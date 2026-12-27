//! Merakit dokumen Office di memori, supaya isinya terbaca di tesnya sendiri.
#![allow(dead_code)]

use miniz_oxide::deflate::compress_to_vec;

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub content: Vec<u8>,
    pub flags: u16,
    pub method: u16,
}

pub fn entry(name: &str, content: &str) -> Entry {
    Entry { name: name.to_owned(), content: content.as_bytes().to_vec(), flags: 0, method: 8 }
}

pub fn zip(entries: &[Entry]) -> Vec<u8> {
    let (mut bytes, mut list) = (Vec::new(), Vec::new());
    for entry in entries {
        let packed =
            if entry.method == 8 { compress_to_vec(&entry.content, 6) } else { entry.content.clone() };
        let at = size(bytes.len());
        let mut about = Vec::new();
        about.extend(20_u16.to_le_bytes());
        about.extend(entry.flags.to_le_bytes());
        about.extend(entry.method.to_le_bytes());
        about.extend([0; 8]);
        about.extend(size(packed.len()));
        about.extend(size(entry.content.len()));
        about.extend(u16::try_from(entry.name.len()).unwrap().to_le_bytes());
        about.extend([0; 2]);
        bytes.extend(b"PK\x03\x04");
        bytes.extend(&about);
        bytes.extend(entry.name.as_bytes());
        bytes.extend(packed);
        list.extend(b"PK\x01\x02\x14\x00");
        list.extend(&about);
        list.extend([0; 10]);
        list.extend(at);
        list.extend(entry.name.as_bytes());
    }
    let count = u16::try_from(entries.len()).unwrap().to_le_bytes();
    let (at, length) = (size(bytes.len()), size(list.len()));
    bytes.extend(list);
    bytes.extend(b"PK\x05\x06\0\0\0\0");
    bytes.extend([count, count].concat());
    bytes.extend(length);
    bytes.extend(at);
    bytes.extend([0; 2]);
    bytes
}

fn size(value: usize) -> [u8; 4] {
    u32::try_from(value).unwrap().to_le_bytes()
}

const WORD: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
    xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"";

pub fn word(body: &str) -> Vec<u8> {
    let styles = format!(
        "<w:styles {WORD}><w:style w:styleId=\"Judul\"><w:name w:val=\"Title\"/></w:style>\
         <w:style w:styleId=\"Judul2\"><w:name w:val=\"heading 2\"/></w:style></w:styles>"
    );
    zip(&[
        entry("word/document.xml", &format!("<w:document {WORD}><w:body>{body}</w:body></w:document>")),
        entry("word/styles.xml", &styles),
    ])
}

pub struct Book {
    pub about: &'static str,
    /// Nama, atribut tambahan, dan isi `sheetData`.
    pub sheets: Vec<(&'static str, &'static str, String)>,
    pub shared: &'static str,
    pub styles: &'static str,
}

impl Book {
    pub fn of(rows: &str) -> Self {
        Self { about: "", sheets: vec![("Stok", "", rows.to_owned())], shared: "", styles: "" }
    }

    pub fn bytes(&self) -> Vec<u8> {
        const MAIN: &str = "xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"";
        let (mut list, mut links, mut entries) = (String::new(), String::new(), Vec::new());
        for (at, (name, more, rows)) in self.sheets.iter().enumerate() {
            list.push_str(&format!("<sheet name=\"{name}\" sheetId=\"{at}\" r:id=\"r{at}\" {more}/>"));
            links.push_str(&format!("<Relationship Id=\"r{at}\" Target=\"worksheets/sheet{at}.xml\"/>"));
            let sheet = format!("<worksheet {MAIN}><sheetData>{rows}</sheetData></worksheet>");
            entries.push(entry(&format!("xl/worksheets/sheet{at}.xml"), &sheet));
        }
        let relations = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        entries.extend([
            entry(
                "xl/workbook.xml",
                &format!(
                    "<workbook {MAIN} xmlns:r=\"{relations}\"><workbookPr {}/><sheets>{list}</sheets></workbook>",
                    self.about
                ),
            ),
            entry("xl/_rels/workbook.xml.rels", &format!("<Relationships>{links}</Relationships>")),
            entry("xl/sharedStrings.xml", &format!("<sst {MAIN}>{}</sst>", self.shared)),
            entry("xl/styles.xml", &format!("<styleSheet {MAIN}>{}</styleSheet>", self.styles)),
        ]);
        zip(&entries)
    }
}
