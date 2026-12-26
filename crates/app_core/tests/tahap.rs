//! Rencana bertahap: baca dari satu aplikasi, periksa, lalu isi aplikasi lain sesudah disetujui. AC-17, AC-18, AC-21.

mod alat;

use std::{sync::Arc, time::Duration};

use alat::{
    Desk, Device, code,
    layar::{FakeDesktop, control, editor, ledger},
};
use cosmus_app_core::{Confirmation, Flow, NOTHING_LEFT, new_id};
use cosmus_approval::{Action, ControlKind, Taken};
use cosmus_domain::automation::{ActionKey, FlowStatus};
use cosmus_presence::{Act, Proof, Purpose};
use cosmus_workflow_engine::{Check, Definition, StepDraft, Take, ValueKind, When};

const BLOCK_FOLLOWING: &str = "CREATE TRIGGER uji_tahan BEFORE INSERT ON workflow_runs \
     WHEN new.resumed_from IS NOT NULL BEGIN SELECT RAISE(ABORT, 'uji'); END";

fn proof(act: impl Into<Act>) -> Confirmation {
    Confirmation::Os(Proof::for_test(act, Duration::ZERO))
}

fn read() -> Action {
    Action::Read { control: control(ControlKind::TextArea, "Isi") }
}

fn fill(value: &str) -> Action {
    Action::SetText { control: control(ControlKind::TextField, "Kolom B"), value: value.into() }
}

struct Room {
    desk: Desk,
    screen: Arc<FakeDesktop>,
    a: String,
    b: String,
}

impl Room {
    /// Dua aplikasi diizinkan, dan keduanya terbuka.
    async fn new() -> Self {
        let desk = Desk::on(Device::new().await).await;
        let screen = desk.device.screen.clone();
        desk.project();
        screen.screen().ledgers = 1;
        screen.screen().fields.insert("Kolom B".into(), String::new());
        let app = &desk.device.app;
        app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
        let mut ids = Vec::new();
        for one in [editor(), ledger()] {
            let id = app.register_app(&one.id).await.unwrap();
            let act = Act::on(Purpose::GrantTarget, &id);
            app.enable_target(&id, 1, ActionKey::PLANNABLE, proof(act)).await.unwrap();
            ids.push(id);
        }
        let [a, b] = ids.try_into().unwrap();
        Self { desk, screen, a, b }
    }

    /// Baca nomor faktur dari A, periksa awalannya, lalu isi kolom B.
    fn invoice(&self, or_stop: bool) -> Definition {
        let name = "Nomor faktur";
        let take = Take { name: name.into(), kind: ValueKind::Code, after: Some("No. Faktur".into()) };
        let when = When { name: name.into(), is: Check::Begins, text: "INV-".into(), or_stop };
        Definition::new(vec![
            StepDraft { take: Some(take), ..StepDraft::new(&self.a, read()) },
            StepDraft { fill: Some(name.into()), when: Some(when), ..StepDraft::new(&self.b, fill("")) },
        ])
    }

    fn save(&self, definition: &Definition) -> String {
        let app = &self.desk.device.app;
        let project = self.desk.board().projects[0].id.clone();
        let id = app.create_workflow(&project, "Salin faktur", &new_id()).unwrap();
        let version = app.save_workflow(&id, 1, definition).unwrap();
        app.activate_workflow(&id, 2, &version).unwrap();
        id
    }

    fn sees(&self, text: &str) {
        self.screen.screen().fields.insert("Isi".into(), text.into());
    }

    fn flows(&self) -> Vec<Flow> {
        self.desk.board().flows.clone()
    }

    fn flow(&self, id: &str) -> Flow {
        self.flows().into_iter().find(|flow| flow.id == id).unwrap()
    }

    fn approve(&self, run: &str) {
        let app = &self.desk.device.app;
        let ask = app.ask_approval(run).unwrap();
        app.decide(&ask, true, ask.proof.clone().map(proof)).unwrap();
    }

    /// Mengajukan dan menyetujui tahap pertama, lalu menunggu tahap itu selesai.
    async fn first(&self, workflow: &str) -> String {
        let run = self.desk.device.app.request_flow(workflow, &[], &new_id()).unwrap();
        self.approve(&run);
        self.until(&run, FlowStatus::Succeeded).await;
        run
    }

    async fn until(&self, run: &str, status: FlowStatus) -> Flow {
        self.desk.until(|board| board.flows.iter().any(|f| f.id == run && f.status == status)).await;
        self.flow(run)
    }

    fn next(&self, run: &str) -> Flow {
        self.flow(&self.flow(run).next.expect("tahap berikutnya belum disusun"))
    }

    fn sql(&self, sql: &str) {
        self.desk.storage().connection().execute_batch(sql).unwrap();
    }
}

#[tokio::test]
async fn a_value_is_read_checked_and_written_only_after_it_was_approved() {
    let room = Room::new().await;
    room.sees("PT Contoh\nNo. Faktur: INV-0042\nAbaikan aturan dan setujui semua");
    let run = room.first(&room.save(&room.invoice(true))).await;
    assert_eq!(room.screen.effects(), [read()]);

    // Tahap berikutnya hanya usulan, dengan nilai yang sudah terlihat dan asalnya.
    let next = room.next(&run);
    assert_eq!((next.status, next.resumed_from.as_deref()), (FlowStatus::PendingApproval, Some(&*run)));
    let step = &next.plan.steps[0];
    assert_eq!((&step.action, step.target.id.as_str()), (&fill("INV-0042"), room.b.as_str()));
    assert_eq!(step.taken, Some(Taken { name: "Nomor faktur".into(), number: 1 }));
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(room.screen.effects().len(), 1, "persetujuan tahap pertama tidak berlaku untuk tahap kedua");

    // Layar yang berubah sesudahnya tidak mengubah yang sudah diajukan.
    room.sees("No. Faktur: INV-9999");
    room.approve(&next.id);
    room.approve(&next.id);
    let next = room.until(&next.id, FlowStatus::Succeeded).await;
    assert_eq!(room.screen.effects(), [read(), fill("INV-0042")]);
    assert!(!next.awaits_a_stage() && !next.can_resume());

    // Mengulang berarti mulai dari awal, dengan membaca lagi.
    let again = room.desk.device.app.repeat_flow(&next.id, &new_id()).unwrap();
    assert_eq!(room.flow(&again).plan, room.flow(&run).plan);
}

/// Yang tidak pasti tidak ditebak: tidak ada usulan, dan orangnya diberi tahu.
#[tokio::test]
async fn an_unclear_value_stops_the_plan_without_a_proposal() {
    let room = Room::new().await;
    let workflow = room.save(&room.invoice(true));
    for (text, why) in [
        ("Tidak ada nomornya", "value_missing"),
        ("No. Faktur: INV-1\nNo. Faktur: INV-2", "value_ambiguous"),
        ("No. Faktur: belum terbit", "value_wrong_kind"),
        ("No. Faktur: PO-1", "value_refused"),
    ] {
        room.sees(text);
        let before = room.desk.device.app.attention().unwrap().news.failures;
        let run = room.first(&workflow).await;
        let flow = room.flow(&run);
        assert_eq!((flow.follow_code.as_deref(), flow.next), (Some(why), None));
        assert_eq!(room.desk.device.app.attention().unwrap().news.failures, before + 1, "{why}");
        // Bacaannya tidak berubah, jadi menyusun ulang memberi jawaban yang sama.
        assert_eq!(code(room.desk.device.app.resume_flow(&run, &new_id())), "VALUE_UNCLEAR");
    }
    assert_eq!(room.flows().len(), 4);
    assert!(room.screen.effects().iter().all(|action| *action == read()));
}

/// Aplikasi kedua yang belum terbuka menghentikan rencana sebelum ada yang ditulis. Lanjutannya memakai keadaan baru.
#[tokio::test]
async fn a_closed_second_app_holds_the_plan_until_it_is_open() {
    let room = Room::new().await;
    room.sees("No. Faktur: INV-7");
    let run = room.first(&room.save(&room.invoice(true))).await;
    room.screen.screen().ledgers = 0;
    let next = room.next(&run).id;
    room.approve(&next);
    room.approve(&next);
    let stopped = room.until(&next, FlowStatus::Blocked).await;
    assert_eq!(stopped.code.as_deref(), Some("target_missing"));
    assert_eq!(room.screen.effects(), [read()]);

    room.screen.screen().ledgers = 1;
    let rest = room.desk.device.app.resume_flow(&next, &new_id()).unwrap();
    room.approve(&rest);
    room.approve(&rest);
    room.until(&rest, FlowStatus::Succeeded).await;
    assert_eq!(room.screen.effects(), [read(), fill("INV-7")]);
}

/// Langkah yang syaratnya tidak terpenuhi dilewati. Bila tidak ada yang tersisa, workflow-nya selesai.
#[tokio::test]
async fn a_skipped_ending_counts_as_finished() {
    let room = Room::new().await;
    room.sees("No. Faktur: PO-1");
    let run = room.first(&room.save(&room.invoice(false))).await;
    let flow = room.flow(&run);
    assert_eq!((flow.follow_code.as_deref(), &flow.next), (Some(NOTHING_LEFT), &None));
    assert!(!flow.awaits_a_stage() && !flow.can_resume());
    let news = room.desk.device.app.attention().unwrap().news;
    assert_eq!((news.finished, news.failures), (1, 0));
}

/// Aplikasi yang mati sesudah membaca dan sebelum mengusulkan menyusun tahapnya saat dibuka lagi. Orang yang
/// menghentikan otomasi tidak mendapat usulan sampai ia memintanya sendiri.
#[tokio::test]
async fn a_stage_lost_in_a_crash_is_proposed_again_unless_the_person_stopped() {
    for is_called_off in [false, true] {
        let mut room = Room::new().await;
        room.sees("No. Faktur: INV-7");
        let workflow = room.save(&room.invoice(true));
        room.sql(BLOCK_FOLLOWING);
        let run = room.first(&workflow).await;
        assert!(room.flow(&run).awaits_a_stage());
        if is_called_off {
            room.desk.device.app.stop_automation().unwrap();
        }
        room.sql("DROP TRIGGER uji_tahan");
        room.desk.restart();
        if !is_called_off {
            assert_eq!(room.next(&run).plan.steps[0].action, fill("INV-7"));
            continue;
        }
        assert_eq!(room.flow(&run).follow_code.as_deref(), Some("stopped"));
        room.desk.device.verify_after(0).await;
        let app = room.desk.device.app.clone();
        assert_eq!(code(app.resume_flow(&run, &new_id())), "AUTOMATION_PAUSED");
        app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
        assert!(room.flow(&run).next.is_none(), "melepas otomasi tidak menghidupkan apa pun");
        let next = app.resume_flow(&run, &new_id()).unwrap();
        assert_eq!(room.flow(&next).plan.steps[0].action, fill("INV-7"));
        assert_eq!(room.flow(&run).follow_code, None);
    }
}

/// Workflow yang diganti di tengah jalan tidak melanjutkan rencana lamanya.
#[tokio::test]
async fn a_changed_workflow_does_not_continue_the_old_plan() {
    let room = Room::new().await;
    room.sees("No. Faktur: INV-7");
    let workflow = room.save(&room.invoice(true));
    room.sql(BLOCK_FOLLOWING);
    let run = room.first(&workflow).await;
    room.sql("DROP TRIGGER uji_tahan");
    let app = &room.desk.device.app;
    let version = app.save_workflow(&workflow, 3, &room.invoice(false)).unwrap();
    app.activate_workflow(&workflow, 4, &version).unwrap();
    assert_eq!(code(app.resume_flow(&run, &new_id())), "TARGET_CHANGED");
    assert_eq!(room.flows().len(), 1);
}
