//! Mengenali tugas yang bahannya ada di aplikasi lain, supaya aplikasinya dibaca lebih dulu. Hanya mencocokkan kata,
//! dan akibatnya selalu sebuah pertanyaan kepada orangnya.

/// Bagian kata yang ada di semua bentuk kerjanya: "baca", "membaca", "bacakan".
const READING: [&str; 13] = [
    "baca", "riksa", "rangkum", "ringkas", "lapor", "lihat", "analis", "antau", "injau", "rekap", "simpul",
    "cek", "buka",
];
const TALKING: [&str; 10] =
    ["chat", "pesan", "grup", "group", "percakapan", "obrolan", "diskusi", "unread", "inbox", "wa"];
/// Aplikasi percakapan yang dikenali walaupun sedang tertutup dan belum didaftarkan.
const TALK_APPS: [&str; 4] = ["WhatsApp", "Telegram", "Slack", "Discord"];
/// Nama yang biasa ditulis orang untuk sebuah aplikasi.
const NICKNAMES: [(&str, &str); 1] = [("whatsapp", "wa")];
/// Kata sebelum nama aplikasi yang menjadi tujuan, bukan sumber: "kirim ke WhatsApp".
const TOWARD: [&str; 6] = ["ke", "untuk", "lewat", "via", "melalui", "to"];

/// Tugasnya meminta sesuatu dibaca.
pub fn wants_reading(text: &str) -> bool {
    words(text).iter().any(|word| READING.iter().any(|part| word.contains(part)))
}

/// Yang dibaca adalah percakapan.
pub fn is_about_talks(text: &str) -> bool {
    words(text).iter().any(|word| TALKING.contains(&word.as_str()))
}

/// Aplikasi percakapan yang disebut tugasnya sebagai sumber.
pub fn talk_app(text: &str) -> Option<&'static str> {
    TALK_APPS.into_iter().find(|app| mentions(text, app))
}

/// Nama itu disebut sebagai sumbernya. Besar kecil huruf dan tanda baca tidak dibedakan.
pub fn mentions(text: &str, name: &str) -> bool {
    let (text, name) = (words(text), words(name));
    let is_named = |name: &[String]| {
        !name.is_empty()
            && text.windows(name.len()).enumerate().any(|(at, found)| {
                found == name && !at.checked_sub(1).is_some_and(|at| TOWARD.contains(&text[at].as_str()))
            })
    };
    let nickname = NICKNAMES.iter().find(|(full, _)| name == [*full]);
    is_named(&name) || nickname.is_some_and(|(_, short)| is_named(&[(*short).to_owned()]))
}

fn words(text: &str) -> Vec<String> {
    let words = text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    words.map(str::to_lowercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_to_read_are_recognised_in_their_usual_forms() {
        for text in [
            "periksa semua group whatsapp, baca semua pesan yang belum dibaca dan laporkan",
            "rangkum semua isi chat disemua group dan laporkan",
            "Tolong analisa grup WA",
            "Memantau percakapan tim",
        ] {
            assert!(wants_reading(text) && is_about_talks(text), "{text}");
        }
        for text in ["Tulis caption promosi kopi", "Susun jadwal shift", ""] {
            assert!(!wants_reading(text), "{text}");
        }
    }

    #[test]
    fn a_talk_app_is_known_before_it_is_allowed() {
        assert_eq!(talk_app("Laporkan chat wa"), Some("WhatsApp"));
        assert_eq!(talk_app("Rangkum grup SLACK"), Some("Slack"));
        for text in ["Rangkum penjualan lalu kirim ke WhatsApp", "Rangkum laporan stok"] {
            assert_eq!(talk_app(text), None, "{text}");
        }
    }

    #[test]
    fn an_app_counts_only_as_a_source() {
        // Nama WhatsApp di macOS diawali tanda arah tulisan yang tidak terlihat.
        let app = "\u{200e}WhatsApp";
        for text in ["Rangkum chat WhatsApp.", "laporan chat wa hari ini", "baca grup di whatsapp"] {
            assert!(mentions(text, app), "{text}");
        }
        for text in [
            "rangkum penjualan lalu kirim ke WhatsApp",
            "laporkan lewat wa",
            "wawancara pelamar",
            "whatsappweb",
        ] {
            assert!(!mentions(text, app), "{text}");
        }
        assert!(mentions("baca buku besar minggu ini", "Buku besar") && !mentions("baca buku", "Buku besar"));
        assert!(!mentions("baca semuanya", "\u{200e}"));
        assert!(mentions("Kirim ke WhatsApp ringkasan grup WhatsApp", app));
    }
}
