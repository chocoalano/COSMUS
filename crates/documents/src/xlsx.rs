use std::collections::BTreeMap;

use roxmltree::{Document, Node};

use crate::{Broken, CELLS, Extract, LeftOut, archive::Archive, left_out, table::markdown, written};

/// Lembar yang terlihat sebagai tabel Markdown. Rumus tidak dihitung ulang: yang dipakai hasil terakhir yang disimpan
/// aplikasinya. Lembar tersembunyi tidak dibaca, karena orangnya tidak melihatnya saat memilih berkasnya.
pub fn xlsx(bytes: &[u8]) -> Result<Extract, Broken> {
    let archive = Archive::open(bytes)?;
    let book = archive.text("xl/workbook.xml")?.ok_or(Broken::Damaged)?;
    let book = parse(&book)?;
    let links = archive.text("xl/_rels/workbook.xml.rels")?.ok_or(Broken::Damaged)?;
    let links = parse(&links)?;
    let shared = archive.text("xl/sharedStrings.xml")?;
    let shared = shared.map(|shared| shared_words(&shared)).transpose()?.unwrap_or_default();
    let styles = archive.text("xl/styles.xml")?;
    let shapes = styles.map(|styles| shapes(&styles)).transpose()?.unwrap_or_default();
    let is_from_1904 = named(book.root_element(), "workbookPr")
        .and_then(|about| about.attribute("date1904"))
        .is_some_and(|value| value == "1" || value == "true");
    let words = Words { shared, shapes, is_from_1904 };

    let sheets = named(book.root_element(), "sheets").ok_or(Broken::Damaged)?;
    let (mut text, mut hidden, mut left) = (String::new(), 0, CELLS);
    for sheet in sheets.children().filter(|node| node.tag_name().name() == "sheet") {
        if sheet.attribute("state").is_some_and(|state| state != "visible") {
            hidden += 1;
            continue;
        }
        let id =
            sheet.attributes().find(|attribute| attribute.name() == "id" && attribute.namespace().is_some());
        let id = id.ok_or(Broken::Damaged)?.value();
        let mut targets = links.root_element().children().filter(|link| link.attribute("Id") == Some(id));
        let target = targets.next().and_then(|link| link.attribute("Target")).ok_or(Broken::Damaged)?;
        let path = target.strip_prefix('/').map_or_else(|| format!("xl/{target}"), ToOwned::to_owned);
        // Lembar grafik tidak punya sel.
        if !path.contains("worksheets/") {
            continue;
        }
        let content = archive.text(&path)?.ok_or(Broken::Damaged)?;
        let Some(table) = markdown(&words.rows(&content, &mut left)?) else { continue };
        let name = sheet.attribute("name").unwrap_or_default();
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&format!("## {}\n\n{table}\n", name.split_whitespace().collect::<Vec<_>>().join(" ")));
    }
    if text.is_empty() {
        return Err(Broken::Empty);
    }
    Ok(Extract { text, left_out: left_out(&[LeftOut::HiddenSheets(hidden)]) })
}

fn parse(content: &str) -> Result<Document<'_>, Broken> {
    Document::parse(content).map_err(|_| Broken::Damaged)
}

fn named<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|child| child.tag_name().name() == name)
}

/// Tulisan satu butir. Cara bacanya (`rPh`) bukan isinya.
fn words_of(item: Node<'_, '_>) -> String {
    let runs = item.descendants().filter(|node| {
        node.tag_name().name() == "t" && !node.ancestors().any(|outer| outer.tag_name().name() == "rPh")
    });
    runs.map(written).collect()
}

fn shared_words(content: &str) -> Result<Vec<String>, Broken> {
    let content = parse(content)?;
    let items = content.root_element().children().filter(|node| node.tag_name().name() == "si");
    Ok(items.map(words_of).collect())
}

/// Cara sebuah angka ditampilkan. Yang lain ditulis sebagai angka biasa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Shape {
    #[default]
    Number,
    Percent,
    Date,
    Time,
    DateTime,
    /// Lama waktu, yang jamnya boleh lebih dari 24.
    Elapsed,
}

fn shapes(content: &str) -> Result<Vec<Shape>, Broken> {
    let content = parse(content)?;
    let root = content.root_element();
    let own: BTreeMap<&str, Shape> = named(root, "numFmts")
        .into_iter()
        .flat_map(|formats| formats.children())
        .filter_map(|format| Some((format.attribute("numFmtId")?, shape_of(format.attribute("formatCode")?))))
        .collect();
    let cells = named(root, "cellXfs").into_iter().flat_map(|cells| cells.children());
    let cells = cells.filter(|cell| cell.tag_name().name() == "xf").map(|cell| {
        let id = cell.attribute("numFmtId").unwrap_or("0");
        own.get(id).copied().unwrap_or(match id {
            "9" | "10" => Shape::Percent,
            "14" | "15" | "16" | "17" => Shape::Date,
            "18" | "19" | "20" | "21" | "45" | "47" => Shape::Time,
            "22" => Shape::DateTime,
            "46" => Shape::Elapsed,
            _ => Shape::Number,
        })
    });
    Ok(cells.collect())
}

fn shape_of(code: &str) -> Shape {
    // Hanya bentuk untuk angka positif. Tulisan di dalam kutip dan sesudah garis miring terbalik bukan kode.
    let (mut plain, mut boxed) = (String::new(), String::new());
    let mut letters = code.chars();
    while let Some(letter) = letters.next() {
        match letter {
            ';' => break,
            '"' => {
                letters.by_ref().find(|letter| *letter == '"');
            }
            '\\' | '_' | '*' => {
                letters.next();
            }
            '[' => boxed.extend(letters.by_ref().take_while(|letter| *letter != ']').chain([' '])),
            _ => plain.push(letter.to_ascii_lowercase()),
        }
    }
    let boxed = boxed.to_ascii_lowercase();
    if boxed.split(' ').any(|part| matches!(part, "h" | "hh" | "m" | "mm" | "s" | "ss")) {
        return Shape::Elapsed;
    }
    if plain.contains('%') {
        return Shape::Percent;
    }
    if plain.contains(['0', '#', '?']) && !plain.contains(['y', 'd', 'h']) && !plain.contains("ss") {
        return Shape::Number;
    }
    let has_time = plain.contains(['h', 's']);
    let has_date = plain.contains(['y', 'd']) || (plain.contains('m') && !has_time);
    match (has_date, has_time) {
        (true, true) => Shape::DateTime,
        (true, false) => Shape::Date,
        (false, true) => Shape::Time,
        (false, false) => Shape::Number,
    }
}

struct Words {
    shared: Vec<String>,
    shapes: Vec<Shape>,
    is_from_1904: bool,
}

impl Words {
    /// Hanya baris dan kolom yang berisi.
    fn rows(&self, content: &str, left: &mut usize) -> Result<Vec<Vec<String>>, Broken> {
        let content = parse(content)?;
        let rows = named(content.root_element(), "sheetData").into_iter().flat_map(|data| data.children());
        let mut table: Vec<BTreeMap<usize, String>> = Vec::new();
        let mut used = BTreeMap::new();
        for row in rows.filter(|node| node.tag_name().name() == "row") {
            let mut cells = BTreeMap::new();
            let mut next = 0;
            for cell in row.children().filter(|node| node.tag_name().name() == "c") {
                let column = cell.attribute("r").and_then(column_of).unwrap_or(next);
                next = column + 1;
                let words = self.cell(cell)?;
                if words.trim().is_empty() {
                    continue;
                }
                *left = left.checked_sub(1).ok_or(Broken::TooLarge)?;
                used.insert(column, 0);
                cells.insert(column, words);
            }
            if !cells.is_empty() {
                table.push(cells);
            }
        }
        // Kolom kosong di antaranya tidak ikut, jadi satu sel yang jauh tidak melebarkan tabelnya.
        used.values_mut().enumerate().for_each(|(at, place)| *place = at);
        if table.len().saturating_mul(used.len()) > CELLS * 4 {
            return Err(Broken::TooLarge);
        }
        let rows = table.into_iter().map(|cells| {
            let mut row = vec![String::new(); used.len()];
            for (column, words) in cells {
                row[used[&column]] = words;
            }
            row
        });
        Ok(rows.collect())
    }

    fn cell(&self, cell: Node<'_, '_>) -> Result<String, Broken> {
        let value = named(cell, "v").map(written).unwrap_or_default();
        Ok(match cell.attribute("t").unwrap_or("n") {
            "s" => {
                let index: usize = value.trim().parse().map_err(|_| Broken::Damaged)?;
                self.shared.get(index).cloned().ok_or(Broken::Damaged)?
            }
            "inlineStr" => named(cell, "is").map(words_of).unwrap_or_default(),
            "b" => if value.trim() == "1" { "TRUE" } else { "FALSE" }.to_owned(),
            "n" => {
                let shape =
                    cell.attribute("s").and_then(|style| self.shapes.get(style.parse::<usize>().ok()?));
                match value.trim().parse::<f64>() {
                    Ok(number) if number.is_finite() => {
                        self.number(number, shape.copied().unwrap_or_default())
                    }
                    _ => value,
                }
            }
            // Hasil rumus berupa teks, tanggal ISO, dan kesalahan seperti #DIV/0!.
            _ => value,
        })
    }

    fn number(&self, number: f64, shape: Shape) -> String {
        let is_moment = matches!(shape, Shape::Date | Shape::Time | Shape::DateTime | Shape::Elapsed);
        if !is_moment || !(0. ..3_000_000.).contains(&number) {
            return match shape {
                Shape::Percent => format!("{}%", short(number * 100.)),
                _ => short(number),
            };
        }
        let seconds = (number * 86_400.).round() as i64;
        let (day, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
        let (hour, minute, second) = (rest / 3_600, rest / 60 % 60, rest % 60);
        let clock = |hour: i64| {
            let seconds = if second == 0 { String::new() } else { format!(":{second:02}") };
            format!("{hour:02}:{minute:02}{seconds}")
        };
        match shape {
            Shape::Elapsed => clock(day * 24 + hour),
            Shape::Time => clock(hour),
            Shape::DateTime => format!("{} {}", self.date(day), clock(hour)),
            _ => self.date(day),
        }
    }

    fn date(&self, day: i64) -> String {
        // Excel menghitung 29 Februari 1900, yang tidak pernah ada.
        let since_1899 = match (self.is_from_1904, day) {
            (true, _) => day + 1_462,
            (false, ..60) => day + 1,
            (false, _) => day,
        };
        let (year, month, day) = civil(since_1899 - 25_569);
        format!("{year:04}-{month:02}-{day:02}")
    }
}

/// Hari sejak 1 Januari 1970 menjadi tanggal.
fn civil(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let part = (5 * of_year + 2) / 153;
    let month = if part < 10 { part + 3 } else { part - 9 };
    (year + era * 400 + i64::from(month <= 2), month, of_year - (153 * part + 2) / 5 + 1)
}

/// Lima belas angka penting, seperti yang ditampilkan aplikasi tabel. `0.1+0.2` tidak menjadi `0.30000000000000004`.
fn short(number: f64) -> String {
    if number == 0. {
        return "0".to_owned();
    }
    let size = number.abs().log10().floor() as i32;
    // Nomor panjang seperti NIK ditulis utuh.
    if number.fract() == 0. && size < 20 {
        return format!("{number:.0}");
    }
    if !(-6..15).contains(&size) {
        return format!("{number:e}");
    }
    let text = format!("{number:.*}", usize::try_from(14 - size).unwrap_or_default());
    if !text.contains('.') {
        return text;
    }
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// "AB12" berada di kolom ke-28, dihitung dari nol.
fn column_of(place: &str) -> Option<usize> {
    let letters = place.bytes().take_while(u8::is_ascii_alphabetic);
    let column = letters.fold(0_usize, |sum, letter| {
        sum.saturating_mul(26).saturating_add(usize::from(letter.to_ascii_uppercase() - b'A') + 1)
    });
    (1..=16_384).contains(&column).then(|| column - 1)
}
