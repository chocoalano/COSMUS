//! Pemberitahuan OS dan lencana Dock dari sudut pengguna: hanya jumlah, hanya saat ia tidak melihat COSMUS, dan tidak
//! pernah menjadi jalan untuk menyetujui atau membuka kunci. AC-19, AC-23, AC-35.

mod common;

use std::{sync::atomic::Ordering::SeqCst, time::Duration};

use common::{Backstage, layar::control, until, window::Window};
use cosmus_app_core::{
    Confirmation, Definition, StepDraft, TaskDraft, Terms,
    automation::{ActionKey, FlowStatus},
    new_id,
    rules::Template,
};
use cosmus_approval::{Action, ControlKind};
use cosmus_desktop::Screen;
use cosmus_presence::{Act, Proof, Purpose};
use cosmus_storage_sqlite::{Binding, Workspace};
use gpui::{SystemNotification, SystemNotificationResponse, TestAppContext};

const SECRET: &str = "Pesangon direksi";

/// Ruang kerja dengan satu proyek, dan jendela yang sedang dilihat orangnya.
fn studio(cx: &mut TestAppContext) -> Window<'_> {
    let mut window = Window::open(Backstage::new(), cx);
    window.cx.update(|_, cx| cx.set_app_identity("id.cosmus.uji", "COSMUS"));
    window.sign_in(|_| {});
    window.create("Studio");
    window.back.app.create_project("Kampanye", &new_id()).unwrap();
    window
}

fn storage(window: &Window) -> Workspace {
    let id = window.back.app.opened().unwrap().unwrap().id;
    let binding = Binding { workspace_id: id, issuer: window.back.esas.issuer(), tenant_id: "t-1".into() };
    Workspace::open(&window.back.data, &*window.back.vault, &binding).unwrap()
}

/// Mengerjakan satu tugas sampai hasilnya menunggu tinjauan.
fn result(window: &Window) {
    let app = &window.back.app;
    let opened = app.opened().unwrap().unwrap();
    let draft = TaskDraft {
        title: SECRET,
        instructions: "Satu",
        agent_id: Some(&opened.office.agents[0].id),
        template: Template::Checklist,
        waits_for: &[],
        terms: Terms::default(),
    };
    let before = app.attention().unwrap().waiting.results;
    let task = app.create_task(&opened.board.projects[0].id, &draft, &new_id()).unwrap();
    app.start_task(&task, 1, None, &[], &new_id()).unwrap();
    until("hasilnya siap", || app.attention().unwrap().waiting.results > before);
}

/// Satu run yang menunggu persetujuan.
fn request(window: &Window) -> String {
    let (app, runtime) = (&window.back.app, &window.back.runtime);
    let proof = |act: Act| Confirmation::Os(Proof::for_test(act, Duration::ZERO));
    app.release_automation(proof(Purpose::ReleaseStop.into())).unwrap();
    let target = runtime.block_on(app.register_app(&common::layar::editor().id)).unwrap();
    let act = proof(Act::on(Purpose::GrantTarget, &target));
    runtime.block_on(app.enable_target(&target, 1, ActionKey::PLANNABLE, act)).unwrap();
    let action = Action::SetText { control: control(ControlKind::TextField, "Judul"), value: "tetap".into() };
    let steps = vec![StepDraft::new(target, action)];
    let project = app.opened().unwrap().unwrap().board.projects[0].id.clone();
    let id = app.create_workflow(&project, SECRET, &new_id()).unwrap();
    let version = app.save_workflow(&id, 1, &Definition::new(steps)).unwrap();
    app.activate_workflow(&id, 2, &version).unwrap();
    app.request_flow(&id, &[], &new_id()).unwrap()
}

fn event(storage: &Workspace, run: &str, end: &str) {
    let sql = "INSERT INTO event_journal (subject_type, subject_id, event_type, payload_json, created_at_ms) \
               VALUES ('flow', ?1, 'flow.end', ?2, 9)";
    storage.connection().execute(sql, [run, end]).unwrap();
}

fn shown(window: &mut Window) -> Vec<SystemNotification> {
    window.cx.run_until_parked();
    window.cx.delivered_system_notifications()
}

#[track_caller]
fn wait_for(window: &mut Window, tag: &str, part: &str) {
    until(&format!("pemberitahuan {tag}: {part}"), || {
        shown(window).iter().any(|one| one.tag == tag && one.body.contains(part))
    });
}

fn badge(window: &Window) -> usize {
    window.back.os.badge.load(SeqCst)
}

fn press(window: &mut Window, tag: &str) {
    let response = SystemNotificationResponse { tag: tag.to_owned().into(), action_id: None };
    window.cx.simulate_system_notification_response(response);
    window.cx.run_until_parked();
}

/// Yang sedang dilihat orangnya tidak diberitahukan lagi. Lencananya tetap menunjukkan yang menunggu.
#[gpui::test]
fn nothing_pops_up_while_the_person_is_looking(cx: &mut TestAppContext) {
    let window = studio(cx);
    window.cx.update(|window, _| window.activate_window());
    result(&window);
    until("lencana", || {
        window.cx.run_until_parked();
        badge(&window) == 1
    });
    assert!(window.cx.shown_system_notifications().is_empty());
}

/// Jendela yang ditinggal terbuka tidak berarti ada yang melihatnya.
#[gpui::test]
fn an_open_window_without_anyone_is_not_being_looked_at(cx: &mut TestAppContext) {
    let mut window = studio(cx);
    window.cx.update(|window, _| window.activate_window());
    *window.back.os.idle.lock().unwrap() = Some(Duration::from_secs(90));
    result(&window);
    wait_for(&mut window, "hasil", "1 hasil tugas");
}

/// Jumlahnya saja: tanpa judul, nama aplikasi, atau tombol yang bisa menyetujui.
#[gpui::test]
fn what_happens_behind_another_window_is_told_without_any_content(cx: &mut TestAppContext) {
    let mut window = studio(cx);
    window.cx.deactivate_window();
    let run = request(&window);
    let storage = storage(&window);
    wait_for(&mut window, "keputusan", "1 run otomasi");
    result(&window);
    wait_for(&mut window, "hasil", "1 hasil tugas");
    event(&storage, &run, r#"{"status":"succeeded"}"#);
    wait_for(&mut window, "hasil", "1 run otomasi selesai");
    event(&storage, &run, r#"{"status":"failed","code":"app_gone"}"#);
    wait_for(&mut window, "gagal", "1 pekerjaan");
    assert_eq!(badge(&window), 2);
    for one in window.cx.shown_system_notifications() {
        let text = format!("{one:?}");
        assert!(one.actions.is_empty(), "{text}");
        for hidden in [SECRET, "Editor", "Judul", "Kampanye"] {
            assert!(!text.contains(hidden), "{hidden} terlihat di {text}");
        }
    }
    assert_eq!(window.back.os.beeps.load(SeqCst), 0, "suaranya mati secara bawaan");

    // Kembali ke jendelanya berarti sudah tahu.
    window.cx.update(|window, _| window.activate_window());
    until("ditarik", || shown(&mut window).is_empty());
    assert_eq!(badge(&window), 2, "yang menunggu tetap menunggu");
}

/// Terkunci pun pemberitahuannya datang. Menekannya hanya membawa ke halamannya, sesudah orangnya membuka kunci.
#[gpui::test]
fn behind_the_lock_a_notice_opens_nothing_by_itself(cx: &mut TestAppContext) {
    let mut window = studio(cx);
    let (run, storage) = (request(&window), storage(&window));
    window.click("kunci");
    window.wait(Screen::Locked);
    window.wait_for("1 menunggu keputusan");
    event(&storage, &run, r#"{"status":"needs_confirmation"}"#);
    wait_for(&mut window, "keputusan", "1 run otomasi");
    window.back.os.refuses.store(true, SeqCst);
    press(&mut window, "keputusan");
    assert_eq!(window.screen(), Screen::Locked);
    assert!(window.back.os.asked.lock().unwrap().is_empty(), "tidak meminta verifikasi sendiri");
    window.assert_hidden(SECRET);

    window.back.os.refuses.store(false, SeqCst);
    window.click("buka-kunci");
    window.wait(Screen::Workflows);
    let flows = window.back.app.opened().unwrap().unwrap().board.flows.clone();
    assert_eq!(flows[0].status, FlowStatus::PendingApproval, "menekannya bukan persetujuan");
}

#[gpui::test]
fn a_notice_leads_to_the_page_it_is_about(cx: &mut TestAppContext) {
    let mut window = studio(cx);
    for (tag, screen) in
        [("hasil", Screen::Tasks), ("gagal", Screen::History), ("keputusan", Screen::Workflows)]
    {
        press(&mut window, tag);
        window.wait(screen);
    }
    press(&mut window, "tag-lain");
    assert_eq!(window.screen(), Screen::Workflows);
}

/// Yang dijawab di tempat lain tidak lagi diminta.
#[gpui::test]
fn an_answered_request_is_withdrawn(cx: &mut TestAppContext) {
    let mut window = studio(cx);
    window.cx.deactivate_window();
    let run = request(&window);
    wait_for(&mut window, "keputusan", "1 run otomasi");
    window.back.app.cancel_flow(&run).unwrap();
    until("ditarik", || shown(&mut window).iter().all(|one| one.tag != "keputusan"));
    assert_eq!(badge(&window), 0);
}

/// Mematikannya menghapus lencana dan pemberitahuan yang masih tampil. Suara hanya ada bila dipilih.
#[gpui::test]
fn the_person_chooses_notices_and_sound(cx: &mut TestAppContext) {
    let mut window = studio(cx);
    window.click("menu-pengaturan");
    window.click("suara-pemberitahuan");
    window.settle();
    assert!(window.back.app.device_settings().unwrap().notify_sound);
    window.cx.deactivate_window();
    result(&window);
    wait_for(&mut window, "hasil", "1 hasil tugas");
    assert_eq!(window.back.os.beeps.load(SeqCst), 1);
    result(&window);
    wait_for(&mut window, "hasil", "2 hasil tugas");
    assert_eq!(window.back.os.beeps.load(SeqCst), 2);

    window.click("pemberitahuan");
    window.settle();
    assert!(!window.back.app.device_settings().unwrap().notifies);
    until("bersih", || shown(&mut window).is_empty() && badge(&window) == 0);
    result(&window);
    std::thread::sleep(Duration::from_millis(1_200));
    assert!(shown(&mut window).is_empty());
    assert_eq!((badge(&window), window.back.os.beeps.load(SeqCst)), (0, 2));
    assert!(!window.has("suara-pemberitahuan"));
}

/// Contohnya dikirim hanya saat diminta, sehingga dialog izin macOS muncul ketika orangnya siap.
#[gpui::test]
fn a_sample_is_sent_only_when_asked(cx: &mut TestAppContext) {
    let mut window = studio(cx);
    window.click("menu-pengaturan");
    assert!(window.cx.shown_system_notifications().is_empty());
    window.click("contoh-pemberitahuan");
    wait_for(&mut window, "contoh", "berfungsi");
}

/// Keluar menutup ruang kerjanya, jadi tidak ada lagi yang dihitung.
#[gpui::test]
fn signing_out_clears_the_badge(cx: &mut TestAppContext) {
    let window = studio(cx);
    result(&window);
    until("lencana", || {
        window.cx.run_until_parked();
        badge(&window) == 1
    });
    window.back.app.close_workspace();
    until("lencana hilang", || {
        window.cx.run_until_parked();
        badge(&window) == 0
    });
}
