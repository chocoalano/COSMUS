//! Catatan kerja untuk diagnosa. Isinya hanya kata dari kode sumber ini, ID run, dan angka, sehingga teks layar, isi
//! dokumen, token, dan nama orang tidak punya jalan masuk. Aturannya di `docs/06-security.md` bagian "Catatan kerja".

use std::{
    collections::{BTreeMap, VecDeque},
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use cosmus_storage_sqlite::prepare_dir;
use serde_json::json;

const FILE_BYTES: u64 = 512 * 1024;
const FILES: usize = 4;
const LIFE_MS: i64 = 14 * 86_400_000;
/// Yang tampil di Pengaturan.
const RECENT: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub at_ms: i64,
    pub name: &'static str,
    /// Kode dari `docs/04-api-contract.md`, atau nama bagian yang mengalaminya.
    pub code: Option<&'static str>,
    pub run_id: Option<String>,
    pub is_failure: bool,
}

impl Event {
    fn line(&self) -> String {
        json!({
            "at": self.at_ms,
            "event": self.name,
            "code": self.code,
            "run": self.run_id,
            "failed": self.is_failure,
        })
        .to_string()
    }
}

/// Pekerjaan latar yang berhenti karena kesalahan program dan dimulai lagi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trouble {
    pub times: u32,
    pub at_ms: i64,
}

#[derive(Default)]
struct Book {
    recent: VecDeque<Event>,
    troubles: BTreeMap<&'static str, Trouble>,
}

/// Semua nama di catatan kerja. Yang baru ditambahkan di sini supaya punya kalimat untuk pengguna.
pub const EVENTS: &[&str] = &[
    "app.started",
    "part.crashed",
    "run.started",
    "run.ended",
    "order.failed",
    "run.unsaved",
    "step.unsaved",
    "report.unsaved",
    "film.unsaved",
    "copy.made",
    "copy.failed",
    "anchor.failed",
    "transfer.recovery_failed",
    "workspace.not_opened",
    "workspace.not_resumed",
    "workspace.resumed",
    "workspace.frozen",
    "workspace.thawed",
    "workspace.restored",
    "workspace.older_accepted",
    "workspace.deleted",
    "workspace.delete_unfinished",
    "update.checked",
    "update.refused",
    "update.installed",
    "update.failed",
    "pilot.license_ended",
    "pilot.not_entered",
    "pilot.wind_down",
];

pub(crate) struct Journal {
    folder: PathBuf,
    book: Mutex<Book>,
}

impl Journal {
    pub fn new(data_dir: &Path) -> Self {
        Self { folder: data_dir.join("log"), book: Mutex::default() }
    }

    pub fn note(&self, at_ms: i64, name: &'static str) {
        self.write(Event { at_ms, name, code: None, run_id: None, is_failure: false });
    }

    /// Akhir sebuah run. `code` kosong bila berhasil.
    pub fn run(&self, at_ms: i64, name: &'static str, run_id: &str, code: Option<&'static str>) {
        // ID dibuat COSMUS sendiri. Yang lain tidak ikut tertulis.
        let run_id = is_id(run_id).then(|| run_id.to_owned());
        self.write(Event { at_ms, name, code, run_id, is_failure: code.is_some() });
    }

    pub fn failure(&self, at_ms: i64, name: &'static str, code: &'static str) {
        self.write(Event { at_ms, name, code: Some(code), run_id: None, is_failure: true });
    }

    pub fn crash(&self, at_ms: i64, part: &'static str) -> u32 {
        debug_assert!(crate::DUTIES.contains(&part), "{part} belum ada di DUTIES");
        let times = {
            let mut book = self.book();
            let trouble = book.troubles.entry(part).or_insert(Trouble { times: 0, at_ms });
            *trouble = Trouble { times: trouble.times.saturating_add(1), at_ms };
            trouble.times
        };
        self.failure(at_ms, "part.crashed", part);
        times
    }

    pub fn troubles(&self) -> BTreeMap<&'static str, Trouble> {
        self.book().troubles.clone()
    }

    pub fn recent(&self) -> Vec<Event> {
        self.book().recent.iter().rev().cloned().collect()
    }

    /// Seluruh catatan yang masih tersimpan, yang tertua lebih dulu.
    pub fn text(&self) -> String {
        let _one = self.book();
        (0..FILES).rev().filter_map(|index| fs::read_to_string(self.file(index)).ok()).collect()
    }

    /// Kegagalan menulis tidak menghentikan apa pun, karena catatan ini bukan bukti dan bukan syarat.
    fn write(&self, event: Event) {
        debug_assert!(EVENTS.contains(&event.name), "{} belum ada di EVENTS", event.name);
        let mut book = self.book();
        let line = event.line();
        let at_ms = event.at_ms;
        book.recent.push_back(event);
        if book.recent.len() > RECENT {
            book.recent.pop_front();
        }
        let _ = self.append(&line, at_ms);
    }

    fn append(&self, line: &str, now_ms: i64) -> Result<(), Box<dyn std::error::Error>> {
        prepare_dir(&self.folder)?;
        let current = self.file(0);
        if current.metadata().is_ok_and(|file| file.len() > FILE_BYTES) {
            for index in (1..FILES).rev() {
                let _ = fs::rename(self.file(index - 1), self.file(index));
            }
        }
        for index in 0..FILES {
            if self.last_line_is_old(index, now_ms) {
                fs::remove_file(self.file(index))?;
            }
        }
        let mut options = OpenOptions::new();
        options.append(true).create(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(current)?;
        writeln!(file, "{line}")?;
        // Umurnya dibandingkan dengan jam COSMUS, jadi waktunya juga dari sana. Jam sistem berkas bisa berbeda, dan
        // selisih dua minggu membuat tiap baris menghapus baris sebelumnya.
        file.set_modified(std::time::UNIX_EPOCH + Duration::from_millis(now_ms.try_into()?))?;
        Ok(())
    }

    fn last_line_is_old(&self, index: usize, now_ms: i64) -> bool {
        let modified = self.file(index).metadata().and_then(|file| file.modified()).ok();
        let written = modified.and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
        written.is_some_and(|at| now_ms - i64::try_from(at.as_millis()).unwrap_or(i64::MAX) > LIFE_MS)
    }

    fn file(&self, index: usize) -> PathBuf {
        self.folder.join(if index == 0 { "cosmus.jsonl".into() } else { format!("cosmus.{index}.jsonl") })
    }

    fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn is_id(text: &str) -> bool {
    text.len() == 36 && text.bytes().all(|byte| byte == b'-' || byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_from_the_code_and_ids_are_written() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::new(dir.path());
        journal.run(1, "run.ended", "rahasia: Budi 0812", Some("MODEL_TIMEOUT"));
        journal.run(2, "run.ended", "0198f3a0-0000-7000-8000-000000000001", None);
        let text = journal.text();
        assert!(!text.contains("Budi"), "{text}");
        assert!(text.contains("0198f3a0-0000-7000-8000-000000000001") && text.contains("MODEL_TIMEOUT"));
        assert_eq!(journal.recent()[0].at_ms, 2, "yang terbaru lebih dulu");
    }

    /// Nama yang belum terdaftar menghentikan pekerja yang mencatatnya, tepat saat ada yang gagal.
    #[test]
    fn every_name_that_is_written_is_known() {
        let mut names = Vec::new();
        let mut paths = vec![PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))];
        while let Some(path) = paths.pop() {
            if path.is_dir() {
                paths.extend(fs::read_dir(path).unwrap().map(|entry| entry.unwrap().path()));
                continue;
            }
            let source = fs::read_to_string(path).unwrap();
            let calls = source.split("journal.").skip(1);
            for call in
                calls.filter(|call| ["note(", "failure(", "run("].iter().any(|kind| call.starts_with(kind)))
            {
                let name = call.split('"').nth(1).unwrap().to_owned();
                assert!(EVENTS.contains(&name.as_str()), "{name} belum ada di EVENTS");
                names.push(name);
            }
        }
        // Yang ini dicatat lewat `crash`.
        for name in EVENTS.iter().filter(|name| **name != "part.crashed") {
            assert!(names.iter().any(|written| written == name), "{name} tidak pernah dicatat");
        }
    }

    /// Umurnya dihitung dari waktu kejadiannya, bukan dari jam yang dipakai sistem berkas.
    #[test]
    fn a_new_line_never_erases_the_one_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::new(dir.path());
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        let ahead = i64::try_from(now.as_millis()).unwrap() + 2 * LIFE_MS;
        journal.failure(ahead, "order.failed", "STORAGE");
        journal.note(ahead + 1, "copy.made");
        let text = journal.text();
        assert!(text.contains("order.failed") && text.contains("copy.made"), "{text}");
    }

    #[test]
    fn the_journal_rotates_and_forgets() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::new(dir.path());
        prepare_dir(&journal.folder).unwrap();
        for _ in 0..FILES + 2 {
            fs::write(journal.file(0), vec![b'x'; usize::try_from(FILE_BYTES).unwrap() + 1]).unwrap();
            journal.note(1, "app.started");
        }
        assert_eq!(fs::read_dir(&journal.folder).unwrap().count(), FILES);
        assert!(journal.file(0).metadata().unwrap().len() < 200);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        journal.note(i64::try_from(now.as_millis()).unwrap() + LIFE_MS + 60_000, "app.started");
        assert_eq!(fs::read_dir(&journal.folder).unwrap().count(), 1, "yang lewat dua minggu hilang");
        assert_eq!(journal.crash(5, "cloud"), 1);
        assert_eq!(journal.crash(6, "cloud"), 2);
        assert_eq!(journal.troubles()["cloud"], Trouble { times: 2, at_ms: 6 });
    }
}
