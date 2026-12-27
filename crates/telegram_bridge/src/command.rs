//! Daftar perintah yang tertutup. Teksnya harus sama persis, tanpa tebakan. Hanya tugas dan catatan revisi yang boleh
//! memuat teks bebas, dan teks itu diteruskan utuh sebagai isi, tidak pernah ditafsirkan di sini.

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
    Agents,
    /// Nama agen dan tugasnya, seperti yang ditulis orangnya.
    Task(String),
    /// Kode tugas, juga untuk yang di bawah.
    Result(String),
    Accept(String),
    Work {
        task: String,
        is_cloud: bool,
    },
    Revise {
        /// Kosong bila kodenya tidak ditulis, sehingga tugasnya dicari seperti untuk [`Self::Say`].
        task: Option<String>,
        note: String,
    },
    /// Kalimat biasa, tanpa perintah.
    Say(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Misread {
    Unknown,
    RunUsage,
    CancelUsage,
    TaskUsage,
    CodeUsage,
    ReviseUsage,
}

impl Command {
    /// `bot` adalah nama bot ini, karena Telegram kadang menambahkannya di belakang perintah.
    pub fn parse(text: &str, bot: &str) -> Result<Self, Misread> {
        if let Some(command) = Self::free(text, bot) {
            return command;
        }
        let said = text.trim();
        if !said.is_empty() && !said.starts_with('/') {
            return Ok(Self::Say(said.into()));
        }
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
            ("/agents", None) => Ok(Self::Agents),
            ("/result", Some(task)) if is_reference(task) => Ok(Self::Result(task.to_ascii_lowercase())),
            ("/accept", Some(task)) if is_reference(task) => Ok(Self::Accept(task.to_ascii_lowercase())),
            ("/work", Some(rest)) => {
                let (task, is_cloud) = rest.strip_suffix(" cloud").map_or((rest, false), |task| (task, true));
                if !is_reference(task) {
                    return Err(Misread::CodeUsage);
                }
                Ok(Self::Work { task: task.to_ascii_lowercase(), is_cloud })
            }
            ("/result" | "/accept" | "/work", _) => Err(Misread::CodeUsage),
            _ => Err(Misread::Unknown),
        }
    }
}

impl Command {
    /// Perintah yang memuat teks bebas. `None` bila bukan salah satunya.
    fn free(text: &str, bot: &str) -> Option<Result<Self, Misread>> {
        let text = text.trim();
        if text.starts_with('@') {
            return Some(Ok(Self::Task(text.into())));
        }
        let (word, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let word = match word.split_once('@') {
            Some((word, name)) if name == bot => word,
            Some(_) => return None,
            None => word,
        };
        let rest = rest.trim();
        match word {
            "/task" if rest.is_empty() => Some(Err(Misread::TaskUsage)),
            "/task" => Some(Ok(Self::Task(rest.into()))),
            "/revise" => {
                let (first, note) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                let (first, note) = (first.trim_end_matches([':', ',']), note.trim());
                Some(if is_reference(first) && !note.is_empty() {
                    Ok(Self::Revise { task: Some(first.to_ascii_lowercase()), note: note.into() })
                } else if rest.is_empty() || looks_like_a_code(first) {
                    Err(Misread::ReviseUsage)
                } else {
                    Ok(Self::Revise { task: None, note: rest.into() })
                })
            }
            _ => None,
        }
    }
}

/// Kode pendek sebuah run atau tugas: delapan karakter terakhir ID-nya, yang acak.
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

/// Kode tanpa catatan, atau kode yang salah ketik. Tidak boleh dikira awal sebuah catatan.
fn looks_like_a_code(text: &str) -> bool {
    text.len() >= REFERENCE_BYTES - 2
        && text.bytes().all(|b| b.is_ascii_hexdigit())
        && text.bytes().any(|b| b.is_ascii_digit())
}
