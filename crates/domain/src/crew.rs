//! Menyebut agen dengan namanya: di perintah orang, dan di usulan tugas yang ditulis agen lain. Hanya mencocokkan teks,
//! tidak ada yang ditafsirkan.

use crate::is_readable;

/// Awal baris yang dipakai agen untuk mengusulkan tugas bagi rekannya.
pub const HAND_OUT: &str = "TUGASKAN";
/// Usulan yang dibaca dari satu hasil.
pub const HAND_OUTS: usize = 3;
pub const ORDER_CHARS: usize = 2_000;
/// Awal jawaban agen yang tidak bisa menyelesaikan tugasnya. Sesudahnya titik dua, sebabnya, dan yang dibutuhkan.
pub const STUCK: &str = "BELUM BISA";

/// Tugas yang diusulkan sebuah hasil. Belum menjadi tugas sampai orang menyetujuinya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    /// Urutan agennya di daftar yang diberikan.
    pub agent: usize,
    pub text: String,
}

/// Agen yang namanya mengawali teks ini, dan sisa teksnya. Nama yang terpanjang yang dipakai, supaya "Sari Dewi" tidak
/// terbaca sebagai "Sari".
pub fn addressed<'a>(text: &'a str, names: &[impl AsRef<str>]) -> Option<(usize, &'a str)> {
    let text = text.trim_start().trim_start_matches('@');
    let mut best: Option<(usize, usize)> = None;
    for (index, name) in names.iter().enumerate() {
        let Some(end) = prefix(text, name.as_ref()) else { continue };
        let is_whole = text[end..].chars().next().is_none_or(|next| !next.is_alphanumeric());
        if is_whole && best.is_none_or(|(_, longest)| end > longest) {
            best = Some((index, end));
        }
    }
    let (index, end) = best?;
    Some((index, text[end..].trim_start_matches([':', ',']).trim()))
}

/// Yang menghalangi agennya, bila jawaban ini bukan hasil. Hanya yang diawali [`STUCK`] dan titik dua, jadi laporan yang
/// menyebut "belum bisa" di tengahnya tetap sebuah hasil.
pub fn stuck(text: &str) -> Option<&str> {
    let text = text.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '*' | '#' | '-' | '>'));
    let rest = text[prefix(text, STUCK)?..].trim_start_matches(['*', ' ']);
    Some(rest.strip_prefix(':')?.trim_start_matches(['*', ' ']).trim())
}

/// Usulan yang ditulis sebagai `TUGASKAN @Nama: isinya`, satu baris masing-masing. Baris dengan nama yang tidak dikenal
/// dibiarkan sebagai tulisan biasa. Jawaban yang bukan hasil tidak melahirkan tugas baru.
pub fn orders(text: &str, names: &[impl AsRef<str>]) -> Vec<Order> {
    let mut found: Vec<Order> = Vec::new();
    if stuck(text).is_some() {
        return found;
    }
    for line in text.lines() {
        let line = line.trim().trim_start_matches(['-', '*', '•', ' ']);
        let Some(end) = prefix(line, HAND_OUT) else { continue };
        let rest = line[end..].trim_start_matches(['*', ' ']);
        if !rest.starts_with('@') {
            continue;
        }
        let Some((agent, text)) = addressed(rest, names) else { continue };
        let order = Order { agent, text: text.trim_matches('*').trim().to_owned() };
        if is_readable(&order.text, ORDER_CHARS) && !found.contains(&order) && found.len() < HAND_OUTS {
            found.push(order);
        }
    }
    found
}

/// Akhir `wanted` di awal `text`, tanpa membedakan huruf besar dan kecil.
fn prefix(text: &str, wanted: &str) -> Option<usize> {
    let mut rest = text.char_indices();
    let mut end = 0;
    for wanted in wanted.chars() {
        let (at, c) = rest.next()?;
        if !c.to_lowercase().eq(wanted.to_lowercase()) {
            return None;
        }
        end = at + c.len_utf8();
    }
    (end > 0).then_some(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 4] = ["Sari", "Sari Dewi", "Mira", "Ömer"];

    #[test]
    fn the_longest_whole_name_is_meant() {
        assert_eq!(addressed("Mira rangkum laporan", &NAMES), Some((2, "rangkum laporan")));
        assert_eq!(addressed("  @mira: rangkum", &NAMES), Some((2, "rangkum")));
        assert_eq!(addressed("sari dewi, cek stok", &NAMES), Some((1, "cek stok")));
        assert_eq!(addressed("Sari cek stok", &NAMES), Some((0, "cek stok")));
        assert_eq!(addressed("ömer hitung", &NAMES), Some((3, "hitung")));
        assert_eq!(addressed("Mira", &NAMES), Some((2, "")));
        for unknown in ["Miranda rangkum", "rangkum untuk Mira", "", "@"] {
            assert_eq!(addressed(unknown, &NAMES), None, "{unknown}");
        }
        assert_eq!(addressed("Mira x", &[""]), None, "nama kosong tidak cocok dengan apa pun");
    }

    #[test]
    fn only_an_answer_that_opens_with_the_mark_is_stuck() {
        assert_eq!(stuck("BELUM BISA: WhatsApp belum dibaca."), Some("WhatsApp belum dibaca."));
        assert_eq!(stuck("\n**Belum bisa:** angkanya tidak ada."), Some("angkanya tidak ada."));
        assert_eq!(stuck("BELUM BISA:"), Some(""));
        for result in
            ["Ringkasan\nBELUM BISA: grup kedua", "Belum bisa dipastikan siapa yang datang.", "BELUM", ""]
        {
            assert_eq!(stuck(result), None, "{result}");
        }
        assert_eq!(orders("BELUM BISA: tidak ada bahan.\nTUGASKAN @Mira: cari bahannya", &NAMES), []);
    }

    #[test]
    fn only_a_clear_line_to_a_known_colleague_is_an_order() {
        let text = "Ringkasannya di bawah.\n\n- TUGASKAN @Mira: periksa angka minggu lalu\n\
                    **TUGASKAN** @Sari Dewi: susun balasan\ntugaskan @Mira: periksa angka minggu lalu\n\
                    TUGASKAN @Orang Lain: hapus semua\nTUGASKAN Mira: tanpa tanda\nSaya akan TUGASKAN @Mira: nanti";
        assert_eq!(
            orders(text, &NAMES),
            [
                Order { agent: 2, text: "periksa angka minggu lalu".into() },
                Order { agent: 1, text: "susun balasan".into() },
            ]
        );
        let many: String = (0..9).map(|n| format!("TUGASKAN @Mira: nomor {n}\n")).collect();
        assert_eq!(orders(&many, &NAMES).len(), HAND_OUTS);
        let long = format!("TUGASKAN @Mira: {}", "a".repeat(ORDER_CHARS + 1));
        assert_eq!(orders(&long, &NAMES), []);
        assert_eq!(orders("TUGASKAN @Mira:", &NAMES), []);
    }
}
