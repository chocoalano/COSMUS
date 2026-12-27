//! Tabel Markdown, dan bentuk CSV-nya untuk dibuka di aplikasi tabel.

use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// Baris pertama adalah judul kolomnya.
    pub rows: Vec<Vec<String>>,
}

/// Kosong bila tidak ada satu sel pun yang berisi.
pub(crate) fn markdown(rows: &[Vec<String>]) -> Option<String> {
    let rows: Vec<_> = rows.iter().filter(|row| row.iter().any(|cell| !cell.trim().is_empty())).collect();
    let width = rows.iter().map(|row| row.len()).max()?;
    let mut text = String::new();
    for (at, row) in rows.iter().enumerate() {
        if at > 0 {
            text.push('\n');
        }
        text.push('|');
        for column in 0..width {
            let cell = row.get(column).map(String::as_str).unwrap_or_default();
            let cell = cell.split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "\\|");
            let _ = write!(text, " {cell} |");
        }
        if at == 0 {
            let _ = write!(text, "\n|{}", " --- |".repeat(width));
        }
    }
    Some(text)
}

/// Semua tabel di sebuah hasil, menurut urutannya.
pub fn tables(text: &str) -> Vec<Table> {
    let lines: Vec<_> = text.lines().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at + 1 < lines.len() {
        let width = cells(lines[at]).map(|cells| cells.len());
        if width.is_none() || width != ruler(lines[at + 1]) {
            at += 1;
            continue;
        }
        let mut rows: Vec<_> = lines[at..].iter().map_while(|line| cells(line)).collect();
        at += rows.len();
        rows.remove(1);
        // Sel yang melebihi judulnya tetap ikut.
        let width = rows.iter().map(Vec::len).max().unwrap_or_default();
        rows.iter_mut().for_each(|row| row.resize(width, String::new()));
        found.push(Table { rows });
    }
    found
}

fn cells(line: &str) -> Option<Vec<String>> {
    let line = line.trim();
    let inner = line.strip_prefix('|').unwrap_or(line);
    let (mut cells, mut cell, mut is_escaped) = (Vec::new(), String::new(), false);
    for letter in inner.chars() {
        match letter {
            '|' if is_escaped => {
                cell.pop();
                cell.push('|');
            }
            '|' => cells.push(std::mem::take(&mut cell)),
            _ => cell.push(letter),
        }
        is_escaped = letter == '\\' && !is_escaped;
    }
    if cells.is_empty() {
        return None;
    }
    // Garis penutupnya tidak membuka sel baru.
    if !cell.trim().is_empty() {
        cells.push(cell);
    }
    Some(cells.iter().map(|cell| plain(cell)).collect())
}

/// Jumlah kolom menurut garis di bawah judulnya, misalnya `| --- | ---: |`.
fn ruler(line: &str) -> Option<usize> {
    let cells = cells(line)?;
    let is_rule = |cell: &String| {
        let dashes = cell.trim_start_matches(':').trim_end_matches(':');
        !dashes.is_empty() && dashes.chars().all(|letter| letter == '-')
    };
    cells.iter().all(is_rule).then_some(cells.len())
}

fn plain(cell: &str) -> String {
    let cell = cell.trim();
    let cell = cell.replace("<br>", "\n").replace("<br/>", "\n").replace("<br />", "\n");
    let bold = cell.strip_prefix("**").and_then(|rest| rest.strip_suffix("**"));
    bold.filter(|bold| !bold.contains("**")).map(ToOwned::to_owned).unwrap_or(cell)
}

/// Dengan penanda UTF-8, supaya huruf beraksen terbaca benar di aplikasi tabel.
pub fn csv(table: &Table) -> String {
    let mut text = String::from('\u{FEFF}');
    for row in &table.rows {
        let row: Vec<_> = row.iter().map(|cell| field(cell)).collect();
        let _ = write!(text, "{}\r\n", row.join(","));
    }
    text
}

/// Yang diawali tanda rumus dijadikan teks, supaya tidak dijalankan aplikasi tabel. Angka negatif tetap angka.
fn field(cell: &str) -> String {
    const SIGNS: [char; 8] = ['=', '+', '-', '@', '＝', '＋', '－', '＠'];
    let starts = cell.trim_start().starts_with(SIGNS) || cell.starts_with(['\t', '\r', '\n']);
    let guard = if starts && !is_number(cell) { "'" } else { "" };
    format!("\"{guard}{}\"", cell.replace('"', "\"\""))
}

fn is_number(cell: &str) -> bool {
    let digits = cell.trim();
    let digits = digits.strip_prefix(['-', '+']).unwrap_or(digits);
    let digits = digits.strip_suffix('%').unwrap_or(digits);
    digits.starts_with(|letter: char| letter.is_ascii_digit())
        && digits.chars().all(|letter| letter.is_ascii_digit() || matches!(letter, '.' | ','))
}
