mod common;

use common::Book;
use cosmus_documents::{Broken, LeftOut, Table, csv, tables, xlsx};

fn text(rows: &str) -> String {
    xlsx(&Book::of(rows).bytes()).unwrap().text
}

#[test]
fn a_visible_sheet_becomes_a_table() {
    let rows = "<row r=\"2\"><c r=\"B2\" t=\"s\"><v>0</v></c><c r=\"D2\" t=\"s\"><v>1</v></c></row><row r=\"3\"/>\
        <row r=\"9\"><c r=\"B9\" t=\"inlineStr\"><is><t>Kertas</t></is></c><c r=\"D9\"><f>1+1</f><v>2.5</v></c></row>\
        <row r=\"10\"><c r=\"B10\" t=\"b\"><v>1</v></c><c r=\"D10\" t=\"e\"><v>#DIV/0!</v></c></row>";
    let mut book = Book::of(rows);
    book.shared = "<si><t>Barang</t></si><si><r><t>Jum</t></r><r><t>lah</t></r><rPh><t>baca</t></rPh></si>";
    let read = xlsx(&book.bytes()).unwrap();
    let expected = "## Stok\n\n| Barang | Jumlah |\n| --- | --- |\n| Kertas | 2.5 |\n| TRUE | #DIV/0! |\n";
    assert_eq!((read.text.as_str(), read.left_out.len()), (expected, 0));
}

#[test]
fn hidden_sheets_are_counted_but_not_read() {
    let cell = |words: &str| format!("<row><c t=\"inlineStr\"><is><t>{words}</t></is></c></row>");
    let mut book = Book::of(&cell("terlihat"));
    book.sheets.push(("Gaji", "state=\"hidden\"", cell("rahasia")));
    book.sheets.push(("Lain", "state=\"veryHidden\"", cell("rahasia")));
    book.sheets.push(("Kosong", "", String::new()));
    let read = xlsx(&book.bytes()).unwrap();
    assert!(read.text.contains("terlihat") && !read.text.contains("rahasia") && !read.text.contains("Gaji"));
    assert!(!read.text.contains("Kosong"));
    assert_eq!(read.left_out, [LeftOut::HiddenSheets(2)]);
    book.sheets.remove(0);
    assert_eq!(xlsx(&book.bytes()), Err(Broken::Empty));
}

/// Tanggal di Excel hanyalah angka. Tanpa ini, "46001" yang sampai ke model.
#[test]
fn numbers_read_the_way_they_are_shown() {
    let mut book = Book::of("");
    book.styles = "<numFmts><numFmt numFmtId=\"164\" formatCode=\"[$-421]dd\\ mmmm\\ yyyy;@\"/>\
        <numFmt numFmtId=\"165\" formatCode=\"[h]:mm\"/><numFmt numFmtId=\"166\" formatCode=\"&quot;Rp&quot;#,##0\"/>\
        <numFmt numFmtId=\"167\" formatCode=\"yyyy-mm-dd hh:mm\"/><numFmt numFmtId=\"168\" formatCode=\"[Red]0.00\"/>\
        </numFmts><cellXfs><xf numFmtId=\"0\"/><xf numFmtId=\"14\"/><xf numFmtId=\"164\"/><xf numFmtId=\"165\"/>\
        <xf numFmtId=\"166\"/><xf numFmtId=\"167\"/><xf numFmtId=\"10\"/><xf numFmtId=\"20\"/><xf numFmtId=\"168\"/></cellXfs>";
    let mut shown = |style: usize, value: &str| {
        book.sheets[0].2 = format!("<row><c s=\"{style}\"><v>{value}</v></c></row>");
        let text = xlsx(&book.bytes()).unwrap().text;
        text.lines().nth(2).unwrap().trim_matches(['|', ' ']).to_owned()
    };
    for (style, value, expected) in [
        (0, "0.30000000000000004", "0.3"),
        (0, "1500000", "1500000"),
        (0, "-12.50", "-12.5"),
        (0, "3201012345678901", "3201012345678901"),
        (0, "0", "0"),
        (0, "1E-9", "1e-9"),
        (1, "46383", "2026-12-27"),
        (2, "46383", "2026-12-27"),
        (1, "1", "1900-01-01"),
        (1, "59", "1900-02-28"),
        (1, "61", "1900-03-01"),
        (1, "-5", "-5"),
        (3, "1.5", "36:00"),
        (4, "1500000", "1500000"),
        (5, "46383.75", "2026-12-27 18:00"),
        (6, "0.125", "12.5%"),
        (7, "0.5", "12:00"),
        (8, "2.5", "2.5"),
        (99, "7", "7"),
    ] {
        assert_eq!(shown(style, value), expected, "gaya {style}, {value}");
    }
    book.about = "date1904=\"1\"";
    book.sheets[0].2 = "<row><c s=\"1\"><v>0</v></c></row>".into();
    assert!(xlsx(&book.bytes()).unwrap().text.contains("1904-01-01"));
}

#[test]
fn broken_books_say_why() {
    assert_eq!(xlsx(&common::word("<w:p/>")), Err(Broken::Damaged));
    let read = |rows: &str| xlsx(&Book::of(rows).bytes());
    // Nomor tulisan bersama yang tidak ada.
    assert_eq!(read("<row><c t=\"s\"><v>9</v></c></row>"), Err(Broken::Damaged));
    assert_eq!(read(""), Err(Broken::Empty));
    let rows = format!("<row>{}</row>", "<c><v>1</v></c>".repeat(500)).repeat(401);
    assert_eq!(read(&rows), Err(Broken::TooLarge));
    // Sel yang berserakan membuat tabel yang hampir kosong tetapi sangat besar.
    let column =
        |at: usize| format!("{}{}", char::from(b'A' + (at / 26) as u8), char::from(b'A' + (at % 26) as u8));
    let rows: String =
        (0..600).map(|at| format!("<row><c r=\"{}1\"><v>1</v></c></row>", column(at))).collect();
    assert!(read(&rows).is_ok());
    let rows: String = rows.repeat(3);
    assert_eq!(read(&rows), Err(Broken::TooLarge));
}

/// Tiap lembarnya masih di bawah batasnya sendiri, tetapi bersama-sama memenuhi memori.
#[test]
fn many_sheets_together_cannot_swell_without_end() {
    let mut book = Book::of("<row><c><v>1</v></c></row>");
    let blank = " ".repeat(25 * 1024 * 1024);
    book.sheets.extend([("B", "", blank.clone()), ("C", "", blank.clone())]);
    assert!(xlsx(&book.bytes()).is_ok());
    book.sheets.push(("D", "", blank));
    assert_eq!(xlsx(&book.bytes()), Err(Broken::TooLarge));
}

#[test]
fn a_cell_far_away_does_not_widen_the_table() {
    let read = text("<row><c r=\"A1\"><v>1</v></c><c r=\"XFD1\"><v>2</v></c></row>");
    assert!(read.contains("| 1 | 2 |"), "{read}");
}

#[test]
fn tables_in_a_result_are_found() {
    let result = "# Stok\n\n| Barang | Jumlah |\n|:---|---:|\n| **Kertas** | 12 |\n| a\\|b |\n\nIsi | bukan tabel\n\n\
        Nama | Umur\n--- | ---\nAli | 3 | lebih\n\n| tanpa | garis |\n";
    let rows = |table: &Table| table.rows.iter().map(|row| row.join(";")).collect::<Vec<_>>();
    let found = tables(result);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(rows(&found[0]), ["Barang;Jumlah", "Kertas;12", "a|b;"]);
    // Sel yang berlebih tidak dibuang diam-diam.
    assert_eq!(rows(&found[1]), ["Nama;Umur;", "Ali;3;lebih"]);
    assert!(tables("tidak ada").is_empty() && tables("").is_empty());
}

/// Aplikasi tabel menjalankan sel yang diawali tanda ini sebagai rumus.
#[test]
fn a_cell_never_becomes_a_formula() {
    let one = |cell: &str| csv(&Table { rows: vec![vec![cell.to_owned()]] });
    for cell in [
        "=1+1",
        "+cmd",
        "-cmd|' /C calc'!A0",
        "@SUM(A1)",
        " =1",
        "\t=1",
        "-",
        "-1+HYPERLINK(1)",
        "+-1=2",
        "--5",
        "=",
        " =",
        "＝1+1",
    ] {
        assert!(one(cell).starts_with("\u{FEFF}\"'"), "{cell}: {}", one(cell));
    }
    for cell in ["-12.500,75", "+3", "-5%", "12", "a=b", ""] {
        assert_eq!(one(cell), format!("\u{FEFF}\"{cell}\"\r\n"));
    }
    let table = Table { rows: vec![vec!["a\"b".into(), "c,d".into()], vec!["e\nf".into(), String::new()]] };
    assert_eq!(csv(&table), "\u{FEFF}\"a\"\"b\",\"c,d\"\r\n\"e\nf\",\"\"\r\n");
}

/// Tabel yang diimpor lalu disimpan kembali tetap tabel yang sama.
#[test]
fn an_imported_table_can_be_saved_again() {
    let read = text(
        "<row><c t=\"inlineStr\"><is><t>a|b</t></is></c><c><v>2</v></c></row><row><c><v>3</v></c></row>",
    );
    assert_eq!(tables(&read)[0].rows, [["a|b", "2"], ["3", ""]]);
}
