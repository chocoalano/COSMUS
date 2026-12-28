//! Menyimpan gambar tiap layar untuk diperiksa mata: `cargo run -p cosmus-desktop --example gambar -- <folder>`.
//! Dengan `perkenalan`, `kaca`, `agen`, `cloud`, `model`, `otomasi`, `susun`, `lewat-layar`, `persiapan`, `panduan`, `langsung-baca`, `bahan`, `inbox`, `telegram`, atau `pengaturan` sesudah
//! foldernya, hanya layar bagian itu yang diambil. Gambar `kaca` tembus pandang, jadi letakkan di atas sebuah wallpaper saat memeriksanya.
//! Memakai ESAS palsu dan vault di memori. Jendelanya berada di luar layar, dan karena itu kantornya tidur: OS menganggap
//! jendelanya tidak terlihat. Kantor yang bergerak ada di contoh `peraga`.

#[path = "../tests/common/mod.rs"]
mod common;
#[cfg(feature = "pilot")]
#[path = "gambar/uji_coba.rs"]
mod uji_coba;

use std::{path::PathBuf, sync::atomic::Ordering::SeqCst, time::Duration};

use common::{
    Backstage,
    layar::{control, editor},
    lokal::{Rig, gguf},
    rencana::Planner,
    sso::perangkat::MINUTE,
    telegram::{FakeTelegram, Fault, OWNER, TOKEN},
    tenants, until,
};
use cosmus_app_core::{
    Action, AgendaAccess, AgentDraft, AppService, Check, Confirmation, ControlKind, Definition, Delivery,
    Device, DeviceSettings, Expect, NewModel, NewReview, OfficeView, PlanRequest, ReportPolicy, RuleAction,
    RuleDraft, RuleFilter, Source, SourceKey, SourcePolicy, StepDraft, Take, TaskDraft, Terms, Theme,
    ValueKind, View, When,
    automation::ActionKey,
    cost::{CostLimits, Price},
    cost_limits_act, managing_team, new_id,
    notices::{Hours, Priority},
    rules::{Decision, Provider, Region, TaskStatus, Template},
    whole_workspace,
};
use cosmus_approval::{Mark, Place};
use cosmus_desktop::{Screen, Shell};
use cosmus_local_runtime::catalog::ENTRIES;
use cosmus_platform_bridge::{AgendaKind, Permission};
use cosmus_presence::{Act, Proof, Purpose};
use cosmus_storage_sqlite::{Binding, Workspace};
use gpui::{KeyUpEvent, Keystroke, Size, VisualTestAppContext, WindowHandle, px, size};
use secrecy::SecretString;

/// Izinkan atau hentikan. Profil uji coba tidak punya keduanya.
const AUTOMATION: usize = if cfg!(feature = "pilot") { 0 } else { 1 };

/// Tab sampai tombol izin pertama di Kantor, sesudah header, rail, dan menu ruang kerjanya.
const WAITED_PERMISSION: usize = AUTOMATION + 13;

/// Tab sampai "Nanti saja" di kartu persiapan.
const LATER: usize = WAITED_PERMISSION;

struct Camera {
    cx: VisualTestAppContext,
    folder: PathBuf,
}

impl Camera {
    fn open(&mut self, back: &Backstage, area: Size<gpui::Pixels>) -> WindowHandle<Shell> {
        let services = back.services();
        self.cx
            .open_offscreen_window(area, |window, cx| {
                use gpui::AppContext;
                cx.new(|cx| Shell::new(services, window, cx))
            })
            .unwrap()
    }

    fn wait(&mut self, window: WindowHandle<Shell>, screen: Screen) {
        until(&format!("layar {screen:?}"), || {
            self.cx.run_until_parked();
            window.read_with(&self.cx, |shell, _| shell.screen()).unwrap() == screen
        });
    }

    fn press(&mut self, window: WindowHandle<Shell>, keys: &str) {
        for key in keys.split(' ') {
            self.cx.simulate_keystrokes(window.into(), key);
            let keystroke = Keystroke { key: key.into(), ..Keystroke::default() };
            self.cx.simulate_event(window.into(), KeyUpEvent { keystroke });
        }
    }

    /// Membuka menu rail lewat papan ketik. Di depannya ada tombol otomasi, akun, dan kunci, dan fokus kembali ke awal
    /// setiap kali halamannya berganti.
    fn turn_to(&mut self, window: WindowHandle<Shell>, screen: Screen) {
        self.turn_past(window, AUTOMATION, screen);
    }

    /// Dengan `before` tombol lagi di header, yaitu persetujuan dan satu tombol otomasi.
    fn turn_past(&mut self, window: WindowHandle<Shell>, before: usize, screen: Screen) {
        let menus = [
            Screen::Workspace,
            Screen::Crew,
            Screen::Tasks,
            Screen::Inbox,
            Screen::Knowledge,
            Screen::History,
            Screen::Usage,
            Screen::Models,
            Screen::Settings,
        ];
        let index = menus.iter().position(|known| *known == screen).unwrap();
        self.tab(window, before + index + 3);
        self.press(window, "enter");
        self.wait(window, screen);
    }

    /// Membuka persetujuan yang pertama menunggu lewat tombol di header, yang tidak ada di Kantor.
    fn review(&mut self, window: WindowHandle<Shell>) {
        self.turn_to(window, Screen::Crew);
        self.press(window, "tab enter");
        self.wait(window, Screen::Workflows);
    }

    fn tab(&mut self, window: WindowHandle<Shell>, times: usize) {
        for _ in 0..times {
            self.press(window, "tab");
        }
    }

    #[cfg(not(feature = "pilot"))]
    fn click(&mut self, window: WindowHandle<Shell>, x: f32, y: f32) {
        self.cx.simulate_click(window.into(), gpui::point(px(x), px(y)), gpui::Modifiers::default());
        self.cx.run_until_parked();
    }

    /// Menekan tombol yang sekian Tab dari awal layarnya.
    fn choose(&mut self, window: WindowHandle<Shell>, tabs: usize) {
        self.tab(window, tabs);
        self.press(window, "enter");
        self.cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(150));
    }

    /// Layar mendengar perubahan yang tidak berasal darinya paling lambat pada detak berikutnya.
    fn shoot_later(&mut self, window: WindowHandle<Shell>, name: &str) {
        std::thread::sleep(Duration::from_millis(1100));
        self.shoot(window, name);
    }

    /// Perkenalan digambar menurut jam uji, sekian milidetik sesudah babaknya mulai.
    fn shoot_after(&mut self, window: WindowHandle<Shell>, ms: u64, name: &str) {
        for _ in 0..ms / 20 {
            self.cx.advance_clock(Duration::from_millis(20));
        }
        self.shoot(window, name);
    }

    fn shoot(&mut self, window: WindowHandle<Shell>, name: &str) {
        // Halaman yang baru dibuka selesai bergeser masuk lebih dulu.
        self.cx.advance_clock(Duration::from_millis(400));
        window.update(&mut self.cx, |_, window, _| window.refresh()).unwrap();
        for _ in 0..40 {
            self.cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(10));
        }
        let image = self.cx.capture_screenshot(window.into()).unwrap();
        image.save(self.folder.join(format!("{name}.png"))).unwrap();
        println!("{name}");
    }
}

fn wide() -> Size<gpui::Pixels> {
    size(px(1280.), px(800.))
}

/// Alur contoh sampai checklist selesai, dengan satu revisi dan satu dokumen.
fn work(back: &Backstage, camera: &mut Camera, window: WindowHandle<Shell>) {
    let app = &back.app;
    let board = || app.opened().unwrap().unwrap().board;
    let task = |index: usize| board().tasks[index].clone();
    let run = |index: usize, sources: &[Source]| {
        let wanted = task(index);
        app.start_task(&wanted.id, wanted.version, None, sources, &new_id()).unwrap();
        until("hasil siap ditinjau", || task(index).status == TaskStatus::Review);
    };
    let look = |change: &dyn Fn(&mut View)| {
        let mut view = board().view.clone();
        change(&mut view);
        app.look(view).unwrap();
    };
    let review = |index: usize, decision, note| {
        look(&|view| view.task_id = Some(task(index).id));
        let run_id = board().detail.as_ref().unwrap().runs[0].id.clone();
        let expected_version = task(index).version;
        app.review(&NewReview { run_id: &run_id, expected_version, decision, note }).unwrap();
    };

    camera.turn_to(window, Screen::Tasks);
    camera.shoot_later(window, "10-tugas-kosong");
    app.create_example(&new_id()).unwrap();
    camera.shoot_later(window, "10b-tugas-contoh");
    let project = board().view.project_id.clone().unwrap();
    let path = back.data.join("catatan-produk.md");
    let notes =
        "# Kopi susu gula aren\n\nHarga Rp18.000 sampai 31 Januari.\nTersedia di semua gerai Malang.\n\n";
    std::fs::write(&path, notes.repeat(12)).unwrap();
    app.import_file(&project, &path, &new_id()).unwrap();
    let version = board().documents[0].latest.clone();
    run(0, &[Source { version_id: version.id.clone(), start: 25, end: 58 }]);
    look(&|view| view.task_id = Some(task(0).id));
    camera.shoot_later(window, "10c-tugas-ditinjau");
    review(0, Decision::RevisionRequested, "Sebutkan juga gerainya.");
    run(0, &[]);
    review(0, Decision::Approved, "");
    run(1, &[]);
    review(1, Decision::Approved, "");
    run(2, &[]);
    camera.shoot_later(window, "10d-tugas-checklist");
    look(&|view| view.task_id = Some(task(0).id));
    let tall = camera.open(back, size(px(1280.), px(1700.)));
    camera.turn_to(tall, Screen::Tasks);
    camera.shoot_later(tall, "10e-tugas-lengkap");
    camera.turn_to(tall, Screen::Settings);
    camera.shoot_later(tall, "13-pengaturan-lengkap");
    let form = camera.open(back, wide());
    camera.turn_to(form, Screen::Tasks);
    // Menu rail, workflow, proyek, dua tombol proyek, lalu tombol tugas baru.
    camera.tab(form, AUTOMATION + 16);
    camera.press(form, "enter");
    camera.shoot_later(form, "10f-tugas-isian");
    let small = camera.open(back, size(px(720.), px(560.)));
    camera.turn_to(small, Screen::Tasks);
    camera.shoot_later(small, "10g-tugas-720");
    let small = camera.open(back, size(px(960.), px(640.)));
    camera.turn_to(small, Screen::Tasks);
    camera.shoot_later(small, "10h-tugas-960");

    camera.turn_to(window, Screen::Knowledge);
    look(&|view| view.reading = Some((version.id.clone(), 0)));
    camera.shoot_later(window, "11-pengetahuan");
    look(&|view| view.query = "gerai".into());
    camera.shoot_later(window, "11b-pengetahuan-cari");
    camera.turn_to(window, Screen::Usage);
    camera.shoot_later(window, "12-pemakaian");
    let dark = DeviceSettings { theme: Theme::Dark, ..DeviceSettings::default() };
    app.change_device_settings(&dark).unwrap();
    camera.shoot_later(window, "12b-pemakaian-gelap");
    camera.turn_to(window, Screen::Tasks);
    camera.shoot_later(window, "10i-tugas-gelap");
    app.change_device_settings(&DeviceSettings { theme: Theme::Light, ..dark }).unwrap();
    camera.turn_to(window, Screen::Workspace);
    camera.shoot_later(window, "6i-kantor-bekerja");
}

/// Pembuka dan tiga babak, di jendela biasa, yang terkecil, dan saat gerakan dikurangi.
fn introduction(camera: &mut Camera) {
    let back = Backstage::first_time();
    let window = camera.open(&back, wide());
    camera.shoot_after(window, 300, "20-pembuka-awal");
    camera.shoot_after(window, 2600, "20b-pembuka");
    camera.press(window, "enter");
    camera.shoot_after(window, 40, "20c-babak-1-masuk");
    camera.shoot_after(window, 6000, "20d-babak-1");
    camera.press(window, "right");
    camera.shoot_after(window, 3000, "20e-babak-2");
    camera.shoot_after(window, 4400, "20f-babak-2-selesai");
    camera.press(window, "right");
    camera.shoot_after(window, 2600, "20g-babak-3");
    for (area, name) in [(size(px(720.), px(560.)), "720"), (size(px(1680.), px(1000.)), "1680")] {
        let window = camera.open(&back, area);
        camera.shoot_after(window, 2600, &format!("21-pembuka-{name}"));
        camera.press(window, "enter");
        for chapter in 1..=3 {
            camera.shoot_after(window, 3000, &format!("21-babak-{chapter}-{name}"));
            camera.press(window, "right");
        }
    }
    back.os.reduces_motion.store(true, SeqCst);
    let window = camera.open(&back, wide());
    camera.shoot(window, "22-pembuka-diam");
}

/// Layar yang sama di atas jendela tembus pandang.
fn glass(camera: &mut Camera) {
    let back = Backstage::new();
    back.os.is_glass.store(true, SeqCst);
    let window = camera.open(&back, wide());
    camera.shoot(window, "23-kaca-masuk");
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let app = &back.app;
    let id = app.create_workspace("Alfa Sentosa", "Rencana kuartal pertama", &new_id()).unwrap();
    app.create_workspace("Alfa Sentosa", "Riset pasar Jawa Timur", &new_id()).unwrap();
    camera.wait(window, Screen::Home);
    camera.shoot_later(window, "23b-kaca-beranda");
    app.open_workspace(&id).unwrap();
    app.create_example(&new_id()).unwrap();
    camera.wait(window, Screen::Workspace);
    for (theme, name) in [(Theme::Light, "terang"), (Theme::Dark, "gelap")] {
        app.change_device_settings(&DeviceSettings { theme, ..DeviceSettings::default() }).unwrap();
        for (screen, page) in
            [(Screen::Workspace, "kantor"), (Screen::Tasks, "tugas"), (Screen::Settings, "pengaturan")]
        {
            // Menekan menu yang sudah terbuka tidak memindahkan fokus, jadi hitungan Tab berikutnya akan meleset.
            if window.read_with(&camera.cx, |shell, _| shell.screen()).unwrap() != screen {
                camera.turn_to(window, screen);
            }
            camera.shoot_later(window, &format!("24-kaca-{page}-{name}"));
        }
    }
    let small = camera.open(&back, size(px(720.), px(560.)));
    camera.shoot_later(small, "24b-kaca-720");
    app.lock();
    camera.wait(window, Screen::Locked);
    camera.shoot(window, "24c-kaca-terkunci");
}

fn connect(
    app: &AppService,
    provider: Provider,
    region: Option<Region>,
    base: Option<&str>,
    model: &str,
    key: &SecretString,
) {
    let new =
        NewModel::new(provider, region, base, model, key, Price { input: 2_500_000, output: 10_000_000 })
            .unwrap();
    let proof = Proof::for_test(new.act(), Duration::ZERO);
    app.connect_model(&new, Confirmation::Os(proof)).unwrap();
}

/// Koneksi, izin, dan pratinjau pengiriman. Providernya tidak ada, dan tidak ada yang dikirim.
fn cloud(camera: &mut Camera) {
    let back = Backstage::with_provider("http://127.0.0.1:9".parse().unwrap());
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let app = &back.app;
    let id = app.create_workspace("Alfa Sentosa", "Kampanye kopi", &new_id()).unwrap();
    app.open_workspace(&id).unwrap();
    let key = SecretString::from("kunci-contoh-123");
    connect(app, Provider::QwenCloud, Some(Region::Singapore), None, "qwen4-max", &key);
    connect(app, Provider::Anthropic, None, None, "claude-opus-5-6", &key);
    let proof = Proof::for_test(whole_workspace(), Duration::ZERO);
    app.allow_cloud(Confirmation::Os(proof)).unwrap();
    let limits = CostLimits { daily: Some(2_000_000), monthly: Some(25_000_000) };
    app.create_example(&new_id()).unwrap();
    let mut view = app.opened().unwrap().unwrap().board.view.clone();
    let board = app.opened().unwrap().unwrap().board;
    view.task_id = board.tasks.iter().find(|task| !task.is_blocked()).map(|task| task.id.clone());
    app.look(view).unwrap();
    app.set_cost_limits(limits, Confirmation::Os(Proof::for_test(cost_limits_act(limits), Duration::ZERO)))
        .unwrap();

    let tall = size(px(1280.), px(2400.));
    let window = camera.open(&back, tall);
    camera.turn_to(window, Screen::Models);
    camera.shoot_later(window, "14-model-cloud");
    for (area, name) in [(wide(), "15"), (size(px(720.), px(560.)), "15b")] {
        let window = camera.open(&back, area);
        camera.turn_to(window, Screen::Tasks);
        // Akun, kunci, menu, workflow, proyek, tugas baru, pencarian, tiga tugas, model lokal, lalu Claude.
        camera.press(window, &["tab"; 23].join(" "));
        camera.press(window, "enter");
        camera.shoot(window, &format!("{name}-pilih-model"));
        camera.press(window, "tab tab tab enter");
        std::thread::sleep(Duration::from_millis(300));
        camera.cx.advance_clock(Duration::from_secs(1));
        camera.shoot(window, &format!("{name}-pratinjau"));
    }

    // Layanan dengan alamat sendiri, sesudah kelima provider lain.
    let base = Some("https://ai.contoh.com/v1");
    connect(app, Provider::Compatible, None, base, "model-contoh", &key);
    let window = camera.open(&back, tall);
    camera.turn_to(window, Screen::Models);
    camera.shoot_later(window, "14b-kompatibel");
}

/// Katalog sungguhan di perangkat 8 GB, dengan runtime dan Hugging Face palsu.
fn models(camera: &mut Camera) {
    let mut rig = rig_of_8_gb();
    let small = Rig::default().catalog[0];
    rig.catalog = Box::leak([&[small][..], ENTRIES].concat().into_boxed_slice());
    rig.hub.then(rig.serves(0).slow(Duration::from_secs(20)));
    let back = Backstage::with_rig(rig);
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let app = &back.app;
    let id = app.create_workspace("Alfa Sentosa", "Kampanye kopi", &new_id()).unwrap();
    app.open_workspace(&id).unwrap();
    app.create_example(&new_id()).unwrap();
    let import = |name: &str, content: String| {
        let path = back.data.join(name);
        std::fs::write(&path, content).unwrap();
        app.import_model(&path).unwrap();
    };
    let window = camera.open(&back, wide());
    camera.turn_to(window, Screen::Models);
    camera.shoot_later(window, "16-model-kosong");
    import("asisten-internal-q4.gguf", gguf("llama", 4_000));
    until("impor diuji", || app.shelf().unwrap().installed.iter().any(|installed| installed.is_usable));
    import("catatan-rapat.gguf", "bukan model".into());
    app.download_model(small.id).unwrap();
    until("unduhan berjalan", || app.shelf().unwrap().transfers.iter().any(|moving| moving.received > 0));
    camera.shoot_later(window, "16b-model");
    // Tinggi, supaya model lain dan rinciannya terlihat sekaligus.
    let tall = camera.open(&back, size(px(1280.), px(2600.)));
    camera.turn_to(tall, Screen::Models);
    camera.shoot_later(tall, "16c-model-terpasang");
    let dark = DeviceSettings { theme: Theme::Dark, ..DeviceSettings::default() };
    app.change_device_settings(&dark).unwrap();
    camera.shoot_later(window, "16e-model-gelap");
    app.change_device_settings(&DeviceSettings { theme: Theme::Light, ..dark }).unwrap();
    let small = camera.open(&back, size(px(720.), px(900.)));
    camera.turn_to(small, Screen::Models);
    camera.shoot_later(small, "16g-model-720");
    let mut view = app.opened().unwrap().unwrap().board.view.clone();
    view.task_id = app.opened().unwrap().unwrap().board.tasks.first().map(|task| task.id.clone());
    app.look(view).unwrap();
    camera.turn_to(window, Screen::Tasks);
    camera.shoot_later(window, "16f-tugas-model-lokal");
}

/// Workflow aplikasi dengan desktop tiruan. Yang tersimpan diisi langsung, dan yang dipilih ditekan di layar.
fn flows(camera: &mut Camera) {
    let back = Backstage::new();
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let app = &back.app;
    let id = app.create_workspace("Alfa Sentosa", "Kampanye kopi", &new_id()).unwrap();
    app.open_workspace(&id).unwrap();
    app.create_example(&new_id()).unwrap();
    // Dari awal layar Tugas: header, sembilan menu, lalu tombol Workflow aplikasi.
    let enter = |camera: &mut Camera, area, before: usize| {
        let window = camera.open(&back, area);
        camera.turn_past(window, before, Screen::Tasks);
        camera.tab(window, before + 12);
        camera.press(window, "enter");
        camera.wait(window, Screen::Workflows);
        window
    };
    back.screen.screen().permission = Permission::Missing;
    let window = enter(camera, wide(), 1);
    camera.shoot_later(window, "17-workflow-kosong");
    back.screen.screen().permission = Permission::Granted;

    let proof = |act: Act| Confirmation::Os(Proof::for_test(act, Duration::ZERO));
    app.release_automation(proof(Purpose::ReleaseStop.into())).unwrap();
    let target = back.runtime.block_on(app.register_app(&editor().id)).unwrap();
    let grant = proof(Act::on(Purpose::GrantTarget, &target));
    back.runtime.block_on(app.enable_target(&target, 1, ActionKey::PLANNABLE, grant)).unwrap();
    let step = |action, ask: Option<&str>| StepDraft {
        ask: ask.map(Into::into),
        ..StepDraft::new(target.clone(), action)
    };
    let field = |label| control(ControlKind::TextField, label);
    let read = step(Action::Read { control: control(ControlKind::TextArea, "Isi") }, None);
    let title = step(
        Action::SetText { control: field("Judul"), value: String::new() },
        Some("Judul laporan minggu ini?"),
    );
    let body = step(
        Action::SetText {
            control: control(ControlKind::TextArea, "Isi"),
            value: "Halo tim,\n\nPromosi kopi susu gula aren berjalan sampai 31 Januari.\n\tHarga: Rp18.000\nSalam".into(),
        },
        None,
    );
    let send = step(Action::Invoke { control: control(ControlKind::Button, "Kirim"), expect: None }, None);
    let sign = Expect { control: field("Judul"), text: "Terkirim".into() };
    let sure =
        step(Action::Invoke { control: control(ControlKind::Button, "Kirim"), expect: Some(sign) }, None);
    let project = app.opened().unwrap().unwrap().board.projects[0].id.clone();
    let flow = app.create_workflow(&project, "Kirim laporan mingguan", &new_id()).unwrap();
    let first = Definition::new(vec![read.clone(), title.clone(), send]);
    let version = app.save_workflow(&flow, 1, &first).unwrap();
    app.activate_workflow(&flow, 2, &version).unwrap();
    app.save_workflow(&flow, 3, &Definition::new(vec![read, title, body, sure])).unwrap();

    let tall = enter(camera, size(px(1280.), px(1500.)), 1);
    // Kembali, lalu daftar workflow.
    camera.tab(tall, 1 + 12 + 1);
    camera.press(tall, "enter");
    camera.shoot_later(tall, "17b-workflow-versi");
    let window = enter(camera, wide(), 1);
    camera.tab(window, 1 + 12 + 3);
    camera.press(window, "enter");
    camera.shoot_later(window, "17c-aplikasi");
    camera.press(window, "tab enter");
    std::thread::sleep(Duration::from_millis(300));
    camera.shoot(window, "17d-cari-aplikasi");

    let run = app.request_flow(&flow, &["Laporan minggu ke-52".into()], &new_id()).unwrap();
    let ask = |camera: &mut Camera, area, name: &str| {
        let window = camera.open(&back, area);
        std::thread::sleep(Duration::from_millis(100));
        camera.review(window);
        std::thread::sleep(Duration::from_millis(300));
        camera.shoot(window, name);
        window
    };
    ask(camera, wide(), "18-sheet-rencana");
    let window = camera.open(&back, wide());
    camera.shoot_later(window, "17g-kantor-antrean");
    let answer = || {
        let ask = app.ask_approval(&run).unwrap();
        app.decide(&ask, true, ask.proof.clone().map(proof)).unwrap();
    };
    let waits_for = |ordinal: usize| {
        until("langkah berikutnya menunggu", || {
            let flow = app.opened().unwrap().unwrap().board.flows[0].clone();
            flow.steps[ordinal - 1].status == cosmus_app_core::automation::StepStatus::AwaitingApproval
        });
    };
    answer();
    waits_for(2);
    let window = ask(camera, wide(), "18b-sheet-langkah");
    camera.press(window, "escape");
    camera.shoot(window, "18c-run-menunggu");
    ask(camera, size(px(960.), px(640.)), "18d-sheet-960");
    ask(camera, size(px(720.), px(560.)), "18e-sheet-720");
    let dark = DeviceSettings { theme: Theme::Dark, ..DeviceSettings::default() };
    app.change_device_settings(&dark).unwrap();
    answer();
    waits_for(3);
    ask(camera, wide(), "18f-sheet-gelap");
    back.screen.screen().end = Some(cosmus_platform_bridge::Outcome::Uncertain);
    answer();
    until("perlu verifikasi", || {
        let flow = app.opened().unwrap().unwrap().board.flows[0].clone();
        flow.status == cosmus_app_core::automation::FlowStatus::NeedsConfirmation
    });
    camera.shoot_later(window, "18g-perlu-verifikasi-gelap");
    app.change_device_settings(&DeviceSettings { theme: Theme::Light, ..dark }).unwrap();

    let window = enter(camera, size(px(1280.), px(1500.)), 1);
    camera.tab(window, 1 + 12 + 1);
    camera.press(window, "enter");
    // Dari tombol versi baru ke tombol ubah langkah.
    camera.shoot_later(window, "17e-workflow-aktif");
    app.stop_automation().unwrap();
    camera.shoot_later(window, "17f-berhenti");
}

/// Menyusun workflow bertahap: isiannya, langkah yang diubah, pertanyaan sebelum pindah, dan persetujuan tahap kedua.
fn composing(camera: &mut Camera) {
    let back = Backstage::new();
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let app = &back.app;
    let id = app.create_workspace("Alfa Sentosa", "Kampanye kopi", &new_id()).unwrap();
    app.open_workspace(&id).unwrap();
    app.create_example(&new_id()).unwrap();
    let proof = |act: Act| Confirmation::Os(Proof::for_test(act, Duration::ZERO));
    app.release_automation(proof(Purpose::ReleaseStop.into())).unwrap();
    let target = back.runtime.block_on(app.register_app(&editor().id)).unwrap();
    let grant = proof(Act::on(Purpose::GrantTarget, &target));
    back.runtime.block_on(app.enable_target(&target, 1, ActionKey::PLANNABLE, grant)).unwrap();
    back.screen.screen().fields.insert("Isi".into(), "PT Contoh\nNo. Faktur: INV-0042".into());
    let name = "Nomor faktur";
    let take = Take { name: name.into(), kind: ValueKind::Code, after: Some("No. Faktur".into()) };
    let when = When { name: name.into(), is: Check::Begins, text: "INV-".into(), or_stop: true };
    let read = Action::Read { control: control(ControlKind::TextArea, "Isi") };
    let fill = Action::SetText { control: control(ControlKind::TextField, "Judul"), value: String::new() };
    let definition = Definition::new(vec![
        StepDraft { take: Some(take), ..StepDraft::new(&target, read) },
        StepDraft { fill: Some(name.into()), when: Some(when), ..StepDraft::new(&target, fill) },
    ]);
    let project = app.opened().unwrap().unwrap().board.projects[0].id.clone();
    let flow = app.create_workflow(&project, "Salin nomor faktur", &new_id()).unwrap();
    let version = app.save_workflow(&flow, 1, &definition).unwrap();
    app.activate_workflow(&flow, 2, &version).unwrap();

    let enter = |camera: &mut Camera, area| {
        let window = camera.open(&back, area);
        camera.turn_past(window, 1, Screen::Tasks);
        camera.choose(window, 1 + 12);
        camera.wait(window, Screen::Workflows);
        camera.choose(window, 1 + 12 + 1);
        window
    };
    let tall = enter(camera, size(px(1280.), px(2300.)));
    camera.shoot_later(tall, "46-bertahap-aktif");
    // Workflow baru, dua tombol aplikasi, ajukan, jadwalkan, lalu ubah langkah.
    camera.choose(tall, 6);
    camera.shoot_later(tall, "46b-susun");
    camera.choose(tall, 17 + 4);
    camera.shoot_later(tall, "46c-ubah-langkah");

    let run = app.request_flow(&flow, &[], &new_id()).unwrap();
    let window = camera.open(&back, wide());
    camera.review(window);
    camera.shoot_later(window, "46f-tahap-pertama");
    let ask = app.ask_approval(&run).unwrap();
    app.decide(&ask, true, ask.proof.clone().map(proof)).unwrap();
    until("tahap kedua", || app.opened().unwrap().unwrap().board.flows.len() == 2);
    camera.press(window, "escape");
    camera.shoot_later(window, "46g-tahap-menunggu");
    let window = camera.open(&back, wide());
    camera.review(window);
    camera.shoot_later(window, "46h-tahap-kedua");

    // Lebih dari satu permintaan: tombol di header membuka daftarnya.
    let press = |label| Action::Invoke { control: control(ControlKind::Button, label), expect: None };
    let read = Action::Read { control: control(ControlKind::TextArea, "Isi") };
    let steps = [read, press("Lampirkan"), press("Kirim")].map(|action| StepDraft::new(&target, action));
    let other = app.create_workflow(&project, "Kirim laporan mingguan", &new_id()).unwrap();
    let version = app.save_workflow(&other, 1, &Definition::new(steps.into())).unwrap();
    app.activate_workflow(&other, 2, &version).unwrap();
    app.request_flow(&other, &[], &new_id()).unwrap();
    for (area, name) in [(wide(), "47-antrean"), (size(px(720.), px(560.)), "47b-antrean-720")] {
        let window = camera.open(&back, area);
        camera.turn_to(window, Screen::Crew);
        camera.press(window, "tab enter");
        camera.wait(window, Screen::Queue);
        camera.shoot_later(window, name);
    }
    app.change_device_settings(&DeviceSettings { theme: Theme::Light, ..DeviceSettings::default() }).unwrap();
    let window = camera.open(&back, wide());
    camera.turn_to(window, Screen::Crew);
    camera.press(window, "tab enter");
    camera.wait(window, Screen::Queue);
    camera.shoot_later(window, "47c-antrean-terang");
}

/// Grid Kantor, halaman Agen, dan halaman Riwayat, dengan isi yang banyak dan nama yang panjang.
fn crew(camera: &mut Camera) {
    let back = Backstage::new();
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let app = &back.app;
    let id = app.create_workspace("Alfa Sentosa", "Kampanye kopi susu gula aren", &new_id()).unwrap();
    app.open_workspace(&id).unwrap();
    for _ in 0..3 {
        back.pass(2_000);
    }
    let window = camera.open(&back, wide());
    camera.wait(window, Screen::Workspace);
    camera.shoot_later(window, "30-kantor-kosong");
    app.create_example(&new_id()).unwrap();
    let board = || app.opened().unwrap().unwrap().board;
    let first = board().tasks[0].clone();
    app.start_task(&first.id, first.version, None, &[], &new_id()).unwrap();
    until("hasil siap ditinjau", || board().tasks[0].status == TaskStatus::Review);
    let rules = "Tulis dengan bahasa yang hangat. Jangan menjanjikan hal yang tidak ada di bahan.";
    let role = cosmus_app_core::RoleDraft {
        name: "Penulis konten media sosial",
        description: "Menyusun naskah singkat untuk media sosial.",
        instructions: rules,
    };
    let role = app.create_role(&role, &new_id()).unwrap();
    for (name, sprite) in
        [("Wulandari Kusumaningrum Prawirodirdjo", "tessa"), ("Bima", "bayu"), ("Lala", "luma")]
    {
        app.create_agent(&cosmus_app_core::AgentDraft { name, role_key: &role, sprite }, &new_id()).unwrap();
    }
    let bima = app.opened().unwrap().unwrap().office.agents[11].clone();
    app.set_agent_active(&bima.id, bima.version, false).unwrap();
    for (area, name) in [
        (wide(), "1280"),
        (size(px(720.), px(560.)), "720"),
        (size(px(960.), px(640.)), "960"),
        (size(px(1920.), px(1080.)), "1920"),
        (size(px(720.), px(1900.)), "720-penuh"),
    ] {
        let window = camera.open(&back, area);
        camera.shoot_later(window, &format!("31-kantor-{name}"));
    }
    camera.turn_to(window, Screen::Crew);
    camera.shoot_later(window, "32-agen");
    // Header, sembilan menu, lalu Tambah agen.
    camera.tab(window, 13);
    camera.press(window, "enter");
    camera.shoot_later(window, "32b-agen-baru");
    let tall = camera.open(&back, size(px(1280.), px(1300.)));
    camera.turn_to(tall, Screen::Crew);
    camera.shoot_later(tall, "32c-agen-lengkap");
    camera.tab(tall, 13);
    camera.press(tall, "enter");
    // Tiga belas agen di daftar, nama, lalu peran.
    camera.tab(tall, 15);
    camera.press(tall, "enter");
    camera.shoot_later(tall, "32d-agen-baru-peran");
    let small = camera.open(&back, size(px(720.), px(560.)));
    camera.turn_to(small, Screen::Crew);
    camera.shoot_later(small, "32e-agen-720");
    let tall = camera.open(&back, size(px(1280.), px(1100.)));
    camera.turn_to(tall, Screen::History);
    camera.shoot_later(tall, "33-riwayat");
    let small = camera.open(&back, size(px(720.), px(900.)));
    camera.turn_to(small, Screen::History);
    camera.shoot_later(small, "33b-riwayat-720");
    let dark = DeviceSettings { theme: Theme::Dark, ..DeviceSettings::default() };
    app.change_device_settings(&dark).unwrap();
    let window = camera.open(&back, wide());
    camera.shoot_later(window, "34-kantor-gelap");
}

/// Halaman Kantor pada tiap ukuran jendela yang dijanjikan, dengan satu hasil yang menunggu dan riwayat yang berisi.
fn office(camera: &mut Camera, part: &str) {
    let back = Backstage::new();
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let app = &back.app;
    let id = app.create_workspace("Alfa Sentosa", "Rencana kuartal pertama", &new_id()).unwrap();
    app.open_workspace(&id).unwrap();
    // Pekerja latarnya ikut jendela pertama.
    let window = camera.open(&back, wide());
    camera.wait(window, Screen::Workspace);
    if part == "kantor" {
        camera.shoot_later(window, "40-kantor-baru");
    }
    app.create_example(&new_id()).unwrap();
    let board = || app.opened().unwrap().unwrap().board;
    let run = |index: usize| {
        let wanted = board().tasks[index].clone();
        app.start_task(&wanted.id, wanted.version, None, &[], &new_id()).unwrap();
        until("hasil siap ditinjau", || board().tasks[index].status == TaskStatus::Review);
        app.look(View { task_id: Some(wanted.id), ..board().view.clone() }).unwrap();
    };
    let answer = |index: usize, decision, note| {
        let run_id = board().detail.as_ref().unwrap().runs[0].id.clone();
        let expected_version = board().tasks[index].version;
        app.review(&NewReview { run_id: &run_id, expected_version, decision, note }).unwrap();
    };
    run(0);
    answer(0, Decision::RevisionRequested, "Sebutkan juga gerainya.");
    run(0);
    answer(0, Decision::Approved, "");
    run(1);
    app.decline_backup().unwrap();
    let shoot = |camera: &mut Camera, (width, height): (f32, f32), name: String| {
        let window = camera.open(&back, size(px(width), px(height)));
        camera.wait(window, Screen::Workspace);
        // "Nanti saja" di kartu persiapan. Di jendela sempit ada satu tombol di depannya, dan di satu kolom antreannya
        // juga di depannya.
        camera.tab(window, LATER + usize::from(width < 1120.) + usize::from(width < 978.));
        camera.press(window, "enter");
        // Bagian CPU baru terbaca pada cuplikan kedua.
        for _ in 0..2 {
            back.pass(150_000);
            std::thread::sleep(Duration::from_millis(1100));
        }
        camera.shoot(window, &name);
    };
    match part {
        "kantor" => {
            for area in [(720., 560.), (1024., 768.), (1280., 800.), (1440., 900.), (1920., 1080.)] {
                shoot(camera, area, format!("41-kantor-{}", area.0));
            }
        }
        "kantor-penuh" => {
            shoot(camera, (720., 1900.), "41b-kantor-720-penuh".into());
            shoot(camera, (1024., 1700.), "41b-kantor-1024-penuh".into());
            app.show_office_as(OfficeView::List, false).unwrap();
            shoot(camera, (1280., 800.), "41c-kantor-daftar".into());
        }
        "kantor-tema" => {
            for is_glass in [false, true] {
                back.os.is_glass.store(is_glass, SeqCst);
                for (theme, name) in [(Theme::Dark, "gelap"), (Theme::Light, "terang")] {
                    let settings = DeviceSettings { theme, ..DeviceSettings::default() };
                    app.change_device_settings(&settings).unwrap();
                    let name = format!("42-kantor-{name}{}", if is_glass { "-kaca" } else { "" });
                    shoot(camera, (1280., 800.), name);
                }
            }
        }
        _ => crowded(camera, &back, shoot),
    }
}

/// Tugas yang siap dimulai dari Kantor dan dari halamannya, dengan dan tanpa model di perangkat ini.
fn ready(camera: &mut Camera) {
    for has_model in [true, false] {
        let back = if has_model {
            Backstage::new()
        } else {
            Backstage::with_model(std::sync::Arc::new(cosmus_ai_gateway::NoModel))
        };
        back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
        let app = &back.app;
        let id = app.create_workspace("Alfa Sentosa", "Rencana kuartal pertama", &new_id()).unwrap();
        app.open_workspace(&id).unwrap();
        app.create_example(&new_id()).unwrap();
        app.decline_backup().unwrap();
        let opened = || app.opened().unwrap().unwrap();
        let project_id = opened().board.view.project_id.clone().unwrap();
        let agents = opened().office.agents.clone();
        for (index, (title, template)) in [
            ("Checklist pembukaan gerai", Template::Checklist),
            ("Rencana promosi kopi susu gula aren untuk tiga gerai di Jawa Timur", Template::Brief),
            ("Rangkum catatan produk", Template::Brief),
        ]
        .into_iter()
        .enumerate()
        {
            let draft = TaskDraft {
                title,
                instructions: "Tulis singkat.",
                agent_id: Some(&agents[index + 3].id),
                template,
                waits_for: &[],
                terms: Terms::default(),
            };
            app.create_task(&project_id, &draft, &new_id()).unwrap();
        }
        let first = opened().board.tasks[0].id.clone();
        app.look(View { task_id: Some(first), ..opened().board.view.clone() }).unwrap();
        let kind = if has_model { "model" } else { "tanpa-model" };
        for theme in [Theme::Light, Theme::Dark] {
            app.change_device_settings(&DeviceSettings { theme, ..DeviceSettings::default() }).unwrap();
            let name = if theme == Theme::Light { "terang" } else { "gelap" };
            let window = camera.open(&back, size(px(1280.), px(1000.)));
            camera.wait(window, Screen::Workspace);
            camera.tab(window, LATER);
            camera.press(window, "enter");
            camera.shoot_later(window, &format!("44-siap-{kind}-{name}"));
            camera.turn_to(window, Screen::Tasks);
            camera.shoot_later(window, &format!("45-tugas-{kind}-{name}"));
        }
        let small = camera.open(&back, size(px(720.), px(1700.)));
        camera.shoot_later(small, &format!("44-siap-{kind}-720"));
        let middle = camera.open(&back, size(px(1024.), px(1100.)));
        camera.shoot_later(middle, &format!("44-siap-{kind}-1024"));
    }
}

/// Impor di Pengetahuan, dan hasil bertabel yang bisa disimpan.
fn documents(camera: &mut Camera) {
    let back = Backstage::new();
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let app = &back.app;
    let id = app.create_workspace("Alfa Sentosa", "Stok gudang", &new_id()).unwrap();
    app.open_workspace(&id).unwrap();
    app.decline_backup().unwrap();
    // Pekerjanya hidup bersama jendelanya.
    let window = camera.open(&back, wide());
    camera.wait(window, Screen::Workspace);
    let project_id = app.create_project("Gudang", &new_id()).unwrap();
    let opened = || app.opened().unwrap().unwrap();
    let path = back.data.join("Stok gudang.md");
    let table = "| Barang | Jumlah |\n| --- | --- |\n| Kertas A4 | 40 |\n| Tinta hitam | 12 |\n";
    std::fs::write(&path, format!("## Mei\n\n{table}\n## Juni\n\n{table}")).unwrap();
    app.import_file(&project_id, &path, &new_id()).unwrap();
    let agent = opened().office.agents[0].id.clone();
    let draft = TaskDraft {
        title: "Bandingkan stok dua bulan",
        instructions: "Bandingkan stok Mei dan Juni.",
        agent_id: Some(&agent),
        template: Template::Brief,
        waits_for: &[],
        terms: Terms::default(),
    };
    let task = app.create_task(&project_id, &draft, &new_id()).unwrap();
    let version_id = opened().board.documents[0].latest.id.clone();
    let end = opened().board.documents[0].latest.chars;
    let source = cosmus_app_core::Source { version_id: version_id.clone(), start: 0, end };
    app.start_task(&task, opened().board.tasks[0].version, None, &[source], &new_id()).unwrap();
    until("hasil siap ditinjau", || opened().board.tasks[0].status == TaskStatus::Review);
    let view = View { task_id: Some(task), reading: Some((version_id, 0)), ..opened().board.view.clone() };
    app.look(view).unwrap();
    for theme in [Theme::Light, Theme::Dark] {
        app.change_device_settings(&DeviceSettings { theme, ..DeviceSettings::default() }).unwrap();
        let name = if theme == Theme::Light { "terang" } else { "gelap" };
        for (width, height) in [(1280., 1300.), (720., 1900.)] {
            let window = camera.open(&back, size(px(width), px(height)));
            camera.turn_to(window, Screen::Tasks);
            camera.shoot_later(window, &format!("60-hasil-{name}-{width}"));
            camera.turn_to(window, Screen::Knowledge);
            camera.shoot_later(window, &format!("61-pengetahuan-{name}-{width}"));
        }
    }
}

/// Nama yang panjang, lima belas agen, dan lebih banyak permintaan daripada yang muat di antreannya.
fn crowded(camera: &mut Camera, back: &Backstage, shoot: impl Fn(&mut Camera, (f32, f32), String)) {
    let app = &back.app;
    let opened = || app.opened().unwrap().unwrap();
    let role = opened().office.agents[0].role_key.clone();
    let name = "Wulandari Kusumaningrum Prawirodirdjo";
    let project_id = opened().board.view.project_id.clone().unwrap();
    for (index, sprite) in ["tessa", "bayu", "luma", "raka", "mira"].into_iter().enumerate() {
        let id = app.create_agent(&AgentDraft { name, role_key: &role, sprite }, &new_id()).unwrap();
        let title = format!(
            "Susun rencana promosi kopi susu gula aren untuk {} gerai di Jawa Timur dan Bali sampai akhir tahun",
            index + 3
        );
        let draft = TaskDraft {
            title: &title,
            instructions: "Tulis singkat.",
            agent_id: Some(&id),
            template: Template::Brief,
            waits_for: &[],
            terms: Terms::default(),
        };
        app.create_task(&project_id, &draft, &new_id()).unwrap();
        let task = || opened().board.tasks.iter().find(|task| task.title == title).unwrap().clone();
        app.start_task(&task().id, task().version, None, &[], &new_id()).unwrap();
        until("hasil siap ditinjau", || task().status == TaskStatus::Review);
    }
    shoot(camera, (1280., 1000.), "43-kantor-ramai".into());
    shoot(camera, (1024., 1000.), "43-kantor-ramai-1024".into());
}

/// Aplikasi yang tidak menyebutkan kontrolnya, jadi dibaca dan ditekan lewat layar.
fn on_screen(camera: &mut Camera) {
    let tall = size(px(1280.), px(1400.));
    let back = Backstage::with_model(Planner::new());
    {
        let mut screen = back.screen.screen();
        (screen.has_controls, screen.screen_permission) = (false, Permission::Missing);
        screen.marks = ["Judul", "Laporan minggu ke-52", "Kirim"].map(Into::into).into();
    }
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let app = &back.app;
    let id = app.create_workspace("Alfa Sentosa", "Kampanye kopi", &new_id()).unwrap();
    app.open_workspace(&id).unwrap();
    app.create_example(&new_id()).unwrap();
    let board = || app.opened().unwrap().unwrap().board;
    let proof = |act: Act| Confirmation::Os(Proof::for_test(act, Duration::ZERO));
    app.release_automation(proof(Purpose::ReleaseStop.into())).unwrap();
    let target = back.runtime.block_on(app.register_app(&editor().id)).unwrap();
    let grant = proof(Act::on(Purpose::GrantTarget, &target));
    let allowed = [ActionKey::ScreenRead, ActionKey::ScreenType, ActionKey::ScreenPress];
    back.runtime.block_on(app.enable_target(&target, 1, &allowed, grant)).unwrap();
    // Sampai tombol Workflow aplikasi, lalu `tabs` lagi dari awal layar itu.
    let enter = |camera: &mut Camera, area, tabs: usize| {
        let window = camera.open(&back, area);
        camera.turn_to(window, Screen::Tasks);
        camera.tab(window, 1 + 10);
        camera.press(window, "enter");
        camera.wait(window, Screen::Workflows);
        camera.tab(window, 1 + 12 + tabs);
        camera.press(window, "enter");
        window
    };
    // Minta izin, workflow baru, lalu aplikasinya.
    let window = enter(camera, tall, 3);
    camera.shoot_later(window, "23-izin-layar");
    back.screen.screen().screen_permission = Permission::Granted;

    let mark = |text: &str| Mark { text: text.into(), window: None };
    let typed =
        Action::ScreenType { mark: mark("Judul"), place: Place::Right, value: "Laporan minggu ke-52".into() };
    let pressed = Action::ScreenPress { mark: mark("Kirim"), expect: Some("Terkirim".into()) };
    let steps = [typed, pressed].map(|action| StepDraft::new(target.clone(), action)).to_vec();
    let project = board().projects[0].id.clone();
    let flow = app.create_workflow(&project, "Isi laporan di aplikasi lama", &new_id()).unwrap();
    let version = app.save_workflow(&flow, 1, &Definition::new(steps)).unwrap();
    app.activate_workflow(&flow, 2, &version).unwrap();
    let window = enter(camera, size(px(1280.), px(1700.)), 1);
    camera.shoot_later(window, "23b-workflow-layar");

    let empty = app.create_workflow(&project, "Catat stok di kasir", &new_id()).unwrap();
    let window = enter(camera, size(px(1280.), px(1100.)), 1);
    // Workflow lama, workflow baru, aplikasi, tambah aplikasi, lalu ubah langkah.
    camera.tab(window, 5);
    camera.press(window, "enter");
    // Fokusnya kembali ke awal, dan daftar di kiri dilewati. Aplikasi, mengetik lewat layar, lalu periksa.
    camera.tab(window, 1 + 12 + 1);
    camera.press(window, "enter tab tab enter tab tab enter");
    std::thread::sleep(Duration::from_millis(300));
    camera.shoot_later(window, "23b2-periksa");
    camera.press(window, "tab enter tab tab tab tab enter tab tab tab");
    camera.cx.simulate_input(window.into(), "Laporan minggu ke-52");
    camera.shoot_later(window, "23b3-susun");
    app.set_workflow_state(&empty, 1, cosmus_domain::automation::WorkflowState::Archived).unwrap();

    let run = app.request_flow(&flow, &[], &new_id()).unwrap();
    for (ordinal, name) in [(1, "23c-sheet-ketik"), (2, "23d-sheet-klik")] {
        let ask = app.ask_approval(&run).unwrap();
        app.decide(&ask, true, ask.proof.clone().map(proof)).unwrap();
        until("langkahnya menunggu", || {
            let flow = board().flows[0].clone();
            flow.steps[ordinal - 1].status == cosmus_app_core::automation::StepStatus::AwaitingApproval
        });
        for (area, name) in [(wide(), name.to_owned()), (size(px(720.), px(560.)), format!("{name}-720"))] {
            let window = camera.open(&back, area);
            std::thread::sleep(Duration::from_millis(100));
            camera.review(window);
            std::thread::sleep(Duration::from_millis(300));
            camera.shoot(window, &name);
        }
    }
    app.stop_automation().unwrap();
    app.release_automation(proof(Purpose::ReleaseStop.into())).unwrap();

    let goal = "Isi judul laporan, lalu kirim";
    let agent = app.opened().unwrap().unwrap().office.agents[0].id.clone();
    let request = PlanRequest { target_id: &target, project_id: &project, agent_id: Some(&agent), goal };
    let task_id = back.runtime.block_on(app.plan_with_model(&request, &new_id())).unwrap();
    let task = || board().tasks.iter().find(|task| task.id == task_id).unwrap().clone();
    let mut view = board().view.clone();
    view.task_id = Some(task_id.clone());
    app.look(view).unwrap();
    app.start_task(&task_id, task().version, None, &[], &new_id()).unwrap();
    until("usulannya siap", || task().status == TaskStatus::Review);
    let window = camera.open(&back, tall);
    camera.turn_to(window, Screen::Tasks);
    camera.shoot_later(window, "23e-tugas-rencana");
    let run_id = board().detail.as_ref().unwrap().runs[0].id.clone();
    app.accept_plan(&run_id).unwrap();
    for tabs in [1, 2] {
        let window = enter(camera, tall, tabs);
        camera.shoot_later(window, &format!("23f-usulan-model-{tabs}"));
    }
}

/// Persiapan wajib dari ruang kerja pertama, langkah demi langkah, lalu tiap kartu turnya.
#[cfg(not(feature = "pilot"))]
fn guide(camera: &mut Camera) {
    let small = size(px(720.), px(560.));
    let back = Backstage::unguided(rig_of_8_gb());
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let app = &back.app;
    let id = app.create_workspace("Alfa Sentosa", "Kampanye kopi", &new_id()).unwrap();
    app.open_workspace(&id).unwrap();
    let theme = |theme| {
        app.change_device_settings(&DeviceSettings { theme, ..DeviceSettings::default() }).unwrap();
    };
    let both = |camera: &mut Camera, name: &str, clicks: &[(f32, f32)]| {
        for (shade, end) in [(Theme::Light, ""), (Theme::Dark, "-gelap")] {
            theme(shade);
            let window = camera.open(&back, wide());
            camera.wait(window, Screen::Guide);
            for (x, y) in clicks {
                camera.click(window, *x, *y);
            }
            camera.shoot_later(window, &format!("{name}{end}"));
        }
        theme(Theme::Light);
        let window = camera.open(&back, small);
        camera.shoot_later(window, &format!("{name}-720"));
    };
    both(camera, "50-panduan-model", &[]);
    let window = camera.open(&back, size(px(1280.), px(1700.)));
    camera.shoot_later(window, "50a-panduan-tinggi");
    camera.click(window, 560., 400.);
    camera.shoot_later(window, "50b-panduan-cloud");
    camera.click(window, 1050., 400.);
    camera.shoot_later(window, "50c-panduan-perangkat");

    let key = SecretString::from("kunci-contoh-123");
    connect(app, Provider::Anthropic, None, None, "claude-opus-5-6", &key);
    both(camera, "51-panduan-izin-cloud", &[]);
    app.allow_cloud(Confirmation::Os(Proof::for_test(whole_workspace(), Duration::ZERO))).unwrap();
    both(camera, "52-panduan-aplikasi", &[]);
    let target = back.runtime.block_on(app.register_app(&editor().id)).unwrap();
    let window = camera.open(&back, wide());
    // Klik mengenai yang sudah tergambar, jadi halamannya digambar dulu.
    camera.shoot_later(window, "52a-panduan-aplikasi");
    camera.click(window, 500., 332.);
    camera.shoot_later(window, "52b-panduan-aplikasi-daftar");
    let act = Act::on(Purpose::GrantTarget, &target);
    let actions = [ActionKey::Read, ActionKey::ScreenRead];
    let allowance = cosmus_app_core::Allowance { actions: &actions, reads_on_request: false };
    let proof = Confirmation::Os(Proof::for_test(act, Duration::ZERO));
    back.runtime.block_on(app.enable_target(&target, 1, allowance, proof)).unwrap();
    both(camera, "53-panduan-aksesibilitas", &[]);
    {
        let mut screen = back.screen.screen();
        (screen.permission, screen.input_permission) = (Permission::Granted, Permission::Granted);
    }
    both(camera, "54-panduan-layar", &[]);
    let window = camera.open(&back, wide());
    camera.wait(window, Screen::Guide);
    back.grant(Permission::Granted);
    camera.shoot_later(window, "55-panduan-selesai");

    app.create_example(&new_id()).unwrap();
    app.guide_finished(cosmus_app_core::GuidePart::Setup).unwrap();
    for (area, end) in [(wide(), ""), (small, "-720")] {
        let window = camera.open(&back, area);
        for stop in 1..=10 {
            camera.shoot_later(window, &format!("56-tur-{stop:02}{end}"));
            // Turnya tidak diselesaikan, supaya jendela berikutnya memulainya lagi.
            if stop < 10 {
                camera.press(window, "right");
            }
        }
    }
    theme(Theme::Dark);
    let window = camera.open(&back, wide());
    camera.shoot_later(window, "56-tur-01-gelap");
}

/// Mac dengan memori 8 GB dan katalog sungguhan.
fn rig_of_8_gb() -> Rig {
    const GIB: u64 = 1 << 30;
    let rig = Rig { catalog: ENTRIES, ..Rig::default() };
    *rig.device.lock().unwrap() = Device {
        ram_total: Some(8 * GIB),
        ram_available: Some(3 * GIB),
        disk_free: Some(22 * GIB),
        chip: Some("Apple M2".into()),
        is_memory_shared: true,
    };
    rig
}

/// Kartu persiapan, izin yang dipilihkan untuk WhatsApp, dan tiap halangan di tugas yang menunggunya.
fn setup(camera: &mut Camera) {
    let model = Planner::new();
    let back = Backstage::with_model(model.clone());
    (back.screen.screen().permission, back.screen.screen().screen_permission) =
        (Permission::Missing, Permission::Missing);
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let app = &back.app;
    let id = app.create_workspace("Alfa Sentosa", "Kampanye kopi", &new_id()).unwrap();
    app.open_workspace(&id).unwrap();
    let small = size(px(720.), px(900.));
    for (area, name) in [(wide(), "35-persiapan"), (small, "35b-persiapan-720")] {
        let window = camera.open(&back, area);
        camera.shoot_later(window, name);
    }

    let board = || app.opened().unwrap().unwrap().board;
    let proof = |act: Act| Confirmation::Os(Proof::for_test(act, Duration::ZERO));
    let target = back.runtime.block_on(app.register_app(&editor().id)).unwrap();
    app.close_workspace();
    let binding =
        Binding { workspace_id: id.clone(), issuer: back.esas.issuer(), tenant_id: "Alfa Sentosa".into() };
    let storage = Workspace::open(&back.data, &*back.vault, &binding).unwrap();
    storage.connection().execute("UPDATE automation_targets SET display_name = 'WhatsApp'", []).unwrap();
    drop(storage);
    app.open_workspace(&id).unwrap();
    let project = app.create_project("Laporan", &new_id()).unwrap();
    let agent = app.opened().unwrap().unwrap().office.agents[0].id.clone();
    let asked = |title: &str, instructions: &str, answer: &str| {
        model.says(Some(answer));
        let (agent_id, waits_for, terms) = (Some(agent.as_str()), &[][..], Terms::default());
        let draft =
            TaskDraft { title, instructions, agent_id, template: Template::General, waits_for, terms };
        let task_id = app.create_task(&project, &draft, &new_id()).unwrap();
        app.start_task(&task_id, 1, None, &[], &new_id()).unwrap();
        let is_done =
            || board().tasks.iter().any(|task| task.id == task_id && task.status == TaskStatus::Review);
        until("hasilnya siap", is_done);
        app.look(View { task_id: Some(task_id), ..board().view.clone() }).unwrap();
    };
    let tall = size(px(1280.), px(1100.));
    let shoot = |camera: &mut Camera, name: &str| {
        for (area, name) in [(tall, name.to_owned()), (small, format!("{name}-720"))] {
            let window = camera.open(&back, area);
            camera.turn_to(window, Screen::Tasks);
            camera.shoot_later(window, &name);
        }
    };
    let stuck = "BELUM BISA: isi grupnya tidak ada di bahan. Yang saya butuhkan: WhatsApp dibaca dulu.";
    asked("Laporkan semua grup WhatsApp", "Rangkum tiap grup, lalu beri kesimpulan.", stuck);
    // Aplikasinya terdaftar, tetapi belum diizinkan.
    shoot(camera, "35c-izin-kurang");
    let window = camera.open(&back, tall);
    camera.turn_to(window, Screen::Tasks);
    camera.tab(window, 20);
    camera.press(window, "enter");
    camera.shoot_later(window, "35e-izin-dipilihkan");

    let version = board().targets[0].version;
    let grant = proof(Act::on(Purpose::GrantTarget, &target));
    let allowed = [ActionKey::Read, ActionKey::ScreenRead, ActionKey::ScreenScroll, ActionKey::ScreenTour];
    back.runtime.block_on(app.enable_target(&target, version, &allowed, grant)).unwrap();
    shoot(camera, "35f-tanpa-aksesibilitas");
    back.screen.screen().permission = Permission::Granted;
    back.screen.screen().screen_permission = Permission::Granted;
    shoot(camera, "35g-otomasi-berhenti");
    app.release_automation(proof(Purpose::ReleaseStop.into())).unwrap();
    shoot(camera, "35h-siap-dibaca");
    let without = "BELUM BISA: harga kopi bulan ini tidak ada di bahan. Yang saya butuhkan: daftar harganya.";
    asked("Susun daftar harga", "Tulis daftar harga bulan ini.", without);
    shoot(camera, "35i-belum-bisa");
    let window = camera.open(&back, wide());
    camera.shoot_later(window, "35j-kantor-siap");
}

/// Hasil yang ditulis tanpa isi aplikasinya, dan rencana yang bisa disetujui lalu dikerjakan.
fn material(camera: &mut Camera) {
    let model = Planner::new();
    let back = Backstage::with_model(model.clone());
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let app = &back.app;
    let id = app.create_workspace("Alfa Sentosa", "Kampanye kopi", &new_id()).unwrap();
    app.open_workspace(&id).unwrap();
    let project = app.create_project("Kampanye", &new_id()).unwrap();
    let proof = |act: Act| Confirmation::Os(Proof::for_test(act, Duration::ZERO));
    app.release_automation(proof(Purpose::ReleaseStop.into())).unwrap();
    let target = back.runtime.block_on(app.register_app(&editor().id)).unwrap();
    let grant = proof(Act::on(Purpose::GrantTarget, &target));
    back.runtime.block_on(app.enable_target(&target, 1, ActionKey::PLANNABLE, grant)).unwrap();
    let agent = app.opened().unwrap().unwrap().office.agents[0].id.clone();
    let board = || app.opened().unwrap().unwrap().board;
    // Pekerja layanan mulai bersama jendela pertama.
    camera.open(&back, wide());
    let finished = |title: &str, instructions: &str, answer: &str| {
        model.says(Some(answer));
        let draft = TaskDraft {
            title,
            instructions,
            agent_id: Some(&agent),
            template: Template::General,
            waits_for: &[],
            terms: Terms::default(),
        };
        let task_id = app.create_task(&project, &draft, &new_id()).unwrap();
        let run_id = app.start_task(&task_id, 1, None, &[], &new_id()).unwrap();
        let is_done =
            || board().tasks.iter().any(|task| task.id == task_id && task.status == TaskStatus::Review);
        until("hasilnya siap", is_done);
        let view = View { task_id: Some(task_id), ..board().view.clone() };
        app.look(view).unwrap();
        run_id
    };
    let mut shoot = |name: &str| {
        for (area, name) in [
            (size(px(1280.), px(1500.)), name.to_owned()),
            (size(px(720.), px(1500.)), format!("{name}-720")),
        ] {
            let window = camera.open(&back, area);
            camera.turn_to(window, Screen::Tasks);
            camera.shoot_later(window, &name);
        }
    };
    finished(
        "Rangkum semua grup di Editor kerja",
        "Baca semua grup, lalu laporkan yang perlu ditindaklanjuti.",
        "Jawaban singkat: laporannya belum ada, karena isi percakapannya belum saya terima.",
    );
    shoot("24-bahan-belum-ada");
    let plan = "Rencana: 1. Pilih tiga gerai. 2. Tulis naskahnya. 3. Susun jadwal tayang.";
    let run_id = finished("Rencana promosi", "Susun rencana promosi kopi susu.", plan);
    shoot("24b-setujui-dan-kerjakan");
    let chosen = board().view.task_id.clone();
    let expected_version =
        board().tasks.iter().find(|task| Some(&task.id) == chosen.as_ref()).unwrap().version;
    let review = NewReview { run_id: &run_id, expected_version, decision: Decision::Approved, note: "" };
    app.review(&review).unwrap();
    shoot("24c-kerjakan-isinya");
}

/// Inbox dengan agenda tiruan. Header dan rail punya sembilan tombol, lalu tiga bagian Inbox.
fn inbox(camera: &mut Camera) {
    const FIRST: usize = 9;
    let back = Backstage::new();
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let app = &back.app;
    let id = app.create_workspace("Alfa Sentosa", "Kampanye kopi", &new_id()).unwrap();
    app.open_workspace(&id).unwrap();
    app.create_example(&new_id()).unwrap();
    let board = || app.opened().unwrap().unwrap().board;
    let enter = |camera: &mut Camera, area, tabs: usize| {
        let window = camera.open(&back, area);
        camera.turn_to(window, Screen::Inbox);
        if tabs > 0 {
            camera.tab(window, AUTOMATION + FIRST + tabs);
            camera.press(window, "enter");
        }
        window
    };
    let window = enter(camera, wide(), 0);
    camera.shoot_later(window, "19-inbox-kosong");
    let window = enter(camera, wide(), 2);
    camera.shoot_later(window, "19b-sumber");
    // Sesudah bagian Aturan, empat sumber berurutan.
    camera.press(window, "tab tab tab enter");
    camera.shoot_later(window, "19c-kalender-tanpa-izin");
    back.agenda.book().access = AgendaAccess::Granted;
    camera.shoot_later(window, "19d-kalender-diizinkan");
    camera.press(window, "tab tab enter");
    camera.shoot_later(window, "19e-aplikasi-lain");

    let policy = |key| SourcePolicy { keeps_summary: true, ..SourcePolicy::of(key) };
    for key in [SourceKey::Cosmus, SourceKey::Calendar] {
        app.configure_source(key, true, &policy(key)).unwrap();
    }
    let window = enter(camera, size(px(1280.), px(1100.)), 3);
    camera.press(window, "tab enter");
    camera.cx.simulate_input(window.into(), "Siapkan bahan rapat");
    // Tiga asal, lalu lima kategori, tiga waktu, dan akibat yang ketiga.
    camera.press(window, "tab tab enter");
    camera.press(window, &["tab"; 1 + 1 + 3 + 3].join(" "));
    camera.press(window, "enter");
    camera.shoot_later(window, "20-aturan-baru");

    let rule = |source: SourceKey, title: &str, action: &RuleAction, cooldown_ms| {
        let filter = RuleFilter { categories: source.categories().to_vec(), hours: Hours::Any };
        let id = app.save_rule(
            None,
            &RuleDraft { source, title, filter: &filter, action, cooldown_ms },
            &new_id(),
        );
        app.enable_rule(&id.unwrap(), 1, true).unwrap();
    };
    let project_id = board().projects[0].id.clone();
    rule(
        SourceKey::Calendar,
        "Siapkan bahan rapat",
        &RuleAction::DraftTask { project_id: project_id.clone() },
        0,
    );
    rule(SourceKey::Calendar, "Rapat selalu penting", &RuleAction::Mark(Priority::Important), 0);
    let proof = |act: Act| Confirmation::Os(Proof::for_test(act, Duration::ZERO));
    app.release_automation(proof(Purpose::ReleaseStop.into())).unwrap();
    let target = back.runtime.block_on(app.register_app(&editor().id)).unwrap();
    let grant = proof(Act::on(Purpose::GrantTarget, &target));
    back.runtime.block_on(app.enable_target(&target, 1, ActionKey::PLANNABLE, grant)).unwrap();
    let read = Action::Read { control: control(ControlKind::TextArea, "Isi") };
    let flow = app.create_workflow(&project_id, "Baca catatan rapat", &new_id()).unwrap();
    let steps = vec![StepDraft::new(target, read)];
    let version_id = app.save_workflow(&flow, 1, &Definition::new(steps)).unwrap();
    app.activate_workflow(&flow, 2, &version_id).unwrap();
    rule(SourceKey::Calendar, "Baca catatan sebelum rapat", &RuleAction::Propose { version_id }, 3_600_000);
    let window = enter(camera, wide(), 3);
    camera.press(window, "tab enter");
    camera.shoot_later(window, "20b-aturan-menyala");

    let task = board().tasks[2].clone();
    let _ = app.start_task(&task.id, task.version, None, &[], &new_id());
    for (id, title) in
        [("a", "Rapat kampanye bersama tim gerai"), ("b", "Kode OTP 482913"), ("c", "Tinjau naskah promosi")]
    {
        back.agenda.add(AgendaKind::Events, id, title, app.now_ms() + MINUTE);
        back.pass(30_000);
        std::thread::sleep(Duration::from_millis(1300));
    }
    let window = enter(camera, wide(), 4);
    camera.shoot_later(window, "21-inbox");
    let dark = DeviceSettings { theme: Theme::Dark, ..DeviceSettings::default() };
    app.change_device_settings(&dark).unwrap();
    camera.shoot_later(window, "21b-inbox-gelap");
    app.change_device_settings(&DeviceSettings { theme: Theme::Light, ..dark }).unwrap();
    let small = enter(camera, size(px(720.), px(560.)), 4);
    camera.shoot_later(small, "21c-inbox-720");
    let middle = enter(camera, size(px(960.), px(640.)), 4);
    camera.shoot_later(middle, "21d-inbox-960");
}

/// Bot Telegram dengan Bot API tiruan. Fokus dipindahkan ke isian sesudah bagian Telegram, supaya bagiannya terlihat.
fn telegram(camera: &mut Camera) {
    /// Header, rail, dan bagian Pengaturan di atas Telegram.
    const BEFORE: usize = 31;
    let tall = size(px(1280.), px(1000.));
    let server = FakeTelegram::start();
    let back = Backstage::with_telegram(server.base());
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let app = &back.app;
    let id = app.create_workspace("Alfa Sentosa", "Kampanye kopi", &new_id()).unwrap();
    app.open_workspace(&id).unwrap();
    app.create_example(&new_id()).unwrap();
    let bot = || app.opened().unwrap().unwrap().board.telegram.clone();
    let proof = |act: Act| Confirmation::Os(Proof::for_test(act, Duration::ZERO));
    let shoot = |camera: &mut Camera, area, controls: usize, name: &str| {
        let window = camera.open(&back, area);
        camera.turn_to(window, Screen::Settings);
        camera.tab(window, BEFORE + controls + 1);
        camera.shoot_later(window, name);
    };
    shoot(camera, tall, 2, "22-telegram-kosong");

    back.runtime.block_on(app.connect_bot(&TOKEN.into())).unwrap();
    let link = bot().bot.unwrap().id;
    let pair = || app.begin_pairing(&link, proof(Act::on(Purpose::PairTelegram, &link))).unwrap();
    pair();
    shoot(camera, tall, 3, "22b-kode-pairing");
    server.say(OWNER, &format!("/start {}", bot().pairing.unwrap().code), app.now_ms());
    until("calonnya tampil", || bot().pairing.is_some_and(|pairing| pairing.candidate.is_some()));
    shoot(camera, tall, 3, "22c-calon-chat");
    app.confirm_pairing(OWNER).unwrap();
    until("pesan pertama", || server.texts(OWNER).len() == 1);
    app.set_report_policy(&link, &ReportPolicy { automatic: true, titles: false, daily_hour: Some(23) })
        .unwrap();
    server.say(OWNER, "/status", app.now_ms());
    until("jawaban", || server.texts(OWNER).len() == 2);
    server.fault("sendMessage", Fault::Cut);
    app.send_test().unwrap();
    until("hasilnya belum pasti", || bot().messages[0].status == Delivery::Unknown);
    shoot(camera, tall, 13, "22d-terpasang");
    let dark = DeviceSettings { theme: Theme::Dark, keep_running: true, ..DeviceSettings::default() };
    app.change_device_settings(&dark).unwrap();
    shoot(camera, tall, 14, "22e-terpasang-gelap");
    shoot(camera, size(px(720.), px(1000.)), 14, "22f-terpasang-720");
    app.change_device_settings(&DeviceSettings { theme: Theme::Light, ..dark }).unwrap();

    server.fault("getUpdates", Fault::Status(401, serde_json::json!({ "ok": false, "error_code": 401 })));
    server.say(OWNER, "/help", app.now_ms());
    until("bot berhenti", || bot().bot.is_some_and(|bot| bot.blocked.is_some()));
    shoot(camera, tall, 3, "22g-berhenti");
    let office = camera.open(&back, wide());
    camera.shoot_later(office, "22h-kantor-berhenti");
}

/// Perintah dari Telegram yang menunggu izin, lalu izin **Langsung baca** yang sudah dipilihkan.
fn order(camera: &mut Camera) {
    let small = size(px(720.), px(560.));
    let server = FakeTelegram::start();
    let back = Backstage::with_telegram(server.base());
    (back.screen.screen().permission, back.screen.screen().screen_permission) =
        (Permission::Missing, Permission::Missing);
    back.screen.screen().editor_name = "WhatsApp".into();
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let app = &back.app;
    let id = app.create_workspace("Alfa Sentosa", "Kampanye kopi", &new_id()).unwrap();
    app.open_workspace(&id).unwrap();
    // Pekerja layanan mulai bersama jendela pertama.
    camera.open(&back, wide());
    let bot = || app.opened().unwrap().unwrap().board.telegram.clone();
    let proof = |act: Act| Confirmation::Os(Proof::for_test(act, Duration::ZERO));
    back.runtime.block_on(app.connect_bot(&TOKEN.into())).unwrap();
    let link = bot().bot.unwrap().id;
    app.begin_pairing(&link, proof(Act::on(Purpose::PairTelegram, &link))).unwrap();
    server.say(OWNER, &format!("/start {}", bot().pairing.unwrap().code), app.now_ms());
    until("calonnya tampil", || bot().pairing.is_some_and(|pairing| pairing.candidate.is_some()));
    app.confirm_pairing(OWNER).unwrap();
    let chat = bot().bot.unwrap().chat.unwrap().id;
    app.allow_chat_team(&chat, proof(managing_team(&chat))).unwrap();
    let agent = app.opened().unwrap().unwrap().office.agents[0].name.clone();
    server.say(OWNER, &format!("/task {agent} laporkan isi semua grup WhatsApp"), app.now_ms());
    until("izinnya ditunggu", || !bot().unmet.is_empty());
    let shoot = |camera: &mut Camera, name: &str| {
        for (area, name) in [(wide(), name.to_owned()), (small, format!("{name}-720"))] {
            let window = camera.open(&back, area);
            camera.shoot_later(window, &name);
        }
    };
    shoot(camera, "40-menunggu-izin");
    for (area, name) in [(wide(), "40b-izinkan"), (small, "40b-izinkan-720")] {
        let window = camera.open(&back, area);
        camera.tab(window, WAITED_PERMISSION);
        camera.press(window, "enter");
        camera.shoot_later(window, name);
    }
}

/// Pengaturan yang terisi, dengan pemeriksaan kesiapan yang sudah ditekan, lalu tombol frasa di isian tugas.
fn settings(camera: &mut Camera) {
    let back = Backstage::new();
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let app = &back.app;
    let id = app.create_workspace("Alfa Sentosa", "Rencana kuartal pertama", &new_id()).unwrap();
    app.open_workspace(&id).unwrap();
    app.create_example(&new_id()).unwrap();
    let long = "Rangkum penjualan minggu ini dalam lima poin.\nBandingkan dengan minggu lalu, lalu sebut yang perlu \
                diputuskan, siapa yang mengerjakannya, dan tenggatnya. Pakai angka dari dokumen terakhir.";
    app.save_phrase("Laporan mingguan", long).unwrap();
    app.save_phrase("balasan pelanggan", "Tulis balasan yang sopan dan singkat.").unwrap();
    for (theme, name) in [(Theme::Light, "terang"), (Theme::Dark, "gelap")] {
        let settings = DeviceSettings { theme, is_calm: true, ..app.device_settings().unwrap() };
        app.change_device_settings(&settings).unwrap();
        for (width, height) in [(1280., 960.), (720., 960.)] {
            let window = camera.open(&back, size(px(width), px(height)));
            camera.wait(window, Screen::Workspace);
            camera.turn_to(window, Screen::Settings);
            let back_by = |camera: &mut Camera, times: usize| {
                for _ in 0..times {
                    camera.press(window, "shift-tab");
                }
            };
            back_by(camera, FROM_END);
            camera.press(window, "enter");
            camera.shoot_later(window, &format!("50-kesiapan-{width}-{name}"));
            back_by(camera, TO_PHRASES);
            camera.shoot_later(window, &format!("51-frasa-{width}-{name}"));
        }
    }
}

/// Shift-Tab sampai "Periksa sekarang" dari akhir halaman Pengaturan.
const FROM_END: usize = 3;
/// Shift-Tab dari sana sampai sakelar "Tenang", dengan bagian Frasa singkat di bawahnya.
const TO_PHRASES: usize = 31;

fn main() {
    let folder = PathBuf::from(std::env::args().nth(1).expect("folder tujuan"));
    std::fs::create_dir_all(&folder).unwrap();
    let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
    cx.executor().allow_parking();
    cx.update(cosmus_desktop::bind_keys);
    let mut camera = Camera { cx, folder };

    let only = std::env::args().nth(2);
    #[cfg(feature = "pilot")]
    if only.as_deref() == Some("uji-coba") {
        return uji_coba::trial(&mut camera);
    }
    let wants = |part| only.as_deref().is_none_or(|only| only == part);
    if wants("perkenalan") {
        introduction(&mut camera);
    }
    if wants("kaca") {
        glass(&mut camera);
    }
    if wants("agen") {
        crew(&mut camera);
    }
    if wants("siap") {
        ready(&mut camera);
    }
    if wants("dokumen") {
        documents(&mut camera);
    }
    for part in ["kantor", "kantor-penuh", "kantor-tema", "kantor-ramai"] {
        if wants(part) {
            office(&mut camera, part);
        }
    }
    if wants("cloud") {
        cloud(&mut camera);
    }
    if wants("model") {
        models(&mut camera);
    }
    if wants("otomasi") {
        flows(&mut camera);
    }
    if wants("susun") {
        composing(&mut camera);
    }
    if wants("lewat-layar") {
        on_screen(&mut camera);
    }
    if wants("persiapan") {
        setup(&mut camera);
    }
    #[cfg(not(feature = "pilot"))]
    if wants("panduan") {
        guide(&mut camera);
    }
    if wants("langsung-baca") {
        order(&mut camera);
    }
    if wants("bahan") {
        material(&mut camera);
    }
    if wants("inbox") {
        inbox(&mut camera);
    }
    if wants("telegram") {
        telegram(&mut camera);
    }
    if wants("pengaturan") {
        settings(&mut camera);
    }
    if only.is_some() {
        return;
    }

    let offline = Backstage::without_server();
    let window = camera.open(&offline, wide());
    camera.shoot(window, "1-masuk-tanpa-koneksi");

    let back = Backstage::new();
    let window = camera.open(&back, wide());
    camera.shoot(window, "2-masuk");
    camera.press(window, "tab enter");
    camera.wait(window, Screen::Browser);
    camera.cx.advance_clock(Duration::from_secs(75));
    camera.press(window, "tab tab");
    camera.shoot(window, "2b-menunggu-browser");
    camera.press(window, "escape");

    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa", "Beta Karya"]));
    camera.wait(window, Screen::Home);
    camera.shoot(window, "3-beranda-kosong");
    for title in ["Rencana kuartal pertama", "Riset pasar Jawa Timur"] {
        back.app.create_workspace("Alfa Sentosa", title, &new_id()).unwrap();
    }
    let lost = back.app.create_workspace("Beta Karya", "Peluncuran toko baru", &new_id()).unwrap();
    back.esas.answers().userinfo["tenants"] = tenants(&["Alfa Sentosa"]);
    back.pass(MINUTE);
    until("satu organisasi dicabut", || back.app.open_workspace(&lost).is_err());
    camera.shoot(window, "4-beranda");
    camera.press(window, "tab enter");
    camera.shoot(window, "4b-rincian-akun");
    camera.press(window, "escape");
    let small = camera.open(&back, size(px(960.), px(640.)));
    camera.shoot(small, "5-beranda-kecil");

    let id = back.app.workspaces().unwrap()[0].id.clone();
    back.app.open_workspace(&id).unwrap();
    camera.wait(window, Screen::Workspace);
    camera.shoot(window, "6-kantor");
    back.app.show_office_as(OfficeView::List, false).unwrap();
    camera.shoot(window, "6c-kantor-daftar");
    back.app.show_office_as(OfficeView::Map, false).unwrap();
    for (area, name) in
        [(size(px(960.), px(640.)), "6d-kantor-960"), (size(px(720.), px(560.)), "6e-kantor-720")]
    {
        let small = camera.open(&back, area);
        camera.shoot(small, name);
    }
    let set = |theme| {
        back.app.change_device_settings(&DeviceSettings { theme, ..DeviceSettings::default() }).unwrap()
    };
    set(Theme::Dark);
    camera.shoot(window, "6f-kantor-gelap");
    camera.turn_to(window, Screen::Settings);
    camera.shoot(window, "6g-pengaturan-gelap");
    set(Theme::Light);
    camera.shoot(window, "6h-pengaturan-terang");
    camera.turn_to(window, Screen::Workspace);
    camera.shoot(window, "6i-kantor-terang");
    work(&back, &mut camera, window);

    back.app.lock();
    camera.wait(window, Screen::Locked);
    camera.shoot(window, "7-terkunci");
    back.app.unlock(Proof::for_test(Purpose::UnlockApp, Duration::ZERO)).unwrap();
    camera.wait(window, Screen::Workspace);

    let attempt = back.runtime.block_on(back.app.begin_relogin(Purpose::SetLockPin)).unwrap();
    let url = attempt.url().to_string();
    let app = back.app.clone();
    let saving = back.runtime.spawn(async move { app.set_pin_with_login(&"918273".into(), attempt).await });
    back.finish_in_browser(&url, |_| {});
    back.runtime.block_on(saving).unwrap().unwrap();
    back.os.can_confirm.store(false, SeqCst);
    back.app.lock();
    camera.wait(window, Screen::Locked);
    camera.cx.simulate_input(window.into(), "9182");
    camera.shoot(window, "8-terkunci-tanpa-verifikasi-os");

    back.esas.answers().log_out();
    back.pass(MINUTE);
    camera.wait(window, Screen::SignIn);
    camera.shoot(window, "9-akses-dicabut");
}
