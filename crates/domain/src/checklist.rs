//! Checklist yang dikerjakan aturan, tanpa model dan tanpa token.

use std::{borrow::Cow, fmt::Write};

/// Bahan yang diperiksa checklist.
#[derive(Debug, Clone, Copy)]
pub struct Material<'a> {
    pub label: &'a str,
    pub text: &'a str,
    /// Hasil prasyarat yang disetujui. Selain itu cuplikan dokumen.
    pub is_result: bool,
}

/// Tiap baris `cari: teks` dicari di hasil yang disetujui. Dokumen hanya sumber: yang baru ada di sana disebutkan,
/// tetapi belum memenuhi syarat. Baris lain diserahkan kepada orang. Hasilnya paling jauh berbunyi "siap dijadwalkan",
/// dan tidak ada yang diterbitkan.
pub fn checklist(instructions: &str, materials: &[Material<'_>]) -> String {
    let mut items = String::new();
    for approved in materials.iter().filter(|material| material.is_result) {
        let _ = write!(items, "\n- [x] Disetujui: {}", one_line(approved.label));
    }
    let (mut found, mut missing, mut manual) = (0, 0, 0);
    for line in instructions.lines() {
        let line = line.trim().trim_start_matches(['-', '*']).trim_start();
        let line = line.strip_prefix("[ ]").unwrap_or(line).trim();
        if line.is_empty() {
            continue;
        }
        let wanted = line
            .split_once(':')
            .filter(|(word, wanted)| word.trim().eq_ignore_ascii_case("cari") && !wanted.trim().is_empty())
            .map(|(_, wanted)| wanted.trim());
        let _ = match wanted {
            None => {
                manual += 1;
                write!(items, "\n- [ ] Periksa sendiri: {line}")
            }
            Some(wanted) => {
                let needle = wanted.to_lowercase();
                let holder = |is_result| {
                    let mut wanted = materials.iter().filter(|material| material.is_result == is_result);
                    wanted.find(|material| material.text.to_lowercase().contains(&needle))
                };
                if let Some(result) = holder(true) {
                    found += 1;
                    write!(items, "\n- [x] Ada \"{wanted}\" di {}", one_line(result.label))
                } else {
                    missing += 1;
                    match holder(false) {
                        Some(source) => write!(
                            items,
                            "\n- [ ] \"{wanted}\" hanya ada di bahan {}, belum di hasil yang disetujui",
                            one_line(source.label)
                        ),
                        None => write!(items, "\n- [ ] Belum ada \"{wanted}\""),
                    }
                }
            }
        };
    }
    if items.is_empty() {
        return "Belum siap. Checklist ini belum berisi apa pun.".into();
    }
    let verdict = match (missing, manual) {
        (0, 0) if found == 0 => "Belum siap. Checklist ini belum berisi syarat.".to_owned(),
        (0, 0) => "Siap dijadwalkan. COSMUS tidak menerbitkan apa pun.".to_owned(),
        (missing, 0) => format!("Belum siap. {missing} belum ditemukan."),
        (0, manual) => format!("Belum siap. {manual} perlu diperiksa orang."),
        (missing, manual) => {
            format!("Belum siap. {missing} belum ditemukan, {manual} perlu diperiksa orang.")
        }
    };
    format!("{verdict}\n{items}")
}

fn one_line(label: &str) -> String {
    label.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Teks untuk layar. Karakter yang bisa membuatnya tampak berbeda dari isinya diganti `�` satu untuk satu, sehingga
/// nomor karakternya tetap.
pub fn shown(text: &str) -> Cow<'_, str> {
    let is_hidden = |c: char| crate::is_misleading(c) && !matches!(c, '\n' | '\t');
    if text.contains(is_hidden) {
        text.chars().map(|c| if is_hidden(c) { '\u{FFFD}' } else { c }).collect::<String>().into()
    } else {
        text.into()
    }
}

/// Teks untuk ditinjau sebelum dikirim. Karakter yang tidak terlihat atau mengubah arah ditulis dengan kodenya, misalnya
/// `[U+202E]`, sehingga perintah yang diselundupkan ke dalam bahan ikut terbaca. Begitu juga huruf dari aksara lain yang
/// menyamar sebagai huruf Latin, seperti huruf Kiril di "Hаpus".
pub fn spelled(text: &str) -> Cow<'_, str> {
    const VARIANT: char = '\u{FE0F}';
    let is_hidden = |before: Option<char>, c: char| match c {
        '\n' | '\t' => false,
        // Satu pemilih varian sesudah emoji itu biasa. Yang berderet bisa menyembunyikan data.
        VARIANT => before.is_none_or(|before| before == VARIANT),
        _ => crate::is_misleading(c) || is_blank(c),
    };
    let mut spelled = String::new();
    let mut disguised = crate::letters::disguised(text).into_iter().peekable();
    let (mut before, mut copied) = (None, 0);
    for (at, c) in text.char_indices() {
        if disguised.next_if_eq(&at).is_some() || is_hidden(before, c) {
            spelled.push_str(&text[copied..at]);
            spelled.push_str(&format!("[U+{:04X}]", u32::from(c)));
            copied = at + c.len_utf8();
        }
        before = Some(c);
    }
    if copied == 0 {
        return text.into();
    }
    spelled.push_str(&text[copied..]);
    spelled.into()
}

/// Isi sebuah dokumen tanpa karakter yang tidak terlihat, yang bisa menyembunyikan perintah untuk model. Barisnya tetap,
/// begitu juga penyambung yang dipakai emoji dan beberapa aksara.
pub fn legible(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace(['\r', '\u{B}', '\u{C}', '\u{2028}', '\u{2029}'], "\n");
    let is_kept = |c: &char| match c {
        '\n' | '\t' | '\u{200C}' | '\u{200D}' => true,
        _ => !crate::is_misleading(*c) && !is_blank(*c),
    };
    text.chars().filter(is_kept).collect()
}

/// Teks satu baris tanpa karakter tersembunyi. Untuk teks dari luar yang hanya ditampilkan ringkasannya.
pub fn plain(text: &str) -> String {
    let mut plain = String::new();
    let mut has_gap = false;
    for c in text.chars() {
        if c.is_whitespace() || c.is_control() {
            has_gap = !plain.is_empty();
        } else if !crate::is_misleading(c) && !is_blank(c) {
            if std::mem::take(&mut has_gap) {
                plain.push(' ');
            }
            plain.push(c);
        }
    }
    plain
}

/// Karakter tanpa gambar di luar yang sudah ditolak pada judul dan dokumen.
fn is_blank(c: char) -> bool {
    matches!(
        c,
        '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}' | '\u{180B}'..='\u{180F}'
            | '\u{2028}' | '\u{2029}' | '\u{206A}'..='\u{206F}' | '\u{2800}' | '\u{3164}' | '\u{FE00}'..='\u{FE0E}'
            | '\u{FFA0}' | '\u{FFF0}'..='\u{FFFB}' | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E0FFF}'
    )
}
