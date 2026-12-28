//! Workflow aplikasi perangkat dari sudut pengguna, dengan desktop tiruan yang mencatat setiap efek. AC-17, AC-18,
//! AC-23, AC-32, AC-34, AC-38.

mod common;

use std::{
    sync::{Arc, atomic::Ordering::SeqCst, mpsc},
    time::{Duration, Instant},
};

use common::{Backstage, PATIENCE, layar::control, until, window::Window};
use cosmus_app_core::{Board, Definition, Flow, Reader, StepDraft, new_id};
use cosmus_approval::{Action, Around, Control, ControlKind, Expect, Frame, Mark};
#[cfg(not(windows))]
use cosmus_approval::{Digest, Document, Shortcut, Stroke};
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
    window.click("menu-model");
    window.choose_cloud();
    window.click("penyedia-anthropic");
    for (field, text) in [
        ("id-model", "model-uji"),
        ("kunci-api", "kunci-uji-123"),
        ("harga-masuk", "3"),
        ("harga-keluar", "15"),
    ] {
        window.fill(field, text);
    }
    window.click("hubungkan");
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

    window.click("bagian-izin");
    window.click("cabut-aplikasi");
    window.wait_for("Belum diizinkan");
    assert!(!board(&window).targets[0].is_enabled);
}

/// Pekerjaan yang bisa dipilih terlihat sejak halamannya dibuka, dan kartunya langsung membuka bagian yang dipilih.
#[gpui::test]
fn the_first_page_offers_the_work_itself(cx: &mut TestAppContext) {
    let mut window = workflows(cx);
    window.wait_for("Suruh AI bekerja di aplikasi");
    window.wait_for("Kabari saya saat sesuatu muncul");
    window.wait_for("Butuh satu aplikasi yang Anda izinkan.");
    assert!(!window.has("kerja-di-0") && !window.has("pantau-di-0") && !window.has("semua-pekerjaan"));
    window.click("lepas-otomasi");
    window.wait_for("Otomasi siap");
    // Kartunya sendiri yang menunjukkan jalannya.
    window.click("kerja-di-tambah");
    window.click("daftarkan-0");
    window.wait_for("Belum diizinkan");
    assert!(!window.has("bagian-kendali"), "belum ada yang bisa dikerjakan sebelum diizinkan");
    window.click("izinkan-aplikasi");
    window.wait_for("Editor kerja diizinkan");
    // Sesudah diizinkan, yang tampil pekerjaannya, bukan lagi daftar izinnya.
    until("kendalinya tampil", || window.has("tujuan-kendali"));
    assert!(!window.has("cabut-aplikasi"));
    let page = window.cx.debug_bounds("halaman").unwrap();
    let tab = window.cx.debug_bounds("bagian-kendali").unwrap();
    assert!(tab.top() >= page.top(), "pilihan bagiannya tertutup pesan di atas halaman");

    window.click("semua-pekerjaan");
    window.assert_hidden("Butuh satu aplikasi yang Anda izinkan.");
    window.click("pantau-di-0");
    until("pantauannya tampil", || window.has("pantau-lihat"));
    assert!(!window.has("tujuan-kendali"));
    window.click("semua-pekerjaan");
    window.click("kerja-di-0");
    until("kendalinya tampil", || window.has("tujuan-kendali"));
    window.click("semua-pekerjaan");
    window.click("susun-langkah");
    window.settle();
    window.cx.simulate_input("Isi stok");
    window.click("buat-workflow");
    window.wait_for("Susun langkah");
}

/// Halamannya punya menu sendiri, jadi tidak harus dicari lewat Tugas.
#[gpui::test]
fn the_page_has_its_own_menu(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    window.sign_in(|_| {});
    window.create("Studio");
    window.click("menu-otomasi");
    window.wait(Screen::Workflows);
    // Tanpa proyek, tiga pekerjaan pertama tetap bisa dimulai.
    window.wait_for("Buat proyek di Tugas dulu.");
    assert!(window.has("kerja-di-tambah"));
    // Di jendela sempit pekerjaannya tetap yang pertama terlihat, bukan daftar yang masih kosong.
    window.cx.simulate_resize(size(px(720.), px(640.)));
    window.settle();
    let top = |window: &mut Window, id| window.cx.debug_bounds(id).unwrap().top();
    assert!(top(&mut window, "kerja-di-tambah") < top(&mut window, "cari-aplikasi"));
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

/// Beberapa bagian COSMUS membaca keadaan bersamaan. Yang mulai lebih dulu dan selesai belakangan tidak mengembalikan
/// layar ke isi yang lama.
#[gpui::test]
fn a_late_reading_never_brings_back_an_older_screen(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    let ((entered, is_held), (release, held)) = (mpsc::channel(), mpsc::channel::<()>());
    window.back.agenda.book().before_access = Some(Box::new(move || {
        entered.send(()).unwrap();
        let _ = held.recv();
    }));
    is_held.recv_timeout(PATIENCE).unwrap();

    window.click("workflow-baru");
    window.fill("nama-workflow", "Isi laporan");
    window.click("buat-workflow");
    window.wait_for("Belum ada langkah");
    window.wait_for("Isi laporan");
    release.send(()).unwrap();
    // Pembacaan berikutnya baru datang satu detik kemudian, jadi layar yang mundur sempat terlihat.
    let released = Instant::now();
    while released.elapsed() < Duration::from_millis(600) {
        assert!(window.seen().contains("Isi laporan"), "workflow barunya hilang dari layar");
    }
}

/// AC-18, AC-32: disusun dari kontrol yang terdaftar, ditinjau tanpa efek, dan baru berlaku sesudah diaktifkan.
#[gpui::test]
fn a_workflow_is_composed_reviewed_and_activated_without_any_effect(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    window.click("workflow-baru");
    window.fill("nama-workflow", "Isi laporan");
    window.click("buat-workflow");
    window.wait_for("Belum ada langkah");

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

/// Memilih sebuah berkas lewat dialog milik OS.
#[cfg(not(windows))]
fn choose_file(window: &mut Window, path: std::path::PathBuf) {
    window.click("pilih-berkas");
    until("dialog berkas", || {
        window.cx.run_until_parked();
        window.cx.did_prompt_for_paths()
    });
    window.cx.simulate_path_prompt_response(|_| Some(vec![path]));
    window.settle();
}

/// AC-48: tiap aksi baru punya isiannya sendiri, dan yang tersimpan persis yang diisi. Berkas dengan jalur Windows belum
/// bisa dipilih.
#[cfg(not(windows))]
#[gpui::test]
fn every_new_action_is_composed_from_its_own_form(cx: &mut TestAppContext) {
    let mut window = composing("Ekspor laporan", cx);
    let courier = control(ControlKind::PopUp, "Kurir");
    window.back.screen.screen().extra = vec![courier.clone()];

    window.click("pilih-aksi-ui.select");
    window.click("periksa-aplikasi");
    window.click("kontrol-0");
    window.fill("pilihan", "Kilat");
    window.click("tambah-langkah");
    window.wait_for("Memilih Kilat di Kurir di Editor kerja");

    window.click("pilih-aksi-ui.menu");
    window.fill("jalur-menu", "Berkas > Hapus > Semua");
    window.click("tambah-langkah");
    window.wait_for("hanya boleh Anda tekan sendiri");
    retype(&mut window, "jalur-menu", "Berkas> Ekspor >PDF");
    window.click("tanda-1");
    window.fill("teks-tanda", "Selesai");
    window.click("tambah-langkah");
    window.wait_for("Memilih menu Berkas > Ekspor > PDF di Editor kerja");

    window.click("pilih-aksi-ui.key");
    window.click("kontrol-1");
    window.assert_hidden("Tanda selesai");
    window.click("tambah-langkah");
    window.wait_for("Menekan Tab di kolom Judul di Editor kerja");
    window.click("pilih-aksi-ui.key");
    window.click("kontrol-1");
    window.click("tombol-enter");
    window.wait_for("Tanda selesai");
    window.click("tambah-langkah");
    window.wait_for("Menekan Enter di kolom Judul di Editor kerja");

    window.click("pilih-aksi-ui.shortcut");
    window.click("pintasan-5");
    window.click("tambah-langkah");
    window.wait_for("Menjalankan pintasan Urungkan (⌘Z) di Editor kerja");

    window.click("pilih-aksi-app.open_file");
    window.click("tambah-langkah");
    window.wait_for("Pilih berkasnya dulu.");
    let folder = window.back.data.canonicalize().unwrap();
    std::fs::write(folder.join("jalan.sh"), "echo").unwrap();
    choose_file(&mut window, folder.join("jalan.sh"));
    window.wait_for("Berkas ini tidak bisa dipakai.");
    std::fs::write(folder.join("Laporan.txt"), "stok 40").unwrap();
    choose_file(&mut window, folder.join("Laporan.txt"));
    window.wait_for("Laporan.txt · ");
    window.click("tambah-langkah");
    window.wait_for("Membuka berkas Laporan.txt di Editor kerja");

    // Mengubah lalu menyimpan tanpa mengganti apa pun tidak mengubah langkahnya.
    for step in 0..6 {
        window.click(format!("ubah-langkah-{step}").leak());
        window.click("tambah-langkah");
    }
    window.click("simpan-versi");
    window.wait_for("Versi 1 belum aktif");
    let field = || control(ControlKind::TextField, "Judul");
    let actions: Vec<_> = latest(&window).steps.into_iter().map(|step| step.action).collect();
    let file = Document {
        path: folder.join("Laporan.txt").to_str().unwrap().into(),
        bytes: 7,
        sha256: Digest::of_text("stok 40").to_string(),
    };
    assert_eq!(
        actions,
        [
            Action::Select { control: courier, choice: "Kilat".into() },
            Action::Menu {
                window: None,
                path: ["Berkas", "Ekspor", "PDF"].map(String::from).into(),
                expect: Some(Expect { control: field(), text: "Selesai".into() }),
            },
            Action::Key { control: field(), stroke: Stroke::Tab, expect: None },
            Action::Key { control: field(), stroke: Stroke::Enter, expect: None },
            Action::Shortcut { window: None, shortcut: Shortcut::Undo, expect: None },
            Action::OpenFile { file },
        ]
    );
    effects(&mut window, &[]);
}

/// AC-53 dan T153: alamatnya ditulis orangnya, disimpan dalam satu bentuk, dan tampil utuh di pertanyaannya.
#[gpui::test]
fn an_address_is_composed_and_approved_in_full(cx: &mut TestAppContext) {
    let mut window = workflows(cx);
    window.click("lepas-otomasi");
    window.wait_for("Otomasi siap");
    window.back.screen.screen().is_browser = true;
    window.click("cari-aplikasi");
    window.click("daftarkan-0");
    assert!(!window.has("aksi-app.open_file"), "browser tidak menerima berkas");
    window.click("aksi-app.open_url");
    window.click("izinkan-aplikasi");
    window.wait_for("Editor kerja diizinkan");
    window.click("workflow-baru");
    window.fill("nama-workflow", "Buka toko");
    window.click("buat-workflow");
    window.wait_for("Susun langkah");
    window.click("pilih-aplikasi-0");
    window.click("pilih-aksi-app.open_url");
    for refused in ["", "http://toko.contoh.id/", "https://localhost/", "toko.contoh.id/a b"] {
        retype(&mut window, "alamat-web", refused);
        window.click("tambah-langkah");
        window.wait_for("Alamat ini tidak bisa dibuka.");
    }
    retype(&mut window, "alamat-web", " Toko.contoh.id/Pesanan?x=1 ");
    window.click("tambah-langkah");
    window.wait_for("Membuka alamat https://toko.contoh.id/Pesanan?x=1 di Editor kerja");
    // Dibuka lagi untuk diubah, isinya bentuk yang tersimpan.
    window.click("ubah-langkah-0");
    window.click("tambah-langkah");
    window.click("simpan-versi");
    window.wait_for("Versi 1 belum aktif");
    let open = Action::OpenUrl { address: "https://toko.contoh.id/Pesanan?x=1".into() };
    let actions: Vec<_> = latest(&window).steps.into_iter().map(|step| step.action).collect();
    assert_eq!(actions, std::slice::from_ref(&open));

    window.click("aktifkan");
    window.click("ajukan");
    window.click("tinjau");
    approve(&mut window);
    flow_is(&mut window, FlowStatus::PendingApproval);
    window.click("tinjau");
    window.wait_for("https://toko.contoh.id/Pesanan?x=1");
    window.wait_for("Bisa mengirim ke luar perangkat");
    window.wait_for("setujui hanya bila Anda mengenal alamatnya");
    window.assert_hidden("Jendela mana pun");
    effects(&mut window, &[]);
    approve(&mut window);
    flow_is(&mut window, FlowStatus::Succeeded);
    effects(&mut window, &[open]);
}

/// AC-54: kedua ujungnya dipilih dari yang terlihat, dan tampil di pertanyaannya.
#[gpui::test]
fn a_drag_is_composed_from_two_texts_of_one_window(cx: &mut TestAppContext) {
    let mut window = composing("Pindahkan kartu", cx);
    window.back.screen.screen().marks = ["Kartu stok", "Selesai", "Sampah"].map(String::from).into();
    window.click("pilih-aksi-screen.drag");
    window.click("periksa-aplikasi");
    window.click("tulisan-0");
    window.click("tambah-langkah");
    window.wait_for("Pilih tempat melepasnya dulu.");
    // Yang ditarik tidak ditawarkan sebagai tujuannya, jadi Selesai menjadi yang pertama.
    window.click("tujuan-1");
    window.click("tambah-langkah");
    window.wait_for("hanya boleh Anda tekan sendiri");
    window.click("tujuan-0");
    window.fill("tanda-layar", "Selesai (1)");
    window.click("tambah-langkah");
    window.wait_for("Menarik tulisan Kartu stok ke Selesai di Editor kerja");
    window.click("ubah-langkah-0");
    window.click("tambah-langkah");
    window.click("simpan-versi");
    window.wait_for("Versi 1 belum aktif");
    let mark = |text: &str| Mark { text: text.into(), window: None };
    let drag = Action::ScreenDrag {
        from: mark("Kartu stok"),
        to: mark("Selesai"),
        expect: Some("Selesai (1)".into()),
    };
    let actions: Vec<_> = latest(&window).steps.into_iter().map(|step| step.action).collect();
    assert_eq!(actions, std::slice::from_ref(&drag));

    window.click("aktifkan");
    window.click("ajukan");
    window.click("tinjau");
    approve(&mut window);
    flow_is(&mut window, FlowStatus::PendingApproval);
    window.click("tinjau");
    window.wait_for("Dilepas di");
    window.wait_for("Bisa mengirim ke luar perangkat");
    window.wait_for("Selesai bila “Selesai (1)” muncul");
    window.click("tolak");
    flow_is(&mut window, FlowStatus::Cancelled);
    effects(&mut window, &[]);
}

/// AC-48 dan T143: yang disetujui untuk sebuah situs selalu menyebut situsnya, dan yang bukan milik situs mana pun tidak
/// bisa diubah.
#[gpui::test]
fn a_step_on_a_site_is_composed_and_approved_with_its_site(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    let on_site = |kind, label, origin: &str| Control { origin: Some(origin.into()), ..control(kind, label) };
    let shop = "https://toko.contoh.id";
    window.back.screen.screen().extra = vec![
        on_site(ControlKind::TextField, "Kota", shop),
        on_site(ControlKind::Text, "Status", shop),
        on_site(ControlKind::Text, "Iklan", "https://iklan.contoh.com"),
        on_site(ControlKind::Button, "Simpan", shop),
    ];
    let city = on_site(ControlKind::TextField, "Kota", shop);
    let write = Action::SetText { control: city, value: "Bogor".into() };
    workflow(&mut window, std::slice::from_ref(&write));
    window.click("ajukan");
    window.click("tinjau");
    approve(&mut window);
    flow_is(&mut window, FlowStatus::PendingApproval);
    window.click("tinjau");
    window.wait_for("Mengisi kolom Kota di Editor kerja, situs https://toko.contoh.id");
    window.wait_for("Bisa mengirim ke luar perangkat");
    window.wait_for("Halamannya bisa mengirim isinya begitu tertulis");
    window.click("tolak");
    flow_is(&mut window, FlowStatus::Cancelled);

    storage(&window)
        .connection()
        .execute_batch("UPDATE automation_targets SET app_identity = 'com.google.Chrome', grant_version = grant_version + 1")
        .unwrap();
    window.click("menu-kantor");
    window.leave();
    window.click("buka-0");
    window.wait(Screen::Workspace);
    window.back.screen.screen().is_browser = true;
    window.click("menu-tugas");
    window.click("ke-workflow");
    window.click("workflow-0");
    window.click("ubah-langkah");
    window.click("pilih-aplikasi-0");
    window.click("pilih-aksi-ui.set_text");
    window.wait_for("Hanya kolom, pilihan, dan tombol di dalam halaman https yang bisa dipakai.");
    window.click("periksa-aplikasi");
    window.wait_for("Kota · Kolom satu baris · https://toko.contoh.id");
    assert!(window.has("kontrol-0") && !window.has("kontrol-1"), "Judul tidak berada di sebuah situs");
    window.click("batal-langkah");
    window.click("pilih-aksi-ui.invoke");
    window.click("kontrol-0");
    window.wait_for("Status · Teks · https://toko.contoh.id");
    window.assert_hidden("Iklan · Teks");
    effects(&mut window, &[]);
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
    // Tanpa langkah yang belum selesai itu, versinya kosong.
    window.click("simpan-versi");
    window.click("simpan-tanpa");
    window.wait_for("1 sampai 20 langkah");
    assert!(board(&window).workflows[0].latest.is_none());
}

const SELECT_ALL: &str = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
const PASTE: &str = if cfg!(target_os = "macos") { "cmd-v" } else { "ctrl-v" };

/// Penyusun yang kosong dengan Editor kerja sudah dipilih.
fn composing<'a>(name: &str, cx: &'a mut TestAppContext) -> Window<'a> {
    let mut window = permitted(cx);
    window.click("workflow-baru");
    window.fill("nama-workflow", name);
    window.click("buat-workflow");
    window.wait_for("Susun langkah");
    window.click("pilih-aplikasi-0");
    window
}

fn paste(window: &mut Window, id: &'static str, text: &str) {
    window.click(id);
    window.cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
    window.press(PASTE);
}

fn retype(window: &mut Window, id: &'static str, text: &str) {
    window.click(id);
    window.press(SELECT_ALL);
    window.cx.simulate_input(text);
}

fn latest(window: &Window) -> Definition {
    let workflow = board(window).workflows[0].clone();
    Definition::read(&workflow.latest.expect("belum ada versi").definition).unwrap()
}

/// Baca nomor faktur, periksa awalannya, lalu isi kolom Judul. Disusun lewat layar dan sudah aktif.
fn invoice<'a>(seen: &str, cx: &'a mut TestAppContext) -> Window<'a> {
    let mut window = composing("Salin faktur", cx);
    window.back.screen.screen().fields.insert("Isi".into(), seen.into());
    window.click("pilih-aksi-ui.read");
    window.click("periksa-aplikasi");
    window.click("kontrol-0");
    window.click("ambil-nilai");
    window.click("tambah-langkah");
    window.wait_for("Beri nama nilai yang diambil");
    window.fill("nama-nilai", "Nomor faktur");
    window.fill("sesudah-tulisan", "No. Faktur");
    window.click("tambah-langkah");
    window.wait_for("Mengambil nilai “Nomor faktur”: kode atau nomor sesudah tulisan “No. Faktur”.");

    window.click("pilih-aksi-ui.set_text");
    window.click("kontrol-1");
    window.click("nilai-0");
    assert!(!window.has("isi-langkah"), "nilainya tidak ditulis di sini");
    window.click("pakai-syarat");
    // Kode bukan angka, jadi tidak bisa dibandingkan besarnya.
    assert!(!window.has("banding-4"));
    window.click("banding-3");
    window.click("tambah-langkah");
    window.wait_for("Isi pembanding untuk syaratnya");
    window.fill("teks-syarat", "INV-");
    // Judulnya tetap tampil sesudah kolomnya terisi.
    for title in ["Dari mana nilainya", "Perbandingan", "Bila tidak terpenuhi", "Pembandingnya"] {
        window.wait_for(&format!("\"value\": \"{title}\""));
    }
    window.click("tambah-langkah");
    window.wait_for("Diisi dengan nilai “Nomor faktur” yang dibaca sebelumnya.");
    window.wait_for("Hanya bila “Nomor faktur” diawali “INV-”. Bila tidak, run-nya berhenti.");
    window.click("simpan-versi");
    window.wait_for("Versi 1 belum aktif");
    window.wait_for("Anda ditanya lagi dengan nilai yang sebenarnya");
    window.click("aktifkan");
    window.wait_for("Aktif: versi 1");
    window
}

/// AC-17, AC-21: nilai yang terbaca baru ditulis sesudah orangnya melihat nilai itu dan menyetujuinya.
#[gpui::test]
fn a_value_that_was_read_is_shown_and_approved_before_it_is_written(cx: &mut TestAppContext) {
    let mut window = invoice("PT Contoh\nNo. Faktur: INV-0042", cx);
    window.click("ajukan");
    window.wait_for("Langkah 2 disusun sesudah nilainya terbaca, lalu ditanyakan lagi.");
    window.click("tinjau");
    window.wait_for("Jalankan tahap pertama Salin faktur?");
    window.wait_for("Langkah 2 belum termasuk");
    approve(&mut window);
    until("tahap kedua", || board(&window).flows.len() == 2);
    effects(&mut window, &[read()]);

    window.wait_for("Langkah 2 sudah disusun dan menunggu persetujuan.");
    window.click("tinjau-lanjutan");
    window.wait_for("Jalankan tahap berikutnya dari Salin faktur?");
    window.wait_for("Nilai “Nomor faktur” yang terbaca di langkah 1. Periksa dulu");
    window.wait_for("INV-0042");
    window.assert_hidden("belum termasuk");
    approve(&mut window);
    effects(&mut window, &[read()]);
    window.click("tinjau");
    approve(&mut window);
    flow_is(&mut window, FlowStatus::Succeeded);
    effects(&mut window, &[read(), write("INV-0042")]);
    window.assert_hidden("belum bisa disusun");
}

/// Nilai yang meragukan tidak ditebak. Alasannya tampil, dan tidak ada yang diajukan.
#[gpui::test]
fn an_unclear_value_ends_with_its_reason_and_without_a_question(cx: &mut TestAppContext) {
    let mut window = invoice("No. Faktur: INV-1\nNo. Faktur: INV-2", cx);
    window.click("ajukan");
    window.click("tinjau");
    window.wait_for("Risiko");
    approve(&mut window);
    flow_is(&mut window, FlowStatus::Succeeded);
    window.wait_for("Langkah 2 belum bisa disusun.");
    assert_eq!(board(&window).flows.len(), 1);
    effects(&mut window, &[read()]);
}

/// Langkah diubah di tempatnya. Run yang sudah diajukan tetap memakai versi yang lama.
#[gpui::test]
fn a_step_is_changed_in_its_place(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    workflow(&mut window, &[read(), write("lama"), press(None)]);
    window.click("ajukan");
    window.wait_for("Menunggu persetujuan");
    window.click("workflow-0");
    window.click("ubah-langkah");
    window.click("ubah-langkah-1");
    window.wait_for("Mengubah langkah 2");
    window.wait_for("Sedang diubah di bawah");
    window.click("naik-1");
    window.click("hapus-langkah-0");
    retype(&mut window, "isi-langkah", "Baris satu\nbaris dua");
    window.click("tambah-langkah");
    window.wait_for("hanya satu baris");
    window.click("satukan-baris");
    window.click("tambah-langkah");
    window.assert_hidden("Mengubah langkah 2");
    window.click("simpan-versi");
    window.wait_for("Versi 2 belum aktif");
    let actions: Vec<_> = latest(&window).steps.into_iter().map(|step| step.action).collect();
    assert_eq!(actions, [read(), write("Baris satu baris dua"), press(None)]);
    window.click("aktifkan");
    window.wait_for("Aktif: versi 2");
    assert_eq!(flow(&window).plan.steps[1].action, write("lama"));
}

/// Perubahan yang dibatalkan membiarkan langkahnya, dan yang kosong dari perubahan ditutup tanpa bertanya.
#[gpui::test]
fn a_cancelled_change_leaves_the_step_alone(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    workflow(&mut window, &[read(), write("lama")]);
    window.click("ubah-langkah");
    window.click("ubah-langkah-1");
    retype(&mut window, "isi-langkah", "baru");
    window.click("batal-langkah");
    window.assert_hidden("Mengubah langkah 2");
    window.click("ubah-langkah-0");
    window.wait_for("Mengubah langkah 1");
    window.click("batal-susun");
    window.wait_for("Aktif: versi 1");
    window.assert_hidden("Susun langkah");
    assert_eq!(latest(&window).steps[1].action, write("lama"));
}

/// Langkah yang masih diisi tidak hilang diam-diam saat versinya disimpan.
#[gpui::test]
fn saving_asks_about_the_step_that_is_still_being_filled(cx: &mut TestAppContext) {
    let mut window = composing("Isi laporan", cx);
    window.click("pilih-aksi-ui.set_text");
    window.click("periksa-aplikasi");
    window.click("kontrol-1");
    window.fill("isi-langkah", "Laporan mingguan");
    window.click("simpan-versi");
    window.wait_for("belum masuk ke daftar");
    assert!(board(&window).workflows[0].latest.is_none());
    window.click("lanjut-menyusun");
    window.assert_hidden("belum masuk ke daftar");
    window.wait_for("Laporan mingguan");
    window.click("simpan-versi");
    window.click("masukkan-lalu-simpan");
    window.wait_for("Versi 1 belum aktif");
    assert_eq!(latest(&window).steps[0].action, write("Laporan mingguan"));
}

/// Pindah tidak membuang susunannya. Orangnya memilih menyimpan, membuang, atau melanjutkan.
#[gpui::test]
fn leaving_a_draft_asks_first(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    workflow(&mut window, &[read(), write("lama")]);
    window.click("ubah-langkah");
    window.click("hapus-langkah-1");

    // Halaman lain tidak menyentuhnya.
    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    window.click("ke-workflow");
    window.wait_for("Susun langkah");

    window.click("aplikasi-0");
    window.wait_for("Perubahan di susunan ini belum disimpan");
    window.wait_for("Susun langkah");
    window.click("lanjut-menyusun");
    window.assert_hidden("belum disimpan");
    window.click("aplikasi-0");
    window.click("simpan-dulu");
    until("aplikasinya tampil", || window.has("tujuan-kendali"));
    window.assert_hidden("Susun langkah");
    assert_eq!(latest(&window).steps.len(), 1);

    window.click("workflow-0");
    window.click("ubah-langkah");
    window.click("ubah-langkah-0");
    window.click("ambil-nilai");
    window.click("batal-susun");
    window.wait_for("Perubahan di susunan ini belum disimpan");
    window.click("buang-susunan");
    window.assert_hidden("Susun langkah");
    assert_eq!(latest(&window).steps[0].take, None);
}

/// Langkah yang dipindahkan ke tempat yang salah langsung disebut, dan tidak bisa disimpan.
#[gpui::test]
fn a_step_that_lost_its_value_is_named_while_composing(cx: &mut TestAppContext) {
    let mut window = invoice("No. Faktur: INV-0042", cx);
    window.click("ubah-langkah");
    window.assert_hidden("Langkah 1: ");
    window.click("naik-1");
    window.wait_for("Langkah 1: Salah satu langkahnya memakai nilai");
    window.click("simpan-versi");
    window.settle();
    assert_eq!(board(&window).workflows[0].latest.as_ref().unwrap().number, 1);
    window.click("turun-0");
    window.assert_hidden("Langkah 1: ");
}

/// Jawaban yang ditempel terlalu panjang tidak dipotong diam-diam dan tidak diajukan.
#[gpui::test]
fn an_answer_beyond_the_limit_is_not_requested(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    workflow(&mut window, &[write("")]);
    paste(&mut window, "jawaban-1", &"a".repeat(16_003));
    window.wait_for("16.003 dari 16.000 karakter. Kurangi 3 lagi.");
    window.click("ajukan");
    window.wait_for("Jawabannya 3 karakter lebih panjang dari batasnya");
    assert_eq!(board(&window).flows.len(), 0);
    window.click("jawaban-1-potong");
    window.click("ajukan");
    window.wait_for("Menunggu persetujuan");
    assert_eq!(flow(&window).plan.steps[0].action.value().map(|value| value.len()), Some(16_000));
}

/// Pengulangannya berjumlah tetap, dan yang mengajukan tahu berapa langkah seluruhnya.
#[gpui::test]
fn a_repeated_part_and_a_wait_are_composed_and_shown(cx: &mut TestAppContext) {
    let mut window = composing("Isi laporan", cx);
    window.click("pilih-aksi-ui.set_text");
    window.click("periksa-aplikasi");
    window.click("kontrol-1");
    window.fill("isi-langkah", "Halo");
    window.fill("tunggu-detik", "lama");
    window.click("tambah-langkah");
    window.wait_for("Waktu tunggunya ditulis dengan angka");
    retype(&mut window, "tunggu-detik", "20");
    window.click("tambah-langkah");
    window.click("ulangi");
    window.click("simpan-versi");
    window.wait_for("jumlah pengulangannya dengan angka");
    window.fill("ulang-dari", "1");
    window.fill("ulang-sampai", "1");
    window.fill("ulang-kali", "3");
    window.click("simpan-versi");
    window.wait_for("Langkah 1 dikerjakan 3 kali, jadi seluruhnya 3 langkah.");
    let definition = latest(&window);
    assert_eq!((definition.steps[0].wait_s, definition.order().len()), (Some(20), 3));
    window.click("aktifkan");
    window.wait_for("Aktif: versi 1");
    window.click("ajukan");
    window.wait_for("Menunggu persetujuan");
    assert_eq!(flow(&window).plan.steps.len(), 3);
}

/// Teks yang tidak bisa diketik apa adanya tetap utuh sampai orangnya memilih cara memperbaikinya.
#[gpui::test]
fn text_that_cannot_be_typed_as_it_is_needs_a_decision(cx: &mut TestAppContext) {
    let mut window = composing("Ketik laporan", cx);
    window.back.screen.screen().marks = vec!["Judul".into()];
    window.click("pilih-aksi-screen.type");
    window.click("periksa-aplikasi");
    window.click("tulisan-0");
    paste(&mut window, "isi-ketikan", "Café 日本\nbaris dua");
    window.wait_for("Teksnya berisi baris baru atau tab");
    window.click("tambah-langkah");
    window.assert_hidden("hapus-langkah-0");
    window.click("satukan-baris");
    window.assert_hidden("Teksnya berisi baris baru atau tab");
    window.wait_for("Café 日本 baris dua");

    window.click("isi-ketikan");
    window.press(SELECT_ALL);
    window.cx.write_to_clipboard(ClipboardItem::new_string("a".repeat(1_005)));
    window.press(PASTE);
    window.wait_for("1.005 dari 1.000 karakter. Kurangi 5 lagi.");
    window.click("tambah-langkah");
    window.wait_for("5 karakter lebih panjang dari batasnya");
    window.click("isi-ketikan-potong");
    window.click("tambah-langkah");
    window.click("simpan-versi");
    window.wait_for("Versi 1 belum aktif");
    assert_eq!(latest(&window).steps[0].action.value().map(|value| value.len()), Some(1_000));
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

/// Satu run lagi dari workflow yang sama, diajukan tanpa menyentuh layar.
fn request(window: &mut Window, value: &str) -> String {
    let workflow = board(window).workflows[0].id.clone();
    let answers = if value.is_empty() { vec![] } else { vec![value.to_owned()] };
    window.back.clock.step(1_000);
    let id = window.back.app.request_flow(&workflow, &answers, &new_id()).unwrap();
    let count = board(window).flows.iter().filter(|flow| flow.status == FlowStatus::PendingApproval).count();
    window.wait_for(&format!("Persetujuan · {count}"));
    id
}

/// C7: beberapa permintaan tampil sebagai daftar yang bisa dibaca. Tidak ada tombol yang menjawab semuanya.
#[gpui::test]
fn several_requests_are_listed_with_what_each_will_do(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    workflow(&mut window, &[read(), write("satu")]);
    let first = request(&mut window, "");
    window.click("menu-agen");
    request(&mut window, "");
    let before = asked(&window).len();
    window.click("persetujuan");
    window.wait(Screen::Queue);
    window.wait_for("Menunggu Anda");
    assert!(!window.has("setujui"), "daftarnya tidak menjawab apa pun");
    window.wait_for("Rencana 2 langkah");
    window.wait_for("1. Membaca Isi di Editor kerja");
    window.wait_for("2. Mengisi kolom Judul di Editor kerja");
    window.wait_for("Mengubah keadaan aplikasi");
    window.wait_for(&format!("Diminta oleh {LONG_NAME}, dari COSMUS"));
    window.assert_hidden("etujui semua");

    // Yang paling lama menunggu ada di atas, dan menyetujuinya kembali ke daftar.
    window.click("menunggu-0");
    window.wait_for("Risiko");
    approve(&mut window);
    window.wait(Screen::Queue);
    until("langkah menulis run pertama ditanyakan", || {
        window.cx.run_until_parked();
        let board = board(&window);
        let flow = board.flows.iter().find(|flow| flow.id == first).unwrap();
        flow.status == FlowStatus::PendingApproval && flow.started_at_ms.is_some()
    });
    window.settle();
    window.wait_for("Langkah 2 dari 2");
    window.wait_for("Rencana 2 langkah");
    assert_eq!(asked(&window).len(), before + 1, "hanya yang disetujui, dan hanya sekali");
    effects(&mut window, &[read()]);
}

/// Menolak dari daftar kembali ke daftar selama masih ada yang menunggu, lalu ke rinciannya.
#[gpui::test]
fn refusing_from_the_list_returns_to_what_is_left(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    workflow(&mut window, &[write("x")]);
    request(&mut window, "");
    let second = request(&mut window, "");
    window.click("persetujuan");
    window.wait(Screen::Queue);
    window.click("menunggu-0");
    window.wait_for("Risiko");
    window.click("tolak");
    window.wait(Screen::Queue);
    assert!(window.has("menunggu-0") && !window.has("menunggu-1"));
    window.click("menunggu-0");
    window.wait_for("Risiko");
    window.click("tolak");
    window.wait(Screen::Queue);
    window.wait_for("Tidak ada yang menunggu Anda");
    let ended = |flow: &Flow| flow.status == FlowStatus::Cancelled;
    assert!(
        board(&window).flows.iter().all(ended) && board(&window).flows.iter().any(|flow| flow.id == second)
    );
    effects(&mut window, &[]);
}

/// Langkah yang akibatnya tidak pasti juga menunggu orang, dan daftarnya membawa ke tempat memastikannya.
#[gpui::test]
fn an_uncertain_run_is_in_the_list_too(cx: &mut TestAppContext) {
    let mut window = asking(&[press(None)], cx);
    window.back.screen.screen().end = Some(Outcome::Uncertain);
    approve(&mut window);
    until("langkahnya ditanyakan", || {
        window.cx.run_until_parked();
        flow(&window).started_at_ms.is_some() && flow(&window).status == FlowStatus::PendingApproval
    });
    window.settle();
    window.click("tinjau");
    window.wait_for("Langkah 1 dari 1");
    approve(&mut window);
    flow_is(&mut window, FlowStatus::NeedsConfirmation);
    window.click("menu-kantor");
    window.wait_for("Pastikan hasilnya");
    window.click("antrean-pasti-0");
    window.wait(Screen::Workflows);
    window.wait_for("Perlu verifikasi");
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
    // Selain ukuran yang umum, juga tepat di kedua sisi lebar yang mengganti labelnya.
    let mut all_fit = |asks: bool| {
        for width in [1410., 1409., 1280., 1230., 1229., 1210., 1209., 1120., 1030., 1029., 960., 720.] {
            window.cx.simulate_resize(size(px(width), px(560.)));
            window.cx.run_until_parked();
            assert_eq!(window.has("persetujuan"), asks);
            let asked = asks.then_some("persetujuan");
            for id in ["percakapan", "hentikan-otomasi", "akun", "kunci"].into_iter().chain(asked) {
                let bounds = window.cx.debug_bounds(id).unwrap();
                let is_inside = bounds.left() >= px(0.) && bounds.right() <= px(width);
                assert!(is_inside, "{id} pada {width}, persetujuan {asks}: {bounds:?}");
            }
        }
        window.click("menu-kantor");
    };
    all_fit(true);
    all_fit(false);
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
