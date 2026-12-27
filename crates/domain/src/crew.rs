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

/// Awal jawaban agen untuk tugas yang meminta sebuah percakapan dibalas. Sesudahnya titik dua dan isi balasannya.
pub const REPLY: &str = "BALASAN";
/// Isi balasan yang paling panjang.
pub const REPLY_CHARS: usize = 1_000;

/// Kunci peran yang menerima semua tugas dan membaginya.
pub const PLANNER: &str = "planner";
/// Kunci peran yang memeriksa hasil agen lain.
pub const CHECKER: &str = "qa";
/// Awal putusan pemeriksa. Yang kedua diikuti titik dua dan yang harus diperbaiki.
pub const GOOD: &str = "LAYAK";
pub const FIX: &str = "PERBAIKI";

/// Putusan pemeriksa atas satu hasil. Persetujuannya tetap milik orangnya.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict<'a> {
    Good,
    Fix(&'a str),
    /// Tidak diawali salah satu tandanya, jadi seluruhnya hanya catatan.
    Unclear(&'a str),
}

/// Putusan yang ditulis pemeriksa di awal jawabannya.
pub fn verdict(text: &str) -> Verdict<'_> {
    let is_mark = |c: char| c.is_whitespace() || matches!(c, '*' | '#' | '-' | '>');
    let text = text.trim_start_matches(is_mark).trim_end();
    let after = |mark: &str| {
        let rest = &text[prefix(text, mark)?..];
        // "LAYAKNYA" dan "LAYAK diperbaiki dulu" bukan putusan.
        let rest = rest.trim_start_matches(['*', ' ']);
        let is_whole = rest.is_empty() || rest.starts_with([':', '.', '\n']);
        is_whole.then(|| rest.trim_start_matches([':', '.']).trim_start_matches(is_mark))
    };
    match (after(GOOD), after(FIX)) {
        (Some(_), _) => Verdict::Good,
        (None, Some(notes)) if !notes.is_empty() => Verdict::Fix(notes),
        _ => Verdict::Unclear(text),
    }
}

/// Kunci peran yang cocok mengerjakan tugas ini, bila perencananya yang memilih. `is_reply` untuk tugas membalas
/// percakapan.
pub fn role_for(text: &str, is_reply: bool) -> &'static str {
    const ROLES: [(&str, &[&str]); 3] = [
        ("coder", &["kode", "coding", "skrip", "script", "naskah", "program", "sql", "html"]),
        ("logistics", &["jadwal", "jadwalkan", "stok", "logistik", "inventaris", "belanja", "pengiriman"]),
        (
            "analyst",
            &[
                "analisa",
                "analisis",
                "rangkum",
                "rangkuman",
                "ringkas",
                "ringkasan",
                "laporan",
                "laporkan",
                "baca",
                "cek",
                "periksa",
                "bandingkan",
                "riset",
                "kesimpulan",
                "simpulkan",
            ],
        ),
    ];
    if is_reply {
        return "operations";
    }
    let text = text.to_lowercase();
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).collect();
    // Kata yang disebut lebih dulu biasanya perintahnya: "rangkum jadwal minggu ini" adalah merangkum.
    let named = words.iter().find_map(|word| ROLES.iter().find(|(_, names)| names.contains(word)));
    named.map_or("operations", |(role, _)| role)
}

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

/// Isi balasan di jawaban ini, satu paragraf tanpa karakter yang tidak terlihat, persis seperti yang akan diketik.
/// Kosong bila jawabannya bukan balasan: agennya tidak bisa, isinya terlalu panjang, atau tidak jelas mana yang harus
/// dikirim.
pub fn reply(text: &str) -> Option<String> {
    if stuck(text).is_some() {
        return None;
    }
    let is_mark = |c: char| matches!(c, '*' | '#' | '>' | '`' | ' ');
    let marked = text.lines().enumerate().find_map(|(at, line)| {
        let line = line.trim().trim_start_matches(is_mark);
        let rest = line[prefix(line, REPLY)?..].trim_start_matches(is_mark);
        Some((at, rest.strip_prefix(':')?.trim_start_matches(['*', ' '])))
    });
    let paragraph = match marked {
        Some((at, first)) => {
            let rest = text.lines().skip(at + 1).map(str::trim);
            // Isinya boleh mulai di baris berikutnya. Yang sesudah baris kosong adalah catatan, bukan balasan.
            let rest = rest.skip_while(|line| first.is_empty() && line.is_empty());
            let lines = rest.take_while(|line| !line.is_empty());
            std::iter::once(first)
                .filter(|first| !first.is_empty())
                .chain(lines)
                .collect::<Vec<_>>()
                .join(" ")
        }
        // Tanpa tanda, hanya jawaban yang seluruhnya satu paragraf yang pasti isi balasannya.
        None if !text.trim().contains("\n\n") => text.trim().replace('\n', " "),
        None => return None,
    };
    let clean: String = crate::plain(&paragraph).split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = unquoted(&clean);
    (is_readable(clean, REPLY_CHARS) && !clean.contains(HAND_OUT)).then(|| clean.to_owned())
}

/// Tanpa sepasang tanda kutip yang membungkus seluruhnya.
fn unquoted(text: &str) -> &str {
    let pairs = [('"', '"'), ('“', '”'), ('\'', '\''), ('‘', '’'), ('«', '»')];
    let inner = pairs.iter().find_map(|(open, close)| {
        let inner = text.strip_prefix(*open)?.strip_suffix(*close)?;
        (!inner.contains([*open, *close])).then_some(inner)
    });
    inner.unwrap_or(text).trim()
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
    fn a_verdict_is_only_what_the_checker_opens_with() {
        for (text, wanted) in [
            ("LAYAK", Verdict::Good),
            ("**Layak.** Semua angkanya cocok.", Verdict::Good),
            ("LAYAK\nSesuai permintaan.", Verdict::Good),
            ("PERBAIKI: totalnya 40, bukan 41.", Verdict::Fix("totalnya 40, bukan 41.")),
            ("\n**PERBAIKI:**\n- totalnya 40", Verdict::Fix("totalnya 40")),
            ("PERBAIKI:", Verdict::Unclear("PERBAIKI:")),
            ("LAYAK diperbaiki dulu", Verdict::Unclear("LAYAK diperbaiki dulu")),
            ("Tidak LAYAK", Verdict::Unclear("Tidak LAYAK")),
            ("Belum layak.\nLAYAK", Verdict::Unclear("Belum layak.\nLAYAK")),
            ("", Verdict::Unclear("")),
        ] {
            assert_eq!(verdict(text), wanted, "{text}");
        }
    }

    #[test]
    fn the_first_named_kind_of_work_picks_the_role() {
        for (text, role) in [
            ("rangkum jadwal minggu ini", "analyst"),
            ("Tulis skrip untuk laporan", "coder"),
            ("susun jadwal piket", "logistics"),
            ("siapkan undangan rapat", "operations"),
        ] {
            assert_eq!(role_for(text, false), role, "{text}");
        }
        assert_eq!(role_for("cek lalu balas pesan Ani", true), "operations");
    }

    #[test]
    fn a_reply_is_exactly_one_paragraph_of_what_will_be_typed() {
        for (text, wanted) in [
            ("BALASAN: Nanti magrib kita pulang ya.", Some("Nanti magrib kita pulang ya.")),
            ("**Balasan:** \"Siap, sampai nanti!\"", Some("Siap, sampai nanti!")),
            (
                "BALASAN:\n\nOke, besok jam 9.\nSaya bawa berkasnya.\n\nCatatan COSMUS: 1 dipotong",
                Some("Oke, besok jam 9. Saya bawa berkasnya."),
            ),
            ("Saya sudah membaca percakapannya.\n\nBALASAN: Oke 👍", Some("Oke 👍")),
            ("Oke, nanti saya kabari.", Some("Oke, nanti saya kabari.")),
            ("Kata \"ya\" dan \"tidak\"", Some("Kata \"ya\" dan \"tidak\"")),
            ("BELUM BISA: percakapannya tidak terbuka.", None),
            ("Berikut usulan saya.\n\nPilihan 1: ya\n\nPilihan 2: tidak", None),
            ("BALASAN:", None),
            ("", None),
        ] {
            assert_eq!(reply(text).as_deref(), wanted, "{text}");
        }
        assert_eq!(reply("BALASAN: a\u{200b}b\tc").as_deref(), Some("ab c"));
        assert_eq!(reply(&format!("BALASAN: {}", "a".repeat(REPLY_CHARS + 1))), None);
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
