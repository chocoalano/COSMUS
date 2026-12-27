//! Frasa singkat: beberapa kata yang mewakili tulisan yang lebih panjang. Hasilnya hanya tulisan, tidak pernah perintah.
//! Aturannya di `docs/14-fitur-deskdive.md` bagian K.

use crate::is_readable;

/// Frasa yang boleh tersimpan di satu ruang kerja.
pub const PHRASES: usize = 50;
pub const PHRASE_CHARS: usize = 80;
/// Muat di setiap kolom yang menerima perintah.
pub const MEANING_CHARS: usize = 2_000;

/// Bentuk yang dibandingkan: huruf kecil, satu spasi antar kata, dan tanpa tanda baca di akhir.
pub fn folded(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    words.trim_end_matches(['.', '!', '?', ',', ';', ':', ' ']).to_owned()
}

/// Satu baris yang bisa dibaca, dan bukan perintah chat.
pub fn is_phrase(text: &str) -> bool {
    let folded = folded(text);
    is_readable(text.trim(), PHRASE_CHARS) && folded.chars().count() >= 2 && !folded.starts_with('/')
}

/// Tulisan panjangnya. Bukan perintah chat, juga bukan di balik karakter yang tidak terlihat.
pub fn is_meaning(text: &str) -> bool {
    let text = text.trim();
    let lines = text.lines().filter(|line| !line.trim().is_empty());
    (1..=MEANING_CHARS).contains(&text.chars().count())
        && !text.starts_with('/')
        && lines.into_iter().all(|line| is_readable(&line.replace('\t', " "), MEANING_CHARS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phrase_is_the_same_however_it_is_written() {
        for said in ["Laporan mingguan", " laporan   MINGGUAN. ", "laporan\nmingguan?!"] {
            assert_eq!(folded(said), "laporan mingguan", "{said:?}");
        }
        assert_ne!(folded("laporan mingguan toko"), folded("laporan mingguan"));
    }

    /// T169: tidak ada bentuk yang bisa menjadi perintah chat.
    #[test]
    fn neither_side_can_become_a_command() {
        for bad in ["/run", " /run laporan", "a", "", "  ", "dua\nbaris", "la\u{200b}poran", &"x".repeat(81)]
        {
            assert!(!is_phrase(bad), "{bad:?}");
        }
        for bad in ["/run laporan", "\n /accept 1a2b3c4d", "", " ", "\u{200b}/run x", &"x".repeat(2_001)] {
            assert!(!is_meaning(bad), "{bad:?}");
        }
        assert!(is_phrase("laporan mingguan"));
        assert!(is_meaning(
            "Raka rangkum semua grup WhatsApp.\n\n- Sebut keputusannya\n\t- Sebut tanggalnya"
        ));
    }
}
