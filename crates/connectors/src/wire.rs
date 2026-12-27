//! Pesan MCP yang diterima dari server. Bentuk yang tidak dikenal ditolak, dan teksnya dibersihkan dari karakter yang
//! membuatnya tampak berbeda dari isinya.

use cosmus_approval::Tool;
use cosmus_domain::connector::{REPLY_CHARS, TOOL_ABOUT_CHARS, TOOL_NAME_CHARS, TOOLS};
use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;

use crate::schema::is_usable;

/// Versi yang setiap permintaannya berdiri sendiri.
pub const MODERN: &str = "2026-07-28";
/// Versi dengan `initialize`, dari yang terbaru.
pub const LEGACY: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];
/// Kesalahan yang hanya dikirim server versi baru: header tidak cocok, kemampuan kurang, dan versi tidak dikenal.
const MODERN_CODES: [i64; 3] = [-32_020, -32_021, -32_022];
const TITLE_CHARS: usize = 120;
const REASON_CHARS: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WireError {
    #[error("jawaban servernya bukan pesan MCP")]
    Unreadable,
    /// Kalimat dari servernya, sudah dipendekkan. Hanya ditampilkan sebagai kutipan.
    #[error("servernya menolak permintaannya")]
    Refused { code: i64, message: String },
    #[error("versi MCP servernya tidak didukung")]
    Version,
    #[error("servernya meminta isian tambahan yang belum didukung")]
    NeedsInput,
}

#[derive(Deserialize)]
struct Message {
    jsonrpc: String,
    #[serde(default)]
    result: Option<Value>,
    #[serde(default)]
    error: Option<Refusal>,
}

#[derive(Deserialize)]
struct Refusal {
    code: i64,
    #[serde(default)]
    message: String,
}

/// Isi `result` dari satu jawaban JSON-RPC.
pub fn result(body: &[u8]) -> Result<Value, WireError> {
    let message: Message = serde_json::from_slice(body).map_err(|_| WireError::Unreadable)?;
    match message {
        Message { jsonrpc, .. } if jsonrpc != "2.0" => Err(WireError::Unreadable),
        Message { error: Some(Refusal { code, message }), .. } => {
            Err(WireError::Refused { code, message: line(&message, REASON_CHARS) })
        }
        Message { result: Some(result), .. } if result.is_object() => Ok(result),
        _ => Err(WireError::Unreadable),
    }
}

/// Servernya memakai versi baru, tetapi menolak versi atau bentuk permintaannya. Penolakan lain berarti servernya masih
/// memakai `initialize`.
pub fn is_modern_refusal(body: &[u8]) -> bool {
    matches!(result(body), Err(WireError::Refused { code, .. }) if MODERN_CODES.contains(&code))
}

/// Jawaban `server/discover`: servernya mendukung versi yang dipakai COSMUS.
pub fn discovered(result: &Value) -> Result<(), WireError> {
    let versions = result.get("supportedVersions").and_then(Value::as_array).ok_or(WireError::Unreadable)?;
    if versions.iter().any(|version| version == MODERN) { Ok(()) } else { Err(WireError::Version) }
}

/// Jawaban `initialize`: versi yang dipilih servernya.
pub fn initialized(result: &Value) -> Result<&'static str, WireError> {
    let version = result.get("protocolVersion").and_then(Value::as_str).ok_or(WireError::Unreadable)?;
    LEGACY.iter().find(|known| **known == version).copied().ok_or(WireError::Version)
}

/// Satu halaman daftar alat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub tools: Vec<Tool>,
    /// Alat yang bentuknya belum bisa dipakai COSMUS.
    pub left_out: usize,
    pub next: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Offered {
    name: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    input_schema: Value,
    #[serde(default)]
    annotations: Option<Hints>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hints {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    read_only_hint: Option<bool>,
}

pub fn listed(result: &Value) -> Result<Listed, WireError> {
    let offered = result.get("tools").and_then(Value::as_array).ok_or(WireError::Unreadable)?;
    let mut tools: Vec<Tool> = Vec::new();
    for tool in offered.iter().take(TOOLS) {
        if let Some(tool) = usable(tool).filter(|tool| tools.iter().all(|one| one.name != tool.name)) {
            tools.push(tool);
        }
    }
    let next = result.get("nextCursor").and_then(Value::as_str).map(str::to_owned);
    Ok(Listed { left_out: offered.len() - tools.len(), tools, next: next.filter(|next| !next.is_empty()) })
}

fn usable(tool: &Value) -> Option<Tool> {
    let Offered { name, title, description, input_schema, annotations } = Offered::deserialize(tool).ok()?;
    let is_name = (1..=TOOL_NAME_CHARS).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/'));
    if !is_name || !is_usable(&input_schema) {
        return None;
    }
    let Hints { title: hinted, read_only_hint } = annotations.unwrap_or_default();
    let title = title.or(hinted).map(|title| line(&title, TITLE_CHARS)).filter(|title| !title.is_empty());
    let about = clean(description.as_deref().unwrap_or_default(), TOOL_ABOUT_CHARS);
    Some(Tool { name, title, about, schema: input_schema, claims_to_read: read_only_hint == Some(true) })
}

/// Isi jawaban satu panggilan.
#[derive(Clone, PartialEq, Eq)]
pub struct Heard {
    pub text: String,
    /// Alatnya berjalan, tetapi melaporkan kegagalan.
    pub is_error: bool,
    /// Bagian yang bukan teks, atau yang melewati batas panjang.
    pub is_partial: bool,
}

/// Isinya milik layanan orangnya, jadi tidak ikut tercetak.
impl std::fmt::Debug for Heard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Heard({} byte, is_error: {})", self.text.len(), self.is_error)
    }
}

pub fn heard(result: &Value) -> Result<Heard, WireError> {
    if result.get("resultType").is_some_and(|kind| kind != "complete") {
        return Err(WireError::NeedsInput);
    }
    let parts = match result.get("content") {
        None => &[],
        Some(content) => content.as_array().ok_or(WireError::Unreadable)?.as_slice(),
    };
    let text_of = |part: &Value| match part.get("type").and_then(Value::as_str) {
        Some("text") => part.get("text").and_then(Value::as_str).map(str::to_owned),
        Some("resource") => part.pointer("/resource/text").and_then(Value::as_str).map(str::to_owned),
        _ => None,
    };
    let texts: Vec<_> = parts.iter().filter_map(text_of).collect();
    let mut is_partial = texts.len() < parts.len();
    let mut whole = texts.join("\n");
    if whole.trim().is_empty()
        && let Some(data) = result.get("structuredContent").filter(|data| !data.is_null())
    {
        whole = data.to_string();
    }
    let text = clean(&whole, REPLY_CHARS);
    is_partial |= whole.chars().count() > REPLY_CHARS;
    let is_error = result.get("isError").and_then(Value::as_bool).unwrap_or(false);
    Ok(Heard { text, is_error, is_partial })
}

/// Baris dan tab dipertahankan. Karakter kontrol, tak terlihat, dan pengubah arah dibuang, karena bisa menyembunyikan
/// tulisan dari orangnya.
fn clean(text: &str, most: usize) -> String {
    let is_kept = |c: &char| {
        matches!(c, '\n' | '\t')
            || !(c.is_control()
                || matches!(c, '\u{00AD}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
                    | '\u{2060}'..='\u{206F}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{E0000}'..='\u{E0FFF}'))
    };
    text.chars().filter(is_kept).take(most).collect::<String>().trim().to_owned()
}

fn line(text: &str, most: usize) -> String {
    clean(text, usize::MAX).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
}
