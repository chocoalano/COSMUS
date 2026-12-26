//! Model GGUF dari unduhan atau impor sampai menjawab tugas, terhadap runtime dan Hugging Face palsu.
//! AC-08, AC-09, AC-11, AC-35, AC-39.
#![cfg(unix)]

mod alat;

use std::{fs, path::PathBuf, sync::atomic::Ordering::SeqCst, time::Duration};

use alat::{
    Desk, Device, code,
    lokal::{ANSWER, Rig, answered, gguf, penyedia::Script, sha256},
};
use cosmus_app_core::{DeviceSettings, Installed, Moving, Shelf, TransferState, new_id};
use cosmus_domain::{
    SessionState,
    model::Level,
    work::{Route, RunStatus, TaskStatus, Template, UsageState},
};
use cosmus_local_runtime::guard::Ending;
use cosmus_storage_sqlite::{LoadCheck, Registry};

const MINUTE: i64 = 60_000;

async fn desk(rig: Rig) -> Desk {
    let desk = Desk::on(Device::with_rig(rig).await).await;
    desk.project();
    desk
}

fn shelf(desk: &Desk) -> Shelf {
    desk.device.app.shelf().unwrap()
}

async fn until(desk: &Desk, done: impl Fn(&Shelf) -> bool) -> Shelf {
    for _ in 0..1_000 {
        let shelf = shelf(desk);
        if done(&shelf) {
            return shelf;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("tidak pernah tercapai: {:?}", shelf(desk));
}

/// Pemindahan yang gagal, bersama kodenya.
async fn failure(desk: &Desk) -> (Moving, String) {
    let is_failed =
        |shelf: &Shelf| shelf.transfers.first().is_some_and(|m| m.transfer.state == TransferState::Failed);
    let moving = until(desk, is_failed).await.transfers.remove(0);
    let code = moving.transfer.error.clone().unwrap();
    (moving, code)
}

async fn checked(desk: &Desk) -> Installed {
    let is_checked = |shelf: &Shelf| {
        shelf
            .installed
            .first()
            .is_some_and(|installed| installed.model.check.is_some() && !installed.is_checking)
    };
    until(desk, is_checked).await.installed.remove(0)
}

fn check_code(installed: &Installed) -> &str {
    installed.model.check.as_ref().unwrap().result.as_ref().unwrap_err()
}

/// Model pertama terpasang dan lulus uji load.
async fn with_model(rig: Rig) -> Desk {
    let desk = desk(rig).await;
    let path = desk.file("model.gguf", &desk.device.rig.content);
    desk.device.app.import_model(&path).unwrap();
    assert!(checked(&desk).await.is_usable);
    desk
}

fn cache(desk: &Desk, folder: &str) -> Vec<PathBuf> {
    let found = fs::read_dir(desk.device.dir.path().join("cache").join(folder)).unwrap();
    found.map(|item| item.unwrap().path()).collect()
}

/// Menjalankan satu tugas sampai selesai dan mengembalikan kode kegagalannya.
async fn run(desk: &Desk) -> Result<(), String> {
    let id = desk.task(Template::Brief, "Tulis brief Kopi Susu Pagi.", &[]);
    desk.start(&id, &[]).unwrap();
    desk.look(|view| view.task_id = Some(id.clone()));
    let is_done =
        |board: &cosmus_app_core::Board| board.detail.as_ref().unwrap().runs[0].finished_at_ms.is_some();
    let board = desk.until(is_done).await;
    let run = &board.detail.as_ref().unwrap().runs[0];
    assert_eq!(run.route, Route::Gguf);
    match run.status {
        RunStatus::Succeeded => Ok(()),
        status => Err(run.error_code.clone().unwrap_or(format!("{status:?}"))),
    }
}

/// AC-09 dan AC-39: mengunduh, memeriksa, memuat, lalu bekerja tanpa jaringan dengan angka dari runtime.
#[tokio::test]
async fn a_downloaded_model_works_offline_with_the_runtimes_own_count() {
    let rig = Rig::default();
    rig.hub.then(rig.serves(0));
    let desk = desk(rig).await;
    let offers = shelf(&desk).offers;
    assert_eq!((offers[0].entry.id, offers[0].fit.level), ("kecil", Level::Recommended));
    assert!(desk.board().local.is_empty());

    desk.device.app.download_model("kecil").unwrap();
    let installed = checked(&desk).await;
    assert!(installed.is_usable && installed.is_verified && installed.is_present, "{installed:?}");
    assert_eq!(
        (installed.model.title.as_str(), installed.model.license.as_deref()),
        ("Model Kecil", Some("Apache-2.0"))
    );
    let shown = shelf(&desk);
    assert!(shown.transfers.is_empty() && shown.offers.iter().all(|offer| offer.entry.id != "kecil"));
    assert_eq!(cache(&desk, "transfers"), Vec::<PathBuf>::new());
    let blob = cache(&desk, "gguf").remove(0);
    assert_eq!(fs::read_to_string(&blob).unwrap(), desk.device.rig.content);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&blob).unwrap().permissions().mode() & 0o777, 0o600);
    }

    desk.device.esas.answers().userinfo_status = 503;
    assert_eq!(desk.device.verify_after(100_000).await, SessionState::OfflineGrace);
    let connections = desk.device.rig.hub.connections();
    run(&desk).await.unwrap();
    let board = desk.board();
    let run = &board.detail.as_ref().unwrap().runs[0];
    assert_eq!(run.result.as_deref(), Some("Kopi Susu Pagi ☕ buka pukul 07.00."));
    assert_eq!(run.calls[0].usage_state, UsageState::Reported);
    assert_eq!((board.ledger.input, board.ledger.output, board.ledger.reported), (41, 16, 1));
    let stored: (String, String) = desk
        .storage()
        .connection()
        .query_row(
            "SELECT u.source, r.model_ref FROM usage_receipts u JOIN model_calls c ON c.id = u.call_id \
             JOIN task_runs r ON r.id = c.run_id",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(stored, ("runtime_counted".into(), format!("gguf:{}", desk.device.rig.catalog[0].sha256)));
    assert_eq!(desk.device.rig.hub.connections(), connections, "pekerjaan lokal tidak memakai jaringan");
}

/// Isi yang tidak sama dengan katalog tidak pernah terpasang, dan percobaan berikutnya mulai dari awal.
#[tokio::test]
async fn a_download_with_other_content_is_thrown_away() {
    let rig = Rig::default();
    let honest = rig.serves(0);
    let swapped = Script { parts: vec!["y".repeat(rig.content.len())], ..honest.clone() };
    rig.hub.then(swapped);
    let desk = desk(rig).await;
    let id = desk.device.app.download_model("kecil").unwrap();
    assert_eq!(failure(&desk).await.1, "MODEL_FILE_INVALID", "bukan GGUF sama sekali");
    assert_eq!((cache(&desk, "transfers").len(), cache(&desk, "gguf").len()), (0, 0));

    // GGUF yang sah, tetapi bukan yang ini.
    let other = desk.device.rig.content.replace('x', "y");
    desk.device.rig.hub.then(Script { parts: vec![other], ..honest.clone() });
    desk.device.app.resume_transfer(&id).unwrap();
    let is_mismatch =
        |shelf: &Shelf| shelf.transfers[0].transfer.error.as_deref() == Some("MODEL_HASH_MISMATCH");
    assert!(until(&desk, is_mismatch).await.installed.is_empty());
    assert_eq!((cache(&desk, "transfers").len(), cache(&desk, "gguf").len()), (0, 0));

    desk.device.rig.hub.then(honest);
    desk.device.app.resume_transfer(&id).unwrap();
    assert!(checked(&desk).await.is_usable);
}

#[tokio::test]
async fn what_the_device_cannot_hold_is_refused_before_the_network() {
    let desk = desk(Rig::default()).await;
    let app = &desk.device.app;
    assert_eq!(code(app.download_model("besar")), "MEMORY_LIMIT");
    assert_eq!(code(app.download_model("tidak-ada")), "NOT_FOUND");
    let path = desk.file("model.gguf", &desk.device.rig.content);
    desk.device.rig.device.lock().unwrap().disk_free = Some(1 << 30);
    assert_eq!(code(app.download_model("kecil")), "INSUFFICIENT_DISK");
    assert_eq!(code(app.import_model(&path)), "INSUFFICIENT_DISK");
    assert!(shelf(&desk).transfers.is_empty());
    assert_eq!(desk.device.rig.hub.connections(), 0);
}

/// Disk yang penuh di tengah unduhan menghentikannya, dan yang sudah ada dilanjutkan setelah ada ruang.
#[tokio::test]
async fn a_disk_that_fills_up_stops_the_download() {
    let rig = Rig::default();
    rig.hub.then(rig.serves(0).slow(Duration::from_millis(1_100)));
    let desk = desk(rig).await;
    let id = desk.device.app.download_model("kecil").unwrap();
    until(&desk, |shelf| shelf.transfers[0].received > 0 || desk.device.rig.hub.connections() > 0).await;
    desk.device.rig.device.lock().unwrap().disk_free = Some(0);
    let (moving, code) = failure(&desk).await;
    assert_eq!(code, "INSUFFICIENT_DISK");
    assert!(moving.received > 0, "yang sudah diterima tetap ada");
    desk.device.rig.device.lock().unwrap().disk_free = None;
    desk.device.rig.hub.then(desk.device.rig.serves(usize::try_from(moving.received).unwrap()));
    desk.device.app.resume_transfer(&id).unwrap();
    assert!(checked(&desk).await.is_usable);
}

#[tokio::test]
async fn hugging_face_refusals_are_named() {
    for (status, expected) in
        [(401, "MODEL_GATED"), (404, "MODEL_SOURCE_CHANGED"), (503, "DOWNLOAD_INTERRUPTED")]
    {
        let rig = Rig::default();
        rig.hub.then(Script::json(status, "{}"));
        let desk = desk(rig).await;
        desk.device.app.download_model("kecil").unwrap();
        assert_eq!(failure(&desk).await.1, expected);
    }
}

/// Unduhan yang dijeda melanjutkan byte yang sudah ada. Yang dibatalkan tidak meninggalkan apa pun.
#[tokio::test]
async fn a_paused_download_continues_where_it_stopped() {
    let rig = Rig::default();
    let slow = rig.serves(0).slow(Duration::from_millis(400));
    rig.hub.then(slow.clone());
    let desk = desk(rig).await;
    let (app, hub) = (&desk.device.app, &desk.device.rig.hub);
    let id = app.download_model("kecil").unwrap();
    assert_eq!(code(app.download_model("kecil")), "MODEL_TRANSFER_EXISTS", "sudah berjalan");
    until(&desk, |_| hub.connections() == 1).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    app.pause_transfer(&id).unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let paused = shelf(&desk).transfers.remove(0);
    assert_eq!(paused.transfer.state, TransferState::Paused);
    let kept = usize::try_from(paused.received).unwrap();
    assert!(kept > 0 && kept < desk.device.rig.content.len(), "{kept}");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(hub.connections(), 1, "yang dijeda tidak berjalan lagi sendiri");

    hub.then(desk.device.rig.serves(kept));
    app.resume_transfer(&id).unwrap();
    assert!(checked(&desk).await.is_usable);
    assert_eq!(hub.seen()[1].headers["range"], format!("bytes={kept}-"));

    let model = shelf(&desk).installed.remove(0).model.id;
    app.remove_model(&model).unwrap();
    hub.then(slow);
    let id = app.download_model("kecil").unwrap();
    until(&desk, |shelf| shelf.transfers.first().is_some_and(|moving| moving.received > 0)).await;
    app.cancel_transfer(&id).unwrap();
    until(&desk, |shelf| shelf.transfers.is_empty() && cache(&desk, "transfers").is_empty()).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!((cache(&desk, "transfers").len(), cache(&desk, "gguf").len()), (0, 0));

    // Juga yang dibatalkan setelah dijeda, saat tidak ada lagi yang mengunduhnya.
    let id = app.download_model("kecil").unwrap();
    until(&desk, |shelf| shelf.transfers.first().is_some_and(|moving| moving.received > 0)).await;
    app.pause_transfer(&id).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(cache(&desk, "transfers").len(), 1);
    app.cancel_transfer(&id).unwrap();
    assert_eq!(cache(&desk, "transfers").len(), 0);
}

/// Aplikasi mati di tengah unduhan. Setelah dibuka lagi, pengguna yang memutuskan kelanjutannya.
#[tokio::test]
async fn a_restart_leaves_the_download_paused() {
    let rig = Rig::default();
    rig.hub.then(rig.serves(0).slow(Duration::from_millis(300)));
    let mut desk = desk(rig).await;
    desk.device.app.download_model("kecil").unwrap();
    until(&desk, |shelf| shelf.transfers[0].transfer.state == TransferState::Running).await;
    desk.restart();
    let paused = shelf(&desk).transfers.remove(0).transfer;
    assert_eq!(paused.state, TransferState::Paused);

    // Melanjutkan juga memakai jaringan.
    desk.device.esas.answers().userinfo_status = 503;
    assert_eq!(desk.device.verify_after(100_000).await, SessionState::OfflineGrace);
    assert_eq!(code(desk.device.app.resume_transfer(&paused.id)), "ONLINE_VERIFICATION_REQUIRED");
    assert_eq!(shelf(&desk).transfers[0].transfer.state, TransferState::Paused);
}

/// Impor yang isinya dikenal mendapat nama katalog. Yang lain memakai nama filenya dan tetap belum diverifikasi.
#[tokio::test]
async fn an_import_is_only_verified_when_the_catalog_knows_it() {
    let desk = with_model(Rig::default()).await;
    let known = shelf(&desk).installed.remove(0);
    assert!(known.is_verified);
    assert_eq!(known.model.title, "Model Kecil");
    let original = desk.device.dir.path().join("model.gguf");
    assert!(original.exists(), "file asalnya tidak diubah");

    let path = desk.file("anggaran\u{202E}2027.gguf", gguf("lain", 10));
    desk.device.app.import_model(&path).unwrap();
    let shown = until(&desk, |shelf| shelf.installed.len() == 2).await;
    let other = shown.installed.iter().find(|installed| installed.model.architecture == "lain").unwrap();
    assert!(!other.is_verified);
    assert_eq!(other.model.title, "anggaran\u{FFFD}2027");
    assert_eq!((&other.model.origin, &other.model.license), (&None, &None));
    assert_eq!(other.model.sha256, sha256(&gguf("lain", 10)));
}

#[tokio::test]
async fn what_is_not_a_whole_gguf_is_never_installed() {
    let desk = desk(Rig::default()).await;
    let app = &desk.device.app;
    assert_eq!(code(app.import_model(desk.device.dir.path())), "MODEL_FILE_INVALID", "folder");
    assert_eq!(code(app.import_model(&desk.device.dir.path().join("tidak-ada"))), "MODEL_FILE_INVALID");
    #[cfg(unix)]
    {
        let pipe = desk.device.dir.path().join("pipa.gguf");
        #[expect(clippy::disallowed_types, reason = "tes menyiapkan pipa, dan Rust tidak punya caranya")]
        let made = std::process::Command::new("/usr/bin/mkfifo").arg(&pipe).status().unwrap();
        assert!(made.success());
        assert_eq!(code(app.import_model(&pipe)), "MODEL_FILE_INVALID", "pipa tidak pernah dibuka");
    }
    let whole = desk.device.rig.content.clone();
    for (name, content) in [("teks.gguf", "bukan model"), ("terpotong.gguf", &whole[..200])] {
        let id = app.import_model(&desk.file(name, content)).unwrap();
        let (moving, code) = failure(&desk).await;
        assert_eq!((moving.title.as_str(), code.as_str()), (name, "MODEL_FILE_INVALID"));
        assert_eq!(alat::code(app.resume_transfer(&id)), "INVALID_STATE", "filenya harus dipilih lagi");
        app.cancel_transfer(&id).unwrap();
    }
    assert_eq!((cache(&desk, "transfers").len(), cache(&desk, "gguf").len()), (0, 0));
    assert!(shelf(&desk).installed.is_empty());
}

/// Model yang gagal dimuat tidak bisa dipilih, prosesnya tidak tertinggal, dan alasannya tersimpan.
#[tokio::test]
async fn a_failed_load_check_says_why_and_leaves_nothing_running() {
    let endings = [
        (Ending::Exited, "MODEL_INCOMPATIBLE"),
        (Ending::OverMemory, "MEMORY_LIMIT"),
        (Ending::Damaged, "RUNTIME_DAMAGED"),
        (Ending::NotStarted, "RUNTIME_UNAVAILABLE"),
    ];
    let rig = Rig::default();
    *rig.runtime.ends_with.lock().unwrap() = Some(endings[0].0);
    let desk = desk(rig).await;
    let path = desk.file("model.gguf", &desk.device.rig.content);
    desk.device.app.import_model(&path).unwrap();
    let id = checked(&desk).await.model.id;
    for (index, (_, expected)) in endings.into_iter().enumerate() {
        let is_named = |shelf: &Shelf| {
            let installed = &shelf.installed[0];
            !installed.is_checking && check_code(installed) == expected
        };
        let shown = until(&desk, is_named).await;
        assert!(!shown.installed[0].is_usable && shown.resident.is_none());
        assert_eq!((desk.device.rig.runtime.alive(), desk.board().local.len()), (0, 0));
        if let Some((next, _)) = endings.get(index + 1) {
            *desk.device.rig.runtime.ends_with.lock().unwrap() = Some(*next);
            desk.device.app.check_model(&id).unwrap();
        }
    }
    let task = desk.task(Template::Brief, "Tulis.", &[]);
    assert_eq!(code(desk.start(&task, &[])), "RUNTIME_UNAVAILABLE");
}

/// Model yang termuat dan bisa menghitung token belum tentu bisa menulis.
#[tokio::test]
async fn a_model_that_loads_but_never_writes_does_not_pass() {
    let silent = concat!(
        r#"data: {"choices":[{"finish_reason":"stop","index":0,"delta":{}}]}"#,
        "\n\n",
        r#"data: {"choices":[],"usage":{"prompt_tokens":41,"completion_tokens":0,"total_tokens":41}}"#,
        "\n\ndata: [DONE]\n\n"
    );
    // Yang terpotong tetap terbukti menulis. Model yang berpikir dulu selalu sampai di sini.
    let cut = concat!(
        r#"data: {"choices":[{"finish_reason":"length","index":0,"delta":{}}]}"#,
        "\n\n",
        r#"data: {"choices":[],"usage":{"prompt_tokens":41,"completion_tokens":16,"total_tokens":57}}"#,
        "\n\ndata: [DONE]\n\n"
    );
    for (answer, is_usable) in
        [(Script::stream(&[silent]), false), (Script::json(500, "{}"), false), (Script::stream(&[cut]), true)]
    {
        let rig = Rig::default();
        *rig.runtime.answer.lock().unwrap() = Some(answer);
        let desk = desk(rig).await;
        let path = desk.file("model.gguf", &desk.device.rig.content);
        desk.device.app.import_model(&path).unwrap();
        let installed = checked(&desk).await;
        assert_eq!(installed.is_usable, is_usable);
        assert_eq!(desk.device.rig.runtime.asked(ANSWER), 1);
        if !is_usable {
            assert_eq!(check_code(&installed), "MODEL_INCOMPATIBLE");
        }
    }
}

#[tokio::test]
async fn a_model_that_never_gets_ready_is_stopped() {
    let rig = Rig { load_time: Duration::from_millis(300), ..Rig::default() };
    rig.runtime.is_never_ready.store(true, SeqCst);
    let desk = desk(rig).await;
    let path = desk.file("model.gguf", &desk.device.rig.content);
    desk.device.app.import_model(&path).unwrap();
    assert_eq!(check_code(&checked(&desk).await), "MODEL_TIMEOUT");
    assert_eq!((desk.device.rig.runtime.starts(), desk.device.rig.runtime.alive()), (1, 0));
}

/// Memori yang kurang ditolak sebelum prosesnya dimulai.
#[tokio::test]
async fn a_device_with_too_little_memory_never_starts_the_model() {
    let desk = with_model(Rig::default()).await;
    let starts = desk.device.rig.runtime.starts();
    desk.device.app.unload_model().unwrap();
    until(&desk, |shelf| shelf.resident.is_none()).await;
    desk.device.rig.device.lock().unwrap().ram_total = Some(1 << 30);
    assert_eq!(run(&desk).await.unwrap_err(), "MEMORY_LIMIT");
    assert_eq!(desk.device.rig.runtime.starts(), starts);
}

/// Batas yang diterima penjaga berasal dari perkiraan, bukan dari model.
#[tokio::test]
async fn each_start_gets_limits_and_its_own_folder() {
    let desk = with_model(Rig::default()).await;
    let plan = desk.device.rig.runtime.plans.lock().unwrap()[0].clone();
    assert_eq!(plan.context, 4_096, "konteks model lebih kecil dari batas aplikasi");
    assert!(plan.memory_limit > 512 << 20 && plan.memory_limit < 2 << 30, "{}", plan.memory_limit);
    // Satu jam kerja penuh per utas, ditambah kelonggaran.
    assert!(plan.threads > 0);
    assert_eq!(plan.cpu_seconds, 4_200 * plan.threads as u64);
    assert!(plan.model.starts_with(desk.device.dir.path().canonicalize().unwrap()));
    assert!(!plan.socket.starts_with(desk.device.dir.path().canonicalize().unwrap()));
}

#[tokio::test]
async fn an_idle_model_leaves_memory() {
    let desk = with_model(Rig::default()).await;
    let (app, runtime) = (&desk.device.app, &desk.device.rig.runtime);
    let settings = DeviceSettings { unload_model_after_minutes: 2, ..DeviceSettings::default() };
    app.change_device_settings(&settings).unwrap();
    run(&desk).await.unwrap();
    assert_eq!((runtime.alive(), runtime.starts()), (1, 1), "model yang sama tidak dimuat ulang");
    // Langkah yang panjang dianggap perangkat tidur dan mengunci aplikasi.
    let minute = || {
        for _ in 0..3 {
            desk.device.clock.step(MINUTE / 3);
            app.tick(false);
        }
    };
    minute();
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert_eq!(runtime.alive(), 1);
    minute();
    until(&desk, |shelf| shelf.resident.is_none()).await;
    assert_eq!(runtime.alive(), 0);
    run(&desk).await.unwrap();
    assert_eq!((runtime.alive(), runtime.starts()), (1, 2));
    app.unload_model().unwrap();
    until(&desk, |shelf| shelf.resident.is_none()).await;
    assert_eq!(runtime.alive(), 0);
}

/// Prompt ada di memori runtime, jadi runtime ikut berhenti saat ruang kerja ditutup atau akun keluar.
#[tokio::test]
async fn closing_the_workspace_removes_the_model_from_memory() {
    let desk = with_model(Rig::default()).await;
    assert_eq!(desk.device.rig.runtime.alive(), 1);
    desk.device.app.close_workspace();
    for _ in 0..400 {
        if desk.device.rig.runtime.alive() == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("runtime masih hidup");
}

#[tokio::test]
async fn only_one_model_is_in_memory() {
    let desk = with_model(Rig::default()).await;
    let path = desk.file("lain.gguf", gguf("lain", 10));
    desk.device.app.import_model(&path).unwrap();
    until(&desk, |shelf| shelf.installed.len() == 2 && shelf.installed.iter().all(|model| model.is_usable))
        .await;
    let models = desk.board().local.clone();
    assert_eq!(models.len(), 2);
    for model in models.iter().chain(&models) {
        let id = desk.task(Template::Brief, "Tulis.", &[]);
        let started =
            desk.device.app.start_task(&id, desk.version(&id), Some(&model.model_ref), &[], &new_id());
        started.unwrap();
        desk.until(|_| desk.status(&id) == TaskStatus::Review).await;
    }
    let used = desk.storage().usage(&cosmus_app_core::LedgerFilter::default()).unwrap();
    let mut used: Vec<_> = used.entries.into_iter().map(|entry| entry.call.unwrap().model_ref).collect();
    used.sort_unstable();
    let mut expected: Vec<_> = models.iter().chain(&models).map(|model| model.model_ref.clone()).collect();
    expected.sort_unstable();
    assert_eq!(used, expected);
    let runtime = &desk.device.rig.runtime;
    assert_eq!((runtime.most_alive.load(SeqCst), runtime.alive()), (1, 1));
    let id = desk.task(Template::Brief, "Tulis.", &[]);
    let unknown = desk.device.app.start_task(&id, desk.version(&id), Some("gguf:lain"), &[], &new_id());
    assert_eq!(code(unknown), "RUNTIME_UNAVAILABLE", "tidak diam-diam memakai model lain");
}

/// Runtime yang mati di tengah jawaban tidak pernah menghasilkan jawaban, dan alasannya sampai ke pengguna.
#[tokio::test]
async fn a_runtime_that_dies_while_answering_is_explained() {
    let desk = with_model(Rig::default()).await;
    let runtime = &desk.device.rig.runtime;
    let slow = answered().slow(Duration::from_millis(400));
    // Sambungannya putus setelah tiga potong.
    let parts = slow.parts[0].split_inclusive("\n\n").take(3).map(str::to_owned).collect();
    runtime.servers.lock().unwrap()[0].route(ANSWER, Script { parts, ..slow }.cut());
    let id = desk.task(Template::Brief, "Tulis.", &[]);
    let checks = runtime.asked(ANSWER);
    desk.start(&id, &[]).unwrap();
    desk.look(|view| view.task_id = Some(id.clone()));
    desk.until(|_| runtime.asked(ANSWER) == checks + 1).await;
    runtime.die(Ending::OverMemory);
    let board = desk.until(|_| desk.status(&id) == TaskStatus::Ready).await;
    let run = &board.detail.as_ref().unwrap().runs[0];
    assert_eq!((run.status, run.error_code.as_deref()), (RunStatus::Failed, Some("MEMORY_LIMIT")));
    assert_eq!((run.calls[0].usage_state, run.result.as_deref()), (UsageState::Unknown, None));
    until(&desk, |shelf| shelf.resident.is_none()).await;
}

/// AC-06: jawaban yang terpotong tetap memakai token, jadi angkanya tetap dicatat.
#[tokio::test]
async fn a_cut_answer_is_a_failure_with_its_usage() {
    let rig = Rig::default();
    let cut = answered().parts[0].replace(r#""finish_reason":"stop""#, r#""finish_reason":"length""#);
    *rig.runtime.answer.lock().unwrap() = Some(Script::stream(&[&cut]));
    let desk = with_model(rig).await;
    assert_eq!(run(&desk).await.unwrap_err(), "OUTPUT_LIMIT");
    let ledger = desk.board().ledger.clone();
    assert_eq!((ledger.input, ledger.output, ledger.reported, ledger.unknown), (41, 16, 1, 0));
}

/// Memuat model bisa lama. Pembatalan berlaku selama itu, dan belum ada panggilan yang tercatat.
#[tokio::test]
async fn cancelling_works_while_the_model_is_loading() {
    let desk = with_model(Rig::default()).await;
    let runtime = &desk.device.rig.runtime;
    desk.device.app.unload_model().unwrap();
    until(&desk, |shelf| shelf.resident.is_none()).await;
    runtime.is_never_ready.store(true, SeqCst);
    let id = desk.task(Template::Brief, "Tulis.", &[]);
    let run = desk.start(&id, &[]).unwrap();
    desk.look(|view| view.task_id = Some(id.clone()));
    let loading = until(&desk, |shelf| shelf.resident.is_some()).await.resident.unwrap();
    assert!(!loading.is_ready);
    desk.device.app.cancel_run(&run).unwrap();
    let board = desk.until(|_| desk.status(&id) == TaskStatus::Ready).await;
    let run = &board.detail.as_ref().unwrap().runs[0];
    assert_eq!((run.status, run.calls.len()), (RunStatus::Cancelled, 0));
    until(&desk, |shelf| shelf.resident.is_none() && runtime.alive() == 0).await;
}

/// Runtime baru bisa menolak model yang diterima runtime lama, jadi modelnya diuji lagi.
#[tokio::test]
async fn a_check_by_another_runtime_does_not_count() {
    let desk = with_model(Rig::default()).await;
    let id = shelf(&desk).installed[0].model.id.clone();
    let old = LoadCheck { runtime_build: "b1".into(), context: 4_096, result: Ok(1), checked_at_ms: 0 };
    let registry = Registry::open(desk.device.dir.path(), &*desk.device.vault).unwrap();
    registry.record_load_check(&id, &old).unwrap();
    assert!(!shelf(&desk).installed[0].is_usable);
    let task = desk.task(Template::Brief, "Tulis.", &[]);
    assert_eq!(code(desk.start(&task, &[])), "RUNTIME_UNAVAILABLE");
    desk.device.app.check_model(&id).unwrap();
    until(&desk, |shelf| shelf.installed[0].is_usable).await;
    desk.start(&task, &[]).unwrap();
}

/// File yang berubah atau hilang setelah terpasang.
#[tokio::test]
async fn a_changed_or_missing_file_is_noticed() {
    let desk = with_model(Rig::default()).await;
    let (app, blob) = (&desk.device.app, cache(&desk, "gguf").remove(0));
    let id = shelf(&desk).installed[0].model.id.clone();
    let damaged = desk.device.rig.content.replace('x', "z");
    fs::write(&blob, damaged).unwrap();
    app.check_model(&id).unwrap();
    let is_named = |shelf: &Shelf| {
        let check = shelf.installed[0].model.check.as_ref().unwrap();
        check.result == Err("MODEL_FILE_MISSING".into())
    };
    assert!(!until(&desk, is_named).await.installed[0].is_usable);
    fs::write(&blob, &desk.device.rig.content[1..]).unwrap();
    assert!(!shelf(&desk).installed[0].is_present, "ukurannya berbeda");
    fs::remove_file(&blob).unwrap();
    assert!(!shelf(&desk).installed[0].is_present);
    app.remove_model(&id).unwrap();
    let shown = shelf(&desk);
    assert!(shown.installed.is_empty() && shown.offers.iter().any(|offer| offer.entry.id == "kecil"));
    assert_eq!(cache(&desk, "gguf").len(), 0);
}

/// Hanya Owner dan Admin yang mengubah model di perangkat.
#[tokio::test]
async fn members_cannot_change_the_models() {
    let desk = with_model(Rig::default()).await;
    let id = shelf(&desk).installed[0].model.id.clone();
    let path = desk.file("lain.gguf", gguf("lain", 10));
    desk.become_role("operator");
    let app = &desk.device.app;
    assert_eq!(code(app.download_model("kedua")), "FORBIDDEN");
    assert_eq!(code(app.import_model(&path)), "FORBIDDEN");
    assert_eq!(code(app.check_model(&id)), "FORBIDDEN");
    assert_eq!(code(app.remove_model(&id)), "FORBIDDEN");
    assert_eq!(code(app.resume_transfer("x")), "FORBIDDEN");
    assert_eq!(code(app.pause_transfer("x")), "FORBIDDEN");
    assert_eq!(code(app.cancel_transfer("x")), "FORBIDDEN");
    app.unload_model().unwrap();
    run(&desk).await.unwrap();
    desk.become_role("viewer");
    assert_eq!(code(app.unload_model()), "FORBIDDEN");
    let shown = shelf(&desk);
    assert_eq!((shown.installed.len(), shown.transfers.len()), (1, 0));
    assert_eq!(desk.device.rig.hub.connections(), 0);
}

/// Unduhan memakai jaringan, jadi membutuhkan sesi segar. Impor tidak.
#[tokio::test]
async fn a_download_needs_a_fresh_session_but_an_import_does_not() {
    let desk = desk(Rig::default()).await;
    desk.device.esas.answers().userinfo_status = 503;
    assert_eq!(desk.device.verify_after(100_000).await, SessionState::OfflineGrace);
    assert_eq!(code(desk.device.app.download_model("kecil")), "ONLINE_VERIFICATION_REQUIRED");
    let path = desk.file("model.gguf", &desk.device.rig.content);
    desk.device.app.import_model(&path).unwrap();
    assert!(checked(&desk).await.is_usable);
    desk.device.app.lock();
    assert_eq!(code(desk.device.app.shelf()), "APP_LOCKED");
    assert_eq!(code(desk.device.app.import_model(&path)), "APP_LOCKED");
    assert_eq!(desk.device.rig.hub.connections(), 0);
}

/// Unduhan yang masih antre tidak dimulai selama sesinya belum diperiksa lagi. Yang sudah berjalan diselesaikan.
#[tokio::test]
async fn a_waiting_download_does_not_start_offline() {
    let rig = Rig::default();
    rig.hub.then(rig.serves(0).slow(Duration::from_millis(300)));
    let desk = desk(rig).await;
    desk.device.app.download_model("kecil").unwrap();
    until(&desk, |shelf| shelf.transfers[0].transfer.state == TransferState::Running).await;
    desk.device.app.download_model("kedua").unwrap();
    desk.device.esas.answers().userinfo_status = 503;
    assert_eq!(desk.device.verify_after(100_000).await, SessionState::OfflineGrace);
    assert!(checked(&desk).await.is_usable);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(shelf(&desk).transfers[0].transfer.state, TransferState::Queued);
    assert_eq!(desk.device.rig.hub.connections(), 1);
}

/// Akun yang keluar menghentikan unduhannya.
#[tokio::test]
async fn signing_out_stops_the_download() {
    let rig = Rig::default();
    let script = rig.serves(0);
    let parts: Vec<String> =
        rig.content.as_bytes().chunks(300).map(|part| String::from_utf8(part.into()).unwrap()).collect();
    rig.hub.then(Script { parts, ..script }.slow(Duration::from_millis(400)));
    let desk = desk(rig).await;
    desk.device.app.download_model("kecil").unwrap();
    until(&desk, |shelf| shelf.transfers[0].transfer.state == TransferState::Running).await;
    desk.device.app.sign_out().await.unwrap();
    tokio::time::sleep(Duration::from_millis(1_800)).await;
    desk.device.sign_in("akun-1", &["t-1"]).await;
    assert_eq!(shelf(&desk).transfers[0].transfer.state, TransferState::Paused);
}

/// Platform tanpa sandbox yang terbukti boleh menyimpan model, tetapi tidak menjalankannya.
#[tokio::test]
async fn a_platform_without_a_runtime_never_starts_one() {
    let rig = Rig::default();
    rig.runtime.is_missing.store(true, SeqCst);
    let desk = desk(rig).await;
    let path = desk.file("model.gguf", &desk.device.rig.content);
    desk.device.app.import_model(&path).unwrap();
    let shown = until(&desk, |shelf| shelf.installed.len() == 1).await;
    assert!(!shown.is_supported && !shown.installed[0].is_usable);
    assert_eq!(code(desk.device.app.check_model(&shown.installed[0].model.id)), "RUNTIME_UNAVAILABLE");
    assert_eq!(desk.device.rig.runtime.starts(), 0);
}
