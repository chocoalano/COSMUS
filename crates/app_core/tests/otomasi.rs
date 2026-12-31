//! Workflow perangkat dari izin aplikasi sampai efeknya, dengan desktop tiruan yang mencatat setiap efek. AC-17, AC-18,
//! AC-21, AC-23, AC-33, AC-34, AC-36, AC-38.

mod alat;

use std::{sync::Arc, time::Duration};

use alat::{
    Desk, Device, code,
    layar::{FakeDesktop, Screen, control, editor},
};
use cosmus_app_core::{Ask, Board, Confirmation, Flow, Scene, SessionState, new_id};
use cosmus_approval::{Action, Around, ControlKind, Denied, Frame, Mark, Place, Signer, Spot, Stroke};
use cosmus_domain::automation::{ActionKey, FlowStatus, StepStatus};
use cosmus_platform_bridge::{BridgeError, OsSession, Outcome, Permission};
use cosmus_presence::{Act, Proof, Purpose};
use cosmus_workflow_engine::{Definition, StepDraft};

const ALL: &[ActionKey] = ActionKey::PLANNABLE;

fn proof(act: impl Into<Act>) -> Confirmation {
    Confirmation::Os(Proof::for_test(act, Duration::ZERO))
}

fn read() -> Action {
    Action::Read { control: control(ControlKind::TextArea, "Isi") }
}

fn write(value: &str) -> Action {
    Action::SetText { control: control(ControlKind::TextField, "Judul"), value: value.into() }
}

fn send() -> Action {
    Action::Invoke { control: control(ControlKind::Button, "Kirim"), expect: None }
}

fn mark(text: &str) -> Mark {
    Mark { text: text.into(), window: None }
}

struct Room {
    desk: Desk,
    screen: Arc<FakeDesktop>,
    target: String,
}

impl Room {
    /// Otomasi dilepas dan satu aplikasi diizinkan.
    async fn new() -> Self {
        Self::on(false, ALL).await
    }

    async fn in_browser() -> Self {
        Self::on(true, ActionKey::IN_BROWSER).await
    }

    async fn on(is_browser: bool, allowed: &[ActionKey]) -> Self {
        let desk = Desk::on(Device::new().await).await;
        let screen = desk.device.screen.clone();
        screen.screen().is_browser = is_browser;
        let first = screen.screen().first();
        desk.project();
        let app = &desk.device.app;
        app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
        let target = app.register_app(&first.id).await.unwrap();
        let act = Act::on(Purpose::GrantTarget, &target);
        app.enable_target(&target, 1, allowed, proof(act)).await.unwrap();
        Self { desk, screen, target }
    }

    fn board(&self) -> Arc<Board> {
        self.desk.board()
    }

    fn definition(&self, actions: &[Action]) -> Definition {
        let step = |action: &Action| StepDraft {
            ask: matches!(action, Action::SetText { value, .. } if value.is_empty()).then(|| "Judul?".into()),
            ..StepDraft::new(self.target.clone(), action.clone())
        };
        Definition::new(actions.iter().map(step).collect())
    }

    /// Workflow baru yang sudah ditinjau dan aktif.
    fn workflow(&self, actions: &[Action]) -> String {
        let app = &self.desk.device.app;
        let project = self.board().projects[0].id.clone();
        let id = app.create_workflow(&project, "Isi laporan", &new_id()).unwrap();
        let version = app.save_workflow(&id, 1, &self.definition(actions)).unwrap();
        app.activate_workflow(&id, 2, &version).unwrap();
        id
    }

    fn request(&self, actions: &[Action], values: &[&str]) -> String {
        let values: Vec<String> = values.iter().map(|value| (*value).to_owned()).collect();
        self.desk.device.app.request_flow(&self.workflow(actions), &values, &new_id()).unwrap()
    }

    fn flow(&self, id: &str) -> Flow {
        self.board().flows.iter().find(|flow| flow.id == id).unwrap().clone()
    }

    fn ask(&self, run: &str) -> Ask {
        self.desk.device.app.ask_approval(run).unwrap()
    }

    fn approve(&self, run: &str) {
        let ask = self.ask(run);
        let proof = ask.proof.clone().map(proof);
        self.desk.device.app.decide(&ask, true, proof).unwrap();
    }

    async fn until(&self, run: &str, status: FlowStatus) -> Flow {
        let is_there = |board: &Board| board.flows.iter().any(|f| f.id == run && f.status == status);
        self.desk.until(is_there).await;
        self.flow(run)
    }

    /// Menunggu akhir apa pun.
    async fn ended(&self, run: &str) -> Flow {
        let is_over = |board: &Board| board.flows.iter().any(|f| f.id == run && f.status.is_final());
        self.desk.until(is_over).await;
        self.flow(run)
    }

    /// Memberi pelaksana kesempatan untuk berbuat salah.
    async fn nothing_new(&self, effects: usize) {
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(self.screen.effects().len(), effects, "{:?}", self.screen.effects());
    }

    fn sql(&self, sql: &str) {
        self.desk.storage().connection().execute_batch(sql).unwrap();
    }

    fn count(&self, table: &str) -> i64 {
        let sql = format!("SELECT count(*) FROM {table}");
        self.desk.storage().connection().query_row(&sql, [], |row| row.get(0)).unwrap()
    }
}

/// AC-18 dan AC-23: hanya yang disetujui yang terjadi, persis seperti yang tampil, tanpa panggilan model.
#[tokio::test]
async fn a_workflow_runs_exactly_what_was_approved_one_answer_at_a_time() {
    let room = Room::new().await;
    let run = room.request(&[read(), write(""), write("tetap"), send()], &["Laporan akhir"]);
    room.nothing_new(0).await;
    assert_eq!(room.count("approval_requests"), 0, "belum ada yang membuka permintaannya");

    let ask = room.ask(&run);
    assert_eq!(ask.ordinal, None);
    assert_eq!(ask.plan.steps[1].action, write("Laporan akhir"));
    room.nothing_new(0).await;
    room.approve(&run);
    let flow = room.until(&run, FlowStatus::PendingApproval).await;
    assert_eq!(flow.steps[0].read.as_deref(), Some("isi lama"));
    let mut expected = vec![read()];
    for (ordinal, action) in [(2, write("Laporan akhir")), (3, write("tetap")), (4, send())] {
        room.nothing_new(expected.len()).await;
        let ask = room.ask(&run);
        assert_eq!(ask.ordinal, Some(ordinal));
        assert_eq!(ask.proof.is_some(), ordinal == 4, "bukti untuk run yang sama berlaku lima menit");
        let proof = ask.proof.clone().map(proof);
        room.desk.device.app.decide(&ask, true, proof).unwrap();
        expected.push(action);
        room.desk.until(|board| board.flows[0].steps[ordinal - 1].status == StepStatus::Verified).await;
        assert_eq!(room.screen.effects(), expected);
    }
    let flow = room.until(&run, FlowStatus::Succeeded).await;
    assert_eq!((flow.code, room.screen.screen().fields["Judul"].as_str()), (None, "tetap"));
    room.nothing_new(4).await;
    assert_eq!((room.count("model_calls"), room.count("xp_events")), (0, 0));
}

/// AC-38: perangkat baru dan aplikasi yang baru dimulai selalu berhenti dulu.
#[tokio::test]
async fn automation_starts_stopped_and_only_a_present_admin_releases_it() {
    let mut desk = Desk::on(Device::new().await).await;
    let app = desk.device.app.clone();
    assert!(app.automation_stop().is_engaged);
    assert_eq!(code(app.release_automation(proof(Purpose::UnlockApp))), "PRESENCE_REQUIRED");
    desk.become_role("operator");
    assert_eq!(code(app.release_automation(proof(Purpose::ReleaseStop))), "FORBIDDEN");
    desk.become_role("admin");
    app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
    assert!(!app.automation_stop().is_engaged);
    drop(app);
    desk.restart();
    assert!(desk.device.app.automation_stop().is_engaged);

    desk.storage().connection().execute_batch("DROP TRIGGER audit_no_update; UPDATE audit_events SET details_json = '{\"x\":1}' WHERE sequence = 1").unwrap();
    desk.restart();
    desk.device.verify_after(0).await;
    assert_eq!(code(desk.device.app.release_automation(proof(Purpose::ReleaseStop))), "AUDIT_BROKEN");
    assert!(desk.device.app.automation_stop().is_engaged, "audit yang rusak menahan otomasi");
}

#[tokio::test]
async fn nothing_can_be_requested_or_approved_while_automation_is_stopped() {
    let room = Room::new().await;
    let app = &room.desk.device.app;
    let workflow = room.workflow(&[write("x")]);
    let run = app.request_flow(&workflow, &[], &new_id()).unwrap();
    let ask = room.ask(&run);
    app.stop_automation().unwrap();
    assert_eq!(room.flow(&run).code.as_deref(), Some("stopped"));
    assert_eq!(code(app.request_flow(&workflow, &[], &new_id())), "AUTOMATION_PAUSED");
    assert_eq!(code(app.ask_approval(&run)), "AUTOMATION_PAUSED");
    assert_eq!(code(app.decide(&ask, true, ask.proof.clone().map(proof))), "AUTOMATION_PAUSED");

    app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
    assert_eq!(room.flow(&run).status, FlowStatus::Blocked, "yang lama tidak hidup lagi");
    assert_eq!(code(app.decide(&ask, true, ask.proof.clone().map(proof))), "APPROVAL_REQUIRED");
    room.nothing_new(0).await;
    // Mengajukan ulang membuat run baru dengan nilai yang sama.
    let again = app.repeat_flow(&run, &new_id()).unwrap();
    assert_eq!(room.flow(&again).plan, room.flow(&run).plan);
    room.approve(&again);
    room.approve(&again);
    room.until(&again, FlowStatus::Succeeded).await;
    assert_eq!(room.screen.effects(), [write("x")]);
}

type Spoil = (&'static str, fn(&mut Screen), Denied);
const SPOILED: &[Spoil] = &[
    ("penanda tangan lain", |s| s.signer = Some(Signer::Team("ZZZZZ99999".into())), Denied::TargetChanged),
    ("tanda tangan rusak", |s| s.signer = None, Denied::TargetChanged),
    ("dua proses", |s| s.copies = 2, Denied::TargetAmbiguous),
    ("menjadi alat pengembang", |s| s.is_developer_tool = true, Denied::TargetBlocked),
    ("izin OS dicabut", |s| s.permission = Permission::Missing, Denied::PermissionMissing),
    ("layar terkunci", |s| s.session = OsSession::Locked, Denied::DeviceLocked),
    ("sesi OS lain", |s| s.session = OsSession::NotInteractive, Denied::DeviceLocked),
    ("kontrol kembar", |s| s.matches = 2, Denied::ElementAmbiguous),
    ("field rahasia", |s| s.is_secret = true, Denied::SecretField),
];

/// AC-17 dan AC-33: yang berubah setelah disetujui menghentikan run sebelum efeknya.
#[tokio::test]
async fn whatever_changed_after_the_approval_stops_the_run_before_its_effect() {
    let room = Room::new().await;
    for (name, spoil, denied) in SPOILED {
        let run = room.request(&[read(), write("x")], &[]);
        room.approve(&run);
        room.until(&run, FlowStatus::PendingApproval).await;
        let ask = room.ask(&run);
        let before = room.screen.effects().len();
        spoil(&mut room.screen.screen());
        room.desk.device.app.decide(&ask, true, None).unwrap();
        let flow = room.ended(&run).await;
        assert_eq!(
            (flow.status, flow.code.as_deref()),
            (FlowStatus::Blocked, Some(denied.as_str())),
            "{name}"
        );
        assert_eq!(room.screen.effects().len(), before, "{name}");
        room.screen.reset();
    }
}

/// AC-17: aplikasi yang belum terbuka atau kontrol yang belum muncul ditunggu sebentar, lalu run-nya berhenti.
#[tokio::test]
async fn a_missing_app_or_control_is_awaited_briefly_and_never_guessed() {
    let room = Room::new().await;
    room.screen.screen().fields.remove("Judul");
    let run = room.request(&[write("x")], &[]);
    room.approve(&run);
    room.approve(&run);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(room.flow(&run).status, FlowStatus::Queued, "masih menunggu kontrolnya");
    room.screen.screen().fields.insert("Judul".into(), String::new());
    room.until(&run, FlowStatus::Succeeded).await;

    room.screen.screen().copies = 0;
    let run = room.request(&[write("y")], &[]);
    room.approve(&run);
    room.approve(&run);
    let flow = room.ended(&run).await;
    assert_eq!(flow.code.as_deref(), Some("target_missing"));
    room.nothing_new(1).await;
}

/// AC-38: berhenti di setiap titik.
#[tokio::test]
async fn a_stop_at_any_point_prevents_every_later_effect() {
    for approvals in 0..=2 {
        let room = Room::new().await;
        let run = room.request(&[write("satu"), write("dua")], &[]);
        for done in 0..approvals {
            room.approve(&run);
            if done == 1 {
                room.desk.until(|board| board.flows[0].steps[0].status == StepStatus::Verified).await;
            }
        }
        let effects = room.screen.effects().len();
        room.desk.device.app.stop_automation().unwrap();
        let flow = room.flow(&run);
        assert_eq!(
            (flow.status, flow.code.as_deref()),
            (FlowStatus::Blocked, Some("stopped")),
            "{approvals}"
        );
        room.nothing_new(effects).await;
        room.desk.device.app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
        room.nothing_new(effects).await;
        assert_eq!(room.flow(&run).status, FlowStatus::Blocked);
    }
}

/// Penghentian yang datang sesudah semua gerbang, tetapi sebelum efeknya.
#[tokio::test]
async fn a_stop_between_the_gates_and_the_effect_still_wins() {
    let room = Room::new().await;
    let app = room.desk.device.app.clone();
    room.screen.screen().before_effect = Some(Box::new(move || app.stop_automation().unwrap()));
    let run = room.request(&[write("x")], &[]);
    room.approve(&run);
    room.approve(&run);
    let flow = room.until(&run, FlowStatus::Failed).await;
    assert_eq!((flow.steps[0].status, flow.code.as_deref()), (StepStatus::Failed, Some("stopped")));
    room.nothing_new(0).await;
}

/// AC-21: proses mati setelah efek dan sebelum konfirmasi.
#[tokio::test]
async fn a_crash_after_the_effect_waits_for_a_person_and_is_never_repeated() {
    let mut room = Room::new().await;
    room.screen.screen().hangs = true;
    let run = room.request(&[write("x"), read()], &[]);
    room.approve(&run);
    room.approve(&run);
    room.until(&run, FlowStatus::Running).await;
    while room.screen.effects().is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    room.desk.restart();
    room.screen.screen().hangs = false;
    let flow = room.flow(&run);
    assert_eq!(
        (flow.status, flow.steps[0].status),
        (FlowStatus::NeedsConfirmation, StepStatus::NeedsConfirmation)
    );
    room.desk.device.verify_after(0).await;
    room.desk.device.app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
    room.nothing_new(1).await;
    assert_eq!(room.flow(&run).status, FlowStatus::NeedsConfirmation);

    room.desk.device.app.resolve_flow(&run, true).unwrap();
    let flow = room.flow(&run);
    assert_eq!((flow.status, flow.steps[0].status), (FlowStatus::Blocked, StepStatus::Verified));
    room.nothing_new(1).await;
}

#[tokio::test]
async fn an_uncertain_or_failed_effect_is_reported_as_such() {
    let cases = [
        (Outcome::Uncertain, FlowStatus::NeedsConfirmation, "uncertain"),
        (Outcome::Partial, FlowStatus::NeedsConfirmation, "partial"),
        (Outcome::NotDone(BridgeError::NotWritable), FlowStatus::Failed, "not_done"),
        (Outcome::NotDone(BridgeError::Moved), FlowStatus::Failed, "target_moved"),
        (Outcome::NotDone(BridgeError::Covered), FlowStatus::Failed, "target_covered"),
        (Outcome::NotDone(BridgeError::Unproven), FlowStatus::Failed, "field_unproven"),
        (Outcome::NotDone(BridgeError::Withdrawn), FlowStatus::Failed, "withdrawn"),
        (Outcome::NotDone(BridgeError::TargetUnavailable), FlowStatus::Failed, "unanswered"),
    ];
    for (end, status, reason) in cases {
        let room = Room::new().await;
        room.screen.screen().end = Some(end);
        let run = room.request(&[send(), read()], &[]);
        room.approve(&run);
        room.approve(&run);
        let flow = room.ended(&run).await;
        assert_eq!((flow.status, flow.code.as_deref()), (status, Some(reason)));
        room.nothing_new(1).await;
    }
}

/// Yang bergeser antara pertanyaan dan jawabannya tidak disentuh, walaupun tulisannya masih sama.
#[tokio::test]
async fn a_target_that_moved_while_the_person_was_deciding_is_not_clicked() {
    let room = Room::new().await;
    room.screen.screen().marks = vec!["Kirim".into()];
    let press = Action::ScreenPress { mark: mark("Kirim"), expect: None };
    for (shift, end) in
        [(0, (FlowStatus::Succeeded, None)), (40, (FlowStatus::Blocked, Some("target_moved")))]
    {
        let run = room.request(std::slice::from_ref(&press), &[]);
        room.approve(&run);
        room.until(&run, FlowStatus::PendingApproval).await;
        let (effects, searches) = (room.screen.effects().len(), room.screen.screen().searches);
        let ask = room.ask(&run);
        while room.screen.screen().searches == searches {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let Spot { at: (x, y), .. } = room.screen.screen().spot;
        room.screen.screen().spot.at = (x, y + shift);
        room.desk.device.app.decide(&ask, true, ask.proof.clone().map(proof)).unwrap();
        let flow = room.ended(&run).await;
        assert_eq!((flow.status, flow.code.as_deref()), end, "{shift}");
        room.nothing_new(effects + usize::from(shift == 0)).await;
    }
}

/// T144: yang dibuka tepat berkas yang disetujui, juga bila aplikasinya belum berjalan. Jalur Windows belum diterima.
#[cfg(not(windows))]
#[tokio::test]
async fn a_file_is_opened_only_while_it_is_still_the_one_that_was_picked() {
    let room = Room::new().await;
    let app = &room.desk.device.app;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Laporan.txt");
    std::fs::write(&path, "stok 40").unwrap();
    let open = Action::OpenFile { file: app.pick_file(path.clone()).await.unwrap() };
    let script = folder.path().join("jalan.command");
    std::fs::write(&script, "x").unwrap();
    assert_eq!(code(app.pick_file(script).await), "INVALID_INPUT");

    room.screen.screen().copies = 0;
    let run = room.request(std::slice::from_ref(&open), &[]);
    room.approve(&run);
    room.until(&run, FlowStatus::PendingApproval).await;
    let ask = room.ask(&run);
    assert_eq!((ask.ordinal, app.scene(&ask)), (Some(1), None), "tidak ada tempat yang ditunjuk");
    let given = ask.proof.clone().map(proof);
    app.decide(&ask, true, given).unwrap();
    assert_eq!(room.ended(&run).await.status, FlowStatus::Succeeded);
    assert_eq!(room.screen.effects(), std::slice::from_ref(&open));

    let run = room.request(&[open], &[]);
    room.approve(&run);
    room.until(&run, FlowStatus::PendingApproval).await;
    std::fs::write(&path, "stok 41").unwrap();
    room.approve(&run);
    let flow = room.ended(&run).await;
    assert_eq!((flow.status, flow.code.as_deref()), (FlowStatus::Blocked, Some("file_changed")));
    room.nothing_new(1).await;
}

/// T153: tiap alamat ditanyakan sendiri dengan alamat utuhnya, juga bila browsernya belum berjalan.
#[tokio::test]
async fn an_address_is_opened_only_after_its_own_answer() {
    let room = Room::in_browser().await;
    let app = &room.desk.device.app;
    let visit = |address: &str| Action::OpenUrl { address: address.into() };
    let (orders, stock) = (visit("https://toko.contoh.id/pesanan"), visit("https://toko.contoh.id/stok"));
    let id = app.create_workflow(&room.board().projects[0].id, "Buka toko", &new_id()).unwrap();
    for refused in ["https://toko.contoh.id", "http://toko.contoh.id/", "https://localhost/"] {
        let refused = app.save_workflow(&id, 1, &room.definition(&[visit(refused)]));
        assert!(matches!(refused, Err(cosmus_app_core::AppError::Flow(_))), "{refused:?}");
    }

    room.screen.screen().copies = 0;
    let run = room.request(&[orders.clone(), stock.clone()], &[]);
    room.approve(&run);
    for (number, open) in [(1, &orders), (2, &stock)] {
        room.until(&run, FlowStatus::PendingApproval).await;
        room.nothing_new(number - 1).await;
        let ask = room.ask(&run);
        assert_eq!((ask.ordinal, app.scene(&ask)), (Some(number), None));
        app.decide(&ask, true, ask.proof.clone().map(proof)).unwrap();
        room.desk.until(|_| room.screen.effects().len() == number).await;
        assert_eq!(room.screen.effects().last(), Some(open));
    }
    assert_eq!(room.ended(&run).await.status, FlowStatus::Succeeded);
}

/// T154: halaman yang tidak terbukti terbuka mengakhiri pekerjaannya, dan langkah berikutnya tidak berjalan.
#[tokio::test]
async fn a_page_that_is_not_proven_ends_the_run() {
    let room = Room::in_browser().await;
    room.screen.screen().end = Some(Outcome::Uncertain);
    let open = Action::OpenUrl { address: "https://toko.contoh.id/pesanan".into() };
    let run = room.request(&[open.clone(), read()], &[]);
    room.approve(&run);
    room.until(&run, FlowStatus::PendingApproval).await;
    room.approve(&run);
    assert_eq!(room.ended(&run).await.status, FlowStatus::NeedsConfirmation);
    room.nothing_new(1).await;
}

/// T155: kedua ujungnya harus masih terlihat, dan yang terputus di tengah tidak disebut berhasil.
#[tokio::test]
async fn a_drag_needs_both_places_and_is_never_called_done_when_cut_short() {
    let room = Room::new().await;
    let drag =
        Action::ScreenDrag { from: mark("Kartu"), to: mark("Selesai"), expect: Some("Tersimpan".into()) };
    for (marks, end, status, effects) in [
        (vec!["Kartu", "Selesai"], None, FlowStatus::Succeeded, 1),
        (vec!["Kartu", "Selesai"], Some(Outcome::Partial), FlowStatus::NeedsConfirmation, 2),
        (vec!["Kartu"], None, FlowStatus::Blocked, 2),
    ] {
        room.screen.screen().marks = marks.into_iter().map(Into::into).collect();
        room.screen.screen().end = end;
        let run = room.request(std::slice::from_ref(&drag), &[]);
        room.approve(&run);
        room.until(&run, FlowStatus::PendingApproval).await;
        room.approve(&run);
        assert_eq!(room.ended(&run).await.status, status);
        room.nothing_new(effects).await;
    }
}

/// T142: pertanyaannya sudah memperlihatkan bahwa Enter di sana akan menghapus, dan gerbangnya menolak.
#[tokio::test]
async fn enter_is_judged_by_the_button_it_presses() {
    let room = Room::new().await;
    let app = &room.desk.device.app;
    let enter = Action::Key {
        control: control(ControlKind::TextField, "Judul"),
        stroke: Stroke::Enter,
        expect: None,
    };
    let refused = |scene| match scene {
        Some(Scene::Seen { refused, .. }) => Some(refused),
        _ => None,
    };
    for (button, end) in [
        (None, Some(Denied::ImpactUnknown)),
        (Some("Hapus"), Some(Denied::Prohibited)),
        (Some("Simpan"), None),
    ] {
        // Tanpa tulisan di dialognya, tombol tanpa nama tidak menjelaskan akibatnya.
        {
            let mut screen = room.screen.screen();
            screen.enters = button.map(Into::into);
            screen.around = Around { frame: Frame::Window, texts: Vec::new() };
        }
        let run = room.request(std::slice::from_ref(&enter), &[]);
        room.approve(&run);
        room.until(&run, FlowStatus::PendingApproval).await;
        let ask = room.ask(&run);
        room.desk.until(|_| refused(app.scene(&ask)).is_some()).await;
        assert_eq!(refused(app.scene(&ask)), Some(end), "{button:?}");
        app.decide(&ask, true, ask.proof.clone().map(proof)).unwrap();
        let flow = room.ended(&run).await;
        assert_eq!(flow.code.as_deref(), end.map(Denied::as_str), "{button:?}");
    }
    assert_eq!(room.screen.effects(), [enter]);
}

/// Persetujuan mengikat sampai huruf terakhir: mencabutnya di tengah ketikan menghentikan sisanya.
#[tokio::test]
async fn withdrawing_a_step_while_it_types_stops_the_rest_and_asks_the_person() {
    type Withdraw = fn(&Room, &str);
    // Penghentian yang lebih dulu tercatat boleh menjadi alasannya.
    let ways: [(&str, Withdraw, &[&str]); 4] = [
        ("dibatalkan", |room, run| room.desk.device.app.cancel_flow(run).unwrap(), &["partial"]),
        ("dihentikan", |room, _| room.desk.device.app.stop_automation().unwrap(), &["stopped"]),
        ("terkunci", |room, _| room.desk.device.app.lock(), &["partial", "paused"]),
        (
            "terkunci dan langsung tercatat",
            |room, _| {
                room.desk.device.app.lock();
                room.desk.device.app.tick(false);
            },
            &["partial", "paused"],
        ),
    ];
    for (name, withdraw, codes) in ways {
        let room = Room::new().await;
        room.screen.screen().marks = vec!["Judul".into()];
        room.screen.screen().hangs = true;
        let value = "satu dua tiga".repeat(20);
        let run =
            room.request(&[Action::ScreenType { mark: mark("Judul"), place: Place::Right, value }], &[]);
        room.approve(&run);
        room.approve(&run);
        while room.screen.effects().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        withdraw(&room, &run);
        while !room.screen.screen().has_let_go {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let stored = || {
            let sql = "SELECT status, error_code FROM workflow_runs WHERE id = ?1";
            let storage = room.desk.storage();
            let row = storage.connection().query_row(sql, [&run], |row| Ok((row.get(0)?, row.get(1)?)));
            row.unwrap()
        };
        let is_wanted = |(status, code): (String, Option<String>)| {
            status == "needs_confirmation" && code.is_some_and(|code| codes.contains(&&*code))
        };
        for _ in 0..200 {
            if is_wanted(stored()) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(is_wanted(stored()), "{name}: {:?}", stored());
    }
}

/// Tidak ada yang tahu apakah efeknya sudah terjadi, jadi orang yang memastikannya.
#[tokio::test]
async fn an_executor_that_dies_mid_step_leaves_the_step_uncertain() {
    let room = Room::new().await;
    room.screen.screen().before_effect = Some(Box::new(|| panic!("sengaja, bagian dari tes")));
    let run = room.request(&[send(), read()], &[]);
    room.approve(&run);
    room.approve(&run);
    let flow = room.ended(&run).await;
    assert_eq!((flow.status, flow.code.as_deref()), (FlowStatus::NeedsConfirmation, Some("uncertain")));
    room.nothing_new(0).await;
}

/// Hasil yang gagal ditulis tidak dianggap sudah tercatat. Selama belum tertulis, tidak ada langkah lain yang berjalan,
/// dan langkahnya sendiri tidak diulang.
#[tokio::test]
async fn a_result_that_cannot_be_written_is_kept_until_it_can() {
    let room = Room::new().await;
    room.sql(
        "CREATE TRIGGER tahan BEFORE UPDATE OF status ON workflow_step_runs WHEN new.status = 'verified'
         BEGIN SELECT RAISE(ABORT, 'disk tiruan penuh'); END;",
    );
    let run = room.request(&[write("x"), read()], &[]);
    room.approve(&run);
    room.approve(&run);
    while !room.desk.device.app.events().iter().any(|event| event.name == "step.unsaved") {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    room.nothing_new(1).await;
    assert_eq!(room.flow(&run).steps[0].status, StepStatus::Dispatching);
    room.sql("DROP TRIGGER tahan");
    room.until(&run, FlowStatus::Succeeded).await;
    assert_eq!(room.screen.effects(), [write("x"), read()], "efeknya tidak diulang");
}

/// Run yang berhenti di tengah dilanjutkan dari langkah yang belum selesai, dan "Ajukan lagi" tetap memuat semuanya.
#[tokio::test]
async fn a_run_that_stopped_halfway_goes_on_without_repeating_anything() {
    let room = Room::new().await;
    let app = &room.desk.device.app;
    let run = room.request(&[write(""), write("dua"), read()], &["satu"]);
    room.approve(&run);
    room.approve(&run);
    room.desk.until(|board| board.flows[0].steps[0].status == StepStatus::Verified).await;
    room.screen.screen().copies = 0;
    room.approve(&run);
    assert_eq!(room.ended(&run).await.code.as_deref(), Some("target_missing"));
    room.screen.reset();

    let rest = app.resume_flow(&run, &new_id()).unwrap();
    assert_eq!(code(app.resume_flow(&run, &new_id())), "INVALID_STATE");
    assert_eq!((room.flow(&rest).plan.steps.len(), room.flow(&rest).plan.number(1)), (2, 2));
    room.nothing_new(1).await;
    room.approve(&rest);
    room.approve(&rest);
    room.until(&rest, FlowStatus::Succeeded).await;
    assert_eq!(room.screen.effects(), [write("satu"), write("dua"), read()]);

    let again = app.repeat_flow(&rest, &new_id()).unwrap();
    assert_eq!(room.flow(&again).plan, room.flow(&run).plan);
    app.stop_automation().unwrap();
    assert_eq!(code(app.resume_flow(&run, &new_id())), "AUTOMATION_PAUSED");
}

#[tokio::test]
async fn a_step_waits_as_long_as_its_plan_says() {
    let room = Room::new().await;
    room.screen.screen().fields.remove("Judul");
    let workflow = {
        let app = &room.desk.device.app;
        let project = room.board().projects[0].id.clone();
        let id = app.create_workflow(&project, "Tunggu", &new_id()).unwrap();
        let mut definition = room.definition(&[write("x")]);
        definition.steps[0].wait_s = Some(1);
        let version = app.save_workflow(&id, 1, &definition).unwrap();
        app.activate_workflow(&id, 2, &version).unwrap();
        id
    };
    let run = room.desk.device.app.request_flow(&workflow, &[], &new_id()).unwrap();
    room.approve(&run);
    room.approve(&run);
    let since = std::time::Instant::now();
    assert_eq!(room.ended(&run).await.code.as_deref(), Some("element_missing"));
    let took = since.elapsed();
    assert!((Duration::from_millis(900)..Duration::from_secs(4)).contains(&took), "{took:?}");
}

/// Mengunci aplikasi menghentikan otomasi, dan membukanya tidak menghidupkan apa pun. Yang menunggu keputusan tetap
/// menunggu sebagai usulan, dengan sisa langkahnya saja.
#[tokio::test]
async fn locking_the_app_ends_every_run_and_keeps_what_waits_for_a_person() {
    let room = Room::new().await;
    let run = room.request(&[read(), write("x")], &[]);
    room.approve(&run);
    room.until(&run, FlowStatus::PendingApproval).await;
    let ask = room.ask(&run);
    let app = &room.desk.device.app;
    app.lock();
    assert_eq!(code(app.decide(&ask, true, None)), "APP_LOCKED");
    app.unlock(Proof::for_test(Purpose::UnlockApp, Duration::ZERO)).unwrap();
    assert!(app.automation_stop().is_engaged);
    let paused = room.flow(&run);
    assert_eq!((paused.status, paused.code.as_deref()), (FlowStatus::Blocked, Some("paused")));
    let rest = paused.next.unwrap();
    assert_eq!((room.flow(&rest).status, room.flow(&rest).plan.number(1)), (FlowStatus::PendingApproval, 2));
    assert_eq!(code(app.ask_approval(&rest)), "AUTOMATION_PAUSED");
    app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
    assert_eq!(code(app.decide(&ask, true, None)), "APPROVAL_REQUIRED");
    room.nothing_new(1).await;
    room.approve(&rest);
    room.approve(&rest);
    room.until(&rest, FlowStatus::Succeeded).await;
    assert_eq!(room.screen.effects(), [read(), write("x")]);
}

/// Aplikasi yang ditutup lalu dibuka lagi: usulan dan langkah yang menunggu orang masih ada di antreannya.
#[tokio::test]
async fn what_waits_for_a_person_survives_a_restart() {
    let mut room = Room::new().await;
    let proposal = room.request(&[read()], &[]);
    let begun = room.request(&[read(), write("x")], &[]);
    room.approve(&begun);
    room.until(&begun, FlowStatus::PendingApproval).await;
    room.desk.restart();
    room.desk.device.verify_after(0).await;
    let rest = room.flow(&begun).next.expect("sisanya masih menunggu");
    for run in [&proposal, &rest] {
        assert_eq!(room.flow(run).status, FlowStatus::PendingApproval);
    }
    room.desk.device.app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
    room.nothing_new(1).await;
    room.approve(&rest);
    room.approve(&rest);
    room.until(&rest, FlowStatus::Succeeded).await;
    room.approve(&proposal);
    room.until(&proposal, FlowStatus::Succeeded).await;
    assert_eq!(room.screen.effects(), [read(), write("x"), read()]);
}

/// Tombol berhenti ada di layar mana pun, juga saat terkunci dan sebelum masuk.
#[tokio::test]
async fn the_stop_works_in_every_state_of_the_session() {
    let device = Device::new().await;
    device.app.stop_automation().unwrap();
    let room = Room::new().await;
    let app = &room.desk.device.app;
    let before = app.automation_stop();
    app.lock();
    app.stop_automation().unwrap();
    let locked = app.automation_stop();
    assert!(locked.is_engaged && locked.epoch > before.epoch);
    app.sign_out().await.unwrap();
    app.stop_automation().unwrap();
    assert!(app.automation_stop().epoch > locked.epoch);
}

/// AC-34: tanpa bukti kehadiran untuk objek yang sama persis tidak ada yang disetujui.
#[tokio::test]
async fn a_proof_for_something_else_approves_nothing() {
    let room = Room::new().await;
    let app = &room.desk.device.app;
    let run = room.request(&[send()], &[]);
    let ask = room.ask(&run);
    let wrong = [
        None,
        Some(proof(Purpose::AutomationRun)),
        Some(proof(Act::on(Purpose::AutomationRun, "run-lain"))),
        Some(proof(Act::on(Purpose::ExternalSend, &run))),
        Some(proof(Purpose::UnlockApp)),
        Some(Confirmation::Os(Proof::for_test(
            Act::on(Purpose::AutomationRun, &run),
            Duration::from_secs(301),
        ))),
    ];
    for proof in wrong {
        assert_eq!(code(app.decide(&ask, true, proof)), "PRESENCE_REQUIRED");
    }
    room.approve(&run);
    let step = room.ask(&run);
    let for_run = Act::on(Purpose::AutomationRun, &run);
    assert_eq!(
        code(app.decide(&step, true, Some(proof(for_run)))),
        "PRESENCE_REQUIRED",
        "butuh bukti khusus"
    );
    room.nothing_new(0).await;

    let other = Act::on(Purpose::GrantTarget, "target-lain");
    let version = room.board().targets[0].version;
    assert_eq!(code(app.enable_target(&room.target, version, ALL, proof(other)).await), "PRESENCE_REQUIRED");
}

/// AC-33: persetujuan dari sesi yang sudah tidak segar, atau dari orang yang haknya dicabut, tidak menghasilkan efek.
#[tokio::test]
async fn an_approval_dies_with_the_right_or_the_session_that_gave_it() {
    let room = Room::new().await;
    let app = &room.desk.device.app;
    // Kontrolnya belum ada, jadi langkahnya menunggu sementara haknya dicabut.
    room.screen.screen().fields.remove("Judul");
    let run = room.request(&[write("x")], &[]);
    room.approve(&run);
    room.approve(&run);
    room.desk.become_role("operator");
    room.screen.screen().fields.insert("Judul".into(), String::new());
    assert_eq!(room.ended(&run).await.code.as_deref(), Some("approver_not_allowed"));
    assert_eq!(code(app.ask_approval(&run)), "FORBIDDEN");
    room.desk.become_role("owner");

    // Sesinya menua saat langkah yang sudah disetujui masih menunggu kontrolnya.
    room.screen.screen().fields.remove("Judul");
    let run = room.request(&[write("x")], &[]);
    let waiting = room.request(&[write("y")], &[]);
    let ask = room.ask(&waiting);
    room.approve(&run);
    room.approve(&run);
    room.desk.device.esas.answers().userinfo_status = 503;
    assert_eq!(room.desk.device.verify_after(100_000).await, SessionState::OfflineGrace);
    room.screen.screen().fields.insert("Judul".into(), String::new());
    assert_eq!(room.ended(&run).await.code.as_deref(), Some("session_not_fresh"));
    assert_eq!(code(app.decide(&ask, true, ask.proof.clone().map(proof))), "ONLINE_VERIFICATION_REQUIRED");
    room.nothing_new(0).await;
}

/// Yang boleh dilakukan tiap role menurut tabel di docs/06-security.md.
#[tokio::test]
async fn each_role_gets_only_its_own_part_of_automation() {
    let room = Room::new().await;
    let app = &room.desk.device.app;
    let workflow = room.workflow(&[write("x")]);
    let project = room.board().projects[0].id.clone();
    let run = app.request_flow(&workflow, &[], &new_id()).unwrap();
    for (role, may_set_up, may_request, may_approve) in [
        ("viewer", false, false, false),
        ("operator", false, true, false),
        ("reviewer", false, false, true),
        ("admin", true, true, true),
    ] {
        room.desk.become_role(role);
        let word = |may| if may { "diizinkan" } else { "FORBIDDEN" };
        assert_eq!(code(app.create_workflow(&project, "Lain", &new_id())), word(may_set_up), "{role}");
        assert_eq!(code(app.register_app(&editor().id).await), word(may_set_up), "{role}");
        assert_eq!(code(app.running_apps().await), word(may_set_up), "{role}");
        assert_eq!(code(app.request_flow(&workflow, &[], &new_id())), word(may_request), "{role}");
        assert_eq!(code(app.ask_approval(&run)), word(may_approve), "{role}");
    }
}

/// AC-36.
#[tokio::test]
async fn forbidden_apps_are_never_offered_or_controlled() {
    let room = Room::new().await;
    let app = &room.desk.device.app;
    let shown: Vec<_> = app.running_apps().await.unwrap().into_iter().map(|app| app.app.id).collect();
    assert_eq!(shown, ["com.contoh.editor", "com.contoh.aneh"]);
    assert_eq!(code(app.register_app("com.apple.Terminal").await), "TARGET_BLOCKED");
    assert_eq!(code(app.register_app("com.tidak.ada").await), "TARGET_CHANGED");
    room.screen.screen().is_developer_tool = true;
    assert_eq!(app.running_apps().await.unwrap(), []);
    assert_eq!(code(app.register_app("com.contoh.aneh").await), "TARGET_BLOCKED", "alat pengembang");
    room.screen.screen().is_developer_tool = false;
    // Nama yang menyesatkan diganti ID aplikasinya.
    let id = app.register_app("com.contoh.aneh").await.unwrap();
    let board = room.board();
    assert_eq!(board.targets.iter().find(|target| target.id == id).unwrap().name, "com.contoh.aneh");

    // Ditulis langsung ke database, dengan rencana dan digest yang ikut disesuaikan.
    let run = room.request(&[write("x")], &[]);
    room.approve(&run);
    room.sql(&format!(
        "UPDATE automation_targets SET app_identity = 'com.apple.Terminal', grant_version = grant_version + 1 WHERE id = '{}'",
        room.target
    ));
    let workflow = room.workflow(&[write("y")]);
    assert_eq!(code(app.request_flow(&workflow, &[], &new_id())), "TARGET_BLOCKED");
    room.nothing_new(0).await;
}

/// Susunan kontrol hanya dibaca atas permintaan orang, dari aplikasi yang boleh dibaca, dan tercatat.
#[tokio::test]
async fn an_app_is_inspected_only_on_request_and_with_its_grant() {
    let room = Room::new().await;
    let app = &room.desk.device.app;
    assert_eq!(app.inspect_app(&room.target).await.unwrap().controls.len(), 3);
    let recorded = "audit_events WHERE action = 'target.inspect'";
    assert_eq!(room.count(recorded), 1);
    room.screen.screen().signer = Some(Signer::Apple);
    assert_eq!(code(app.inspect_app(&room.target).await), "TARGET_CHANGED");
    room.screen.screen().signer = Some(editor().signer);
    room.screen.screen().screen_permission = Permission::Missing;
    room.screen.screen().permission = Permission::Missing;
    assert_eq!(code(app.inspect_app(&room.target).await), "PERMISSION_REQUIRED");
    room.screen.screen().permission = Permission::Granted;
    let version = room.board().targets[0].version;
    app.disable_target(&room.target, version).unwrap();
    assert_eq!(code(app.inspect_app(&room.target).await), "PERMISSION_REQUIRED");
    assert_eq!(room.count(recorded), 1);
    assert_eq!(room.screen.screen().asked_permission, 0, "dialog OS hanya muncul saat diminta");
}

#[tokio::test]
async fn a_rejected_or_cancelled_run_has_no_effect() {
    let room = Room::new().await;
    let app = &room.desk.device.app;
    let run = room.request(&[write("x")], &[]);
    room.approve(&run);
    app.decide(&room.ask(&run), false, None).unwrap();
    assert_eq!(
        (room.flow(&run).status, room.flow(&run).code.as_deref()),
        (FlowStatus::Cancelled, Some("rejected"))
    );
    let run = room.request(&[write("x")], &[]);
    room.approve(&run);
    app.cancel_flow(&run).unwrap();
    assert_eq!(room.flow(&run).status, FlowStatus::Cancelled);
    room.nothing_new(0).await;

    // Dibatalkan ketika pelaksana sudah mencari kontrolnya.
    room.screen.screen().matches = 0;
    let run = room.request(&[read()], &[]);
    room.approve(&run);
    room.nothing_new(0).await;
    assert_eq!(room.flow(&run).status, FlowStatus::Queued, "masih mencari");
    app.cancel_flow(&run).unwrap();
    room.screen.screen().matches = 1;
    tokio::time::sleep(Duration::from_millis(400)).await;
    room.nothing_new(0).await;
    assert_eq!(room.flow(&run).status, FlowStatus::Cancelled);
}
