//! Satu pekerjaan GGUF sungguhan lewat layanan aplikasi, dengan sesi offline.
//! ESAS dan vault-nya palsu. Runtime, sandbox, penjaga, penyimpanan, dan modelnya asli.
//!
//! `cargo run -p cosmus-app-core --example gguf -- <file.gguf atau ID katalog> [program penjaga] [runtime]`
//!
//! ID katalog mengunduh modelnya dari Hugging Face, dengan satu kali jeda di tengahnya.
//!
//! Tanpa program penjaga, contoh ini menjaga runtime-nya sendiri. Dengan `target/debug/cosmus`, yang diuji adalah
//! penjaga di dalam aplikasi. Untuk menguji paket rilis, beri `Contents/MacOS/cosmus` dan
//! `Contents/Resources/runtime` di dalam bundelnya.

#[path = "../tests/alat/mod.rs"]
mod alat;

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    time::{Duration, Instant},
};

use alat::{
    Desk, Device, OnlyKnownWords,
    common::{
        Esas,
        perangkat::{MemoryVault, TestClock},
    },
    lokal::Rig,
};
use cosmus_ai_gateway::NoModel;
use cosmus_app_core::{AppService, LocalParts, Shelf};
use cosmus_domain::{SessionState, work::Template};
use cosmus_egress::{HubEgress, Limits, ProviderEgress};
use cosmus_local_runtime::{
    catalog::ENTRIES,
    guard,
    launch::Guarded,
    manifest::{FOLDER, Manifest},
};

const INSTRUCTIONS: &str = "Tulis brief satu paragraf untuk promosi Kopi Susu Pagi, buka pukul 07.00.";

fn main() -> ExitCode {
    if let Some(code) = guard::run_if_asked(Manifest::embedded(), cosmus_platform_bridge::memory_of) {
        return ExitCode::from(code);
    }
    let mut arguments = std::env::args_os().skip(1).map(PathBuf::from);
    let Some(model) = arguments.next() else {
        eprintln!("Pemakaian: gguf <file.gguf atau ID katalog> [program penjaga] [runtime]");
        return ExitCode::FAILURE;
    };
    let program = arguments.next().unwrap_or_else(|| std::env::current_exe().expect("program ini"));
    let files = arguments
        .next()
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime").join(FOLDER));
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build();
    runtime.expect("tokio").block_on(work(&model, program, &files))
}

async fn work(model: &Path, program: PathBuf, files: &Path) -> ExitCode {
    let entry = ENTRIES.iter().find(|entry| Path::new(entry.id) == model);
    let desk = Desk::on(device(program, files, entry.is_none()).await).await;
    let app = &desk.device.app;
    let started = Instant::now();
    if let Some(entry) = entry {
        let id = app.download_model(entry.id).expect("unduhan diterima");
        let half = entry.needs.weights / 2;
        let shelf = until(app, |shelf| has_failed(shelf) || shelf.transfers[0].received >= half).await;
        if has_failed(&shelf) {
            println!("gagal           {:?}", shelf.transfers[0].transfer.error);
            return ExitCode::FAILURE;
        }
        app.pause_transfer(&id).expect("dijeda");
        tokio::time::sleep(Duration::from_secs(1)).await;
        println!("dijeda          {:.1} s, {} byte", started.elapsed().as_secs_f32(), received(app));
        app.resume_transfer(&id).expect("dilanjutkan");
    } else {
        go_offline(&desk).await;
        app.import_model(model).expect("impor diterima");
    }
    let shelf = until(app, |shelf| !shelf.installed.is_empty() || has_failed(shelf)).await;
    let Some(installed) = shelf.installed.first() else {
        println!("gagal           {:?}", shelf.transfers[0].transfer.error);
        return ExitCode::FAILURE;
    };
    println!("terpasang       {:.1} s, {}", started.elapsed().as_secs_f32(), installed.model.title);
    println!("sesuai katalog  {}", installed.is_verified);
    println!("perkiraan       {:?}", installed.fit);

    let started = Instant::now();
    let is_checked =
        |shelf: &Shelf| shelf.installed[0].model.check.is_some() && !shelf.installed[0].is_checking;
    let shelf = until(app, is_checked).await;
    let check = shelf.installed[0].model.check.as_ref().expect("sudah diuji");
    println!("uji load        {:.1} s, {:?}", started.elapsed().as_secs_f32(), check.result);
    if !shelf.installed[0].is_usable {
        return ExitCode::FAILURE;
    }

    if entry.is_some() {
        go_offline(&desk).await;
    }
    desk.project();
    let task = desk.task(Template::Brief, INSTRUCTIONS, &[]);
    let started = Instant::now();
    desk.start(&task, &[]).expect("tugas dimulai");
    desk.look(|view| view.task_id = Some(task.clone()));
    let run = loop {
        let run = desk.board().detail.as_ref().expect("tugas terbuka").runs[0].clone();
        if run.finished_at_ms.is_some() {
            break run;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    println!(
        "run             {:.1} s, {:?} {:?}",
        started.elapsed().as_secs_f32(),
        run.status,
        run.error_code
    );
    println!("panggilan       {:?}", run.calls);
    println!("hasil           {}", run.result.as_deref().unwrap_or("-"));

    app.unload_model().expect("dilepas");
    let started = Instant::now();
    until(app, |shelf| shelf.resident.is_none()).await;
    println!("dilepas         {:.1} s", started.elapsed().as_secs_f32());
    if run.result.is_some() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

async fn go_offline(desk: &Desk) {
    desk.device.esas.answers().userinfo_status = 503;
    assert_eq!(desk.device.verify_after(100_000).await, SessionState::OfflineGrace);
    println!("sesi            offline");
}

fn received(app: &AppService) -> u64 {
    app.shelf().expect("daftar model").transfers[0].received
}

fn has_failed(shelf: &Shelf) -> bool {
    shelf.transfers.first().is_some_and(|moving| moving.transfer.error.is_some())
}

/// Seperti di aplikasi, kecuali ESAS, vault, dan jamnya.
async fn device(program: PathBuf, files: &Path, is_offline: bool) -> Device {
    let esas = Arc::new(Esas::start().await);
    let dir = tempfile::tempdir().expect("folder data");
    let (vault, clock): (Arc<MemoryVault>, Arc<TestClock>) = Default::default();
    let parts = LocalParts {
        launcher: Arc::new(Guarded::new(program)),
        runtime: files.canonicalize().expect("runtime"),
        cache: dir.path().join("cache"),
        device: Arc::new(cosmus_platform_bridge::device),
        hub: HubEgress::new(is_offline).expect("klien unduhan"),
        catalog: ENTRIES,
        max_context: 8_192,
        load_time: Duration::from_secs(120),
    };
    let providers = ProviderEgress::new(true, Limits::default()).expect("klien provider");
    let gateway = Arc::new(NoModel);
    let data = dir.path().to_owned();
    let app = AppService::assemble(
        esas.client(),
        providers,
        data,
        vault.clone(),
        clock.clone(),
        gateway.clone(),
        parts,
    );
    let screen = Arc::<alat::layar::FakeDesktop>::default();
    let agenda = Arc::<alat::agenda::FakeAgenda>::default();
    let voice = Arc::<alat::suara::FakeVoice>::default();
    let app = app.expect("layanan aplikasi").with_desktop(screen.clone()).with_agenda(agenda.clone());
    let app = app.with_voice(voice.clone());
    let (rig, app) = (Rig::default(), Arc::new(app));
    let words = OnlyKnownWords(dir.path().to_owned());
    Device {
        words,
        esas,
        dir,
        vault,
        clock,
        gateway,
        provider: None,
        telegram: None,
        connector: None,
        rig,
        screen,
        agenda,
        voice,
        updates: None,
        app,
    }
}

async fn until(app: &AppService, done: impl Fn(&Shelf) -> bool) -> Shelf {
    loop {
        let shelf = app.shelf().expect("daftar model");
        if done(&shelf) {
            return shelf;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
