//! Daftar perintah yang tertutup. Teksnya harus sama persis, tanpa tebakan.

/// Lebih panjang dari perintah terpanjang yang sah.
const COMMAND_BYTES: usize = 160;
/// Kode workflow lama bisa berakhir dengan UUID.
const SLUG_BYTES: usize = 90;
const REFERENCE_BYTES: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Dengan kode saat memasangkan chat.
    Start(Option<String>),
    Help,
    Status,
    Tasks,
    Approvals,
    /// Kode workflow.
    Run(String),
    /// Kode run.
    Cancel(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Misread {
    Unknown,
    RunUsage,
    CancelUsage,
}

impl Command {
    /// `bot` adalah nama bot ini, karena Telegram kadang menambahkannya di belakang perintah.
    pub fn parse(text: &str, bot: &str) -> Result<Self, Misread> {
        if text.len() > COMMAND_BYTES || !text.bytes().all(|b| b == b' ' || b.is_ascii_graphic()) {
            return Err(Misread::Unknown);
        }
        let (word, rest) = text.split_once(' ').map_or((text, None), |(word, rest)| (word, Some(rest)));
        let word = match word.split_once('@') {
            Some((word, name)) if name == bot => word,
            Some(_) => return Err(Misread::Unknown),
            None => word,
        };
        match (word, rest) {
            ("/start", None) => Ok(Self::Start(None)),
            ("/start", Some(code)) if is_word(code) => Ok(Self::Start(Some(code.into()))),
            ("/help", None) => Ok(Self::Help),
            ("/status", None) => Ok(Self::Status),
            ("/tasks", None) => Ok(Self::Tasks),
            ("/approvals", None) => Ok(Self::Approvals),
            ("/run", Some(slug)) if is_slug(slug) => Ok(Self::Run(slug.into())),
            ("/run", _) => Err(Misread::RunUsage),
            ("/cancel", Some(run)) if is_reference(run) => Ok(Self::Cancel(run.to_ascii_lowercase())),
            ("/cancel", _) => Err(Misread::CancelUsage),
            _ => Err(Misread::Unknown),
        }
    }
}

/// Kode pendek sebuah run: delapan karakter terakhir ID-nya, yang acak.
pub fn reference(run_id: &str) -> &str {
    run_id.len().checked_sub(REFERENCE_BYTES).and_then(|from| run_id.get(from..)).unwrap_or(run_id)
}

fn is_word(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn is_slug(text: &str) -> bool {
    (1..=SLUG_BYTES).contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_reference(text: &str) -> bool {
    text.len() == REFERENCE_BYTES && text.bytes().all(|b| b.is_ascii_hexdigit())
}
