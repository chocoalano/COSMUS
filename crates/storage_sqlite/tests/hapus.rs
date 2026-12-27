//! Arsip, penghapusan, dan prasyarat yang ditinggalkannya. Yang dihapus benar-benar hilang dari database, sedangkan
//! persetujuan, pemakaian, dan XP tetap tercatat.

mod common;

use common::{MemoryVault, Studio, T0, account};
use cosmus_domain::{
    new_id,
    work::{Decision, TaskStatus, Template},
};
use cosmus_secure_store::Vault;
use cosmus_storage_sqlite::{
    Actor, Affected, Item, NewConnection, NewDocument, NewProof, NewWorkspace, Registry, Source, StoreError,
    Workspace,
};

const SECRET: &str = "RAHASIAPERUSAHAAN";

fn document(studio: &Studio, title: &str, text: &str) -> (String, String) {
    let new = NewDocument { title, kind: "text", text };
    let id = studio.ws.import_document(&studio.at(1), &studio.project, &new, &new_id()).unwrap();
    let version = studio.ws.versions(&id).unwrap()[0].id.clone();
    (id, version)
}

fn approved(studio: &Studio, title: &str, sources: &[Source]) -> String {
    let task = studio.task(title, Template::Brief, &[]);
    let run = studio.try_start(&task, 2, sources, &new_id()).unwrap();
    studio.work(3, Some((420, 210)));
    studio.review(&task, &run, Decision::Approved);
    task
}

fn version(studio: &Studio, task: &str) -> i64 {
    studio.seen(task).version
}

/// Semua teks di database, dari setiap kolom setiap tabel.
fn everything(ws: &Workspace) -> String {
    let conn = ws.connection();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let mut out = String::new();
    for table in tables {
        let mut rows = conn.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let columns = rows.column_count();
        let mut rows = rows.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for column in 0..columns {
                match row.get_ref(column).unwrap() {
                    rusqlite::types::ValueRef::Text(text) | rusqlite::types::ValueRef::Blob(text) => {
                        out.push_str(&String::from_utf8_lossy(text));
                        out.push('\n');
                    }
                    _ => {}
                }
            }
        }
    }
    out.to_uppercase()
}

/// Prasyarat yang sudah disetujui lalu diarsipkan tetap memenuhi tugas yang menunggunya.
#[test]
fn an_approved_task_can_be_archived_without_blocking_the_next_one() {
    let studio = Studio::new();
    let brief = approved(&studio, "Brief", &[]);
    let script = studio.task("Naskah", Template::Script, std::slice::from_ref(&brief));
    studio.ws.archive_task(&studio.at(60), &brief, version(&studio, &brief), &[]).unwrap();
    let seen = studio.seen(&script);
    assert!(!seen.is_blocked());
    assert_eq!(seen.waits_for[0].title, "Brief");
    studio.start(&script, 61);
    // Hasil prasyaratnya tetap ikut menjadi bahan.
    let job = studio.ws.claim_run(T0 + 62).unwrap().unwrap();
    assert_eq!(job.inputs[0].text, "Hasil kerja.");
}

/// Tugas yang belum selesai tidak hilang diam-diam dari tugas yang menunggunya.
#[test]
fn an_unfinished_task_names_the_tasks_that_wait_for_it() {
    let studio = Studio::new();
    let brief = studio.task("Brief", Template::Brief, &[]);
    let script = studio.task("Naskah", Template::Script, std::slice::from_ref(&brief));
    let poster = studio.task("Poster", Template::General, std::slice::from_ref(&brief));
    let waiting = studio.ws.impact(Item::Task(&brief)).unwrap().waiting;
    let named = |id: &str, title: &str| Affected {
        task_id: id.into(),
        title: title.into(),
        status: TaskStatus::Ready,
    };
    assert_eq!(waiting, [named(&script, "Naskah"), named(&poster, "Poster")]);

    let archive = |releasing: &[String]| {
        studio.ws.archive_task(&studio.at(5), &brief, version(&studio, &brief), releasing)
    };
    assert!(matches!(archive(&[]), Err(StoreError::StillNeeded)));
    // Hanya sebagian yang dilihat pengguna, misalnya karena yang kedua baru dibuat.
    assert!(matches!(archive(std::slice::from_ref(&script)), Err(StoreError::StillNeeded)));
    assert!(studio.seen(&script).is_blocked());

    let before = version(&studio, &script);
    archive(&[script.clone(), poster.clone()]).unwrap();
    let seen = studio.seen(&script);
    assert!(seen.waits_for.is_empty() && seen.version > before);
    let history = studio.ws.task_detail(&script).unwrap().history;
    assert_eq!(history[0].reason, "task.released");
    studio.start(&script, 6);
}

/// Tugas yang hasilnya masih dibutuhkan tidak bisa dihapus begitu saja, walaupun sudah disetujui.
#[test]
fn a_deleted_task_leaves_no_text_behind() {
    let studio = Studio::new();
    let (_, source) = document(&studio, "Fakta", "Harga kopi delapan belas ribu.");
    let sources = [Source { version_id: source, start: 0, end: 10 }];
    let task = approved(&studio, &format!("Brief {SECRET}"), &sources);
    let next = studio.task("Naskah", Template::Script, std::slice::from_ref(&task));
    let (xp, receipts) = (studio.count("xp_events"), studio.count("usage_receipts"));

    let impact = studio.ws.impact(Item::Task(&task)).unwrap();
    assert_eq!((impact.results, impact.waiting.len()), (1, 1));
    let delete = |releasing: &[String]| {
        studio.ws.delete_task(&studio.at(60), &task, version(&studio, &task), releasing)
    };
    assert!(matches!(delete(&[]), Err(StoreError::StillNeeded)));
    assert!(everything(&studio.ws).contains(SECRET));
    delete(std::slice::from_ref(&next)).unwrap();

    let left = everything(&studio.ws);
    assert!(!left.contains(SECRET) && !left.contains("HASIL KERJA."), "teks tugasnya masih ada");
    assert!(studio.ws.tasks(&studio.project).unwrap().iter().all(|seen| seen.id != task));
    assert!(studio.ws.archive().unwrap().tasks.is_empty(), "yang dihapus tidak tampil di arsip");
    assert!(studio.seen(&next).waits_for.is_empty());
    assert_eq!((studio.count("xp_events"), studio.count("usage_receipts")), (xp, receipts));
    assert!(studio.ws.audit_intact().unwrap());
    let action = studio.ws.audit_events(1).unwrap().remove(0).action;
    assert_eq!(action, "task.delete");
    // Yang sudah dihapus tidak bisa dihidupkan atau dihapus lagi.
    assert!(matches!(studio.ws.archive_task(&studio.at(61), &task, 1, &[]), Err(StoreError::Missing)));
    assert!(matches!(studio.ws.impact(Item::Task(&task)), Err(StoreError::Missing)));
}

#[test]
fn a_task_at_work_is_not_deleted() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    studio.start(&task, 2);
    assert!(studio.ws.impact(Item::Task(&task)).unwrap().is_working);
    let delete = || studio.ws.delete_task(&studio.at(3), &task, version(&studio, &task), &[]);
    assert!(matches!(delete(), Err(StoreError::InvalidState)));
    studio.ws.claim_run(T0 + 3).unwrap().unwrap();
    assert!(matches!(delete(), Err(StoreError::InvalidState)));
    assert_eq!(studio.seen(&task).title, "Brief");
}

/// Hasil yang belum ditinjau boleh dibuang bersama tugasnya, tanpa XP.
#[test]
fn an_unreviewed_result_can_be_thrown_away() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    studio.start(&task, 2);
    studio.work(3, Some((1, 1)));
    assert_eq!(studio.seen(&task).status, TaskStatus::Review);
    studio.ws.delete_task(&studio.at(4), &task, version(&studio, &task), &[]).unwrap();
    assert_eq!(studio.count("xp_events"), 0);
    assert!(!everything(&studio.ws).contains("HASIL KERJA."));
}

#[test]
fn a_deleted_document_leaves_the_results_that_used_it() {
    let studio = Studio::new();
    let text = format!("{SECRET} harga kopi.");
    let (id, version_id) = document(&studio, &format!("Fakta {SECRET}"), &text);
    studio.ws.add_version(&studio.at(1), &id, 1, &format!("{text} Baru.")).unwrap();
    let sources = [Source { version_id: version_id.clone(), start: 0, end: 5 }];
    let task = approved(&studio, "Brief", &sources);
    assert_eq!(studio.ws.search(&studio.project, "kopi").unwrap().len(), 1);
    assert_eq!(studio.ws.impact(Item::Document(&id)).unwrap().results, 1);

    let delete = |seen: i64| studio.ws.delete_document(&studio.at(9), &id, seen);
    assert!(matches!(delete(1), Err(StoreError::VersionConflict)), "ada versi baru yang belum dilihat");
    delete(2).unwrap();
    assert!(!everything(&studio.ws).contains(SECRET));
    assert!(studio.ws.documents(&studio.project).unwrap().iter().all(|document| document.id != id));
    assert!(studio.ws.search(&studio.project, "kopi").unwrap().is_empty());
    let run = studio.ws.task_detail(&task).unwrap().runs.remove(0);
    assert_eq!(run.result.as_deref(), Some("Hasil kerja."));
    assert!(run.sources[0].is_gone && run.sources[0].text.is_empty());
    assert!(matches!(delete(2), Err(StoreError::Missing)));
    assert!(matches!(studio.ws.version_text(&studio.project, &version_id), Err(StoreError::Missing)));
}

#[test]
fn a_document_in_use_is_not_deleted() {
    let studio = Studio::new();
    let (id, version_id) = document(&studio, "Fakta", "Harga kopi.");
    let task = studio.task("Brief", Template::Brief, &[]);
    let sources = [Source { version_id, start: 0, end: 5 }];
    studio.try_start(&task, 2, &sources, &new_id()).unwrap();
    assert!(studio.ws.impact(Item::Document(&id)).unwrap().is_working);
    assert!(matches!(studio.ws.delete_document(&studio.at(3), &id, 1), Err(StoreError::InvalidState)));
    // Bahannya tetap sampai ke pekerjanya.
    assert_eq!(studio.ws.claim_run(T0 + 4).unwrap().unwrap().inputs[0].text, "Harga");
}

#[test]
fn a_project_is_deleted_from_the_archive_by_its_name() {
    let studio = Studio::new();
    let ws = &studio.ws;
    document(&studio, "Fakta", &format!("{SECRET} harga."));
    approved(&studio, &format!("Brief {SECRET}"), &[]);
    studio.task(&format!("Draf {SECRET}"), Template::General, &[]);
    let definition = format!(r#"{{"schema":1,"note":"{SECRET}"}}"#);
    let workflow = ws.create_workflow(&studio.at(0), &studio.project, "Isi laporan", &new_id()).unwrap();
    ws.save_workflow_version(&studio.at(0), &workflow, 1, &definition).unwrap();
    let other = ws.create_project(&studio.at(0), "Lain", &new_id()).unwrap();

    let impact = ws.impact(Item::Project(&studio.project)).unwrap();
    assert_eq!(
        (impact.documents, impact.tasks, impact.unfinished, impact.results, impact.workflows),
        (2, 2, 1, 1, 1),
        "satu impor dan satu hasil yang disetujui"
    );
    let delete = |version: i64, name: &str| ws.delete_project(&studio.at(9), &studio.project, version, name);
    assert!(matches!(delete(1, "Kampanye"), Err(StoreError::InvalidState)), "belum diarsipkan");
    ws.archive_project(&studio.at(5), &studio.project, 1).unwrap();
    assert_eq!(ws.archive().unwrap().projects[0].name, "Kampanye");
    assert!(matches!(delete(2, "Kampany"), Err(StoreError::NameMismatch)));
    assert!(matches!(delete(1, "Kampanye"), Err(StoreError::VersionConflict)));
    assert!(everything(ws).contains(SECRET));
    delete(2, " Kampanye ").unwrap();

    let left = everything(ws);
    assert!(!left.contains(SECRET) && !left.contains("KAMPANYE") && !left.contains("ISI LAPORAN"));
    assert!(ws.archive().unwrap().projects.is_empty());
    assert!(ws.workflows().unwrap().is_empty() && ws.flows(50).unwrap().is_empty());
    assert_eq!(ws.projects().unwrap()[0].id, other);
    assert_eq!(studio.count("xp_events"), 1);
    assert!(ws.audit_intact().unwrap());
    let reopen = ws.reopen_project(&studio.at(10), &studio.project, 3);
    assert!(matches!(reopen, Err(StoreError::Missing)));
}

#[test]
fn an_archived_project_can_be_opened_again() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    studio.ws.archive_project(&studio.at(5), &studio.project, 1).unwrap();
    assert!(studio.ws.projects().unwrap().is_empty());
    let reopen = |version: i64| studio.ws.reopen_project(&studio.at(6), &studio.project, version);
    assert!(matches!(reopen(1), Err(StoreError::VersionConflict)));
    reopen(2).unwrap();
    assert_eq!(studio.ws.projects().unwrap()[0].version, 3);
    studio.start(&task, 7);
}

/// Ruang kerja yang dihapus kehilangan kuncinya lebih dulu, lalu semua filenya.
#[test]
fn a_deleted_workspace_loses_its_keys_and_files() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let registry = Registry::open(dir.path(), &vault).unwrap();
    let owner = account("pemilik");
    registry
        .connection()
        .execute_batch(&format!(
            "INSERT INTO principals VALUES ('{id}','{iss}','pemilik','Pemilik',NULL,1,1);
             INSERT INTO tenants VALUES ('{iss}','t-1','tenant','Tenant',1);
             INSERT INTO tenant_grants VALUES ('{id}','{iss}','t-1','user','[]','active',1);",
            id = owner.id,
            iss = owner.issuer
        ))
        .unwrap();
    let by = Actor { principal_id: &owner.id, session_id: "s-1", now_ms: T0 };
    let new = |title: &'static str, key: &'static str| NewWorkspace {
        owner: &owner,
        session_id: "s-1",
        tenant_id: "t-1",
        title,
        request_key: key,
        now_ms: T0,
    };
    let open = |title: &'static str, key: &'static str| {
        let id = registry.plan_workspace(&new(title, key)).unwrap();
        let binding = registry.workspace_binding(&owner.id, &id).unwrap();
        let ws = Workspace::create(dir.path(), &vault, &binding, T0).unwrap();
        ws.ensure_owner(&owner, T0).unwrap();
        registry.activate_workspace(&id).unwrap();
        ws.anchor(&vault, T0).unwrap();
        (id, ws)
    };
    let (id, ws) = open("Pabrik", "k-1");
    let (kept, _other) = open("Lain", "k-2");
    let proof = NewProof { method: "os_local_auth", age_ms: 0 };
    vault.write("provider/satu", b"kunci").unwrap();
    let connection = NewConnection {
        provider: cosmus_domain::work::Provider::OpenAi,
        region: None,
        base: None,
        model_ref: "gpt-5",
        secret_ref: "provider/satu",
        price: cosmus_domain::cost::Price { input: 0, output: 0 },
    };
    ws.connect_model(&by, &connection, &proof).unwrap();
    ws.keep_copy(dir.path(), T0).unwrap();
    drop(ws);

    let delete = |name: &str| {
        registry.delete_workspace(&by, "os_local_auth", &id, name)?;
        registry.finish_deletions(dir.path(), &vault, T0 + 1)
    };
    assert!(matches!(delete("Pabrikan"), Err(StoreError::NameMismatch)));
    assert!(vault.read(&format!("workspace/{id}")).unwrap().is_some());

    delete("Pabrik").unwrap();
    let names: Vec<String> = vault.entries.borrow().keys().cloned().collect();
    assert!(names.iter().all(|name| !name.contains(&id) && name != "provider/satu"), "{names:?}");
    assert!(names.iter().any(|name| name.contains(&kept)));
    let is_there = |path: &str| dir.path().join(path).exists();
    assert!(!is_there(&format!("workspaces/{id}")) && !is_there(&format!("cadangan/{id}")));
    assert!(is_there(&format!("workspaces/{kept}")));
    let listed: Vec<String> = registry.workspaces(&owner.id).unwrap().into_iter().map(|w| w.id).collect();
    assert_eq!(listed, [kept]);
    let title: String = registry
        .connection()
        .query_row("SELECT title || slug FROM workspaces WHERE id = ?1", [&id], |row| row.get(0))
        .unwrap();
    assert_eq!(title, id);
    assert!(matches!(registry.workspace_binding(&owner.id, &id), Err(StoreError::Missing)));
}
