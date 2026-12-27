//! Sumber berversi, pencarian, dan cuplikan. AC-12, AC-15.

mod common;

use common::Studio;
use cosmus_domain::{
    new_id,
    work::{Decision, Template},
};
use cosmus_storage_sqlite::{
    Finish, How, Item, Limits, NewDocument, RunRequest, Source, StoreError, TaskDraft,
};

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

// Pengetahuan dari pekerjaan yang disetujui

const PRICES: &str = "Harga kopi susu Rp18.000.\nHarga teh Rp9.000.";

/// Membuat tugas umum, mengerjakannya dengan hasil `text`, lalu memutuskannya. Hasilnya ID tugas itu.
fn done(studio: &Studio, title: &str, text: &str, decision: Decision) -> String {
    let task = studio.task(title, Template::General, &[]);
    let run = studio.start(&task, 2);
    finish(studio, text);
    studio.review(&task, &run, decision);
    task
}

fn finish(studio: &Studio, text: &str) {
    let job = studio.ws.claim_run(common::T0 + 3).unwrap().expect("ada run yang antre");
    studio.ws.finish_run(&job.run_id, Finish::Succeeded { text }, common::T0 + 4).unwrap();
}

/// Judul bahan yang dipakai pengerjaan terakhir tugas itu.
fn used(studio: &Studio, task: &str) -> Vec<String> {
    let run = studio.ws.task_detail(task).unwrap().runs.remove(0);
    run.sources.into_iter().map(|source| source.title).collect()
}

fn titles(studio: &Studio) -> Vec<String> {
    studio.ws.documents(&studio.project).unwrap().into_iter().map(|document| document.title).collect()
}

#[test]
fn approved_work_becomes_knowledge_for_the_next_task() {
    let studio = Studio::new();
    done(&studio, "Daftar harga kopi", PRICES, Decision::Approved);
    assert_eq!(titles(&studio), ["Daftar harga kopi"]);
    let learned = studio.ws.documents(&studio.project).unwrap().remove(0);
    assert!(learned.is_learned);
    let text = latest(&studio, &learned.id);
    assert_eq!(studio.ws.version_text(&studio.project, &text).unwrap(), PRICES);

    let next = studio.task("Poster harga kopi", Template::General, &[]);
    studio.start(&next, 60);
    assert_eq!(used(&studio, &next), ["Daftar harga kopi"]);
    let job = studio.ws.claim_run(common::T0 + 61).unwrap().unwrap();
    assert_eq!(job.inputs.len(), 1);
    assert_eq!(job.inputs[0].text, PRICES);
}

#[test]
fn only_what_the_person_approved_is_learned() {
    let studio = Studio::new();
    let task = done(&studio, "Daftar harga kopi", PRICES, Decision::RevisionRequested);
    assert!(titles(&studio).is_empty());
    let forged = studio.ws.connection().execute_batch(&format!(
        "INSERT INTO documents (id, project_id, title, source_kind, created_at_ms) \
         VALUES ('d-1', '{}', 'Palsu', 'markdown', 1); INSERT INTO learned_documents VALUES ('d-1', '{task}');",
        studio.project
    ));
    assert!(forged.unwrap_err().to_string().contains("only approved work"));
}

#[test]
fn what_is_about_something_else_is_not_used() {
    let studio = Studio::new();
    done(&studio, "Daftar harga kopi", PRICES, Decision::Approved);
    for title in ["Jadwal kerja gudang", "Kopi", "Buatkan laporan untuk semua tugas"] {
        let task = studio.task(title, Template::General, &[]);
        studio.start(&task, 60);
        assert!(used(&studio, &task).is_empty(), "{title}");
        finish(&studio, "Selesai.");
    }
    let elsewhere = studio.ws.create_project(&studio.at(60), "Lain", &new_id()).unwrap();
    let draft = studio.draft("Poster harga kopi", Template::General, &[]);
    let task = studio.ws.create_task(&studio.at(60), &elsewhere, &draft, &new_id()).unwrap();
    let profile = studio.profile();
    let limits = Limits { input_tokens: 8_192, output_tokens: 600, model_calls: 1 };
    let how = How::Local { profile_id: &profile.id, profile_version: profile.version, limits };
    let request =
        RunRequest { task_id: &task, expected_version: 1, how, sources: &[], request_key: &new_id() };
    studio.ws.start_run(&studio.at(61), &request).unwrap();
    assert!(used(&studio, &task).is_empty(), "pengetahuan proyek lain");
}

/// Yang dipilih orangnya, hasil prasyarat, dan sakelar yang dimatikan masing-masing mengalahkan rujukan otomatis.
#[test]
fn chosen_material_comes_first_and_recall_can_be_turned_off() {
    let studio = Studio::new();
    let prices = done(&studio, "Daftar harga kopi", PRICES, Decision::Approved);
    let brief = latest(&studio, &import(&studio, "Brief", "Harga kopi baru Rp20.000."));
    let task = studio.task("Poster harga kopi", Template::General, &[]);
    let source = Source { version_id: brief, start: 0, end: 10 };
    studio.try_start(&task, 60, &[source], &new_id()).unwrap();
    assert_eq!(used(&studio, &task), ["Brief"]);
    finish(&studio, "Selesai.");

    let follows = studio.task("Poster harga kopi", Template::General, &[prices]);
    studio.start(&follows, 70);
    assert!(used(&studio, &follows).is_empty(), "hasilnya sudah ikut sebagai prasyarat");
    let job = studio.ws.claim_run(common::T0 + 71).unwrap().unwrap();
    assert_eq!(job.inputs.len(), 1);
    studio.ws.finish_run(&job.run_id, Finish::Succeeded { text: "Selesai." }, common::T0 + 72).unwrap();

    assert!(studio.ws.recalls().unwrap());
    studio.ws.set_recalls(&studio.at(80), false).unwrap();
    studio.ws.set_recalls(&studio.at(81), false).unwrap();
    assert!(!studio.ws.recalls().unwrap());
    let task = studio.task("Poster harga kopi", Template::General, &[]);
    studio.start(&task, 90);
    assert!(used(&studio, &task).is_empty());
}

/// Rujukan tidak pernah membuat tugas yang tadinya muat menjadi terlalu panjang.
#[test]
fn recalled_text_only_takes_the_room_that_is_left() {
    let studio = Studio::new();
    let long = format!("Harga kopi susu Rp18.000.\n{}", "Rincian biaya bahan baku. ".repeat(400));
    done(&studio, "Daftar harga kopi", &long, Decision::Approved);
    let instructions = "Tulis dengan rapi. ".repeat(150);
    let mut lengths = Vec::new();
    for input_tokens in [1_024, 3_600, 6_144] {
        let draft = TaskDraft {
            instructions: &instructions,
            ..studio.draft("Poster harga kopi", Template::General, &[])
        };
        let task = studio.ws.create_task(&studio.at(60), &studio.project, &draft, &new_id()).unwrap();
        let profile = studio.profile();
        let limits = Limits { input_tokens, output_tokens: 600, model_calls: 1 };
        let how = How::Local { profile_id: &profile.id, profile_version: profile.version, limits };
        let request =
            RunRequest { task_id: &task, expected_version: 1, how, sources: &[], request_key: &new_id() };
        studio.ws.start_run(&studio.at(61), &request).unwrap();
        let run = studio.ws.task_detail(&task).unwrap().runs.remove(0);
        lengths.push(run.sources.iter().map(|used| used.source.end - used.source.start).sum::<usize>());
        finish(&studio, "Selesai.");
    }
    assert_eq!((lengths[0], lengths[2]), (0, 2_000));
    assert!((400..2_000).contains(&lengths[1]), "{lengths:?}");
}

#[test]
fn deleting_the_task_deletes_what_was_learned_from_it() {
    let studio = Studio::new();
    let task = done(&studio, "Daftar harga kopi", PRICES, Decision::Approved);
    assert_eq!(studio.ws.impact(Item::Task(&task)).unwrap().documents, 1);
    let next = studio.task("Poster harga kopi", Template::General, &[]);
    studio.start(&next, 60);
    let version = studio.seen(&task).version;
    let busy = studio.ws.delete_task(&studio.at(61), &task, version, &[]);
    assert!(matches!(busy, Err(StoreError::InvalidState)), "sedang dipakai tugas lain");
    finish(&studio, "Selesai.");
    studio.ws.delete_task(&studio.at(62), &task, version, &[]).unwrap();
    assert!(titles(&studio).is_empty());
    assert!(studio.ws.search(&studio.project, "harga").unwrap().is_empty());
    let kept = "SELECT count(*) FROM document_versions WHERE content_text <> ''";
    assert_eq!(studio.ws.connection().query_row(kept, [], |row| row.get::<_, i64>(0)).unwrap(), 0);
}
