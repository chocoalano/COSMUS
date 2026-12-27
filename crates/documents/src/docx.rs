use std::collections::HashMap;

use roxmltree::{Document, Node};

use crate::{Broken, DEPTH, Extract, LeftOut, archive::Archive, left_out, table::markdown};

/// Tulisan sebuah dokumen Word sebagai Markdown: judul, daftar, dan tabelnya tetap terbaca susunannya.
pub fn docx(bytes: &[u8]) -> Result<Extract, Broken> {
    let archive = Archive::open(bytes)?;
    let content = archive.text("word/document.xml")?.ok_or(Broken::Damaged)?;
    let styles = archive.text("word/styles.xml")?;
    let levels = styles.map(|styles| headings(&styles)).transpose()?.unwrap_or_default();
    let document = Document::parse(&content).map_err(|_| Broken::Damaged)?;
    let body = child(document.root_element(), "body").ok_or(Broken::Damaged)?;
    let mut reader = Reader { levels, pictures: 0, notes: 0 };
    let blocks = reader.blocks(body, 0)?;
    if blocks.is_empty() {
        return Err(Broken::Empty);
    }
    let left_out = left_out(&[LeftOut::Pictures(reader.pictures), LeftOut::Notes(reader.notes)]);
    Ok(Extract { text: joined(&blocks), left_out })
}

struct Reader {
    /// Tingkat judul menurut ID gayanya. Word berbahasa Indonesia memakai ID seperti "Judul1".
    levels: HashMap<String, usize>,
    pictures: usize,
    notes: usize,
}

#[derive(Debug, PartialEq, Eq)]
enum Block {
    Text(String),
    /// Butir yang berurutan tidak dipisahkan baris kosong.
    Item(String),
}

fn joined(blocks: &[Block]) -> String {
    let mut text = String::new();
    let mut was_item = false;
    for block in blocks {
        let (words, is_item) = match block {
            Block::Text(words) => (words, false),
            Block::Item(words) => (words, true),
        };
        if !text.is_empty() {
            text.push_str(if was_item && is_item { "\n" } else { "\n\n" });
        }
        text.push_str(words);
        was_item = is_item;
    }
    text.push('\n');
    text
}

impl Reader {
    fn blocks(&mut self, place: Node<'_, '_>, depth: usize) -> Result<Vec<Block>, Broken> {
        if depth > DEPTH {
            return Err(Broken::TooLarge);
        }
        let mut blocks = Vec::new();
        for node in place.children().filter(Node::is_element) {
            match node.tag_name().name() {
                "p" => blocks.extend(self.paragraph(node, depth)?),
                "tbl" => blocks.extend(self.table(node, depth)?),
                "sdt" | "sdtContent" | "customXml" | "ins" | "moveTo" => {
                    blocks.extend(self.blocks(node, depth + 1)?);
                }
                _ => {}
            }
        }
        Ok(blocks)
    }

    fn paragraph(&mut self, node: Node<'_, '_>, depth: usize) -> Result<Option<Block>, Broken> {
        let mut words = String::new();
        self.words(node, &mut words, depth)?;
        let words = words.trim();
        if words.is_empty() {
            return Ok(None);
        }
        let about = child(node, "pPr");
        let style = about.and_then(|about| child(about, "pStyle")).and_then(|style| value(style, "val"));
        if let Some(level) = style.and_then(|style| self.levels.get(style)) {
            let title = words.split_whitespace().collect::<Vec<_>>().join(" ");
            return Ok(Some(Block::Text(format!("{} {title}", "#".repeat(*level)))));
        }
        let numbering = about.and_then(|about| child(about, "numPr"));
        let is_item = |list: &Node<'_, '_>| {
            child(*list, "numId").and_then(|id| value(id, "val")).is_some_and(|id| id != "0")
        };
        let Some(list) = numbering.filter(is_item) else { return Ok(Some(Block::Text(words.to_owned()))) };
        let level = child(list, "ilvl").and_then(|level| value(level, "val")?.parse::<usize>().ok());
        let indent = "  ".repeat(level.unwrap_or_default().min(8));
        Ok(Some(Block::Item(format!("{indent}- {}", words.replace('\n', " ")))))
    }

    fn words(&mut self, node: Node<'_, '_>, words: &mut String, depth: usize) -> Result<(), Broken> {
        if depth > DEPTH {
            return Err(Broken::TooLarge);
        }
        for part in node.children().filter(Node::is_element) {
            match part.tag_name().name() {
                "t" => words.push_str(&crate::written(part)),
                "tab" | "ptab" => words.push(' '),
                "br" | "cr" => words.push('\n'),
                "noBreakHyphen" => words.push('-'),
                "footnoteReference" | "endnoteReference" => self.notes += 1,
                "drawing" | "pict" | "object" => {
                    let inside = part.descendants().find(|inner| inner.tag_name().name() == "txbxContent");
                    let Some(inside) = inside else {
                        self.pictures += 1;
                        continue;
                    };
                    for block in self.blocks(inside, depth + 1)? {
                        let (Block::Text(text) | Block::Item(text)) = block;
                        words.push('\n');
                        words.push_str(&text);
                    }
                }
                // Yang sudah dihapus tetapi masih dilacak, dan salinan untuk program lama.
                "del" | "moveFrom" | "Fallback" => {}
                _ => self.words(part, words, depth + 1)?,
            }
        }
        Ok(())
    }

    fn table(&mut self, node: Node<'_, '_>, depth: usize) -> Result<Vec<Block>, Broken> {
        let mut rows = Vec::new();
        for row in node.descendants().filter(|row| is_own(row, "tr", node)) {
            let mut cells = Vec::new();
            for cell in row.descendants().filter(|cell| is_own(cell, "tc", node)) {
                let inside = self.blocks(cell, depth + 4)?;
                let words = inside.iter().map(|(Block::Text(words) | Block::Item(words))| words.trim());
                cells.push(words.collect::<Vec<_>>().join(" "));
                let span = child(cell, "tcPr").and_then(|about| child(about, "gridSpan"));
                let span = span.and_then(|span| value(span, "val")?.parse::<usize>().ok()).unwrap_or(1);
                cells.extend(vec![String::new(); span.clamp(1, 64) - 1]);
            }
            rows.push(cells);
        }
        // Tabel satu kolom hanya bingkai di sekitar tulisannya.
        if rows.iter().all(|row| row.len() <= 1) {
            let cells = rows.into_iter().flatten().filter(|cell| !cell.is_empty());
            return Ok(cells.map(Block::Text).collect());
        }
        Ok(markdown(&rows).map(Block::Text).into_iter().collect())
    }
}

/// Milik tabel ini, bukan milik tabel lain di dalamnya.
fn is_own(node: &Node<'_, '_>, name: &str, table: Node<'_, '_>) -> bool {
    node.tag_name().name() == name
        && node.ancestors().skip(1).find(|outer| outer.tag_name().name() == "tbl") == Some(table)
}

fn headings(styles: &str) -> Result<HashMap<String, usize>, Broken> {
    let styles = Document::parse(styles).map_err(|_| Broken::Damaged)?;
    let all = styles.root_element().children().filter(|node| node.tag_name().name() == "style");
    let levels = all.filter_map(|style| {
        let name = value(child(style, "name")?, "val")?.to_ascii_lowercase();
        let level = match name.strip_prefix("heading ") {
            Some(level) => level.parse::<usize>().ok()?.clamp(1, 6),
            None => (name == "title").then_some(1)?,
        };
        Some((value(style, "styleId")?.to_owned(), level))
    });
    Ok(levels.collect())
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|child| child.tag_name().name() == name)
}

/// Atributnya bernama sama di kedua bentuk namespace yang dipakai Word.
fn value<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes().find(|attribute| attribute.name() == name).map(|attribute| attribute.value())
}
