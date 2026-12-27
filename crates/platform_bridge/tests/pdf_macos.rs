//! PDFKit terhadap PDF yang dirakit di sini. Halaman pindaiannya gambar buatan sendiri dengan isi karangan.
#![cfg(target_os = "macos")]

use std::{
    sync::LazyLock,
    time::{Duration, Instant},
};

use cosmus_platform_bridge::{Clarity, Desktop, NativeDesktop, PdfError, PdfText, read_pdf};

const SCAN: &[u8] = include_bytes!("rekaman/pindaian.png");

#[derive(Clone, Copy)]
enum Page<'a> {
    Text(&'a str),
    /// Diputar sekian derajat, seperti pindaian yang miring lalu diluruskan pembacanya.
    Scan(i32),
    /// Hanya tintanya, tanpa latar putih. Kertasnya harus digambar pembacanya.
    Ink,
    Blank,
}

/// PDF tanpa tabel objek. PDFKit menyusunnya sendiri, dan isinya tetap terbaca di sini.
fn pdf(pages: &[Page<'_>], more: &str) -> Vec<u8> {
    let kids: String = (0..pages.len()).map(|at| format!("{} 0 R ", 10 + 2 * at)).collect();
    let mut bytes = format!(
        "%PDF-1.7\n1 0 obj<</Type/Catalog/Pages 2 0 R {more}>>endobj\n2 0 obj<</Type/Pages/Kids[{kids}]/Count {}>>\
         endobj\n3 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>endobj\n",
        pages.len()
    )
    .into_bytes();
    let (width, height, image) = scan();
    for (id, decode) in [(4, "0 1"), (5, "1 0")] {
        let about = format!(
            "{id} 0 obj<</Type/XObject/Subtype/Image/Width {width}/Height {height}/ColorSpace/DeviceGray\
             /BitsPerComponent 8/Decode[{decode}]/Filter/FlateDecode\
             /DecodeParms<</Predictor 15/Colors 1/Columns {width}>>/Length {}>>stream\n",
            image.len()
        );
        bytes.extend(about.bytes());
        bytes.extend(image);
        bytes.extend(b"\nendstream endobj\n");
    }
    bytes.extend(
        b"6 0 obj<</Type/XObject/Subtype/Image/Width 1/Height 1/ColorSpace/DeviceGray/BitsPerComponent 8/SMask 5 0 R\
          /Length 1>>stream\n\0\nendstream endobj\n",
    );
    for (at, page) in pages.iter().enumerate() {
        let (content, rotation, size) = match page {
            Page::Text(text) => {
                let lines: String = text.lines().map(|line| format!("({line}) Tj T* ")).collect();
                (format!("BT /F 12 Tf 14 TL 60 700 Td {lines}ET"), 0, "595 842")
            }
            Page::Scan(90) => ("0 595 -148.4 0 148.4 0 cm /I Do".to_owned(), 90, "148.4 595"),
            Page::Scan(turn) => ("595 0 0 148.4 0 0 cm /I Do".to_owned(), *turn, "595 148.4"),
            Page::Ink => ("595 0 0 148.4 0 0 cm /J Do".to_owned(), 0, "595 148.4"),
            Page::Blank => (String::new(), 0, "595 842"),
        };
        let (page, stream) = (10 + 2 * at, 11 + 2 * at);
        bytes.extend(format!(
            "{page} 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 {size}]/Rotate {rotation}/Contents {stream} 0 R\
             /Resources<</Font<</F 3 0 R>>/XObject<</I 4 0 R/J 6 0 R>>>>>>endobj\n{stream} 0 obj<</Length {}>>stream\n{content}\n\
             endstream endobj\n",
            content.len()
        ).bytes());
    }
    bytes.extend(b"trailer<</Root 1 0 R>>\n%%EOF\n");
    bytes
}

/// Ukuran dan isi gambarnya. PDF memakai pemadatan yang sama dengan PNG.
fn scan() -> (u32, u32, &'static [u8]) {
    let number = |at: usize| u32::from_be_bytes(SCAN[at..at + 4].try_into().unwrap());
    let from = SCAN.windows(4).position(|part| part == b"IDAT").unwrap();
    let length = usize::try_from(number(from - 4)).unwrap();
    (number(16), number(20), &SCAN[from + 4..from + 4 + length])
}

/// Untuk biner baru, macOS menyiapkan dulu pengenalnya yang teliti. Itu bisa lebih dari satu menit dan bisa gagal
/// selagi mesinnya sibuk. Yang diuji di sini bacaannya, bukan kesiapannya.
fn wait_for_the_reader() {
    static READY: LazyLock<bool> = LazyLock::new(|| {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(200) {
            if NativeDesktop::default().check_reader() == Ok(Clarity::Full) {
                return true;
            }
        }
        false
    });
    assert!(*READY, "pengenal tulisan macOS yang teliti belum siap di mesin ini");
}

#[test]
fn the_text_of_every_page_is_read_in_order() {
    let pages = [
        Page::Text("Laporan stok gudang bulan ini\nKertas 40 rim"),
        Page::Text("Halaman kedua tentang tinta hitam"),
    ];
    let read = read_pdf(&pdf(&pages, "")).unwrap();
    assert_eq!(
        read.text,
        "Laporan stok gudang bulan ini\nKertas 40 rim\n\nHalaman kedua tentang tinta hitam\n"
    );
    assert_eq!((read.pages, read.recognised, read.blank), (2, 0, 0));
}

/// Halaman pindaian dibaca pengenal tulisan macOS di perangkat ini, juga yang diputar.
#[test]
fn a_scanned_page_is_read_from_its_picture() {
    wait_for_the_reader();
    let typed = "Halaman ini ditulis, bukan dipindai";
    let started = Instant::now();
    let pages = [Page::Text(typed), Page::Scan(0), Page::Blank, Page::Scan(90), Page::Ink];
    let read = read_pdf(&pdf(&pages, "")).unwrap();
    println!("4 halaman tanpa tulisan: {} ms", started.elapsed().as_millis());
    assert_eq!((read.pages, read.recognised, read.blank), (5, 3, 1), "{}", read.text);
    assert_eq!(read.text.matches("Rp52.000").count(), 3, "{}", read.text);
    // Yang sebaris di kertasnya tetap sebaris.
    assert_eq!(read.text.matches("\nKertas A4  40 rim\nTinta hitam  12 botol\n").count(), 3, "{}", read.text);
    let at = |part: &str| read.text.find(part).unwrap();
    assert!(at(typed) < at("Daftar stok") && at("Daftar stok") < at("Harga kertas"));
}

/// Tautan, skrip, dan tindakan saat dibuka bukan tulisan di halamannya.
#[test]
fn actions_inside_the_file_are_not_read_as_text() {
    let action = "/OpenAction<</S/JavaScript/JS(app.alert\\(1\\))>>/AA<</WC<</S/Launch/F(contoh.app)>>>>";
    let read = read_pdf(&pdf(&[Page::Text("Tulisan biasa yang cukup panjang")], action)).unwrap();
    assert_eq!(read.text, "Tulisan biasa yang cukup panjang\n");
}

#[test]
fn what_cannot_be_read_says_why() {
    wait_for_the_reader();
    assert_eq!(read_pdf(b"bukan pdf"), Err(PdfError::Damaged));
    assert_eq!(read_pdf(b"%PDF-1.7\nrusak"), Err(PdfError::Damaged));
    assert_eq!(read_pdf(&[]), Err(PdfError::Damaged));
    assert_eq!(read_pdf(include_bytes!("rekaman/terkunci.pdf")), Err(PdfError::Locked));
    assert_eq!(read_pdf(include_bytes!("rekaman/larangan-salin.pdf")), Err(PdfError::Barred));
    assert_eq!(read_pdf(&pdf(&[Page::Blank], "")), Err(PdfError::Empty));
    assert_eq!(read_pdf(&pdf(&[Page::Text("x"); 501], "")), Err(PdfError::TooManyPages));
    assert_eq!(read_pdf(&pdf(&[Page::Blank; 51], "")), Err(PdfError::TooManyScans));
    let most: Result<PdfText, _> =
        read_pdf(&pdf(&[Page::Text("Halaman dengan tulisan yang cukup"); 500], ""));
    assert_eq!(most.unwrap().pages, 500);
}
