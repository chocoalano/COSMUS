//! Suara: mengisi satu kolom dengan bicara, dan membacakan satu hasil. Aturannya di `docs/06-security.md` bagian "Suara".
//!
//! Tidak ada yang dimulai atau disetujui dari sini. Yang terdengar hanya diserahkan ke pemanggilnya, dan tidak dicatat di
//! mana pun. Memberi tugas dengan bicara ada di `conversation`.

use std::{sync::Arc, time::Duration};

use cosmus_domain::legible;
use cosmus_sso_client::Need;
use cosmus_storage_sqlite::StoreError;
use cosmus_voice::{Heard, Hearing, Voice};
use tokio::{
    sync::{mpsc, oneshot},
    time::{Instant, sleep},
};

use crate::{AppError, AppService, Part};

/// Jarak antar pemeriksaan kunci dan batas waktu.
const TICK: Duration = Duration::from_millis(200);
/// Paling lama satu kali mendengarkan.
pub const LISTEN_MOST: Duration = Duration::from_secs(120);
/// Tanpa kata baru selama ini, mikrofonnya dimatikan.
pub const SILENCE: Duration = Duration::from_secs(8);
/// Batas menunggu kata terakhir sesudah mikrofonnya dimatikan.
const LAST_WORDS: Duration = Duration::from_secs(5);
/// Hasil yang lebih panjang dibacakan sampai di sini.
const SPOKEN_CHARS: usize = 6_000;
const CUT: &str = " Selebihnya ada di layar.";

/// Mengapa mendengarkannya berakhir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Halt {
    /// Dihentikan orangnya.
    Stopped,
    Silent,
    TooLong,
    /// COSMUS atau perangkatnya terkunci.
    Locked,
    /// Mikrofonnya terputus, atau pengenalnya gagal.
    Broken,
}

/// Mikrofonnya mati begitu ini dilepas, juga bila pekerjaannya dibatalkan di tengah.
struct Ear(Arc<dyn Voice>);

impl Drop for Ear {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// Pembacanya diam begitu ini dilepas.
struct Mouth(Arc<dyn Voice>);

impl Drop for Mouth {
    fn drop(&mut self) {
        self.0.hush();
    }
}

impl AppService {
    /// Mikrofon dan pembaca suaranya. Tanpa ini perangkatnya dianggap tidak punya keduanya.
    #[must_use]
    pub fn with_voice(mut self, voice: Arc<dyn Voice>) -> Self {
        self.voice = voice;
        self
    }

    /// Bertanya kepada OS, jadi dipanggil di luar thread layar.
    pub fn hearing(&self) -> Hearing {
        if self.offers(Part::Voice) { self.voice.hearing() } else { Hearing::Unsupported }
    }

    pub fn can_read_aloud(&self) -> bool {
        self.offers(Part::Voice) && self.voice.can_read()
    }

    /// Meminta izin mikrofon dan paket bahasanya kepada OS. Bisa memakan waktu beberapa menit.
    pub fn prepare_voice(&self) -> Result<Hearing, AppError> {
        self.may_use_voice()?;
        Ok(self.voice.prepare())
    }

    fn may_use_voice(&self) -> Result<(), AppError> {
        self.must_offer(Part::Voice)?;
        self.sessions.authorize(Need::Local)?;
        Ok(())
    }

    /// Mendengarkan sampai dihentikan, diam, terkunci, atau lewat batas. `writes` menerima seluruh yang terdengar sejauh ini,
    /// setiap kali berubah. Yang belum selesai membacakan dihentikan dulu.
    pub async fn dictate(&self, writes: impl FnMut(&str) + Send) -> Result<Halt, AppError> {
        self.hear(SILENCE, writes).await
    }

    /// Seperti [`Self::dictate`], dan sesudah ada yang terucap cukup diam selama `pause` untuk mengakhirinya.
    pub(crate) async fn hear(
        &self,
        pause: Duration,
        mut writes: impl FnMut(&str) + Send,
    ) -> Result<Halt, AppError> {
        self.may_use_voice()?;
        self.voice.hush();
        let _turn = self.voice_turn.lock().await;
        self.may_use_voice()?;
        let voice = self.voice.clone();
        let hearing = tokio::task::spawn_blocking(move || voice.hearing()).await;
        if hearing.ok() != Some(Hearing::Ready) {
            return Err(AppError::NoVoice);
        }
        let mut heard = self.open_ear().await?;
        let _ear = Ear(self.voice.clone());
        let since = Instant::now();
        let (mut last, mut last_word, mut halted) = (String::new(), since, None);
        loop {
            let news = tokio::select! {
                news = heard.recv() => Some(news),
                () = sleep(TICK) => None,
            };
            // Yang terucap sesudah terkunci tidak pernah sampai ke kolomnya.
            if !self.is_attended() {
                return Ok(Halt::Locked);
            }
            match news {
                Some(Some(Heard::Text(text))) if text != last => {
                    (last, last_word) = (text, Instant::now());
                    writes(&last);
                }
                Some(Some(Heard::Failed)) => halted = Some((Halt::Broken, Instant::now())),
                Some(Some(Heard::Ended) | None) => {
                    return Ok(halted.map_or(Halt::Stopped, |(halt, _)| halt));
                }
                Some(Some(Heard::Text(_))) | None => {}
            }
            match halted {
                Some((halt, at)) if at.elapsed() > LAST_WORDS => return Ok(halt),
                Some(_) => {}
                None => {
                    let silence = if last.trim().is_empty() { SILENCE } else { pause };
                    let halt = (since.elapsed() >= LISTEN_MOST)
                        .then_some(Halt::TooLong)
                        .or((last_word.elapsed() >= silence).then_some(Halt::Silent));
                    if let Some(halt) = halt {
                        self.voice.stop();
                        halted = Some((halt, Instant::now()));
                    }
                }
            }
        }
    }

    /// Yang sebelumnya bisa masih menyelesaikan kata terakhirnya, jadi dicoba lagi sebentar.
    async fn open_ear(&self) -> Result<mpsc::UnboundedReceiver<Heard>, AppError> {
        let since = Instant::now();
        loop {
            let (tell, heard) = mpsc::unbounded_channel();
            if self.voice.listen(Box::new(move |news| drop(tell.send(news)))) {
                return Ok(heard);
            }
            if since.elapsed() > LAST_WORDS {
                return Err(AppError::NoVoice);
            }
            sleep(TICK).await;
        }
    }

    /// Mengakhiri [`Self::dictate`]. Kata terakhirnya masih menyusul.
    pub fn end_dictation(&self) {
        self.voice.stop();
    }

    /// Run terakhir tugas itu.
    pub fn latest_result(&self, task_id: &str) -> Option<String> {
        let detail = self.open().as_ref()?.workspace.task_detail(task_id).ok()?;
        detail.runs.into_iter().next().map(|run| run.id)
    }

    /// Membacakan hasil satu run sampai selesai, terkunci, atau dilepas. Mikrofonnya dimatikan dulu.
    pub async fn read_result(&self, run_id: &str) -> Result<(), AppError> {
        self.may_use_voice()?;
        let result = self.open().as_ref().ok_or(StoreError::Missing)?.workspace.result_text(run_id)?;
        self.aloud(&spoken(&legible(&result), SPOKEN_CHARS)).await
    }

    /// Membacakan satu teks. [`AppError::NoVoice`] bila perangkatnya tidak punya pembacanya.
    pub(crate) async fn aloud(&self, text: &str) -> Result<(), AppError> {
        self.may_use_voice()?;
        self.voice.stop();
        self.voice.hush();
        let _turn = self.voice_turn.lock().await;
        self.may_use_voice()?;
        let (tell, mut ended) = oneshot::channel();
        if !self.voice.read(text, Box::new(move || _ = tell.send(()))) {
            return Err(AppError::NoVoice);
        }
        let _mouth = Mouth(self.voice.clone());
        loop {
            tokio::select! {
                _ = &mut ended => return Ok(()),
                () = sleep(TICK) => if !self.is_attended() {
                    return Ok(());
                }
            }
        }
    }
}

/// Isi hasil tanpa tanda Markdown, yang tidak berarti apa pun bila diucapkan. Paling banyak `most` karakter.
pub(crate) fn spoken(result: &str, most: usize) -> String {
    let mut said = String::new();
    for line in result.lines() {
        let line = line.trim();
        let is_ruler = !line.is_empty() && line.chars().all(|c| "|-:=*_ ".contains(c));
        if is_ruler || line.starts_with("```") {
            continue;
        }
        let line = line.trim_start_matches(['#', '>', '-', '*', '+', ' ', '|']).trim_end_matches(['|', ' ']);
        let line = line.replace('|', ",").replace(['*', '`', '_'], "");
        let words: Vec<_> = line.split_whitespace().map(without_address).collect();
        if !words.is_empty() {
            said.push_str(&words.join(" "));
            // Jeda di akhir baris, supaya butir daftar tidak menyatu.
            said.push_str(if said.ends_with(['.', '!', '?', ':', ',', ';']) { "\n" } else { ".\n" });
        }
    }
    if let Some((end, _)) = said.char_indices().nth(most) {
        let kept = said[..end].rfind(['.', '!', '?', '\n']).map_or(end, |at| at + 1);
        said.truncate(kept);
        said.push_str(CUT);
    }
    said.trim_end().to_owned()
}

/// Alamat web dibacakan sebagai "tautan", dan tautan Markdown sebagai namanya.
fn without_address(word: &str) -> String {
    let word = match word.split_once("](") {
        Some((name, rest)) => {
            let after = rest.split_once(')').map_or("", |(_, after)| after);
            format!("{}{after}", name.trim_start_matches(['!', '[']))
        }
        None => word.trim_start_matches('[').to_owned(),
    };
    match ["https://", "http://"].iter().find_map(|scheme| word.find(scheme)) {
        Some(at) => format!("{}tautan", &word[..at]),
        None => word,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_is_read_without_its_marks() {
        let result = "## Ringkasan\n\n- **Penjualan** naik 12%\n- Lihat [laporan](https://contoh.id/a) dulu\n\n\
                      | Kota | Jumlah |\n| --- | --- |\n| Bandung | 4 |\n\nSumber: https://contoh.id/b?x=1";
        assert_eq!(
            spoken(result, SPOKEN_CHARS),
            "Ringkasan.\nPenjualan naik 12%.\nLihat laporan dulu.\nKota , Jumlah.\nBandung , 4.\nSumber: tautan."
        );
        assert_eq!(spoken("Selesai.\n```\n---\n", SPOKEN_CHARS), "Selesai.");
    }

    #[test]
    fn a_long_result_stops_at_a_sentence_and_says_so() {
        let said = spoken(&"Satu kalimat pendek. ".repeat(600), SPOKEN_CHARS);
        assert!(
            said.ends_with("Satu kalimat pendek. Selebihnya ada di layar."),
            "{}",
            &said[said.len() - 80..]
        );
        assert!(said.chars().count() <= SPOKEN_CHARS + CUT.len());
    }
}
