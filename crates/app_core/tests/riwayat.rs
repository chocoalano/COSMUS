//! Riwayat, laporan, dan monitoring lewat aplikasi.

mod alat;

use std::{sync::Arc, time::Duration};

use alat::{Desk, Device, code};
use cosmus_ai_gateway::NoModel;
use cosmus_app_core::{ActivityFilter, AgentDraft, Outcome, WorkerState, new_id};
use cosmus_domain::work::{TaskStatus, Template};

#[tokio::test]
async fn a_report_names_no_person_and_no_task() {
    let desk = Desk::with(Arc::new(NoModel)).await;
    let app = &desk.device.app;
    desk.project();
    let task = desk.task(Template::Checklist, "cari: RAHASIA-ISI", &[]);
    desk.start(&task, &[]).unwrap();
    desk.until(|_| desk.status(&task) == TaskStatus::Review).await;
    let draft = AgentDraft { name: "=1+1\"x", role_key: "qa", sprite: "mira" };
    app.create_agent(&draft, &new_id()).unwrap();
    desk.become_role("operator");
    let words = |entry: &cosmus_app_core::Activity| (entry.action.clone(), format!("{:?}", entry.outcome));
    assert_eq!(code(app.history_report(&ActivityFilter::default(), words)), "FORBIDDEN");
    desk.become_role("owner");

    let report = app.history_report(&ActivityFilter::default(), words).unwrap();
    assert!(report.contains("\"run.succeeded\",\"Allowed\"") && report.contains("+07:00"), "{report}");
    assert!(report.contains("\"'=1+1\"\"x\""), "rumus dijadikan teks: {report}");
    let name = app.status().unwrap().account.unwrap().name;
    for secret in ["RAHASIA-ISI", "Tugas", "Kampanye", name.as_str()] {
        assert!(!report.contains(secret), "{secret} ikut keluar: {report}");
    }
    let board = desk.board();
    assert_eq!(board.recent.entries[0].action, "history.export", "ekspornya sendiri tercatat");
    let denied = ActivityFilter { outcome: Some(Outcome::Denied), ..ActivityFilter::default() };
    let history = desk.look(|view| view.history = denied);
    assert_eq!(history.history.entries[0].action, "history.export");
}

#[tokio::test]
async fn every_background_worker_reports_and_the_device_is_measured() {
    let device = Device::with(Arc::new(NoModel)).await;
    let watch = alat::watch_with(&device, cosmus_app_core::DeviceState::default, || ());
    let app = &device.app;
    for _ in 0..400 {
        if app.load().workers.len() == 17 && !app.load().samples.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let load = app.load();
    assert_eq!(load.workers.len(), 17, "{load:?}");
    assert!(load.workers.iter().all(|worker| worker.state == WorkerState::Ready), "{load:?}");
    let sample = load.samples[0];
    assert_eq!((sample.own_cpu, sample.device_cpu), (None, None), "satu pembacaan belum cukup");
    if cfg!(target_os = "macos") {
        assert!(sample.own_ram.is_some() && sample.ram_used < sample.ram_total && sample.disk_free.is_some());
    }
    watch.abort();
}
