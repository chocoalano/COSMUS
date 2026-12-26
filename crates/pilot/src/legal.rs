//! Naskah legal. Ditulis di `docs/legal` dengan Markdown yang sangat terbatas, lalu diisi dari konfigurasi yang sudah
//! diverifikasi. Naskah yang masih memuat penanda kosong tidak pernah ditampilkan untuk disetujui.

use std::collections::BTreeMap;

use crate::{hex_digest, pdf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Terms,
    Privacy,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LegalError {
    #[error("naskah belum lengkap: {}", .0.join(", "))]
    Unfilled(Vec<String>),
    #[error("naskah memuat karakter yang tidak bisa dicetak")]
    Unprintable,
}

/// Nilai untuk penanda `{{NAMA}}`.
pub type Facts = BTreeMap<String, String>;

/// Satu versi naskah yang sudah lengkap. Salinannya disimpan bersama persetujuannya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub version: String,
    /// Tanggal mulai berlaku, seperti yang ditampilkan.
    pub effective: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part<'a> {
    Title(&'a str),
    Heading(&'a str),
    Paragraph(String),
    Item(String),
}

impl Document {
    pub fn fill(template: &str, version: &str, effective: &str, facts: &Facts) -> Result<Self, LegalError> {
        let mut text = template.trim().to_owned();
        text = text.replace("{{VERSI}}", version).replace("{{TANGGAL_BERLAKU}}", effective);
        for (name, value) in facts.iter().filter(|(_, value)| !value.trim().is_empty()) {
            text = text.replace(&format!("{{{{{name}}}}}"), value.trim());
        }
        let left = blanks(&text);
        if !left.is_empty() {
            return Err(LegalError::Unfilled(left));
        }
        if !text.chars().all(|c| c == '\n' || pdf::code_of(c).is_some()) {
            return Err(LegalError::Unprintable);
        }
        Ok(Self { version: version.to_owned(), effective: effective.to_owned(), text })
    }

    pub fn digest(&self) -> String {
        hex_digest(format!("{}\n{}\n{}", self.version, self.effective, self.text).as_bytes())
    }

    /// Baris yang berurutan menjadi satu paragraf, seperti di Markdown.
    pub fn parts(&self) -> Vec<Part<'_>> {
        let mut parts: Vec<Part<'_>> = Vec::new();
        let mut is_open = false;
        for line in self.text.lines().map(str::trim) {
            let mut starts = |part| {
                parts.push(part);
                is_open = false;
            };
            if line.is_empty() {
                is_open = false;
            } else if let Some(heading) = line.strip_prefix("## ") {
                starts(Part::Heading(heading));
            } else if let Some(title) = line.strip_prefix("# ") {
                starts(Part::Title(title));
            } else if let Some(item) = line.strip_prefix("- ") {
                parts.push(Part::Item(item.to_owned()));
                is_open = true;
            } else if let (true, Some(Part::Paragraph(text) | Part::Item(text))) = (is_open, parts.last_mut())
            {
                text.push(' ');
                text.push_str(line);
            } else {
                parts.push(Part::Paragraph(line.to_owned()));
                is_open = true;
            }
        }
        parts
    }
}

/// Penanda yang masih kosong, masing-masing satu kali.
fn blanks(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some((_, after)) = rest.split_once("{{") {
        let Some((name, tail)) = after.split_once("}}") else {
            found.push("penanda yang tidak ditutup".into());
            break;
        };
        if !found.iter().any(|known| known == name) {
            found.push(name.to_owned());
        }
        rest = tail;
    }
    found
}
