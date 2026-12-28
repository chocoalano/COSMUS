//! Persiapan wajib dan tur menu dari sudut pengguna: tidak ada jalan melewati langkah yang belum selesai, dan tidak ada
//! orang yang terkunci karena langkah yang tidak bisa ia selesaikan. AC-13, AC-31.
#![cfg(not(feature = "pilot"))]

mod common;

use std::{sync::Arc, time::Duration};

use common::{Backstage, lokal::Rig, sso::perangkat::MINUTE, until, window::Window};
use cosmus_ai_gateway::Simulator;
use cosmus_app_core::{Guide, GuidePart};
use cosmus_desktop::Screen;
use cosmus_platform_bridge::Permission;
use cosmus_storage_sqlite::{Binding, Workspace};
use gpui::{TestAppContext, px, size};

const MENUS: [&str; 10] = [
    "menu-kantor",
    "menu-agen",
    "menu-tugas",
    "menu-otomasi",
    "menu-inbox",
    "menu-pengetahuan",
    "menu-riwayat",
    "menu-pemakaian",
    "menu-model",
    "menu-pengaturan",
];

/// Ruang kerja pertama di perangkat itu. Yang terbuka sesudahnya disebut `then`.
fn create(back: Backstage, then: Screen, cx: &mut TestAppContext) -> Window<'_> {
    let mut window = Window::open(back, cx);
    window.sign_in(|_| {});
    window.fill("nama-ruang", "Studio");
    window.click("buat");
    window.wait(then);
    window
}

/// Modelnya sudah ada, jadi yang tersisa aplikasi dan izinnya.
fn with_a_model(mut back: Backstage) -> Backstage {
    back.gateway = Arc::new(Simulator::new(Duration::ZERO));
    back.restart();
    back
}

fn choose_an_app(window: &mut Window) {
    window.click("cari-aplikasi");
    window.wait_for("Editor kerja");
    window.click("pilih-aplikasi-0");
    window.wait_for("Izinkan agen membaca Editor kerja?");
    window.click("izinkan-aplikasi");
}

/// COSMUS ditutup lalu dibuka lagi, sampai ruang kerjanya terbuka.
fn open_again(window: &mut Window) {
    window.reopen();
    window.wait(Screen::Locked);
    window.click("buka-kunci");
    window.wait(Screen::Home);
    window.click("buka-0");
}

fn guide(window: &Window) -> Guide {
    window.back.app.guide().unwrap()
}

fn no_menu(window: &mut Window) {
    for menu in MENUS {
        assert!(!window.has(menu), "{menu} terbuka sebelum persiapannya selesai");
    }
}

fn storage(window: &Window) -> Workspace {
    let id = window.back.app.opened().unwrap().unwrap().id;
    let binding = Binding { workspace_id: id, issuer: window.back.esas.issuer(), tenant_id: "t-1".into() };
    Workspace::open(&window.back.data, &*window.back.vault, &binding).unwrap()
}

/// Dari ruang kerja pertama sampai semua menunya terbuka. Tiap langkah selesai dari keadaan yang sebenarnya, bukan dari
/// tombol yang ditekan.
#[cfg(unix)]
#[gpui::test]
fn nothing_opens_until_every_required_step_is_done(cx: &mut TestAppContext) {
    let rig = Rig::default();
    rig.hub.then(rig.serves(0));
    let mut window = create(Backstage::unguided(rig), Screen::Guide, cx);
    window.wait_for("Siapkan COSMUS");
    window.wait_for("0 dari 4 langkah selesai");
    window.wait_for("Beri agen Anda model AI");
    window.assert_hidden("Agen belum punya model AI");
    no_menu(&mut window);
    assert!(window.has("kunci") && window.has("akun") && window.has("tutup"));
    assert!(!window.has("lihat-pekerjaan"), "belum ada pekerjaan yang bisa dibuka");
    assert!(!window.has("izinkan-berjalan"));

    window.click("cara-perangkat");
    window.wait_for("Model yang disarankan untuk komputer ini");
    window.click("unduh-kecil");
    window.wait_for("1 dari 4 langkah selesai");
    window.wait_for("Pilih satu aplikasi untuk dibaca agen");
    no_menu(&mut window);

    window.click("cari-aplikasi");
    window.wait_for("Editor kerja");
    window.assert_hidden("Terminal\"");
    window.click("pilih-aplikasi-0");
    window.wait_for("Izinkan agen membaca Editor kerja?");
    window.wait_for("1 dari 4 langkah selesai");
    window.back.os.refuses.store(true, std::sync::atomic::Ordering::SeqCst);
    window.click("izinkan-aplikasi");
    window.wait_for("Verifikasi dibatalkan atau gagal");
    let targets = |window: &Window| window.back.app.opened().unwrap().unwrap().board.targets.clone();
    assert!(!targets(&window)[0].is_enabled, "klik saja tidak mengizinkan aplikasinya");
    window.back.os.refuses.store(false, std::sync::atomic::Ordering::SeqCst);
    window.click("izinkan-aplikasi");
    window.wait_for("2 dari 4 langkah selesai");
    assert!(
        targets(&window)[0].is_enabled && !targets(&window)[0].reads_on_request,
        "bukan aplikasi percakapan"
    );

    window.wait_for("Izinkan COSMUS membuka dan menggulir aplikasi");
    window.click("siap-aksesibilitas");
    until("dialognya diminta", || window.back.screen.screen().asked_permission == 1);
    window.wait_for("2 dari 4 langkah selesai");
    {
        let mut screen = window.back.screen.screen();
        (screen.permission, screen.input_permission) = (Permission::Granted, Permission::Granted);
    }
    window.wait_for("Izinkan COSMUS membaca tulisan di layar");
    window.click("siap-layar");
    until("dialognya diminta", || window.back.screen.screen().asked_screen == 1);
    window.wait_for("3 dari 4 langkah selesai");
    no_menu(&mut window);
    window.back.grant(Permission::Granted);
    window.wait_for("COSMUS siap bekerja");
    assert_eq!(guide(&window), Guide::default(), "orangnya sendiri yang melanjutkan");
    no_menu(&mut window);

    window.click("mulai-bekerja");
    window.wait(Screen::Workspace);
    window.wait_for("Tur menu, 1 dari 10");
    until("persiapannya tercatat", || guide(&window).is_set_up);
    for menu in MENUS {
        assert!(window.has(menu), "{menu}");
    }
}

/// Model cloud yang baru terhubung belum cukup: harganya dan izinnya juga harus ada.
#[gpui::test]
fn a_cloud_without_its_permission_is_not_a_model_yet(cx: &mut TestAppContext) {
    let mut window = create(Backstage::unguided(Rig::default()), Screen::Guide, cx);
    window.choose_cloud();
    window.wait_for("1. Pilih layanan AI");
    window.click("penyedia-anthropic");
    window.wait_for("platform.claude.com/keys/api-keys");
    window.fill("kunci-api", "kunci-uji-rahasia-123");
    window.fill("id-model", "model-uji");
    window.fill("harga-masuk", "3");
    window.fill("harga-keluar", "15");
    window.click("hubungkan");
    window.wait_for("Claude · model-uji tinggal diizinkan");
    window.wait_for("0 dari 4 langkah selesai");
    window.click("kunci");
    window.wait(Screen::Locked);
    window.assert_hidden("Siapkan COSMUS");
    window.click("buka-kunci");
    window.wait(Screen::Guide);
    window.wait_for("Claude · model-uji tinggal diizinkan");
    // Yang diubah dari luar COSMUS baru terbaca sesudah ruang kerjanya dibuka lagi.
    storage(&window).connection().execute_batch("DELETE FROM model_prices").unwrap();
    window.click("tutup");
    window.wait(Screen::Home);
    window.click("buka-0");
    window.wait(Screen::Guide);
    window.wait_for("Claude · model-uji tinggal diisi harganya");
    window.click("model-berikutnya");
    window.fill("ubah-harga-masuk", "3");
    window.fill("ubah-harga-keluar", "15");
    window.click("simpan-harga");
    window.wait_for("Claude · model-uji tinggal diizinkan");
    no_menu(&mut window);
    window.click("model-berikutnya");
    window.wait_for("1 dari 4 langkah selesai");
    window.wait_for("Pilih satu aplikasi untuk dibaca agen");
}

/// Orang boleh melihat langkah mana pun, tetapi melihatnya tidak menyelesaikan apa pun.
#[gpui::test]
fn looking_ahead_or_pressing_everything_opens_nothing(cx: &mut TestAppContext) {
    let mut window = create(with_a_model(Backstage::unguided(Rig::default())), Screen::Guide, cx);
    window.back.grant(Permission::Missing);
    window.wait_for("1 dari 4 langkah selesai");
    for (step, shown) in [
        ("langkah-siap-layar", "Izinkan COSMUS membaca tulisan di layar"),
        ("langkah-siap-aksesibilitas", "Izinkan COSMUS membuka dan menggulir aplikasi"),
        ("langkah-siap-model", "Siap. Agen memakai"),
        ("langkah-siap-aplikasi", "Pilih satu aplikasi untuk dibaca agen"),
    ] {
        window.click(step);
        window.wait_for(shown);
        assert!(!window.has("mulai-bekerja"));
    }
    for key in ["escape", "right", "left", "enter", "space"] {
        window.press(key);
    }
    assert_eq!(window.screen(), Screen::Guide);
    no_menu(&mut window);
    open_again(&mut window);
    window.wait(Screen::Guide);
    assert_eq!(guide(&window), Guide::default());
}

/// Perangkat yang semuanya sudah siap tidak disuruh mengulang. Ia langsung melihat turnya.
#[gpui::test]
fn a_device_that_is_ready_goes_straight_to_the_tour(cx: &mut TestAppContext) {
    let mut window = create(with_a_model(Backstage::unguided(Rig::default())), Screen::Guide, cx);
    choose_an_app(&mut window);
    window.wait_for("2 dari 4 langkah selesai");
    window.back.grant(Permission::Granted);
    window.wait_for("COSMUS siap bekerja");
    // Ditutup sebelum Mulai bekerja ditekan.
    open_again(&mut window);
    window.wait(Screen::Workspace);
    window.wait_for("Tur menu, 1 dari 10");
    until("persiapannya tercatat", || guide(&window).is_set_up);
}

/// Sesudah selesai sekali, izin yang dicabut hanya tampil sebagai kartu di Kantor. Pekerjaannya tidak disandera.
#[gpui::test]
fn a_permission_lost_later_does_not_lock_the_menus(cx: &mut TestAppContext) {
    let back = with_a_model(Backstage::unguided(Rig::default()));
    back.app.guide_finished(GuidePart::Setup).unwrap();
    back.app.guide_finished(GuidePart::Tour).unwrap();
    back.grant(Permission::Missing);
    let mut window = create(back, Screen::Workspace, cx);
    window.wait_for("Siapkan tim Anda");
    for menu in MENUS {
        assert!(window.has(menu), "{menu}");
    }
}

/// Pekerjaan yang sudah ada sebelum panduannya bisa dibuka, dan panduannya kembali saat COSMUS dibuka lagi.
#[gpui::test]
fn existing_work_is_reachable_and_the_guide_comes_back(cx: &mut TestAppContext) {
    let back = with_a_model(Backstage::unguided(Rig::default()));
    let mut window = create(back, Screen::Guide, cx);
    window.back.app.create_example("contoh").unwrap();
    window.click("lihat-pekerjaan");
    window.wait(Screen::Workspace);
    window.wait_for("Siapkan tim Anda");
    window.assert_hidden("Tur menu");
    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    assert_eq!(guide(&window), Guide::default());
    open_again(&mut window);
    window.wait(Screen::Guide);
}

/// Peran yang tidak boleh menghubungkan model atau mengizinkan aplikasi tidak bisa menyelesaikannya, jadi tidak ditahan,
/// dan panduannya tidak dicatat selesai atas nama pemiliknya.
#[gpui::test]
fn a_member_who_cannot_finish_it_is_not_held(cx: &mut TestAppContext) {
    let mut window = create(Backstage::unguided(Rig::default()), Screen::Guide, cx);
    let sql = "INSERT INTO workspace_members VALUES ('lain', 'i', 's', 'Budi', 'owner', 1, 0);
               UPDATE workspace_members SET role = 'viewer' WHERE principal_id <> 'lain';";
    storage(&window).connection().execute_batch(sql).unwrap();
    window.click("tutup");
    window.wait(Screen::Home);
    window.click("buka-0");
    window.wait(Screen::Workspace);
    window.wait_for("Tur menu, 1 dari 10");
    assert!(!guide(&window).is_set_up);
}

/// Di platform tanpa adapter, izin macOS tidak akan pernah ada. Yang wajib hanya modelnya.
#[gpui::test]
fn a_platform_that_cannot_control_apps_only_asks_for_a_model(cx: &mut TestAppContext) {
    let back = Backstage::unguided(Rig::default());
    back.screen.screen().has_no_adapter = true;
    let mut window = create(back, Screen::Guide, cx);
    window.wait_for("0 dari 1 langkah selesai");
    assert!(!window.has("langkah-siap-layar") && !window.has("langkah-siap-aplikasi"));
}

/// Tiap kartu berada di halaman yang dijelaskannya, dan yang di belakangnya tidak bisa ditekan.
#[gpui::test]
fn the_tour_turns_every_page_and_ends_in_tasks(cx: &mut TestAppContext) {
    let mut window = toured(cx);
    let stops = [
        (Screen::Workspace, "Aktifkan otomasi di bilah atas"),
        (Screen::Crew, "Anggota tim Anda"),
        (Screen::Tasks, "Tempat memberi pekerjaan"),
        (Screen::Workflows, "Suruh AI bekerja di aplikasi"),
        (Screen::Inbox, "Kabar dari kalender"),
        (Screen::Knowledge, "Bahan yang boleh dirujuk agen"),
        (Screen::History, "Catatan semua yang terjadi"),
        (Screen::Usage, "Jumlah token dan biaya"),
        (Screen::Models, "Otak agen Anda"),
        (Screen::Settings, "Telegram, cadangan"),
    ];
    for (index, (screen, text)) in stops.into_iter().enumerate() {
        window.wait(screen);
        window.wait_for(&format!("Tur menu, {} dari 10", index + 1));
        window.wait_for(text);
        // Klik di menu lain jatuh di lapisan turnya.
        let menu = window.cx.debug_bounds("menu-riwayat").unwrap().center();
        window.cx.simulate_click(menu, gpui::Modifiers::default());
        assert_eq!(window.screen(), screen, "menu di belakang turnya ikut tertekan");
        assert_eq!(window.has("tur-kembali"), index > 0);
        assert_eq!(window.has("tur-lewati"), index < 9);
        window.click("tur-lanjut");
    }
    window.wait(Screen::Tasks);
    window.assert_hidden("Tur menu,");
    until("turnya tercatat", || guide(&window).is_toured);
    window.click("menu-riwayat");
    window.wait(Screen::History);
}

/// Panah dan Enter berjalan, Tab hanya berkeliling di kartunya, dan Esc melewatinya. Dari Pengaturan bisa diputar lagi.
#[gpui::test]
fn the_tour_works_from_the_keyboard_and_can_be_replayed(cx: &mut TestAppContext) {
    let mut window = toured(cx);
    let focused = |window: &mut Window| window.focused().map(|(label, _)| label);
    window.wait_for("Tur menu, 1 dari 10");
    assert_eq!(focused(&mut window).as_deref(), Some("Lanjut"));
    window.press("tab");
    assert_eq!(focused(&mut window).as_deref(), Some("Lewati tur"));
    window.press("tab");
    assert_eq!(focused(&mut window).as_deref(), Some("Lanjut"));
    window.press("enter");
    window.wait(Screen::Crew);
    window.press("right");
    window.wait(Screen::Tasks);
    window.press("left");
    window.wait(Screen::Crew);
    window.press("shift-tab");
    assert_eq!(focused(&mut window).as_deref(), Some("Kembali"));
    window.press("escape");
    window.wait(Screen::Workspace);
    window.assert_hidden("Tur menu,");
    until("turnya tercatat", || guide(&window).is_toured);

    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    window.click("putar-tur");
    window.wait(Screen::Workspace);
    window.wait_for("Tur menu, 1 dari 10");
    window.click("tur-lewati");
    window.assert_hidden("Tur menu,");
}

/// Layar kunci tidak pernah tertutup turnya, dan turnya melanjutkan dari kartu yang sama.
#[gpui::test]
fn a_lock_hides_the_tour_and_keeps_its_place(cx: &mut TestAppContext) {
    let mut window = toured(cx);
    window.click("tur-lanjut");
    window.wait(Screen::Crew);
    window.click("kunci");
    window.wait(Screen::Locked);
    window.assert_hidden("Tur menu");
    window.click("buka-kunci");
    window.wait(Screen::Crew);
    window.wait_for("Tur menu, 2 dari 10");
    window.back.pass(20 * MINUTE);
    window.wait(Screen::Locked);
    window.assert_hidden("Anggota tim Anda");
}

/// Semua tombol panduan dan kartu tur terlihat, dari jendela terkecil sampai yang lebar.
#[gpui::test]
fn the_card_fits_in_every_window(cx: &mut TestAppContext) {
    let mut window = toured(cx);
    for (width, height) in [(1680., 1000.), (1280., 800.), (1000., 600.), (720., 560.)] {
        window.cx.simulate_resize(size(px(width), px(height)));
        window.click("menu-pengaturan");
        if window.has("putar-tur") {
            window.click("putar-tur");
        }
        window.wait_for("Tur menu, 1 dari 10");
        for index in 0..10 {
            for id in ["tur", "tur-lanjut"] {
                assert!(window.has(id));
                let bounds = window.cx.debug_bounds(id).unwrap();
                let fits = bounds.left() >= px(0.)
                    && bounds.top() >= px(62.)
                    && bounds.right() <= px(width)
                    && bounds.bottom() <= px(height);
                assert!(fits, "{id} di kartu {index}, {width}x{height}: {bounds:?}");
            }
            if index < 9 {
                window.press("right");
                window.wait_for(&format!("Tur menu, {} dari 10", index + 2));
            }
        }
        window.press("escape");
        window.wait(Screen::Workspace);
    }
}

/// Persiapannya sudah selesai, dan turnya baru mulai.
fn toured(cx: &mut TestAppContext) -> Window<'_> {
    let back = with_a_model(Backstage::unguided(Rig::default()));
    back.app.guide_finished(GuidePart::Setup).unwrap();
    back.grant(Permission::Granted);
    create(back, Screen::Workspace, cx)
}
