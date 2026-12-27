//! Workflow aplikasi perangkat dari sudut pengguna, dengan desktop tiruan yang mencatat setiap efek. AC-17, AC-18,
//! AC-23, AC-32, AC-34, AC-38.

mod common;

use std::{sync::Arc, sync::atomic::Ordering::SeqCst, time::Duration};

use common::{Backstage, layar::control, until, window::Window};
use cosmus_app_core::{Board, Definition, Flow, Reader, StepDraft, new_id};
use cosmus_approval::{Action, Around, ControlKind, Expect, Frame};
use cosmus_desktop::Screen;
use cosmus_domain::automation::{ActionKey, FlowStatus, Purpose};
use cosmus_platform_bridge::{Outcome, Permission};
use cosmus_presence::Act;
use cosmus_storage_sqlite::{Binding, Registry, Workspace};
use gpui::{
    ClipboardItem, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, MouseDownEvent, MouseUpEvent,
    ScrollDelta, ScrollEvent, TestAppContext, point, px, size,
};

const BLINK: Duration = Duration::from_millis(799);
const LONG_NAME: &str = "Raden Mas Aryasatya Kusumawardhana Notonegoro";

fn board(window: &Window) -> Arc<Board> {
    window.back.app.opened().unwrap().unwrap().board
}

fn asked(window: &Window) -> Vec<Act> {
    window.back.os.asked.lock().unwrap().clone()
}

fn wait(window: &mut Window, time: Duration) {
    window.cx.executor().advance_clock(time);
    window.cx.run_until_parked();
}

fn storage(window: &Window) -> Workspace {
    let id = window.back.app.opened().unwrap().unwrap().id;
    let binding = Binding { workspace_id: id, issuer: window.back.esas.issuer(), tenant_id: "t-1".into() };
    Workspace::open(&window.back.data, &*window.back.vault, &binding).unwrap()
}

/// Halaman Workflow di ruang kerja baru dengan satu proyek. Otomasi masih berhenti.
fn workflows(cx: &mut TestAppContext) -> Window<'_> {
    let mut window = Window::open(Backstage::new(), cx);
    window.sign_in(|answers| answers.userinfo["name"] = LONG_NAME.into());
    window.create("Studio");
    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    window.fill("nama-proyek", "Kampanye");
    window.click("buat-proyek");
    window.wait_for("Belum ada tugas");
    window.click("ke-workflow");
    window.wait(Screen::Workflows);
    window
}

/// Otomasi dilepas dan Editor kerja diizinkan untuk semua aksinya.
fn permitted(cx: &mut TestAppContext) -> Window<'_> {
    let mut window = workflows(cx);
    window.click("lepas-otomasi");
    window.wait_for("Otomasi siap");
    window.click("cari-aplikasi");
    window.click("daftarkan-0");
    // Tiga yang pertama sudah dipilihkan.
    let chosen = [ActionKey::Read, ActionKey::ScreenRead, ActionKey::ScreenScroll];
    for key in ActionKey::PLANNABLE.iter().filter(|key| !chosen.contains(key)) {
        window.click(format!("aksi-{}", key.as_str()).leak());
    }
    window.click("izinkan-aplikasi");
    window.wait_for("Editor kerja diizinkan");
    window
}

fn write(value: &str) -> Action {
    Action::SetText { control: control(ControlKind::TextField, "Judul"), value: value.into() }
}

fn read() -> Action {
    Action::Read { control: control(ControlKind::TextArea, "Isi") }
}

fn press(expect: Option<Expect>) -> Action {
    Action::Invoke { control: control(ControlKind::Button, "Kirim"), expect }
}

/// Workflow aktif yang disimpan langsung, lalu dipilih di layar.
fn workflow(window: &mut Window, actions: &[Action]) {
    let (app, board) = (window.back.app.clone(), board(window));
    let target_id = &board.targets[0].id;
    let step = |action: &Action| StepDraft {
        ask: matches!(action, Action::SetText { value, .. } if value.is_empty())
            .then(|| "Judul laporannya apa?".into()),
        ..StepDraft::new(target_id.clone(), action.clone())
    };
    let definition = Definition::new(actions.iter().map(step).collect());
    let id = app.create_workflow(&board.projects[0].id, "Isi laporan", &new_id()).unwrap();
    let version = app.save_workflow(&id, 1, &definition).unwrap();
    app.activate_workflow(&id, 2, &version).unwrap();
    window.wait_for("Aktif: versi 1");
    window.click("workflow-0");
}

/// Satu run yang sheet rencananya sedang terbuka.
fn asking<'a>(actions: &[Action], cx: &'a mut TestAppContext) -> Window<'a> {
    let mut window = permitted(cx);
    workflow(&mut window, actions);
    window.click("ajukan");
    window.click("tinjau");
    window.wait_for("Risiko");
    window
}

/// Menunggu jedanya, lalu menyetujui yang tampil.
fn approve(window: &mut Window) {
    until("tombol setuju", || window.has("setujui"));
    wait(window, Duration::from_millis(800));
    window.click("setujui");
    window.settle();
}

fn flow(window: &Window) -> Flow {
    board(window).flows[0].clone()
}

fn flow_is(window: &mut Window, status: FlowStatus) {
    until(&format!("run menjadi {status:?}"), || {
        window.cx.run_until_parked();
        flow(window).status == status
    });
    window.settle();
}

/// Memberi pelaksana kesempatan untuk berbuat salah.
fn effects(window: &mut Window, expected: &[Action]) {
    window.settle();
    std::thread::sleep(Duration::from_millis(80));
    window.cx.run_until_parked();
    assert_eq!(window.back.screen.effects(), expected);
}

// Penghentian

/// AC-38: tombolnya ada di semua layar, bekerja saat itu juga, dan melepasnya membutuhkan orangnya.
#[gpui::test]
fn the_stop_is_always_in_reach_and_only_a_present_person_releases_it(cx: &mut TestAppContext) {
    let mut window = workflows(cx);
    window.wait_for("Dari aplikasi mana pun, hentikan otomasi dengan ⌃⌥⌘.");
    window.wait_for("Otomasi berhenti");
    window.back.os.refuses.store(true, SeqCst);
    window.click("lepas-otomasi");
    window.wait_for("Verifikasi dibatalkan atau gagal");
    assert!(window.back.app.automation_stop().is_engaged);
    window.back.os.refuses.store(false, SeqCst);
    window.click("lepas-otomasi");
    window.wait_for("Otomasi siap");
    assert_eq!(asked(&window).last(), Some(&Purpose::ReleaseStop.into()));

    for page in ["menu-kantor", "menu-tugas", "menu-pengetahuan", "menu-pemakaian", "menu-pengaturan"] {
        window.click(page);
        window.settle();
        assert!(window.has("hentikan-otomasi"), "{page}");
    }
    window.click("hentikan-otomasi");
    window.wait_for("Otomasi berhenti");
    assert!(window.back.app.automation_stop().is_engaged);

    window.click("menu-tugas");
    window.click("ke-workflow");
    window.click("lepas-otomasi");
    window.wait_for("Otomasi siap");
    window.press(if cfg!(target_os = "macos") { "cmd-." } else { "ctrl-." });
    window.wait_for("Otomasi berhenti");
    assert!(window.back.app.automation_stop().is_engaged);
}

/// Sesudah berhenti, tombol penggantinya berada di tempat yang sama. Klik kedua yang tergesa tidak boleh memintanya
/// berjalan lagi.
#[gpui::test]
fn a_hurried_second_click_never_asks_to_run_again(cx: &mut TestAppContext) {
    let mut window = workflows(cx);
    window.click("lepas-otomasi");
    window.wait_for("Otomasi siap");
    let before = asked(&window).len();
    window.double_click("hentikan-otomasi");
    window.wait_for("Otomasi berhenti");
    window.settle();
    assert!(window.back.app.automation_stop().is_engaged);
    assert_eq!(asked(&window).len(), before, "tidak ada permintaan izin berjalan");
    // Satu klik yang sengaja tetap memintanya.
    window.click("izinkan-berjalan");
    window.wait_for("Otomasi siap");
    assert_eq!(asked(&window).last(), Some(&Purpose::ReleaseStop.into()));
}

/// Kunci menghentikan sementara. Orang yang menghentikan tidak disamakan dengan itu.
#[gpui::test]
fn a_lock_is_not_called_a_stop_by_the_person(cx: &mut TestAppContext) {
    let mut window = workflows(cx);
    window.wait_for("Otomasi berhenti sementara, karena COSMUS baru dibuka atau baru terkunci.");
    window.click("lepas-otomasi");
    window.wait_for("Otomasi siap");
    window.click("hentikan-otomasi");
    window.wait_for("Otomasi dihentikan. Selama berhenti,");
    window.assert_hidden("berhenti sementara");
}

/// "Otomasi siap" hanya tampil setelah semua izin ada dan pembaca layarnya terbukti bekerja.
#[gpui::test]
fn ready_means_the_reader_was_proven(cx: &mut TestAppContext) {
    let mut window = workflows(cx);
    window.click("lepas-otomasi");
    window.wait_for("Otomasi siap");
    let screen = window.back.screen.clone();
    assert!(screen.screen().reader_checks > 0);

    screen.screen().screen_permission = Permission::Missing;
    window.wait_for("Siap tanpa layar");
    // Bukti lamanya gugur saat pemantau melihat izinnya hilang, sesudah layarnya berubah.
    until("bukti lama gugur", || window.back.app.readiness().reader != Reader::Works);
    screen.screen().is_unreadable = true;
    screen.screen().screen_permission = Permission::Granted;
    window.wait_for("Pembaca layar gagal");
    window.wait_for("tidak lolos pemeriksaan");
    window.assert_hidden("Otomasi siap");

    // Dengan pengenal cadangan, membaca tetap bisa. Itu tidak disebut siap sepenuhnya.
    screen.screen().is_unreadable = false;
    screen.screen().is_rough = true;
    window.click("periksa-pembaca");
    window.wait_for("Siap membaca saja");
    window.wait_for("Kosongkan ruangnya, lalu buka ulang COSMUS.");
    window.assert_hidden("Otomasi siap");

    screen.screen().is_rough = false;
    window.click("periksa-pembaca");
    window.wait_for("Otomasi siap");
    window.assert_hidden("tidak lolos pemeriksaan");

    screen.screen().input_permission = Permission::Missing;
    window.wait_for("Izin otomasi kurang");
    window.wait_for("belum mengizinkan COSMUS mengirim klik dan ketikan");
    screen.screen().permission = Permission::Missing;
    window.wait_for("belum mendapat izin Aksesibilitas");
    window.wait_for("Izin otomasi kurang");
}

/// Tombolnya tetap berpengaruh walaupun tidak ada yang bisa ditulis, dan layarnya mengatakan apa adanya.
#[gpui::test]
fn a_stop_that_cannot_be_stored_still_stops(cx: &mut TestAppContext) {
    let mut window = asking(&[write("x")], cx);
    let registry = Registry::open(&window.back.data, &*window.back.vault).unwrap();
    let full = "CREATE TRIGGER penuh BEFORE UPDATE ON automation_kill_switch BEGIN SELECT RAISE(ABORT, 'penuh'); END";
    registry.connection().execute_batch(full).unwrap();
    window.click("hentikan-otomasi");
    window.wait_for("Otomasi berhenti");
    window.wait_for("Otomasi sudah berhenti, tetapi catatannya belum bisa disimpan.");
    assert!(window.back.app.automation_stop().is_engaged);
    assert!(!window.has("setujui"), "sheet yang terbuka ikut hilang");
}

/// Saat menunggu browser pun otomasi bisa dihentikan.
#[gpui::test]
fn the_stop_is_on_the_screens_without_a_header_too(cx: &mut TestAppContext) {
    let mut window = workflows(cx);
    window.click("lepas-otomasi");
    window.wait_for("Otomasi siap");
    window.back.os.can_confirm.store(false, SeqCst);
    window.click("menu-pengaturan");
    window.click("izin-cloud");
    window.wait(Screen::Browser);
    window.click("hentikan-otomasi");
    until("otomasi berhenti", || window.back.app.automation_stop().is_engaged);
    window.click("batal");
    window.click("kunci");
    window.wait(Screen::Locked);
    window.wait_for("Berhenti");
}

#[gpui::test]
fn without_os_verification_the_browser_releases_the_stop(cx: &mut TestAppContext) {
    let mut window = workflows(cx);
    window.back.os.can_confirm.store(false, SeqCst);
    window.click("lepas-otomasi");
    window.finish_login(|_| {});
    window.wait(Screen::Workflows);
    window.wait_for("Otomasi siap");
    assert!(!window.back.app.automation_stop().is_engaged);
}

// Aplikasi

/// AC-32: aplikasi terdaftar dalam keadaan mati, dan hanya aksi yang dipilih yang diizinkan.
#[gpui::test]
fn an_app_starts_without_any_right_and_gets_only_what_was_chosen(cx: &mut TestAppContext) {
    let mut window = workflows(cx);
    window.wait_for("Belum ada aplikasi");
    window.click("cari-aplikasi");
    window.wait_for("Editor kerja");
    window.wait_for("com.contoh.editor");
    window.wait_for("Editor[U+202E]palsu");
    window.assert_hidden("com.apple.Terminal");
    window.click("daftarkan-0");
    window.wait_for("Belum diizinkan");
    window.wait_for("Tim pengembang ABCDE12345");
    assert!(!board(&window).targets[0].is_enabled);
    window.click("aksi-ui.set_text");
    window.back.os.refuses.store(true, SeqCst);
    window.click("izinkan-aplikasi");
    window.wait_for("Verifikasi dibatalkan atau gagal");
    assert!(!board(&window).targets[0].is_enabled);
    window.back.os.refuses.store(false, SeqCst);
    window.click("izinkan-aplikasi");
    window.wait_for("Editor kerja diizinkan");
    let target = board(&window).targets[0].clone();
    let allowed = vec![ActionKey::Read, ActionKey::SetText, ActionKey::ScreenRead, ActionKey::ScreenScroll];
    assert_eq!((target.is_enabled, target.allowed), (true, allowed));
    assert!(!target.reads_on_request, "selain aplikasi percakapan, Langsung baca dipilih orangnya");
    assert_eq!(asked(&window).last(), Some(&Act::on(Purpose::GrantTarget, &target.id)));

    window.click("cabut-aplikasi");
    window.wait_for("Belum diizinkan");
    assert!(!board(&window).targets[0].is_enabled);
}

#[gpui::test]
fn without_os_verification_the_browser_permits_an_app(cx: &mut TestAppContext) {
    let mut window = workflows(cx);
    window.click("cari-aplikasi");
    window.click("daftarkan-0");
    window.wait_for("Belum diizinkan");
    window.back.os.can_confirm.store(false, SeqCst);
    window.click("izinkan-aplikasi");
    window.finish_login(|_| {});
    window.wait(Screen::Workflows);
    window.wait_for("Editor kerja diizinkan");
    assert!(board(&window).targets[0].is_enabled);
}

/// AC-23: izin OS diminta hanya saat tombolnya ditekan.
#[gpui::test]
fn the_os_permission_is_explained_and_requested_only_on_demand(cx: &mut TestAppContext) {
    let mut window = workflows(cx);
    window.assert_hidden("izin Aksesibilitas");
    window.back.screen.screen().permission = Permission::Missing;
    window.wait_for("izin Aksesibilitas");
    assert_eq!(window.back.screen.screen().asked_permission, 0);
    window.click("minta-izin");
    window.settle();
    assert_eq!(window.back.screen.screen().asked_permission, 1);
}

// Menyusun workflow

/// AC-18, AC-32: disusun dari kontrol yang terdaftar, ditinjau tanpa efek, dan baru berlaku sesudah diaktifkan.
#[gpui::test]
fn a_workflow_is_composed_reviewed_and_activated_without_any_effect(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    window.click("workflow-baru");
    window.fill("nama-workflow", "Isi laporan");
    window.click("buat-workflow");
    window.wait_for("Susun langkah");

    window.click("pilih-aplikasi-0");
    window.click("pilih-aksi-ui.read");
    window.wait_for("Periksa aplikasi");
    window.click("periksa-aplikasi");
    window.click("kontrol-0");
    window.click("tambah-langkah");
    window.wait_for("Membaca Isi di Editor kerja");

    window.click("pilih-aksi-ui.set_text");
    // Tombol tidak bisa diisi, jadi tidak ditawarkan.
    assert!(!window.has("kontrol-2"));
    window.click("kontrol-1");
    window.fill("isi-langkah", "Laporan mingguan");
    window.click("tambah-langkah");
    window.wait_for("Mengisi kolom Judul di Editor kerja");
    window.wait_for("Laporan mingguan");

    window.click("pilih-aksi-ui.invoke");
    window.click("kontrol-0");
    window.wait_for("selalu berakhir Perlu verifikasi");
    window.click("tambah-langkah");
    window.wait_for("Menekan tombol Kirim di Editor kerja");
    window.wait_for("Bisa mengirim ke luar perangkat");
    window.click("simpan-versi");
    window.wait_for("Versi 1 belum aktif");
    window.assert_hidden("belum ditinjau");
    let workflow = board(&window).workflows[0].clone();
    assert!(workflow.active.is_none());
    assert!(!window.has("ajukan"), "versi yang belum ditinjau tidak bisa dijalankan");
    window.click("aktifkan");
    window.wait_for("Aktif: versi 1");
    let actions = Definition::read(&board(&window).workflows[0].active.as_ref().unwrap().definition).unwrap();
    let actions: Vec<_> = actions.steps.into_iter().map(|step| step.action).collect();
    assert_eq!(actions, [read(), write("Laporan mingguan"), press(None)]);

    // Versi berikutnya memperlihatkan bedanya sebelum aktif.
    window.click("ubah-langkah");
    window.click("hapus-langkah-2");
    window.click("naik-1");
    window.click("simpan-versi");
    window.wait_for("Versi 2 belum aktif");
    window.wait_for("Dihapus");
    window.wait_for("Baru");
    window.wait_for("Aktif: versi 1");
    window.click("aktifkan");
    window.wait_for("Aktif: versi 2");
    effects(&mut window, &[]);
    assert_eq!(board(&window).flows.len(), 0);
}

#[gpui::test]
fn a_button_can_name_the_text_that_proves_it_worked(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    window.click("workflow-baru");
    window.fill("nama-workflow", "Kirim laporan");
    window.click("buat-workflow");
    window.click("pilih-aplikasi-0");
    window.click("pilih-aksi-ui.invoke");
    window.click("periksa-aplikasi");
    window.click("kontrol-0");
    window.click("tanda-1");
    window.fill("teks-tanda", "Terkirim");
    window.click("tambah-langkah");
    window.wait_for("Selesai bila Judul berisi");
    window.click("pilih-aksi-ui.set_text");
    window.click("kontrol-1");
    window.click("tanyakan");
    window.fill("pertanyaan", "Judul laporannya apa?");
    window.click("tambah-langkah");
    window.wait_for("Ditanyakan setiap kali");
    window.click("simpan-versi");
    window.wait_for("Versi 1 belum aktif");
    let latest = board(&window).workflows[0].latest.clone().unwrap();
    let steps = Definition::read(&latest.definition).unwrap().steps;
    let expect = Expect { control: control(ControlKind::TextField, "Judul"), text: "Terkirim".into() };
    assert_eq!(steps[0].action, press(Some(expect)));
    assert_eq!((&steps[1].action, steps[1].ask.as_deref()), (&write(""), Some("Judul laporannya apa?")));
}

/// AC-18: usulan yang bukan tulisan orang diberi label, dan tidak aktif sendiri.
#[gpui::test]
fn a_version_from_elsewhere_is_labelled_until_someone_activates_it(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    workflow(&mut window, &[read()]);
    let sql = "INSERT INTO workflow_versions (id, workflow_id, version_number, created_by, authored_via, \
               definition_json, definition_digest, created_at_ms) SELECT 'usulan', workflow_id, 2, created_by, \
               'model_suggestion', definition_json, definition_digest, created_at_ms FROM workflow_versions;";
    storage(&window).connection().execute_batch(sql).unwrap();
    window.click("menu-kantor");
    window.leave();
    window.click("buka-0");
    window.wait(Screen::Workspace);
    window.click("menu-tugas");
    window.click("ke-workflow");
    window.click("workflow-0");
    window.wait_for("Versi 2 belum aktif");
    window.wait_for("Usulan model · belum ditinjau");
    window.wait_for("Aktif: versi 1");
    window.click("aktifkan");
    window.wait_for("Aktif: versi 2");
    window.assert_hidden("belum ditinjau");
}

/// Aplikasi yang isinya belum pernah diperiksa tidak dibaca diam-diam.
#[gpui::test]
fn an_incomplete_step_is_refused_with_a_reason(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    window.click("workflow-baru");
    window.fill("nama-workflow", "Isi laporan");
    window.click("buat-workflow");
    window.wait_for("Susun langkah");
    window.click("tambah-langkah");
    window.wait_for("Pilih aplikasi dan aksinya dulu");
    window.click("pilih-aplikasi-0");
    window.click("pilih-aksi-ui.set_text");
    window.click("tambah-langkah");
    window.wait_for("Pilih kontrolnya dulu");
    window.click("simpan-versi");
    window.wait_for("1 sampai 20 langkah");
    assert!(board(&window).workflows[0].latest.is_none());
}

// Persetujuan

/// AC-34: satu persetujuan untuk satu langkah tulis, dan tidak ada efek sebelum atau di luar itu.
#[gpui::test]
fn every_writing_step_waits_for_its_own_answer(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    workflow(&mut window, &[read(), write(""), write("tetap")]);
    window.click("ajukan");
    window.wait_for("Jawab semua pertanyaannya dulu");
    window.fill("jawaban-1", "Laporan akhir");
    window.click("ajukan");
    window.wait_for("Menunggu persetujuan");
    effects(&mut window, &[]);

    window.click("tinjau");
    window.wait_for("Jalankan Isi laporan?");
    window.wait_for(&format!("Diminta oleh: {LONG_NAME}, dari COSMUS"));
    for shown in
        ["Membaca Isi di Editor kerja", "Mengisi kolom Judul di Editor kerja", "Laporan akhir", "tetap"]
    {
        window.wait_for(shown);
    }
    let (focused, _) = window.focused().expect("ada yang difokus");
    assert_eq!(focused, "Tolak");
    approve(&mut window);
    let run = flow(&window).id;
    assert_eq!(asked(&window).last(), Some(&Act::on(Purpose::AutomationRun, &run)));
    flow_is(&mut window, FlowStatus::PendingApproval);
    until("langkah pertama selesai", || !window.back.screen.effects().is_empty());
    effects(&mut window, &[read()]);
    window.wait_for("Dari Editor kerja");
    window.wait_for("isi lama");

    // Sheet berikutnya tidak pernah muncul sendiri.
    assert!(!window.has("setujui"));
    let before = asked(&window).len();
    window.click("tinjau");
    window.wait_for("Langkah 2 dari 3");
    window.wait_for("Laporan akhir");
    window.wait_for("Isi lama di kolom ini diganti seluruhnya");
    window.wait_for("nilainya 13 karakter");
    window.wait_for("com.contoh.editor");
    window.wait_for("Tim pengembang ABCDE12345");
    approve(&mut window);
    until("langkah kedua selesai", || window.back.screen.effects().len() == 2);
    assert_eq!(asked(&window).len(), before, "kehadiran untuk run yang sama berlaku lima menit");
    effects(&mut window, &[read(), write("Laporan akhir")]);
    window.click("tinjau");
    window.wait_for("Langkah 3 dari 3");
    approve(&mut window);
    flow_is(&mut window, FlowStatus::Succeeded);
    effects(&mut window, &[read(), write("Laporan akhir"), write("tetap")]);
    window.wait_for("Selesai");
}

/// AC-34: klik yang terlalu cepat, tombol yang ditahan, dan klik yang mengaktifkan jendela tidak dihitung.
#[gpui::test]
fn only_a_deliberate_answer_counts(cx: &mut TestAppContext) {
    let mut window = asking(&[write("x")], cx);
    let before = asked(&window).len();
    let state = |window: &Window| flow(window).status;
    window.click("setujui");
    window.settle();
    wait(&mut window, BLINK);
    window.click("setujui");
    window.settle();
    wait(&mut window, Duration::from_millis(1));
    let place = window.cx.debug_bounds("setujui").unwrap().center();
    window.cx.simulate_event(MouseDownEvent {
        position: place,
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: true,
        ..MouseDownEvent::default()
    });
    window.cx.simulate_event(MouseUpEvent {
        position: place,
        button: MouseButton::Left,
        click_count: 1,
        ..MouseUpEvent::default()
    });
    window.settle();
    let enter = Keystroke { key: "enter".into(), ..Keystroke::default() };
    for _ in 0..8 {
        if window.focused().is_some_and(|(label, _)| label.starts_with("Setujui")) {
            break;
        }
        window.press("tab");
    }
    window.cx.simulate_event(KeyDownEvent {
        keystroke: enter.clone(),
        is_held: true,
        prefer_character_input: false,
    });
    window.cx.simulate_event(KeyUpEvent { keystroke: enter });
    window.settle();
    assert_eq!((asked(&window).len(), state(&window)), (before, FlowStatus::PendingApproval));
    window.press("enter");
    window.settle();
    assert_eq!(asked(&window).len(), before + 1);
}

/// AC-34: nilai yang belum terlihat seluruhnya tidak bisa disetujui, dan karakter tersembunyi dieja.
#[gpui::test]
fn a_long_or_misleading_value_is_seen_in_full_first(cx: &mut TestAppContext) {
    let lines: Vec<_> = (1..=150).map(|line| format!("Baris nomor {line}")).collect();
    let long = Action::SetText {
        control: control(ControlKind::TextArea, "Isi"),
        value: format!("Awal\u{202E}\n{}", lines.join("\n")),
    };
    let mut window = permitted(cx);
    window.cx.simulate_resize(size(px(960.), px(640.)));
    workflow(&mut window, &[long]);
    window.click("ajukan");
    window.click("tinjau");
    window.wait_for("Awal[U+202E]");
    window.wait_for("karakter yang tidak terlihat");
    // Teks di atas juga tampil di halaman run. Jedanya baru dihitung sejak sheet terbuka.
    window.wait_for("Baca sampai akhir");
    let before = asked(&window).len();
    wait(&mut window, Duration::from_secs(2));
    window.click("setujui");
    window.settle();
    assert_eq!(asked(&window).len(), before);
    let place = window.cx.debug_bounds("isi-setuju").expect("isi persetujuan").center();
    for _ in 0..30 {
        window.cx.simulate_event(ScrollEvent {
            position: place,
            delta: ScrollDelta::Pixels(point(px(0.), px(-160.))),
            ..ScrollEvent::default()
        });
        window.cx.run_until_parked();
    }
    window.wait_for("Semua isi sudah terlihat");
    window.click("setujui");
    window.settle();
    assert_eq!(asked(&window).len(), before + 1);
}

/// Menolak mengakhiri run. Menutup sheet tidak menjawab apa pun.
#[gpui::test]
fn closing_the_sheet_answers_nothing_and_refusing_ends_the_run(cx: &mut TestAppContext) {
    let mut window = asking(&[write("x")], cx);
    window.press("escape");
    window.settle();
    assert!(!window.has("setujui"));
    assert_eq!(flow(&window).status, FlowStatus::PendingApproval);
    window.click("tinjau");
    window.wait_for("Risiko");
    window.click("lihat-rencana");
    window.settle();
    assert!(!window.has("setujui"));
    window.click("tinjau");
    window.wait_for("Risiko");
    window.click("menu-kantor");
    window.settle();
    // Di Kantor kartunya sendiri yang membukanya, dan dari halaman lain lewat header.
    assert!(!window.has("persetujuan"), "satu permintaan, satu tombol");
    window.wait_for("Tinjau tindakan: Isi laporan");
    window.wait_for("Editor kerja");
    window.click("antrean-otomasi-0");
    window.wait_for("Risiko");
    window.click("menu-tugas");
    window.settle();
    window.click("persetujuan");
    window.wait_for("Risiko");
    window.click("kunci");
    window.wait(Screen::Locked);
    window.click("buka-kunci");
    window.settle();
    assert!(!window.has("setujui"));
    let run = flow(&window);
    assert_eq!((run.status, run.code), (FlowStatus::PendingApproval, None), "usulannya tetap menunggu");
    assert!(window.back.app.automation_stop().is_engaged);
    effects(&mut window, &[]);
}

/// Run yang berhenti di tengah dilanjutkan dari langkah berikutnya. Yang sudah selesai tidak pernah diulang.
#[gpui::test]
fn a_run_that_stopped_halfway_offers_to_go_on(cx: &mut TestAppContext) {
    let mut window = asking(&[read(), write("satu"), write("dua")], cx);
    approve(&mut window);
    until("langkah pertama selesai", || window.back.screen.effects().len() == 1);
    window.settle();
    window.click("tinjau");
    window.wait_for("Langkah 2 dari 3");
    approve(&mut window);
    until("langkah kedua selesai", || window.back.screen.effects().len() == 2);
    // Tombol untuk langkah berikutnya muncul di sebelah kiri "Batalkan" dan menggesernya.
    window.wait_for("Tinjau langkah 3");
    window.click("batalkan-run");
    window.wait_for("Dibatalkan");
    window.wait_for("Lanjutkan dari langkah 3");
    let before = flow(&window).id;

    window.click("lanjutkan-run");
    window.wait_for("Melanjutkan run sebelumnya dari langkah 3 dari 3");
    window.wait_for("3. Mengisi kolom Judul di Editor kerja");
    window.assert_hidden("Membaca Isi di Editor kerja");
    assert_eq!(flow(&window).resumed_from.as_ref(), Some(&before));
    effects(&mut window, &[read(), write("satu")]);
    window.click("tinjau");
    window.wait_for("Jalankan sisa Isi laporan?");
    window.wait_for("Langkah 1 sampai 2 sudah selesai di run sebelumnya dan tidak diulang");
    approve(&mut window);
    until("rencana lanjutannya disetujui", || flow(&window).started_at_ms.is_some());
    flow_is(&mut window, FlowStatus::PendingApproval);
    window.click("tinjau");
    window.wait_for("Langkah 3 dari 3");
    approve(&mut window);
    window.wait_for("Langkah 3 disetujui");
    flow_is(&mut window, FlowStatus::Succeeded);
    effects(&mut window, &[read(), write("satu"), write("dua")]);

    window.click("run-sebelumnya");
    window.wait_for("Dibatalkan");
    assert!(!window.has("lanjutkan-run"), "sudah dilanjutkan satu kali");
    window.click("run-lanjutan");
    window.wait_for("Melanjutkan run sebelumnya");
}

/// Teks dari aplikasi lain dihapus sesudah tujuh hari, dan halamannya mengatakannya.
#[gpui::test]
fn text_that_was_removed_is_said_to_be_removed(cx: &mut TestAppContext) {
    let mut window = asking(&[read()], cx);
    approve(&mut window);
    flow_is(&mut window, FlowStatus::Succeeded);
    window.wait_for("isi lama");
    let later = window.back.app.now_ms() + cosmus_domain::automation::SEEN_TEXT_MS + 1;
    storage(&window).purge_seen_text(later).unwrap();
    window.click("menu-kantor");
    window.leave();
    window.click("buka-0");
    window.wait(Screen::Workspace);
    window.click("menu-tugas");
    window.click("ke-workflow");
    window.click("run-0");
    window.wait_for("Yang terbaca sudah dihapus karena masa simpannya tujuh hari");
    window.assert_hidden("isi lama");
}

/// Waktu tunggu yang dipilih penyusunnya ikut ditinjau.
#[gpui::test]
fn a_longer_wait_is_shown_to_who_approves(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    let (app, board) = (window.back.app.clone(), board(&window));
    let step = StepDraft { wait_s: Some(90), ..StepDraft::new(board.targets[0].id.clone(), read()) };
    let id = app.create_workflow(&board.projects[0].id, "Tunggu lama", &new_id()).unwrap();
    let version = app.save_workflow(&id, 1, &Definition::new(vec![step])).unwrap();
    app.activate_workflow(&id, 2, &version).unwrap();
    window.wait_for("Aktif: versi 1");
    window.click("workflow-0");
    window.wait_for("Ditunggu sampai 90 detik");
    window.click("ajukan");
    window.click("tinjau");
    window.wait_for("Risiko");
    window.wait_for("90 detik");
}

#[gpui::test]
fn refusing_ends_the_run_without_an_effect(cx: &mut TestAppContext) {
    let mut window = asking(&[write("x")], cx);
    let before = asked(&window).len();
    window.click("tolak");
    window.wait_for("Anda menolaknya");
    assert!(!window.has("setujui"));
    assert!(!window.has("persetujuan"), "tidak ada lagi yang menunggu");
    assert_eq!((flow(&window).status, asked(&window).len()), (FlowStatus::Cancelled, before));
    effects(&mut window, &[]);
}

/// Sheet yang tertinggal di layar tidak bisa dipakai sesudah penghentian atau sesudah lewat waktunya.
#[gpui::test]
fn a_stopped_or_expired_question_disappears(cx: &mut TestAppContext) {
    let mut window = asking(&[write("x")], cx);
    window.wait_for("Sisa waktu");
    window.back.pass(5 * 60_000);
    wait(&mut window, Duration::from_secs(1));
    window.wait_for("sudah lewat");
    window.click("setujui");
    window.settle();
    assert_eq!(window.back.screen.effects().len(), 0);
    // Satu putaran penuh dengan Tab. Tombol yang mati tidak disinggahi.
    let mut visited: Vec<String> = Vec::new();
    loop {
        window.press("tab");
        let focused = window.focused().map(|(label, _)| label).unwrap_or_default();
        if visited.first() == Some(&focused) {
            break;
        }
        visited.push(focused);
    }
    assert!(visited.iter().any(|label| label == "Tolak"), "{visited:?}");
    assert!(!visited.iter().any(|label| label.starts_with("Setujui")), "{visited:?}");
    window.click("lihat-rencana");
    let app = window.back.app.clone();
    window.back.runtime.block_on(app.verify()).unwrap();
    window.click("tinjau");
    window.wait_for("Risiko");
    window.click("hentikan-otomasi");
    window.settle();
    assert!(!window.has("setujui"));
    window.wait_for("Otomasi dihentikan");
    effects(&mut window, &[]);
}

/// Run-nya berakhir karena hal lain, misalnya izin aplikasinya dicabut. Tidak ada lagi yang bisa disetujui.
#[gpui::test]
fn a_question_about_an_ended_run_disappears(cx: &mut TestAppContext) {
    let mut window = asking(&[write("x")], cx);
    let run = flow(&window).id;
    window.back.app.cancel_flow(&run).unwrap();
    window.wait_for("Dibatalkan");
    assert!(!window.has("setujui"));
    effects(&mut window, &[]);
}

#[gpui::test]
fn without_os_verification_the_browser_proves_who_approves(cx: &mut TestAppContext) {
    let mut window = asking(&[write("x")], cx);
    window.back.os.can_confirm.store(false, SeqCst);
    wait(&mut window, Duration::from_millis(800));
    window.click("setujui");
    window.finish_login(|_| {});
    window.wait(Screen::Workflows);
    window.click("tinjau");
    window.wait_for("Langkah 1 dari 1");
    approve(&mut window);
    flow_is(&mut window, FlowStatus::Succeeded);
    effects(&mut window, &[write("x")]);
}

/// AC-21, AC-33: yang tidak pasti ditanyakan kepada orangnya, dan tidak pernah diulang sendiri.
#[gpui::test]
fn an_uncertain_step_waits_for_a_person_to_look(cx: &mut TestAppContext) {
    let mut window = asking(&[press(None)], cx);
    window.back.screen.screen().end = Some(Outcome::Uncertain);
    window.wait_for("Bisa mengirim ke luar perangkat");
    approve(&mut window);
    flow_is(&mut window, FlowStatus::PendingApproval);
    window.click("tinjau");
    window.wait_for("Langkah 1 dari 1");
    window.wait_for("Tanpa tanda selesai");
    approve(&mut window);
    let act = asked(&window).last().cloned().unwrap();
    assert!(act.covers(&act) && act != Purpose::ExternalSend.into(), "bukti kirim terikat pada langkahnya");
    flow_is(&mut window, FlowStatus::NeedsConfirmation);
    window.wait_for("Buka Editor kerja dan periksa");
    effects(&mut window, &[press(None)]);
    window.click("sudah-terjadi");
    window.wait_for("Selesai");
    assert_eq!(flow(&window).status, FlowStatus::Succeeded);
    effects(&mut window, &[press(None)]);
}

/// Mengajukan lagi selalu membuat run baru yang ditinjau dari awal.
#[gpui::test]
fn a_finished_run_can_be_requested_again_but_not_resumed(cx: &mut TestAppContext) {
    let mut window = asking(&[write("x")], cx);
    window.click("tolak");
    window.wait_for("Anda menolaknya");
    window.click("ajukan-lagi");
    window.wait_for("Menunggu persetujuan");
    assert_eq!(board(&window).flows.len(), 2);
    window.click("batalkan-run");
    window.wait_for("Dibatalkan");
    effects(&mut window, &[]);
}

/// Hak mengikuti peran. Yang menjalankan belum tentu yang menyetujui.
#[gpui::test]
fn each_role_sees_only_the_controls_it_may_use(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    workflow(&mut window, &[write("x")]);
    window.click("ajukan");
    window.wait_for("Menunggu persetujuan");
    let sql = "INSERT INTO workspace_members VALUES ('lain', 'i', 's', 'Budi', 'owner', 1, 0);
               UPDATE workspace_members SET role = 'operator' WHERE principal_id <> 'lain';";
    storage(&window).connection().execute_batch(sql).unwrap();
    window.click("menu-kantor");
    window.leave();
    window.click("buka-0");
    window.wait(Screen::Workspace);
    window.click("menu-tugas");
    window.click("ke-workflow");
    window.click("workflow-0");
    window.click("ajukan");
    window.wait_for("Hanya pemilik, admin, atau peninjau yang bisa menyetujui");
    for id in ["tinjau", "persetujuan", "cari-aplikasi", "workflow-baru", "ubah-langkah"] {
        assert!(!window.has(id), "{id}");
    }
    window.click("hentikan-otomasi");
    window.wait_for("Otomasi berhenti");
    assert!(!window.has("lepas-otomasi"), "siapa pun bisa menghentikan, tetapi tidak melepasnya");
}

/// Isi kolom yang ditempel tetap persis.
#[gpui::test]
fn a_pasted_answer_arrives_exactly(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    let ask = Action::SetText { control: control(ControlKind::TextArea, "Isi"), value: String::new() };
    workflow(&mut window, &[ask]);
    window.click("jawaban-1");
    window.cx.write_to_clipboard(ClipboardItem::new_string("Satu\n\tDua".into()));
    window.press(if cfg!(target_os = "macos") { "cmd-v" } else { "ctrl-v" });
    window.click("ajukan");
    window.wait_for("Menunggu persetujuan");
    let Action::SetText { value, .. } = &flow(&window).plan.steps[0].action else { panic!("aksi lain") };
    assert_eq!(value, "Satu\n\tDua");
}

/// Penghentian, persetujuan, dan kunci tetap terjangkau di jendela terkecil, juga dengan nama akun yang panjang.
#[gpui::test]
fn the_header_keeps_every_control_in_a_small_window(cx: &mut TestAppContext) {
    let mut window = asking(&[write("x")], cx);
    window.press("escape");
    window.wait_for(LONG_NAME);
    for (width, height) in [(1280., 800.), (960., 640.), (720., 560.)] {
        window.cx.simulate_resize(size(px(width), px(height)));
        window.cx.run_until_parked();
        for id in ["persetujuan", "hentikan-otomasi", "akun", "kunci"] {
            let bounds = window.cx.debug_bounds(id).unwrap();
            assert!(bounds.left() >= px(0.) && bounds.right() <= px(width), "{id} pada {width}: {bounds:?}");
        }
    }
}

/// Yang menyetujui melihat siapa yang menyusun langkahnya dan tempat langkah itu akan bekerja sekarang.
#[gpui::test]
fn the_sheet_says_who_made_the_step_and_where_it_lands(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    workflow(&mut window, &[press(None)]);
    storage(&window)
        .connection()
        .execute_batch(
            "DROP TRIGGER workflow_versions_immutable; \
             UPDATE workflow_versions SET authored_via = 'model_suggestion', reviewed_by = created_by;",
        )
        .unwrap();
    window.back.screen.screen().around =
        Around { frame: Frame::Dialog, texts: vec!["Simpan f\u{430}ktur?".into()] };
    window.click("ajukan");
    window.click("tinjau");
    window.wait_for(&format!("Asal langkah: Diusulkan model AI, ditinjau {LONG_NAME}"));
    approve(&mut window);
    flow_is(&mut window, FlowStatus::PendingApproval);
    window.click("tinjau");
    window.wait_for("Targetnya terlihat di jendela “Laporan”.");
    window.wait_for("Dialognya berisi: “Simpan f[U+0430]ktur?”");
    window.wait_for("COSMUS tidak tahu akun mana yang sedang masuk");
    window.click("lihat-rencana");

    window.back.screen.screen().around = Around { frame: Frame::Dialog, texts: vec!["Hapus faktur?".into()] };
    window.click("tinjau");
    window.wait_for("Tombol seperti itu hanya boleh Anda tekan sendiri");
    window.click("lihat-rencana");
    window.back.screen.screen().matches = 0;
    window.click("tinjau");
    window.wait_for("Targetnya belum terlihat");
    effects(&mut window, &[]);
}
