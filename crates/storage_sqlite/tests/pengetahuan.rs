//! Sumber berversi, pencarian, dan cuplikan. AC-12, AC-15.

mod common;

use common::Studio;
use cosmus_domain::{
    new_id,
    work::{Decision, Template},
};
use cosmus_storage_sqlite::{NewDocument, Source, StoreError};

fn import(studio: &Studio, title: &str, text: &str) -> String {
    let new = NewDocument { title, kind: "markdown", text };
    studio.ws.import_document(&studio.at(1), &studio.project, &new, &new_id()).unwrap()
}

fn latest(studio: &Studio, document: &str) -> String {
    let documents = studio.ws.documents(&studio.project).unwrap();
    documents.into_iter().find(|d| d.id == document).unwrap().latest.id
}

#[test]
fn a_new_version_leaves_the_old_one_as_it_was() {
    let studio = Studio::new();
    let document = import(&studio, "Brief", "Serat untuk pekerja kantoran.");
    let first = latest(&studio, &document);
    studio.ws.add_version(&studio.at(2), &document, 1, "Serat untuk semua orang.").unwrap();
    let second = latest(&studio, &document);
    assert_ne!(first, second);
    assert_eq!(studio.ws.version_text(&studio.project, &first).unwrap(), "Serat untuk pekerja kantoran.");
    assert_eq!(studio.ws.version_text(&studio.project, &second).unwrap(), "Serat untuk semua orang.");
    let numbers: Vec<_> = studio.ws.versions(&document).unwrap().iter().map(|v| v.number).collect();
    assert_eq!(numbers, [2, 1]);
    let stale = studio.ws.add_version(&studio.at(3), &document, 1, "Lain.");
    assert!(matches!(stale, Err(StoreError::VersionConflict)));
    let changed = studio.ws.connection().execute("UPDATE document_versions SET content_text = 'diubah'", []);
    assert!(changed.unwrap_err().to_string().contains("immutable"));
}

#[test]
fn search_finds_only_the_latest_version_in_this_project() {
    let studio = Studio::new();
    let document = import(&studio, "Brief", "Pembuka panjang. Konsultasi gratis di kantor.");
    let found = |query: &str| studio.ws.search(&studio.project, query).unwrap();
    let hit = &found("konsult")[0];
    assert_eq!((hit.document_id.as_str(), hit.title.as_str()), (document.as_str(), "Brief"));
    assert_eq!(hit.start, 17, "nomor karakter tempat kata itu berada");
    assert!(hit.snippet.contains("Konsultasi"));
    assert_eq!(found("konsultasi kantor").len(), 1, "semua kata harus ada");
    assert!(found("konsultasi harga").is_empty());

    studio.ws.add_version(&studio.at(2), &document, 1, "Isi baru.").unwrap();
    assert!(found("konsultasi").is_empty());
    let other = studio.ws.create_project(&studio.at(2), "Lain", &new_id()).unwrap();
    assert!(studio.ws.search(&other, "baru").unwrap().is_empty());
}

/// Tanda baca milik bahasa kueri FTS diperlakukan sebagai teks biasa.
#[test]
fn a_query_is_only_words() {
    let studio = Studio::new();
    import(&studio, "Brief", "Harga naik AND turun.");
    for query in ["\"", "*", "harga OR", "NEAR(", "content:", "a\" OR \"b", "", "   ", "-harga^2"] {
        assert!(studio.ws.search(&studio.project, query).is_ok(), "{query:?}");
    }
    assert_eq!(studio.ws.search(&studio.project, "\"harga\"").unwrap().len(), 1);
}

/// AC-15: hasil menunjuk versi dan potongan yang dipakai, juga sesudah dokumennya berubah.
#[test]
fn a_result_leads_back_to_the_exact_excerpt() {
    let studio = Studio::new();
    let document = import(&studio, "Brief", "Harga é tetap. Konsultasi gratis.");
    let version = latest(&studio, &document);
    let check = studio.task("Periksa", Template::Checklist, &[]);
    let source = Source { version_id: version.clone(), start: 6, end: 13 };
    let run = studio.try_start(&check, 2, std::slice::from_ref(&source), &new_id()).unwrap();
    let job = studio.work(3, None);
    assert_eq!((job.inputs[0].label.as_str(), job.inputs[0].text.as_str()), ("Brief", "é tetap"));

    studio.ws.add_version(&studio.at(4), &document, 1, "Semua berubah.").unwrap();
    let seen = studio.ws.task_detail(&check).unwrap().runs.remove(0);
    assert_eq!(seen.id, run);
    let used = &seen.sources[0];
    assert_eq!((used.title.as_str(), used.number, used.text.as_str()), ("Brief", 1, "é tetap"));
    assert_eq!(
        (used.source.version_id.as_str(), used.source.start, used.source.end),
        (version.as_str(), 6, 13)
    );
    studio.review(&check, &run, Decision::Approved);
}

#[test]
fn excerpts_outside_the_text_the_project_or_the_limit_are_refused() {
    let (studio, other) = (Studio::new(), Studio::new());
    let document = import(&studio, "Brief", "Sepuluh karakter lebih.");
    let version = latest(&studio, &document);
    let foreign = latest(&other, &import(&other, "Milik lain", "Rahasia organisasi lain."));
    let task = studio.task("Periksa", Template::Checklist, &[]);
    let source = |version: &str, start, end| Source { version_id: version.into(), start, end };
    let start = |sources: &[Source]| studio.try_start(&task, 2, sources, &new_id());
    for bad in [source(&version, 0, 24), source(&version, 5, 5), source(&version, 6, 2)] {
        assert!(matches!(start(&[bad]), Err(StoreError::InvalidExcerpt)));
    }
    assert!(matches!(start(&[source(&foreign, 0, 4)]), Err(StoreError::Missing)));
    let elsewhere = studio.ws.create_project(&studio.at(2), "Lain", &new_id()).unwrap();
    let new = NewDocument { title: "Lain", kind: "text", text: "Proyek lain." };
    let elsewhere_document = studio.ws.import_document(&studio.at(2), &elsewhere, &new, &new_id()).unwrap();
    let elsewhere_version = studio.ws.versions(&elsewhere_document).unwrap().remove(0).id;
    assert!(matches!(start(&[source(&elsewhere_version, 0, 4)]), Err(StoreError::Missing)));
    let nine: Vec<_> = (0..9).map(|start| source(&version, start, start + 1)).collect();
    assert!(matches!(start(&nine), Err(StoreError::InvalidExcerpt)));
    assert!(start(&nine[..8]).is_ok());
    assert_eq!(studio.count("task_runs"), 1);
}

#[test]
fn text_the_app_cannot_show_is_refused() {
    let studio = Studio::new();
    let new = |title, kind, text| {
        let new = NewDocument { title, kind, text };
        studio.ws.import_document(&studio.at(1), &studio.project, &new, &new_id()).map(|_| ())
    };
    assert!(matches!(new("", "text", "isi"), Err(StoreError::InvalidTitle)));
    assert!(matches!(new("Kosong", "text", "  \n"), Err(StoreError::InvalidText)));
    assert!(matches!(new("Biner", "text", "a\0b"), Err(StoreError::InvalidText)));
    let big = "a".repeat(5 * 1024 * 1024 + 1);
    assert!(matches!(new("Besar", "text", &big), Err(StoreError::InvalidText)));
    assert!(new("Pas", "text", &big[1..]).is_ok());
}
