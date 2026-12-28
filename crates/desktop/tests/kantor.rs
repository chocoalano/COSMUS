//! Kantor virtual dan Pengaturan dari sudut pengguna. AC-02, AC-03, AC-13.

mod common;

use std::{sync::atomic::Ordering::SeqCst, time::Duration};

use common::{Backstage, sso::perangkat::MINUTE, until, window::Window};
use cosmus_app_core::{OfficeView, SessionState, Theme};
use cosmus_desktop::Screen;
use cosmus_storage_sqlite::{Binding, Workspace};
use gpui::{Bounds, Pixels, TestAppContext, WindowVisibility, px, size};

const CREW: [(&str, &str, &str); 10] = [
    ("agen-raka", "Raka", "Planner"),
    ("agen-mira", "Mira", "Analis"),
    ("agen-nara", "Nara", "Coder"),
    ("agen-dito", "Dito", "Developer"),
    ("agen-sari", "Sari", "QA"),
    ("agen-tessa", "Tessa", "QA"),
    ("agen-aruna", "Aruna", "Conductor"),
    ("agen-bayu", "Bayu", "Reviewer"),
    ("agen-piko", "Piko", "Agen operasional"),
    ("agen-luma", "Luma", "Agen logistik"),
];

fn office(cx: &mut TestAppContext) -> Window<'_> {
    let mut window = Window::signed_in(cx);
    window.create("Studio");
    window
}

fn places(window: &mut Window) -> Vec<Bounds<Pixels>> {
    window.cx.run_until_parked();
    CREW.map(|(id, _, _)| window.cx.debug_bounds(id).unwrap_or_else(|| panic!("{id} tidak tampil"))).to_vec()
}

/// Waktu layar berjalan, dan panelnya digambar seperti di jendela sungguhan.
fn run(window: &mut Window, seconds: u64) {
    for _ in 0..seconds {
        window.cx.executor().advance_clock(Duration::from_secs(1));
        window.cx.run_until_parked();
    }
}

/// Nama aksesibel semua agen, terurut menurut nomornya.
fn agents_read_aloud(window: &mut Window) -> Vec<String> {
    let tree: serde_json::Value = serde_json::from_str(&window.seen()).unwrap();
    let mut found = Vec::new();
    collect_options(&tree, &mut found);
    found.sort();
    found
}

fn collect_options(node: &serde_json::Value, found: &mut Vec<String>) {
    match node {
        serde_json::Value::Object(fields) => {
            if fields.get("role").is_some_and(|role| role == "ListBoxOption" || role == "listBoxOption") {
                found.push(fields["label"].as_str().unwrap().to_owned());
            }
            fields.values().for_each(|value| collect_options(value, found));
        }
        serde_json::Value::Array(items) => items.iter().for_each(|item| collect_options(item, found)),
        _ => {}
    }
}

/// AC-02.
#[gpui::test]
fn ten_agents_can_be_inspected_and_move_by_themselves(cx: &mut TestAppContext) {
    let mut window = office(cx);
    window.wait_for("10 agen");
    for (id, name, role) in CREW {
        window.click(id);
        window.wait_for(&format!("Agen terpilih: {name}"));
        window.wait_for(&format!("{role} · Agen AI"));
    }
    // Dilihat tiap tiga detik, karena agen bisa pergi lalu kembali ke mejanya dalam menit yang sama.
    let before = places(&mut window);
    let mut has_moved = [false; CREW.len()];
    for _ in 0..20 {
        run(&mut window, 3);
        for (has_moved, (a, b)) in has_moved.iter_mut().zip(before.iter().zip(places(&mut window))) {
            *has_moved |= a.origin != b.origin;
        }
    }
    let moved = has_moved.iter().filter(|has_moved| **has_moved).count();
    assert!(moved >= 5, "hanya {moved} agen yang berpindah dalam satu menit");
    window.wait_for("Belum ada aktivitas di ruang kerja ini.");
}

/// Nama ruang kerja dan peran di bawah judulnya membuka menu, dan di sanalah ruang kerjanya ditutup.
#[gpui::test]
fn the_workspace_is_closed_from_its_menu(cx: &mut TestAppContext) {
    let mut window = office(cx);
    window.wait_for("Studio · Pemilik");
    assert!(!window.has("tutup"));
    window.click("menu-ruang");
    window.wait_for("Tutup ruang kerja");
    window.press("escape");
    window.settle();
    assert!(!window.has("tutup") && window.screen() == Screen::Workspace);
    // Klik di luar hanya menutup menunya.
    window.click("menu-ruang");
    window.click("menu-pengaturan");
    window.settle();
    assert!(!window.has("tutup"));
    assert_eq!(window.screen(), Screen::Workspace);
    // Dari papan ketik, fokusnya masuk ke menunya dan kembali ke tombolnya.
    assert_eq!(window.focused().unwrap().0, "Ruang kerja Studio · Pemilik");
    window.press("enter");
    window.settle();
    assert_eq!(window.focused().unwrap().0, "Tutup ruang kerja");
    window.press("escape");
    window.settle();
    assert_eq!(window.focused().unwrap().0, "Ruang kerja Studio · Pemilik");
    window.press("enter");
    window.settle();
    window.press("enter");
    window.wait(Screen::Home);
}

/// AC-02.
#[gpui::test]
fn pausing_stops_everyone_and_resuming_does_not_jump(cx: &mut TestAppContext) {
    let mut window = office(cx);
    run(&mut window, 20);
    window.click("jeda");
    window.wait_for("animasi dijeda");
    let paused = places(&mut window);
    run(&mut window, 120);
    assert_eq!(places(&mut window), paused);

    window.click("jeda");
    window.wait_for("animasi 0 token");
    let resumed = places(&mut window);
    assert_eq!(resumed, paused, "waktu selama jeda tidak dikejar");
    run(&mut window, 60);
    assert_ne!(places(&mut window), paused);
}

/// Tanpa animasi berjalan, jendela hanya digambar saat ada agen yang berangkat atau tiba, bukan saat berbelok.
#[gpui::test]
fn a_still_view_is_drawn_only_when_it_changes(cx: &mut TestAppContext) {
    let mut window = office(cx);
    for (view, reduce_motion, shown) in
        [(OfficeView::List, false, "daftar"), (OfficeView::Map, true, "denah")]
    {
        window.back.app.show_office_as(view, reduce_motion).unwrap();
        until(shown, || window.has(shown));
        window.drawn.borrow_mut().clear();
        run(&mut window, 60);
        let drawn = window.drawn.borrow().len();

        // Membaca layar juga menggambarnya, jadi perubahannya dihitung pada menit berikutnya.
        let mut heard = agents_read_aloud(&mut window);
        let mut changes = 0;
        for _ in 0..60 {
            run(&mut window, 1);
            let now = agents_read_aloud(&mut window);
            changes += now.iter().zip(&heard).filter(|(now, before)| now != before).count();
            heard = now;
        }
        assert!(changes > 10, "{view:?}: kantor hampir tidak hidup, {changes} perubahan");
        assert!(drawn <= 2 * changes, "{view:?}: digambar {drawn} kali untuk {changes} perubahan");
    }
}

#[gpui::test]
fn a_hidden_office_sleeps(cx: &mut TestAppContext) {
    let mut window = office(cx);
    run(&mut window, 20);
    let before = places(&mut window);
    window.cx.simulate_visibility_change(WindowVisibility::Hidden);
    run(&mut window, 120);
    window.cx.simulate_visibility_change(WindowVisibility::Visible);
    assert_nobody_moved(&before, &places(&mut window));
    run(&mut window, 60);
    let shown = places(&mut window);
    assert_ne!(shown, before);

    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    run(&mut window, 120);
    window.click("menu-kantor");
    window.wait(Screen::Workspace);
    // Kantor juga tidur selama halaman lain terbuka.
    assert_nobody_moved(&shown, &places(&mut window));
}

/// Paling jauh satu gambar, yaitu waktu yang sudah berjalan saat kantornya berhenti.
fn assert_nobody_moved(before: &[Bounds<Pixels>], after: &[Bounds<Pixels>]) {
    for (before, after) in before.iter().zip(after) {
        let moved = after.origin - before.origin;
        assert!(moved.x.abs() + moved.y.abs() < gpui::px(6.), "bergeser {moved:?}");
    }
}

/// AC-13: daftar memuat hal yang sama dengan denah, dan pilihannya ikut.
#[gpui::test]
fn the_list_says_the_same_as_the_map(cx: &mut TestAppContext) {
    let mut window = office(cx);
    // Dipilih selagi semua di mejanya. Sesudah berjalan, agen lain bisa berdiri di depannya dan menerima kliknya.
    window.click("agen-sari");
    window.wait_for("Agen terpilih: Sari");
    run(&mut window, 30);
    window.click("jeda");
    let map = agents_read_aloud(&mut window);
    assert_eq!(map.len(), 10, "{map:?}");
    assert!(window.has("denah"));

    window.click("tampil-daftar");
    window.settle();
    assert!(window.has("daftar") && !window.has("denah"));
    assert_eq!(agents_read_aloud(&mut window), map);
    window.wait_for("Agen terpilih: Sari");
    window.click("agen-luma");
    window.wait_for("Agen terpilih: Luma");
    window.click("tampil-denah");
    window.settle();
    window.wait_for("Agen terpilih: Luma");
}

/// AC-13: semuanya tercapai tanpa tetikus, di denah maupun di daftar.
#[gpui::test]
fn the_keyboard_reaches_every_agent_and_control(cx: &mut TestAppContext) {
    let mut window = office(cx);
    window.click("jeda");
    for view in ["tampil-denah", "tampil-daftar"] {
        window.click(view);
        window.settle();
        // Satu Tab melewati tombol jeda, satu lagi masuk ke agen yang terpilih.
        window.cx.simulate_keystrokes("tab");
        if view == "tampil-denah" {
            window.cx.simulate_keystrokes("tab");
        }
        window.cx.simulate_keystrokes("tab home");
        window.wait_for("Agen terpilih: Raka");
        for (_, name, _) in &CREW[1..] {
            window.cx.simulate_keystrokes("down");
            window.wait_for(&format!("Agen terpilih: {name}"));
        }
        window.cx.simulate_keystrokes("right");
        window.wait_for("Agen terpilih: Luma");
        window.cx.simulate_keystrokes("up left");
        window.wait_for("Agen terpilih: Bayu");
        window.cx.simulate_keystrokes("end");
        window.wait_for("Agen terpilih: Luma");
        window.cx.simulate_keystrokes("home");
        window.wait_for("Agen terpilih: Raka");
    }
    // Dari agen kembali ke tombol jeda.
    window.cx.simulate_keystrokes("shift-tab");
    window.press("enter");
    window.wait_for("animasi 0 token");
}

/// Pengaturan panjang, jadi tiap bagiannya bisa dituju dari daftar isinya, di jendela lebar maupun sempit.
#[gpui::test]
fn the_settings_have_an_index_that_leads_to_each_part(cx: &mut TestAppContext) {
    let mut window = office(cx);
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    for (width, link, part) in [
        (1280., "ke-atur-telegram", "token-bot"),
        (1280., "ke-atur-tampilan", "kurangi-gerakan"),
        (720., "ke-kelompok-sambungan", "buka-model"),
        (720., "ke-kelompok-umum", "kurangi-gerakan"),
    ] {
        window.cx.simulate_resize(size(px(width), px(720.)));
        window.settle();
        window.click(link);
        window.settle();
        let page = window.cx.debug_bounds("halaman").unwrap();
        let shown = window.cx.debug_bounds(part).unwrap_or_else(|| panic!("{part} tidak digambar"));
        assert!(shown.top() >= page.top() && shown.bottom() <= page.bottom(), "{part} belum terlihat");
    }
    assert!(!window.has("ke-atur-telegram"), "di jendela sempit cukup empat kelompoknya");
}

/// AC-13.
#[gpui::test]
fn reduced_motion_replaces_walking_with_arriving(cx: &mut TestAppContext) {
    let mut window = office(cx);
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    window.click("kurangi-gerakan");
    window.settle();
    window.click("menu-kantor");
    window.wait(Screen::Workspace);
    assert_only_jumps(&mut window);

    window.click("kunci");
    window.click("buka-kunci");
    window.wait(Screen::Workspace);
    assert_only_jumps(&mut window);
}

#[gpui::test]
fn the_system_can_ask_for_reduced_motion(cx: &mut TestAppContext) {
    let back = Backstage::new();
    back.os.reduces_motion.store(true, SeqCst);
    let mut window = Window::open(back, cx);
    window.sign_in(|_| {});
    window.create("Studio");
    assert_only_jumps(&mut window);
    window.click("menu-pengaturan");
    window.wait_for("Perangkat ini meminta gerakan dikurangi");
}

/// Perpindahan sekecil langkah berjalan berarti animasinya masih ada.
fn assert_only_jumps(window: &mut Window) {
    let mut last = places(window);
    let mut jumps = 0;
    for _ in 0..240 {
        window.cx.executor().advance_clock(Duration::from_millis(250));
        let now = places(window);
        for (before, after) in last.iter().zip(&now) {
            let moved = f32::from((after.origin - before.origin).x)
                .hypot(f32::from((after.origin - before.origin).y));
            assert!(moved == 0. || moved > 40., "agen masih berjalan: {moved}");
            jumps += usize::from(moved > 0.);
        }
        last = now;
    }
    assert!(jumps > 0, "tidak ada yang berpindah dalam satu menit");
}

/// AC-03.
#[gpui::test]
fn ten_minutes_on_the_map_cost_nothing(cx: &mut TestAppContext) {
    ten_minutes_cost_nothing("tampil-denah", cx);
}

/// AC-03.
#[gpui::test]
fn ten_minutes_in_the_list_cost_nothing(cx: &mut TestAppContext) {
    ten_minutes_cost_nothing("tampil-daftar", cx);
}

fn ten_minutes_cost_nothing(view: &'static str, cx: &mut TestAppContext) {
    let mut window = office(cx);
    window.click(view);
    window.settle();
    let tokens_before = window.back.esas.answers().token_requests.len();
    let asked = window.back.esas.answers().userinfo_requests;
    let mut heard = agents_read_aloud(&mut window);
    let mut changes = 0;
    for ten_seconds in 1..=60 {
        run(&mut window, 10);
        window.back.pass(10_000);
        window.back.app.input();
        if ten_seconds % 12 == 0 {
            // Verifikasinya berjalan di thread lain dengan waktu nyata.
            let checked = asked + ten_seconds / 12;
            until("sesi tetap diperiksa", || window.back.esas.answers().userinfo_requests >= checked);
        }
        let now = agents_read_aloud(&mut window);
        changes += usize::from(now != heard);
        heard = now;
    }
    assert!(changes > 30, "kantor hampir tidak hidup, {changes} perubahan");
    assert_eq!(window.screen(), Screen::Workspace);

    // Lalu lintas yang boleh ada hanya milik sesi: verifikasi tiap menit dan pembaruan access token.
    let checks = window.back.esas.answers().userinfo_requests - asked;
    assert!(checks <= 11, "{checks} pemeriksaan sesi dalam sepuluh menit");
    let refreshed = window.back.esas.answers().token_requests.len() - tokens_before;
    assert!(refreshed <= 1, "{refreshed} permintaan token");

    let id = window.back.app.opened().unwrap().unwrap().id;
    let binding = Binding { workspace_id: id, issuer: window.back.esas.issuer(), tenant_id: "t-1".into() };
    let stored = Workspace::open(&window.back.data, &*window.back.vault, &binding).unwrap();
    for table in ["model_calls", "usage_receipts", "xp_events", "task_runs", "tasks", "audit_events"] {
        let count: i64 = stored
            .connection()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0, "{table}");
    }
}

/// Syarat lulus M2: agen tetap hidup dan navigasi tetap bisa dicoba selama masa tenggang.
#[gpui::test]
fn the_office_lives_without_a_connection(cx: &mut TestAppContext) {
    let mut window = office(cx);
    window.back.esas.answers().userinfo_status = 503;
    window.back.pass(2 * MINUTE);
    window.wait_for("Offline · sisa 6 hari");
    assert_eq!(window.back.app.status().unwrap().state, SessionState::OfflineGrace);
    let before = places(&mut window);
    run(&mut window, 60);
    assert_ne!(places(&mut window), before);
    window.click("tampil-daftar");
    window.settle();
    window.click("agen-dito");
    window.wait_for("Agen terpilih: Dito");
}

/// Panelnya dibuang saat terkunci, bukan disembunyikan. Karena itu jedanya tidak bertahan.
#[gpui::test]
fn the_lock_screen_shows_nobody(cx: &mut TestAppContext) {
    let mut window = office(cx);
    window.wait_for("Agen terpilih: Raka");
    window.click("jeda");
    window.wait_for("animasi dijeda");
    window.click("kunci");
    assert_eq!(window.screen(), Screen::Locked);
    for marker in ["Raka", "Studio", "Planner"] {
        window.assert_hidden(marker);
    }
    window.click("buka-kunci");
    window.wait(Screen::Workspace);
    window.wait_for("Agen terpilih: Raka");
    window.wait_for("animasi 0 token");
}

#[gpui::test]
fn a_shorter_lock_time_is_kept_and_explained(cx: &mut TestAppContext) {
    let mut window = office(cx);
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    window.click("kunci-5");
    window.settle();
    assert_eq!(window.back.app.device_settings().unwrap().lock_after_minutes, 5);
    window.back.pass(5 * MINUTE);
    window.wait(Screen::Locked);
    window.wait_for("tidak dipakai selama 5 menit");
    window.click("buka-kunci");
    window.wait(Screen::Workspace);
}

#[gpui::test]
fn the_theme_choice_reaches_the_login_screen(cx: &mut TestAppContext) {
    let mut window = office(cx);
    window.click("menu-pengaturan");
    for (id, theme, is_dark) in [
        ("tema-gelap", Theme::Dark, true),
        ("tema-terang", Theme::Light, false),
        ("tema-gelap", Theme::Dark, true),
    ] {
        window.click(id);
        window.settle();
        assert_eq!(window.back.app.device_settings().unwrap().theme, theme);
        assert_eq!(is_drawn_dark(&mut window), is_dark, "{id}");
    }
    window.click("akun");
    window.click("keluar");
    window.wait(Screen::SignIn);
    assert!(is_drawn_dark(&mut window));
}

fn is_drawn_dark(window: &mut Window) -> bool {
    window.seen();
    cosmus_desktop::theme::now().background == cosmus_desktop::theme::DARK.background
}

#[gpui::test]
fn a_synced_data_folder_is_pointed_out(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::in_folder("Dropbox"), cx);
    window.sign_in(|_| {});
    window.wait_for("ikut disalin ke Dropbox");
    window.click("menu-pengaturan");
    window.wait_for("ikut disalin ke Dropbox");
}

/// Semua kendali tetap ada pada ukuran jendela terkecil.
#[gpui::test]
fn a_small_window_keeps_every_control(cx: &mut TestAppContext) {
    let window = office(cx);
    for (width, height) in [(1280., 800.), (960., 640.), (720., 560.)] {
        window.cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
        window.cx.run_until_parked();
        for id in ["tampil-denah", "tampil-daftar", "jeda", "menu-ruang", "kunci", "akun", "menu-pengaturan"]
        {
            let bounds = window.cx.debug_bounds(id).unwrap();
            let is_inside = bounds.left() >= gpui::px(0.) && bounds.right() <= gpui::px(width);
            assert!(is_inside, "{id} keluar dari jendela {width}: {bounds:?}");
            assert!(
                bounds.bottom() <= gpui::px(height),
                "{id} tidak terlihat pada {width}×{height}: {bounds:?}"
            );
        }
    }
}
