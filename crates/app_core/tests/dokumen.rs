//! Impor PDF, Word, dan Excel, serta hasil yang disimpan ke file. AC-60.

mod alat;
#[path = "../../documents/tests/common/mod.rs"]
mod dokumen;

use std::{fs, sync::Arc, time::Duration};

use alat::{Desk, code};
use cosmus_ai_gateway::{NoModel, Simulator};
use cosmus_app_core::{AppError, ImportError, LeftOut, ResultForm, Source, new_id};
use cosmus_domain::work::{DOCUMENT_BYTES, IMPORT_BYTES, TaskStatus, Template};
use dokumen::{Book, word};

const PDF_PAGE: &str = "BT /F 12 Tf 60 700 Td (Harga kertas Rp52.000 per rim) Tj ET";

fn pdf(more: &str) -> Vec<u8> {
    format!(
        "%PDF-1.7\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
         3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Contents 5 0 R/Resources<</Font<</F 4 0 R>>>>>>endobj\n\
         4 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj\n5 0 obj<</Length {}>>stream\n{PDF_PAGE}\n\
         endstream endobj\n{more}trailer<</Root 1 0 R>>\n%%EOF\n",
        PDF_PAGE.len()
    )
    .into_bytes()
}

fn paragraph(words: &str) -> String {
    format!("<w:p><w:r><w:t>{words}</w:t></w:r></w:p>")
}

/// Isi dokumen yang sedang terbuka di layar Pengetahuan.
fn text_of(desk: &Desk, document: &str) -> String {
    let board = desk.board();
    let version = &board.documents.iter().find(|found| found.id == document).unwrap().latest;
    let version = version.id.clone();
    desk.look(|view| view.reading = Some((version, 0))).reading.as_ref().unwrap().text.clone()
}

#[tokio::test]
async fn office_documents_become_searchable_sources() {
    let desk = Desk::with(Arc::new(NoModel)).await;
    let project = desk.project();
    let import = |name: &str, content: Vec<u8>| {
        desk.device.app.import_file(&project, &desk.file(name, content), &new_id()).unwrap()
    };
    let body = "<w:p><w:r><w:t>Stok ker\u{200B}tas\u{202E} 40 rim</w:t><w:drawing/></w:r></w:p>";
    let written = import("Notulen.DOCX", word(body));
    assert_eq!(text_of(&desk, &written.id), "Stok kertas 40 rim\n", "huruf tersembunyi tidak ikut");
    assert_eq!((written.notes.pages, written.notes.left_out), (None, vec![LeftOut::Pictures(1)]));

    let cell = "<row><c t=\"inlineStr\"><is><t>Tinta</t></is></c><c><v>12</v></c></row>";
    let mut book = Book::of(cell);
    book.sheets.push(("Gaji", "state=\"hidden\"", cell.into()));
    let counted = import("stok.xlsx", book.bytes());
    assert_eq!(text_of(&desk, &counted.id), "## Stok\n\n| Tinta | 12 |\n| --- | --- |\n");
    assert_eq!(counted.notes.left_out, [LeftOut::HiddenSheets(1)]);
    assert_eq!(desk.look(|view| view.query = "tinta".into()).hits[0].title, "stok");

    // Versi berikutnya boleh berasal dari jenis lain.
    let path = desk.file("stok.docx", word(&paragraph("Tinta habis")));
    desk.device.app.import_version(&counted.id, 1, &path).unwrap();
    assert_eq!(text_of(&desk, &counted.id), "Tinta habis\n");
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_pdf_becomes_a_source_with_its_pages_counted() {
    let desk = Desk::with(Arc::new(NoModel)).await;
    let project = desk.project();
    let read = desk.device.app.import_file(&project, &desk.file("harga.pdf", pdf("")), &new_id()).unwrap();
    assert_eq!(text_of(&desk, &read.id), "Harga kertas Rp52.000 per rim\n");
    assert_eq!(read.notes.pages, Some(cosmus_app_core::Pages { count: 1, recognised: 0, blank: 0 }));
}

/// Tiap kegagalan menyebut sebabnya, dan tidak ada yang tersimpan setengah.
#[tokio::test]
async fn a_refused_file_says_exactly_why() {
    let desk = Desk::with(Arc::new(NoModel)).await;
    let project = desk.project();
    let folder = desk.device.dir.path().join("folder.docx");
    fs::create_dir(&folder).unwrap();
    let long = word(&paragraph(&"a".repeat(IMPORT_BYTES)));
    assert!(long.len() < 100_000, "berkasnya sendiri kecil");
    let locked = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1".to_vec();
    let mut cases = vec![
        (desk.file("makro.docm", word(&paragraph("isi"))), ImportError::Kind),
        (desk.file("lama.doc", locked.clone()), ImportError::Kind),
        (desk.file("tanpa-akhiran", "teks"), ImportError::Kind),
        (desk.device.dir.path().join("hilang.pdf"), ImportError::Unreadable),
        (folder, ImportError::Unreadable),
        (desk.file("besar.txt", vec![b'a'; IMPORT_BYTES + 1]), ImportError::TooLarge),
        (desk.file("besar.docx", vec![b'a'; DOCUMENT_BYTES + 1]), ImportError::TooLarge),
        (desk.file("besar.pdf", vec![b'a'; DOCUMENT_BYTES + 1]), ImportError::TooLarge),
        (desk.file("panjang.docx", long), ImportError::TooLong),
        (desk.file("latin.txt", b"caf\xe9"), ImportError::NotText),
        (desk.file("biner.md", b"a\0b"), ImportError::NotText),
        (desk.file("palsu.docx", "teks biasa"), ImportError::Damaged),
        (desk.file("tertukar.xlsx", word(&paragraph("isi"))), ImportError::Damaged),
        (desk.file("terkunci.docx", locked), ImportError::Locked),
        (desk.file("kosong.md", " \n"), ImportError::Empty),
        (desk.file("kosong.docx", word("<w:p/>")), ImportError::Empty),
        (desk.file("tersembunyi.docx", word(&paragraph("\u{200B}\u{2060}"))), ImportError::Empty),
    ];
    if cfg!(target_os = "macos") {
        cases.push((desk.file("palsu.pdf", "teks biasa"), ImportError::Damaged));
    } else {
        cases.push((desk.file("harga.pdf", pdf("")), ImportError::Unsupported));
    }
    for (path, why) in cases {
        let refused = desk.device.app.import_file(&project, &path, &new_id()).unwrap_err();
        assert_eq!(refused.code(), "INVALID_INPUT");
        assert!(matches!(&refused, AppError::Import(found) if *found == why), "{path:?}: {refused:?}");
    }
    assert!(desk.board().documents.is_empty());
}

/// Yang tidak berhak mengimpor tidak bisa memakai COSMUS untuk mengetahui isi atau keadaan sebuah berkas.
#[tokio::test]
async fn a_file_is_not_opened_for_someone_who_may_not_import() {
    let desk = Desk::with(Arc::new(NoModel)).await;
    let project = desk.project();
    let broken = desk.file("rusak.docx", "bukan dokumen");
    let app = &desk.device.app;
    app.import_file(&project, &desk.file("a.txt", "teks"), &new_id()).unwrap();
    let document = desk.board().documents[0].id.clone();
    desk.become_role("viewer");
    assert_eq!(code(app.import_file(&project, &broken, &new_id())), "FORBIDDEN");
    assert_eq!(code(app.import_version(&document, 1, &broken)), "FORBIDDEN");
}

/// Hasilnya keluar apa adanya, tabelnya sebagai CSV tanpa rumus yang bisa berjalan, dan keduanya tercatat.
#[tokio::test]
async fn a_result_can_be_saved_and_every_save_is_recorded() {
    let desk = Desk::with(Arc::new(Simulator::new(Duration::ZERO))).await;
    let project = desk.project();
    let app = &desk.device.app;
    let table = "| Barang | Jumlah |\n| --- | --- |\n| =HYPERLINK(1) | 40 |\u{200B}\n";
    app.import_file(&project, &desk.file("stok.md", table), &new_id()).unwrap();
    let version_id = desk.board().documents[0].latest.id.clone();
    let task = desk.task(Template::Brief, "Salin tabelnya.", &[]);
    let run = desk.start(&task, &[Source { version_id, start: 0, end: table.chars().count() }]).unwrap();
    desk.until(|_| desk.status(&task) == TaskStatus::Review).await;
    // Yang hanya boleh membaca bisa menyalinnya dari layar, jadi boleh juga menyimpannya.
    desk.become_role("viewer");
    let text = app.export_result(&run, ResultForm::Text).unwrap();
    assert!(text.contains("| =HYPERLINK(1) | 40 |") && !text.contains('\u{200B}'), "{text}");
    let csv = app.export_result(&run, ResultForm::Table(0)).unwrap();
    assert_eq!(csv, "\u{FEFF}\"Barang\",\"Jumlah\"\r\n\"'=HYPERLINK(1)\",\"40\"\r\n");
    assert_eq!(code(app.export_result(&run, ResultForm::Table(1))), "NOT_FOUND");
    assert_eq!(code(app.export_result("tidak-ada", ResultForm::Text)), "NOT_FOUND");
    let recent = &desk.board().recent.entries;
    let saves = recent.iter().filter(|entry| entry.action == "result.export").count();
    assert_eq!(saves, 2, "yang gagal tidak menghasilkan catatan ekspor: {recent:?}");
}
