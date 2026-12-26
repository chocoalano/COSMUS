//! Ukuran waktu dan memori papan dengan isi sebesar pemakaian satu tahun. Dijalankan dengan sengaja:
//! `cargo test -p cosmus-app-core --test volume -- --ignored --nocapture`. Angkanya dicatat di `docs/11-remediasi-audit.md`.

mod alat;

use std::{
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

use alat::Desk;
use cosmus_app_core::{LedgerFilter, TaskDraft, Terms, new_id};
use cosmus_domain::work::Template;

const PROJECTS: usize = 5;
const TASKS: usize = 2_000;
const RUNS: usize = 6_000;
const DOCUMENTS: usize = 300;
/// Kata di tiap dokumen, sekitar 45.000 karakter.
const WORDS: usize = 5_000;

/// Diisi langsung, karena ribuan baris lewat perintah biasa memakan waktu beberapa menit. Trigger yang dilepas hanya
/// menjaga urutan penulisan.
fn seed() -> String {
    let numbers = |count: usize| {
        format!("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {count})")
    };
    format!(
        "DROP TRIGGER model_calls_start_prepared; DROP TRIGGER model_calls_require_model_run;
         DROP TRIGGER model_calls_within_limit; DROP TRIGGER usage_receipts_require_matching_source;
         DROP TRIGGER workflow_runs_start_unapproved; DROP TRIGGER workflow_steps_start_pending;
         DROP TRIGGER task_runs_need_prerequisites;
         BEGIN;
         INSERT INTO model_profiles (id, title, route, provider_key, model_ref, parameters_json, updated_at_ms)
           VALUES ('prof', 'Model', 'gguf', 'llama_cpp', 'model', '{{}}', 1);
         {p} INSERT INTO projects (id, name, status, version, created_at_ms, updated_at_ms) SELECT 'p' || i, 'Proyek ' || i, 'active', 1, i, i FROM n;
         {t} INSERT INTO tasks (id, project_id, agent_id, title, instructions, execution_kind, status, reward_xp,
               version, created_at_ms, updated_at_ms, template_key)
             SELECT 't' || i, 'p' || (i % {PROJECTS} + 1), (SELECT id FROM agents LIMIT 1), 'Tugas nomor ' || i,
               replace(hex(zeroblob(250)), '00', 'isi '), 'model',
               CASE i % 5 WHEN 0 THEN 'ready' WHEN 1 THEN 'review' ELSE 'approved' END, 50, 3, i, i, 'general' FROM n;
         {t} INSERT INTO task_dependencies SELECT 't' || i, 't' || (i - {PROJECTS}), 'p' || (i % {PROJECTS} + 1)
             FROM n WHERE i > {PROJECTS} AND i % 2 = 0;
         {r} INSERT INTO task_runs (id, task_id, project_id, agent_id, requested_by, requested_from, status, route,
               model_profile_id, profile_version, model_ref, input_token_limit, output_token_limit, max_model_calls,
               snapshot_json, request_key, queued_at_ms, started_at_ms, finished_at_ms)
             SELECT 'r' || i, 't' || (i % {TASKS} + 1), 'p' || ((i % {TASKS} + 1) % {PROJECTS} + 1),
               (SELECT id FROM agents LIMIT 1), (SELECT principal_id FROM workspace_members LIMIT 1), 'ready',
               'succeeded', 'gguf', 'prof', 1, 'model', 4096, 1024, 1, '{{}}', 'k' || i, i, i, i + 1 FROM n;
         {r} INSERT INTO task_results SELECT 'r' || i, 'text/markdown', replace(hex(zeroblob(2000)), '00', 'isi '),
               substr(hex(zeroblob(32)), 1, 64), i FROM n;
         {t} INSERT INTO task_reviews SELECT 'v' || i, 'r' || (i - 1 + {TASKS} * 2), 't' || i,
               (SELECT principal_id FROM workspace_members LIMIT 1), 'approved', '', i FROM n WHERE i % 5 > 1;
         {t} INSERT INTO xp_events SELECT 'x' || i, 't' || i, 'v' || i, (SELECT id FROM agents LIMIT 1), 'approval',
               50, i FROM n WHERE i % 5 > 1;
         {r} INSERT INTO model_calls (id, run_id, ordinal, provider_key, provider_scope, model_ref, status, usage_state,
               prepared_at_ms, dispatched_at_ms, settled_at_ms)
             SELECT 'c' || i, 'r' || i, 1, 'llama_cpp', 'local', 'model', 'completed', 'reported', i, i, i FROM n;
         {r} INSERT INTO usage_receipts (call_id, source, input_tokens, output_tokens, raw_usage_json, recorded_at_ms)
             SELECT 'c' || i, 'runtime_counted', 900, 300, '{{}}', i FROM n;
         {d} INSERT INTO documents SELECT 'd' || i, 'p' || (i % {PROJECTS} + 1), 'Dokumen ' || i, 'markdown', i, NULL
             FROM n;
         -- Tiap dokumen berisi kata dengan sebaran yang berbeda: sebagian ada di semua dokumen, sebagian hanya di satu.
         WITH RECURSIVE w(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM w WHERE i < {WORDS}), d(i) AS
             (SELECT 1 UNION ALL SELECT i + 1 FROM d WHERE i < {DOCUMENTS}),
           body(i, text) AS (SELECT d.i, (SELECT group_concat(CASE w.i % 3 WHEN 0 THEN 'umum' || (w.i % 97)
               ELSE 'kata' || ((w.i * 7919 + d.i * 104729) % 20011) END, ' ') FROM w) FROM d)
         INSERT INTO document_versions
             SELECT 'dv' || i, 'd' || i, 'p' || (i % {PROJECTS} + 1), 1, text, substr(hex(zeroblob(32)), 1, 64), i,
               length(text) FROM body;
         COMMIT;",
        p = numbers(PROJECTS),
        t = numbers(TASKS),
        r = numbers(RUNS),
        d = numbers(DOCUMENTS),
    )
}

/// Memori yang benar-benar dipakai menurut OS, termasuk yang sedang dipindahkan ke disk.
#[allow(clippy::disallowed_types, reason = "hanya bertanya kepada OS saat mengukur")]
fn footprint() -> String {
    let out = Command::new("/usr/bin/footprint").arg(std::process::id().to_string()).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let found = text.split("Footprint: ").nth(1).and_then(|rest| rest.split(" (").next());
    found.unwrap_or("tidak terbaca").trim().to_owned()
}

/// Median dan yang terlama dari beberapa pengulangan.
fn measure(name: &str, times: usize, mut work: impl FnMut()) {
    let mut taken: Vec<Duration> = (0..times)
        .map(|_| {
            let started = Instant::now();
            work();
            started.elapsed()
        })
        .collect();
    taken.sort();
    println!("{name}: median {:.1?}, terlama {:.1?}", taken[times / 2], taken[times - 1]);
}

/// Bagian papan satu per satu, supaya yang lambat kelihatan.
fn each_query(desk: &Desk) {
    let store = desk.storage();
    let all = LedgerFilter::default();
    measure("  tugas", 5, || drop(store.tasks("p1").unwrap()));
    measure("  rincian tugas", 5, || drop(store.task_detail("t5").unwrap()));
    measure("  dokumen", 5, || drop(store.documents("p1").unwrap()));
    measure("  pemakaian", 5, || drop(store.usage(&all).unwrap()));
    measure("  token kerja", 5, || {
        store.work_tokens().unwrap();
    });
    measure("  arsip", 5, || drop(store.archive().unwrap()));
    measure("  XP", 5, || drop(store.agent_xp().unwrap()));
    measure("  pekerjaan agen", 5, || drop(store.assignments().unwrap()));
    measure("  workflow dan run", 5, || drop((store.workflows().unwrap(), store.flows(20).unwrap())));
    measure("  audit", 5, || drop(store.audit_events(20).unwrap()));
}

#[tokio::test]
#[ignore = "mengukur, bukan memeriksa"]
async fn a_year_of_work_on_the_board() {
    let desk = Desk::with(Arc::new(cosmus_ai_gateway::NoModel)).await;
    desk.storage().connection().execute_batch(&seed()).unwrap();
    println!("{TASKS} tugas, {RUNS} pengerjaan, {DOCUMENTS} dokumen berisi {WORDS} kata");
    let app = &desk.device.app;
    let before = footprint();
    measure("buka ruang kerja", 5, || {
        app.close_workspace();
        app.open_workspace(&desk.id).unwrap();
    });
    let board = desk.look(|view| view.project_id = Some("p1".into()));
    println!("tugas di proyek: {}, dokumen: {}", board.tasks.len(), board.documents.len());
    drop(board);
    println!("memori: {before} menjadi {}", footprint());
    let mut at = 0;
    measure("memilih tugas", 30, || {
        at = (at + PROJECTS) % TASKS;
        desk.look(|view| view.task_id = Some(format!("t{}", at + PROJECTS)));
    });
    for word in ["umum5", "umum5 umum8 kata1", "kata12"] {
        // Spasi yang berganti membuat tiap ulangan benar-benar mencari.
        measure(&format!("mencari \"{word}\""), 6, || {
            let again = if desk.board().view.query == word { " " } else { "" };
            assert!(!desk.look(|view| view.query = format!("{word}{again}")).hits.is_empty());
        });
    }
    desk.look(|view| view.query.clear());
    each_query(&desk);
    let draft = TaskDraft {
        title: "Tugas ukur",
        instructions: "isi",
        agent_id: None,
        template: Template::General,
        waits_for: &[],
        terms: Terms::default(),
    };
    measure("membuat tugas", 30, || {
        app.create_task("p1", &draft, &new_id()).unwrap();
    });
    println!("memori akhir: {}", footprint());
}
