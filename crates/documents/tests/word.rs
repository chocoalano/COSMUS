mod common;

use common::{Entry, entry, word, zip};
use cosmus_documents::{Broken, LeftOut, docx};
use proptest::prelude::*;

fn text(body: &str) -> String {
    docx(&word(body)).unwrap().text
}

fn paragraph(words: &str) -> String {
    format!("<w:p><w:r><w:t>{words}</w:t></w:r></w:p>")
}

#[test]
fn headings_lists_and_paragraphs_keep_their_shape() {
    let list = |level: u8, words: &str| {
        format!(
            "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"3\"/></w:numPr></w:pPr>\
             <w:r><w:t>{words}</w:t></w:r></w:p>"
        )
    };
    let title = |style: &str, words: &str| {
        format!("<w:p><w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr><w:r><w:t>{words}</w:t></w:r></w:p>")
    };
    let body = [
        title("Judul", "Notulen"),
        title("Judul2", "Keputusan"),
        "<w:p><w:r><w:t xml:space=\"preserve\">Harga </w:t></w:r><w:r><w:t>tetap</w:t><w:tab/><w:t>&amp; stok</w:t>\
         </w:r><w:r><w:br/><w:t>cukup</w:t></w:r></w:p>"
            .to_owned(),
        list(0, "Pesan kertas"),
        list(1, "Ukuran A4"),
        "<w:p/>".to_owned(),
        paragraph("Selesai"),
    ];
    assert_eq!(
        text(&body.concat()),
        "# Notulen\n\n## Keputusan\n\nHarga tetap & stok\ncukup\n\n- Pesan kertas\n  - Ukuran A4\n\nSelesai\n"
    );
}

#[test]
fn a_table_becomes_a_table() {
    let cell = |more: &str, words: &str| format!("<w:tc><w:tcPr>{more}</w:tcPr>{}</w:tc>", paragraph(words));
    let rows = [
        format!("<w:tr>{}{}{}</w:tr>", cell("", "Barang"), cell("", "Jumlah"), cell("", "Catatan")),
        format!("<w:tr>{}{}</w:tr>", cell("<w:gridSpan w:val=\"2\"/>", "Kertas|A4"), cell("", "habis")),
    ];
    let body = format!("<w:tbl>{}</w:tbl>{}", rows.concat(), paragraph("Sekian"));
    let expected =
        "| Barang | Jumlah | Catatan |\n| --- | --- | --- |\n| Kertas\\|A4 |  | habis |\n\nSekian\n";
    assert_eq!(text(&body), expected);
    // Tabel di dalam tabel tidak menambah baris pada tabel luarnya.
    let inner = format!("<w:tbl><w:tr>{}{}</w:tr></w:tbl>", cell("", "x"), cell("", "y"));
    let outer = format!("<w:tbl><w:tr><w:tc>{inner}</w:tc>{}</w:tr></w:tbl>", cell("", "luar"));
    let read = text(&outer);
    assert_eq!(read.lines().count(), 2, "{read}");
    // Tabel satu kolom hanya bingkai.
    assert_eq!(text(&format!("<w:tbl><w:tr>{}</w:tr></w:tbl>", cell("", "Isi bingkai"))), "Isi bingkai\n");
}

/// Yang sudah dihapus penulisnya, kode bidang, dan salinan untuk program lama bukan isi dokumennya.
#[test]
fn deleted_words_and_field_codes_are_not_content() {
    let body = "<w:p><w:del><w:r><w:delText>gaji lama</w:delText><w:t>gaji lama</w:t></w:r></w:del>\
        <w:moveFrom><w:r><w:t>pindah</w:t></w:r></w:moveFrom>\
        <w:ins><w:r><w:t>gaji baru</w:t></w:r></w:ins>\
        <w:r><w:instrText>DDEAUTO cmd</w:instrText></w:r>\
        <mc:AlternateContent><mc:Choice><w:r><w:t>, sah</w:t></w:r></mc:Choice>\
        <mc:Fallback><w:r><w:t>, sah</w:t></w:r></mc:Fallback></mc:AlternateContent></w:p>\
        <w:p><w:pPr><w:tabs><w:tab/></w:tabs></w:pPr><w:r><w:t>Lanjut</w:t></w:r></w:p>";
    assert_eq!(text(body), "gaji baru, sah\n\nLanjut\n");
}

#[test]
fn what_is_not_read_is_counted() {
    let body = "<w:p><w:r><w:t>Lihat bagan</w:t><w:drawing/><w:pict/><w:footnoteReference/></w:r></w:p>";
    let read = docx(&word(body)).unwrap();
    assert_eq!(read.text, "Lihat bagan\n");
    assert_eq!(read.left_out, [LeftOut::Pictures(2), LeftOut::Notes(1)]);
    // Tulisan di dalam kotak bukan gambar.
    let boxed = format!(
        "<w:p><w:r><w:drawing><w:txbxContent>{}</w:txbxContent></w:drawing></w:r></w:p>",
        paragraph("Kotak")
    );
    let read = docx(&word(&boxed)).unwrap();
    assert_eq!((read.text.as_str(), read.left_out.len()), ("Kotak\n", 0));
}

#[test]
fn broken_and_locked_documents_say_why() {
    let good = word(&paragraph("isi"));
    let named = |name: &str, content: &str| docx(&zip(&[entry(name, content)]));
    assert_eq!(docx(b"bukan dokumen"), Err(Broken::Damaged));
    assert_eq!(docx(&[]), Err(Broken::Damaged));
    assert_eq!(docx(&good[..good.len() - 30]), Err(Broken::Damaged));
    assert_eq!(docx(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1 isi terkunci"), Err(Broken::Locked));
    assert_eq!(docx(&word("<w:p/>")), Err(Broken::Empty));
    assert_eq!(named("xl/workbook.xml", "<workbook/>"), Err(Broken::Damaged));
    assert_eq!(named("word/document.xml", "<w:document"), Err(Broken::Damaged));
    let mut locked = entry("word/document.xml", "<a/>");
    locked.flags = 1;
    assert_eq!(docx(&zip(&[locked])), Err(Broken::Locked));
    let mut odd = entry("word/document.xml", "<a/>");
    odd.method = 14;
    assert_eq!(docx(&zip(&[odd])), Err(Broken::Damaged));
    // Dua isi untuk satu nama: Word dan COSMUS bisa membaca yang berbeda.
    let part =
        |words: &str| entry("word/document.xml", &format!("<d><body><p><t>{words}</t></p></body></d>"));
    assert_eq!(docx(&zip(&[part("satu")])).unwrap().text, "satu\n");
    assert_eq!(docx(&zip(&[part("satu"), part("dua")])), Err(Broken::Damaged));
}

/// XML boleh memuat istilah yang mengembang atau menunjuk berkas lain. Dokumen Office tidak pernah memakainya.
#[test]
fn a_document_type_is_refused() {
    let content = "<!DOCTYPE d [<!ENTITY x SYSTEM \"file:///etc/passwd\">]><d><body><p><r><t>&x;</t></r></p></body></d>";
    assert_eq!(docx(&zip(&[entry("word/document.xml", content)])), Err(Broken::Damaged));
}

#[test]
fn a_document_that_swells_or_nests_too_deep_is_refused() {
    let bomb = Entry {
        name: "word/document.xml".into(),
        content: vec![b' '; 33 * 1024 * 1024],
        flags: 0,
        method: 8,
    };
    let bytes = zip(&[bomb]);
    assert!(bytes.len() < 100_000);
    assert_eq!(docx(&bytes), Err(Broken::TooLarge));
    for (open, close) in [
        ("<w:ins>", "</w:ins>"),
        ("<w:p><w:r>", "</w:r></w:p>"),
        ("<w:tbl><w:tr><w:tc>", "</w:tc></w:tr></w:tbl>"),
    ] {
        for depth in [150, 1_000, 60_000] {
            let body = format!("{}{}{}", open.repeat(depth), paragraph("dalam"), close.repeat(depth));
            let bytes = word(&body);
            // Tumpukan pekerja jauh lebih kecil daripada milik program utama.
            let reader = std::thread::Builder::new().stack_size(2 * 1024 * 1024).spawn(move || docx(&bytes));
            let read = reader.unwrap().join().expect("must not overflow the stack");
            assert!(depth < 200 || read.is_err(), "{open} {depth}");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    /// Satu bita yang rusak di mana pun tidak pernah menghentikan aplikasinya.
    #[test]
    fn a_changed_byte_never_panics(at in 0usize..4_096, value: u8, cut in 0usize..4_096) {
        let mut bytes = word(&paragraph("isi"));
        let length = bytes.len();
        bytes[at % length] = value;
        let _ = docx(&bytes);
        let _ = docx(&bytes[..cut % length]);
    }
}
