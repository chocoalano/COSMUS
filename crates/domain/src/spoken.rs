//! Arti satu kalimat yang diucapkan kepada COSMUS. Hanya mencocokkan kata, dan tidak ada arti yang menyetujui apa pun.

use crate::errand::{mentions, wants_reply, words};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Meaning {
    /// Menghentikan semua yang sedang berjalan.
    StopWork,
    /// Tidak ada lagi yang ingin dikatakan.
    Enough,
    /// Hanya setuju atau menolak, dan itu selalu lewat tombol.
    Verdict,
    /// Bekerja di aplikasi itu dengan Kendali AI. Nilainya urutan aplikasinya di daftar yang diberikan.
    Steer(usize),
    /// Catatan untuk hasil yang baru dibacakan.
    Revise,
    /// Tugas untuk tim.
    Order,
}

/// Tidak mengubah arti kalimat pendek: "tolong berhenti dulu ya".
const FILLER: [&str; 22] = [
    "tolong",
    "dong",
    "ya",
    "yah",
    "cosmus",
    "kosmos",
    "sekarang",
    "saja",
    "dulu",
    "semua",
    "semuanya",
    "itu",
    "ini",
    "deh",
    "sih",
    "nya",
    "kerjanya",
    "otomasi",
    "otomasinya",
    "agen",
    "agennya",
    "oke",
];
const STOP: [&str; 7] = ["berhenti", "stop", "setop", "hentikan", "stopkan", "berhentilah", "hentikanlah"];
const ENOUGH: [&str; 12] = [
    "selesai", "cukup", "sudah", "batal", "batalkan", "tutup", "makasih", "terima", "kasih", "tidak", "jadi",
    "nggak",
];
const VERDICT: [&str; 21] = [
    "ya",
    "iya",
    "yes",
    "ok",
    "oke",
    "okay",
    "sip",
    "siap",
    "setuju",
    "setujui",
    "approve",
    "izinkan",
    "ijinkan",
    "kirim",
    "kirimkan",
    "lanjut",
    "lanjutkan",
    "jalankan",
    "jangan",
    "tolak",
    "tidak",
];
/// Awal kata kerja yang mengubah sesuatu di sebuah aplikasi.
const ACTING: [&str; 17] = [
    "buka", "klik", "ketik", "isi", "tulis", "cari", "gulir", "pilih", "tekan", "geser", "tambah", "atur",
    "ganti", "ubah", "buat", "putar", "simpan",
];
/// Bila ini yang diminta, aplikasinya hanya dibaca.
const REPORTING: [&str; 11] =
    ["baca", "rangkum", "ringkas", "lapor", "analis", "rekap", "simpul", "riksa", "cek", "antau", "lihat"];
const REVISING: [&str; 16] = [
    "revisi",
    "perbaiki",
    "ubah",
    "ganti",
    "ulangi",
    "perpendek",
    "persingkat",
    "panjangkan",
    "tambahkan",
    "jadikan",
    "koreksi",
    "kurangi",
    "hapus",
    "terjemahkan",
    "buat",
    "buatkan",
];
/// Sesudah "buat", yang dimaksud hasil tadi hanya bila kata ini mengikutinya: "buat lebih pendek".
const COMPARING: [&str; 3] = ["lebih", "jadi", "menjadi"];

/// `apps` adalah aplikasi yang boleh dikendalikan. `has_result` berarti sebuah hasil baru saja dibacakan.
pub fn meaning(text: &str, apps: &[impl AsRef<str>], has_result: bool) -> Meaning {
    let words = words(text);
    let core: Vec<&str> = words.iter().map(String::as_str).filter(|word| !FILLER.contains(word)).collect();
    let is_only = |known: &[&str]| !core.is_empty() && core.iter().all(|word| known.contains(word));
    if is_only(&STOP) {
        return Meaning::StopWork;
    }
    // "Oke" dan "ya" sendiri tersaring sebagai pengisi, tetapi tetap sebuah jawaban.
    if core.is_empty() && !words.is_empty() || is_only(&VERDICT) {
        return Meaning::Verdict;
    }
    if is_only(&ENOUGH) {
        return Meaning::Enough;
    }
    if has_result && revises(&core) {
        return Meaning::Revise;
    }
    let has = |starts: &[&str]| words.iter().any(|word| starts.iter().any(|start| word.contains(start)));
    if !wants_reply(text) && has(&ACTING) && !has(&REPORTING) {
        // Nama yang terpanjang, supaya "Google Chrome" tidak terbaca sebagai "Google".
        let named = apps.iter().enumerate().filter(|(_, app)| mentions(text, app.as_ref()));
        if let Some((index, _)) = named.max_by_key(|(_, app)| app.as_ref().len()) {
            return Meaning::Steer(index);
        }
    }
    Meaning::Order
}

fn revises(core: &[&str]) -> bool {
    match core {
        ["buat" | "buatkan", next, ..] => COMPARING.contains(next),
        [first, ..] => REVISING.contains(first) && !first.starts_with("buat"),
        [] => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPS: [&str; 4] = ["TextEdit", "Google", "Google Chrome", "WhatsApp"];

    fn of(text: &str) -> Meaning {
        meaning(text, &APPS, false)
    }

    #[test]
    fn stopping_needs_nothing_but_the_word() {
        for text in
            ["Berhenti.", "stop", "Tolong hentikan sekarang ya", "hentikan semua otomasi", "Stop dulu dong"]
        {
            assert_eq!(of(text), Meaning::StopWork, "{text}");
        }
        // Kata yang sama di dalam sebuah tugas bukan perintah berhenti.
        for text in ["Tulis pengumuman bahwa produksi berhenti besok", "Jelaskan cara menghentikan langganan"]
        {
            assert_eq!(of(text), Meaning::Order, "{text}");
        }
    }

    #[test]
    fn a_verdict_is_never_a_task() {
        for text in
            ["Setuju", "ya", "Oke.", "ya, kirim saja", "izinkan", "Lanjutkan", "setujui semuanya", "tidak"]
        {
            assert_eq!(of(text), Meaning::Verdict, "{text}");
            assert_eq!(meaning(text, &APPS, true), Meaning::Verdict, "{text}");
        }
        assert_eq!(of("Kirim laporan penjualan ke tim"), Meaning::Order);
    }

    #[test]
    fn enough_ends_the_talk() {
        for text in ["selesai", "Cukup.", "sudah cukup, terima kasih", "batal", "tidak jadi", "makasih ya"] {
            assert_eq!(of(text), Meaning::Enough, "{text}");
        }
    }

    #[test]
    fn work_inside_an_app_is_told_from_reading_it() {
        assert_eq!(of("Buka TextEdit lalu tulis surat izin"), Meaning::Steer(0));
        assert_eq!(of("cari harga tiket di Google Chrome"), Meaning::Steer(2));
        for text in [
            "Rangkum pesan WhatsApp yang belum dibaca",
            "buka WhatsApp dan laporkan isinya",
            "balas pesan WhatsApp dari Budi",
            "Tulis promosi kopi",
        ] {
            assert_eq!(of(text), Meaning::Order, "{text}");
        }
        // Aplikasi yang belum boleh dikendalikan tidak ada di daftarnya.
        assert_eq!(of("Buka Keynote lalu buat slide"), Meaning::Order);
    }

    #[test]
    fn a_note_belongs_to_the_result_that_was_just_read() {
        for text in [
            "Buat lebih pendek",
            "tolong perbaiki paragraf pertama",
            "Tambahkan harganya",
            "terjemahkan ke Inggris",
        ] {
            assert_eq!(meaning(text, &APPS, true), Meaning::Revise, "{text}");
            assert_eq!(of(text), Meaning::Order, "{text}");
        }
        assert_eq!(meaning("Buatkan jadwal piket", &APPS, true), Meaning::Order);
    }
}
