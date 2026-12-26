//! File teks yang dipilih pengguna. Isinya data, dan tidak pernah dijalankan atau dipakai sebagai instruksi.

use std::{fs::File, io::Read, path::Path};

use cosmus_domain::work::IMPORT_BYTES;

pub(crate) struct Text {
    pub title: String,
    pub kind: &'static str,
    pub text: String,
}

/// `None` bila bukan file teks UTF-8 berakhiran `.txt` atau `.md`, atau lebih besar dari 5 MiB.
pub(crate) fn read(path: &Path) -> Option<Text> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let kind = match extension.as_str() {
        "md" | "markdown" => "markdown",
        "txt" => "text",
        _ => return None,
    };
    // Selain file biasa, pembacaan bisa menggantung, misalnya pada pipa.
    if !path.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path).ok()?.take(IMPORT_BYTES as u64 + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() > IMPORT_BYTES {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).replace("\r\n", "\n").replace('\r', "\n");
    let title = path.file_stem()?.to_str()?.to_owned();
    Some(Text { title, kind, text })
}
