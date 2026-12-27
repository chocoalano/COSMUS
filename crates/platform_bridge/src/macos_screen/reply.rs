//! Mengirim satu balasan yang disetujui: membuka percakapannya, menulis di kolom pesannya, lalu menekan Enter sekali.
//! Judul percakapan dan seluruh isi kolomnya dibaca lagi tepat sebelum Enter.

use std::{
    thread,
    time::{Duration, Instant},
};

use cosmus_approval::plain;

use super::{FOCUS, FRESH, GLIDE, SEEK_FAR, SETTLE, TRIES, Visit, again_while_unanswered};
use crate::{
    BridgeError, Outcome,
    macos_ax::{Field, comes_true, comes_true_within},
    macos_hand as hand,
    sight::{Line, Sight},
};

/// Titik yang diperiksa dari dasar jendela ke atas untuk menemukan kolom pesannya.
const FROM_BOTTOM: std::ops::RangeInclusive<u8> = 2..=15;
const APART: f64 = 8.;
/// Aplikasinya boleh sedikit terlambat menyebutkan yang baru diketik.
const ECHO: Duration = Duration::from_secs(2);
/// Bagian kata yang harus terlihat di percakapannya sesudah dikirim, dalam persen. Pembaca layar sesekali salah huruf.
const SEEN_PERCENT: usize = 70;
/// Kata yang lebih pendek terlalu sering ada di pesan lain.
const LONG_WORD: usize = 3;

impl Visit<'_> {
    /// `Err` selalu berarti pesannya tidak dikirim.
    pub(super) fn reply(&self, name: &str, value: &str) -> Result<Outcome, BridgeError> {
        if self.undisturbed(|_| self.open(name, &[], SEEK_FAR))?.is_none() {
            return Err(BridgeError::Moved);
        }
        let (sight, _) = self.at_talk(name)?;
        let heading = sight.exact_heading(name).ok_or(BridgeError::Moved)?;
        let field = self.composer(heading)?;
        if field.is_secret || hand::is_secret_input() {
            return Err(BridgeError::SecretField);
        }
        // Sisa percobaan sebelumnya yang belum terkirim isinya sama, jadi tidak diketik dua kali.
        let is_there = is_same_text(&field.written(), value);
        if !is_there && !field.written().is_empty() {
            return Err(BridgeError::Occupied);
        }
        self.aim(&field, heading)?;
        let typed = if is_there { Ok(()) } else { self.fill(&field, value) };
        let is_ready = typed.and_then(|()| again_while_unanswered(|| self.recheck(&field, name, value)));
        if let Err(error) = is_ready {
            return Err(take_back(&field, value, error));
        }
        if !self.hand().enter() {
            return Err(take_back(&field, value, BridgeError::Unsent));
        }
        // Mulai dari sini pesannya mungkin sudah terkirim, jadi tidak pernah diulang.
        let is_sent = comes_true(|| field.written().is_empty()) && comes_true(|| self.shows(name, value));
        Ok(if is_sent { Outcome::Verified } else { Outcome::Uncertain })
    }

    /// Layar dengan judul yang persis sama, dibaca oleh pengenal yang teliti.
    fn at_talk(&self, name: &str) -> Result<(Sight, Instant), BridgeError> {
        for _ in 0..TRIES {
            let (now, sight, since) = self.eye.look_now(self.title)?;
            if (now.id, now.area) != (self.window.id, self.window.area) {
                return Err(BridgeError::Moved);
            }
            if sight.namesakes(name) > 1 {
                return Err(BridgeError::Ambiguous);
            }
            if sight.exact_heading(name).is_some() {
                return Ok((sight, since));
            }
            thread::sleep(GLIDE);
        }
        Err(BridgeError::Moved)
    }

    fn at_the_bottom(&self, heading: &Line) -> impl Iterator<Item = (f64, f64)> + use<> {
        let across = self.beside(heading).0;
        let bottom = self.window.area.y + self.window.area.height;
        FROM_BOTTOM.map(move |step| (across, bottom - f64::from(step) * APART))
    }

    /// Kolom pesan percakapan yang terbuka. Yang dinamai pembuat aplikasinya didahulukan daripada yang hanya letaknya
    /// cocok.
    fn composer(&self, heading: &Line) -> Result<Field, BridgeError> {
        let lowest = match self.at_the_bottom(heading).find_map(|at| self.screen.field_at(at)) {
            Some(field) if field.is_composer => return Ok(field),
            lowest => lowest,
        };
        // Jendela yang terlalu besar untuk dijelajahi tidak menghalangi kolom yang sudah terlihat.
        let mut named = self.screen.composers(self.title).unwrap_or_default();
        match (named.pop(), named.is_empty()) {
            (Some(field), true) => Ok(field),
            (Some(_), false) => Err(BridgeError::Ambiguous),
            (None, _) => lowest.ok_or(BridgeError::Unproven),
        }
    }

    /// Mengarahkan ketikan ke kolom itu, dengan klik hanya bila aplikasinya tidak menurut.
    fn aim(&self, field: &Field, heading: &Line) -> Result<(), BridgeError> {
        let is_ready = || self.screen.is_typing_into(field);
        (self.before)()?;
        if is_ready() {
            return Ok(());
        }
        field.focus();
        if comes_true_within(FOCUS, is_ready) {
            return Ok(());
        }
        let is_there = |at: &(f64, f64)| self.screen.field_at(*at).is_some_and(|other| other.is_same(field));
        let at = self.at_the_bottom(heading).find(is_there).ok_or(BridgeError::Unproven)?;
        (self.before)()?;
        self.hand().click(self.window.id, at)?;
        thread::sleep(SETTLE);
        if comes_true_within(FOCUS, is_ready) { Ok(()) } else { Err(BridgeError::Unproven) }
    }

    fn fill(&self, field: &Field, value: &str) -> Result<(), BridgeError> {
        let may_go_on = || (self.before)().is_ok() && self.screen.is_typing_into(field);
        if !self.hand().write(value, &may_go_on) {
            (self.before)()?;
            return Err(BridgeError::Unsent);
        }
        let is_filled = || is_same_text(&field.written(), value);
        if comes_true_within(ECHO, is_filled) { Ok(()) } else { Err(BridgeError::Altered) }
    }

    /// Semua yang menentukan ke mana dan apa yang dikirim, dibaca lagi tepat sebelum Enter.
    fn recheck(&self, field: &Field, name: &str, value: &str) -> Result<(), BridgeError> {
        let (_, since) = self.at_talk(name)?;
        let now = self.eye.only(self.title)?;
        if (now.id, now.area) != (self.window.id, self.window.area) {
            return Err(BridgeError::Moved);
        }
        if hand::is_secret_input() {
            return Err(BridgeError::SecretField);
        }
        if since.elapsed() > FRESH {
            return Err(BridgeError::TargetUnavailable);
        }
        if !is_same_text(&field.written(), value) || !self.screen.is_typing_into(field) {
            return Err(BridgeError::Unsent);
        }
        (self.before)()
    }

    fn shows(&self, name: &str, value: &str) -> bool {
        let Ok((sight, _)) = self.look() else { return false };
        let talk = sight.exact_heading(name).and_then(|heading| sight.under_heading(&heading.text));
        talk.is_some_and(|sight| is_shown(&sight.text(), value))
    }
}

/// Menghapus ketikan COSMUS sendiri yang tidak jadi dikirim. Yang bukan awal dari pesannya dibiarkan, karena mungkin
/// ditulis orangnya.
fn take_back(field: &Field, value: &str, error: BridgeError) -> BridgeError {
    let is_ours = || clean(value).starts_with(&clean(&field.written()));
    if is_ours() {
        field.clear();
    }
    if comes_true_within(FOCUS, || field.written().is_empty()) || error == BridgeError::Altered {
        error
    } else {
        BridgeError::Unsent
    }
}

/// Tanda kutip, elipsis, dan spasi yang dirapikan aplikasinya tidak mengubah isi pesannya. Yang lain harus sama persis.
fn is_same_text(one: &str, other: &str) -> bool {
    clean(one) == clean(other)
}

fn clean(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    for letter in text.trim().chars() {
        match letter {
            '‘' | '’' => clean.push('\''),
            '“' | '”' => clean.push('"'),
            '…' => clean.push_str("..."),
            '\u{a0}' => clean.push(' '),
            // Hanya memilih rupa emoji di depannya.
            '\u{fe0f}' => {}
            letter => clean.push(letter),
        }
    }
    clean
}

fn is_shown(seen: &str, value: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        plain(text).split(' ').filter(|word| word.chars().count() >= LONG_WORD).map(Into::into).collect()
    };
    let (seen, wanted) = (words(seen), words(value));
    let found = wanted.iter().filter(|word| seen.contains(word)).count();
    found * 100 >= wanted.len() * SEEN_PERCENT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_tidied_marks_are_the_same_text() {
        for (one, other) in [
            ("Baik, Pak.", " Baik, Pak. "),
            ("\"Siap\" kata Budi's...", "“Siap” kata Budi’s…"),
            ("Terima kasih ❤️", "Terima\u{a0}kasih ❤"),
        ] {
            assert!(is_same_text(one, other), "{one} / {other}");
        }
        for (one, other) in [
            ("Baik, Pak.", "Baik, Pak"),
            ("Saya transfer 100", "Saya transfer 1000"),
            ("besok", "Besok"),
            ("", "a"),
        ] {
            assert!(!is_same_text(one, other), "{one} / {other}");
        }
    }

    #[test]
    fn a_sent_message_is_known_from_most_of_its_words() {
        let value = "Baik, terima kasih atas kabarnya. Besok saya cek stoknya ya.";
        let shown = "Budi: stok habis\nBaik, terima kasih atas kabamya.\nBesok saya cek stoknya ya.\n14.05";
        assert!(is_shown(shown, value));
        assert!(!is_shown("Budi: stok habis\nBesok saya libur\n14.05", value));
        assert!(!is_shown("", value));
        assert!(is_shown("", "👍"), "tidak ada kata yang bisa dicari");
    }
}
