//! Tujuan pengiriman bukti: nomor WhatsApp pemilik produk.

/// Nomor internasional, hanya angka, seperti yang diminta `wa.me`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Phone(String);

impl Phone {
    /// Menerima `+62 812-3456-7890`. Nomor lokal seperti `0812…` ditolak, karena negaranya tidak bisa ditebak.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let digits = text.strip_prefix('+').unwrap_or(text);
        if !digits.chars().all(|c| c.is_ascii_digit() || matches!(c, ' ' | '-' | '(' | ')')) {
            return None;
        }
        let digits: String = digits.chars().filter(char::is_ascii_digit).collect();
        ((8..=15).contains(&digits.len()) && !digits.starts_with('0')).then_some(Self(digits))
    }

    pub fn digits(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Phone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "+{}", self.0)
    }
}

/// Pesan yang terisi di chat. Isinya hanya ID bukti. Identitas lainnya ada di PDF yang dilampirkan peserta.
pub fn chat_message(evidence_id: &str) -> String {
    format!(
        "Halo, saya mengirim bukti persetujuan uji coba COSMUS dengan ID {evidence_id}. PDF-nya saya lampirkan di \
         chat ini."
    )
}

pub fn chat_url(to: &Phone, evidence_id: &str) -> String {
    let mut url = format!("https://wa.me/{}?text=", to.digits());
    for byte in chat_message(evidence_id).bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            url.push(char::from(byte));
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
}
