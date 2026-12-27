//! Isian alat terhadap bentuk yang diminta servernya. Hanya bagian JSON Schema yang umum yang dinilai. Selebihnya
//! dinilai servernya, dan pemeriksaan di sini hanya supaya model bisa memperbaikinya sebelum ada yang dikirim.

use std::fmt::Write;

use cosmus_domain::connector::ARGUMENT_BYTES;
use serde_json::{Map, Value};
use thiserror::Error;

const SCHEMA_BYTES: usize = 32_000;
const DEPTH: usize = 12;
const HINT_CHARS: usize = 100;
const CHOICES: usize = 20;
/// Permintaan supaya isiannya juga ditulis di header. Belum didukung.
const HEADER_MARK: &str = "x-mcp-header";

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ArgumentError {
    #[error("isiannya bukan objek JSON")]
    NotAnObject,
    #[error("isiannya terlalu panjang")]
    TooLong,
    /// Nama kolomnya, dari skema servernya.
    #[error("isian yang wajib belum ada: {0}")]
    Missing(String),
    #[error("isian yang tidak dikenal: {0}")]
    Unknown(String),
    #[error("jenis isiannya salah: {0}")]
    Wrong(String),
}

/// Bisa dibaca dan diperiksa COSMUS.
pub(crate) fn is_usable(schema: &Value) -> bool {
    let is_object = schema.get("type").is_none_or(|kind| kind == "object");
    schema.is_object()
        && is_object
        && depth(schema) <= DEPTH
        && !mentions(schema, HEADER_MARK)
        && schema.to_string().len() <= SCHEMA_BYTES
}

fn depth(value: &Value) -> usize {
    let deepest = match value {
        Value::Array(items) => items.iter().map(depth).max(),
        Value::Object(map) => map.values().map(depth).max(),
        _ => return 0,
    };
    1 + deepest.unwrap_or(0)
}

fn mentions(value: &Value, key: &str) -> bool {
    match value {
        Value::Array(items) => items.iter().any(|item| mentions(item, key)),
        Value::Object(map) => map.contains_key(key) || map.values().any(|item| mentions(item, key)),
        _ => false,
    }
}

pub fn check_arguments(schema: &Value, arguments: &Value) -> Result<(), ArgumentError> {
    if !arguments.is_object() {
        return Err(ArgumentError::NotAnObject);
    }
    if arguments.to_string().len() > ARGUMENT_BYTES || depth(arguments) > DEPTH {
        return Err(ArgumentError::TooLong);
    }
    Checker { root: schema }.check(schema, arguments, "", 0)
}

struct Checker<'a> {
    root: &'a Value,
}

impl Checker<'_> {
    fn check(&self, schema: &Value, value: &Value, at: &str, level: usize) -> Result<(), ArgumentError> {
        // `true`, `false`, dan rujukan yang berputar dinilai servernya.
        let Some(rules) = schema.as_object().filter(|_| level <= DEPTH) else { return Ok(()) };
        let wrong = || Err(ArgumentError::Wrong(name(at)));
        if let Some(path) = rules.get("$ref").and_then(Value::as_str) {
            let known = path.strip_prefix('#').and_then(|path| self.root.pointer(path));
            return known.map_or(Ok(()), |schema| self.check(schema, value, at, level + 1));
        }
        for key in ["anyOf", "oneOf"] {
            if let Some(choices) = rules.get(key).and_then(Value::as_array) {
                let fits = |schema: &Value| self.check(schema, value, at, level + 1).is_ok();
                if !choices.is_empty() && !choices.iter().any(fits) {
                    return wrong();
                }
            }
        }
        for schema in rules.get("allOf").and_then(Value::as_array).into_iter().flatten() {
            self.check(schema, value, at, level + 1)?;
        }
        if rules.get("type").is_some_and(|kind| !is_kind(kind, value))
            || rules.get("const").is_some_and(|only| only != value)
            || rules.get("enum").and_then(Value::as_array).is_some_and(|all| !all.contains(value))
        {
            return wrong();
        }
        match value {
            Value::Object(fields) => self.fields(rules, fields, at, level),
            Value::Array(items) => {
                let Some(schema) = rules.get("items") else { return Ok(()) };
                items.iter().try_for_each(|item| self.check(schema, item, at, level + 1))
            }
            _ => Ok(()),
        }
    }

    fn fields(
        &self,
        rules: &Map<String, Value>,
        fields: &Map<String, Value>,
        at: &str,
        level: usize,
    ) -> Result<(), ArgumentError> {
        let inside = |key: &str| if at.is_empty() { key.to_owned() } else { format!("{at}.{key}") };
        for key in rules.get("required").and_then(Value::as_array).into_iter().flatten() {
            let Some(key) = key.as_str() else { continue };
            if !fields.contains_key(key) {
                return Err(ArgumentError::Missing(name(&inside(key))));
            }
        }
        let known = rules.get("properties").and_then(Value::as_object);
        let is_closed = rules.get("additionalProperties") == Some(&Value::Bool(false))
            && !rules.contains_key("patternProperties");
        for (key, value) in fields {
            match known.and_then(|known| known.get(key)) {
                Some(schema) => self.check(schema, value, &inside(key), level + 1)?,
                None if is_closed => return Err(ArgumentError::Unknown(name(&inside(key)))),
                None => {}
            }
        }
        Ok(())
    }
}

fn name(at: &str) -> String {
    if at.is_empty() { "isiannya".into() } else { at.chars().take(HINT_CHARS).collect() }
}

fn is_kind(kind: &Value, value: &Value) -> bool {
    let is_one = |kind: &str| match kind {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        "number" => value.is_number(),
        "integer" => value.as_f64().is_some_and(|number| number.fract() == 0.0),
        _ => true,
    };
    match kind {
        Value::String(kind) => is_one(kind),
        Value::Array(kinds) => kinds.iter().filter_map(Value::as_str).any(is_one),
        _ => true,
    }
}

/// Isian yang diminta dalam satu baris pendek untuk tiap kolom, supaya muat di model kecil.
pub fn outline(schema: &Value, most: usize) -> String {
    let mut text = String::new();
    fields(schema, schema, "", 0, &mut text);
    if text.is_empty() {
        return "tanpa isian".into();
    }
    if text.chars().count() > most {
        text = text.chars().take(most).collect();
        text.push('…');
    }
    text
}

fn fields(root: &Value, schema: &Value, at: &str, level: usize, text: &mut String) {
    let schema = seen(root, schema);
    let Some(known) = schema.get("properties").and_then(Value::as_object) else { return };
    let required: Vec<_> = schema
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    for (key, field) in known {
        let field = seen(root, field);
        let path = if at.is_empty() { key.clone() } else { format!("{at}.{key}") };
        let _ = write!(text, "{}{path}: {}", if text.is_empty() { "" } else { "; " }, kind(field));
        if required.contains(&key.as_str()) {
            text.push_str(", wajib");
        }
        let choices = field.get("enum").and_then(Value::as_array).into_iter().flatten().take(CHOICES);
        let choices: Vec<_> = choices.map(Value::to_string).collect();
        if !choices.is_empty() {
            let _ = write!(text, ", salah satu dari {}", choices.join(" "));
        }
        if let Some(hint) = field.get("description").and_then(Value::as_str) {
            let hint = hint.split_whitespace().collect::<Vec<_>>().join(" ");
            let _ = write!(text, " ({})", hint.chars().take(HINT_CHARS).collect::<String>());
        }
        if level < 2 {
            let inner = field.get("items").unwrap_or(field);
            fields(root, inner, &path, level + 1, text);
        }
    }
}

fn seen<'a>(root: &'a Value, schema: &'a Value) -> &'a Value {
    let path = schema.get("$ref").and_then(Value::as_str).and_then(|path| path.strip_prefix('#'));
    path.and_then(|path| root.pointer(path)).unwrap_or(schema)
}

fn kind(field: &Value) -> String {
    let word = |kind: &str| match kind {
        "string" => "teks",
        "integer" => "bilangan bulat",
        "number" => "angka",
        "boolean" => "true atau false",
        "array" => "daftar",
        "object" => "objek",
        _ => "null",
    };
    match field.get("type") {
        Some(Value::String(kind)) => word(kind).into(),
        Some(Value::Array(kinds)) => {
            let kinds: Vec<_> = kinds.iter().filter_map(Value::as_str).map(word).collect();
            kinds.join(" atau ")
        }
        _ => "bebas".into(),
    }
}
