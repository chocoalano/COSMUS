//! Agen dan peran buatan pengguna, riwayat aktivitas, dan grid Kantor, dari sudut pengguna.

mod common;

use common::{until, window::Window};
use cosmus_app_core::{Agent, AgentDraft, Board, OpenedWorkspace, new_id, rules::TaskStatus};
use cosmus_desktop::Screen;
use gpui::{Bounds, Pixels, TestAppContext, px, size};

fn opened(window: &Window) -> OpenedWorkspace {
    window.back.app.opened().unwrap().unwrap()
}

fn board(window: &Window) -> std::sync::Arc<Board> {
    opened(window).board
}

fn agent(window: &Window, name: &str) -> Option<Agent> {
    opened(window).office.agents.into_iter().find(|agent| agent.name == name)
}

fn office(cx: &mut TestAppContext) -> Window<'_> {
    let mut window = Window::signed_in(cx);
    window.create("Studio");
    window
}

fn crew(cx: &mut TestAppContext) -> Window<'_> {
    let mut window = office(cx);
    window.back.app.create_example(&new_id()).unwrap();
    window.click("menu-agen");
    window.wait(Screen::Crew);
    window
}

fn place(window: &mut Window, id: &'static str) -> Bounds<Pixels> {
    window.cx.run_until_parked();
    window.cx.debug_bounds(id).unwrap_or_else(|| panic!("{id} tidak tampil"))
}

#[gpui::test]
fn an_agent_is_added_with_a_new_role_and_a_chosen_character(cx: &mut TestAppContext) {
    let mut window = crew(cx);
    window.click("tambah-agen");
    window.click("simpan-agen");
    window.wait_for("Isi nama agennya dulu.");
    window.fill("nama-agen", "Wulan");
    window.click("simpan-agen");
    window.wait_for("Pilih perannya dulu");

    window.click("peran");
    window.cx.simulate_input("logi");
    window.wait_for("Agen logistik");
    assert!(window.has("peran-0") && !window.has("peran-1"), "hanya yang cocok yang tersisa");
    window.click("peran-baru");
    window.fill("nama-peran", "Penulis konten");
    window.fill("tentang-peran", "Menyusun naskah singkat.");
    window.click("simpan-peran");
    window.wait_for("instruksi kerjanya dulu");
    window.fill("instruksi-peran", "Tulis dengan hangat.");
    window.click("simpan-peran");
    // Isian agennya dilanjutkan, dengan peran baru itu terpilih.
    window.wait_for("Peran: Penulis konten");
    window.wait_for("Wulan");
    window.click("karakter-tessa");
    window.click("simpan-agen");
    window.wait_for("Agen tersimpan.");
    let made = agent(&window, "Wulan").unwrap();
    assert_eq!((made.role_name.as_str(), made.sprite.as_str()), ("Penulis konten", "tessa"));

    window.click("menu-kantor");
    window.wait_for("11 agen");
    window.wait_for("Wulan, Penulis konten");
    window.wait_for("menambah agen");
}

#[gpui::test]
fn a_crew_change_survives_a_restart(cx: &mut TestAppContext) {
    let mut back = common::Backstage::new();
    back.sign_in(|_| {});
    let id = back.app.create_workspace("t-1", "Studio", &new_id()).unwrap();
    let before = back.app.open_workspace(&id).unwrap();
    let raka = &before.office.agents[0];
    let draft = AgentDraft { name: "Raka Pratama", role_key: "qa", sprite: "luma" };
    back.app.update_agent(&raka.id, raka.version, &draft).unwrap();
    back.restart();
    let mut window = Window::open(back, cx);
    window.click("buka-kunci");
    window.wait(Screen::Home);
    window.click("buka-0");
    window.wait(Screen::Workspace);
    window.wait_for("Raka Pratama, QA");
    let after = agent(&window, "Raka Pratama").unwrap();
    assert_eq!((after.id.as_str(), after.sprite.as_str()), (raka.id.as_str(), "luma"));
}

#[gpui::test]
fn leaving_explains_what_happens_and_hands_the_tasks_over(cx: &mut TestAppContext) {
    let mut window = crew(cx);
    let task = board(&window).tasks[0].clone();
    let owner = task.agent_id.clone().unwrap();
    let agents = opened(&window).office.agents;
    let name = agents.iter().find(|agent| agent.id == owner).unwrap().name.clone();
    window.back.app.start_task(&task.id, task.version, None, &[], &new_id()).unwrap();
    until("hasil siap ditinjau", || board(&window).tasks[0].status == TaskStatus::Review);
    let index = agents.iter().position(|agent| agent.id == owner).unwrap();
    window.click(format!("anggota-{index}").leak());
    window.click("keluarkan-agen");
    window.wait_for(&format!("Keluarkan {name} dari Kantor?"));
    window.wait_for("1 run dalam riwayatnya tetap tersimpan");
    window.click("penerima");
    window.cx.simulate_input("bayu");
    window.click("penerima-0");
    window.click("ya-keluarkan");
    window.wait_for("sudah keluar dari kantor");
    assert_eq!(agent(&window, &name), None);
    let bayu = agent(&window, "Bayu").unwrap();
    assert_eq!(board(&window).tasks[0].agent_id.as_ref(), Some(&bayu.id));

    // Riwayatnya tetap menyebut agen yang mengerjakannya.
    window.click("menu-riwayat");
    window.wait_for(&format!("agen {name}"));
}

#[gpui::test]
fn a_paused_agent_is_not_offered_new_work(cx: &mut TestAppContext) {
    let mut window = crew(cx);
    window.click("anggota-9");
    window.click("saklar-agen");
    window.wait_for("Nonaktifkan Luma?");
    window.click("ya-nonaktifkan");
    window.settle();
    window.wait_for("Luma, Agen logistik, Nonaktif");
    window.click("menu-tugas");
    window.click("tugas-baru");
    window.wait_for("Bayu · Reviewer");
    window.assert_hidden("Luma · Agen logistik");
    window.click("menu-kantor");
    window.wait_for("9 agen");
}

#[gpui::test]
fn history_is_filtered_paged_and_opens_its_task(cx: &mut TestAppContext) {
    let mut window = crew(cx);
    for index in 0..30 {
        let draft = AgentDraft { name: &format!("Uji {index}"), role_key: "qa", sprite: "mira" };
        let agent = window.back.app.create_agent(&draft, &new_id());
        if let Ok(id) = agent {
            window.back.app.dismiss_agent(&id, 1, cosmus_app_core::HandOver::Unassigned).unwrap();
        }
    }
    window.click("menu-riwayat");
    window.wait_for("halaman 1 dari 3");
    window.click("halaman-lama");
    window.wait_for("halaman 2 dari 3");
    // Saringan baru mulai lagi dari halaman pertama.
    window.click("jenis-1");
    window.wait_for("Membuat tugas");
    window.assert_hidden("Menambah agen");
    window.assert_hidden("halaman 2");
    window.click("hasil-gagal");
    window.wait_for("Tidak ada aktivitas yang cocok dengan saringan ini.");
    window.click("hasil-semua");

    window.click("rentang-tanggal");
    window.fill("dari-tanggal", "31/02/2027");
    window.click("pakai-tanggal");
    window.wait_for("Tulis tanggalnya seperti 26/12/2026.");
    window.click("rentang-semua");
    window.settle();
    let first = board(&window).history.entries[0].sequence;
    window.click(format!("riwayat-buka-{first}").leak());
    window.wait(Screen::Tasks);
}

/// Dua kolom yang bertumpuk sendiri-sendiri. Aktivitas tidak menunggu denahnya selesai.
#[gpui::test]
fn the_office_grid_follows_the_window(cx: &mut TestAppContext) {
    let mut window = office(cx);
    window.click("persiapan-nanti");
    for (width, height) in [(1024., 768.), (1280., 800.), (1440., 900.), (1920., 1080.)] {
        window.cx.simulate_resize(size(px(width), px(height)));
        let [main, queue, watch, recent] =
            ["kantor", "antrean", "monitoring", "aktivitas"].map(|id| place(&mut window, id));
        let share = main.size.width / (main.size.width + watch.size.width);
        assert!((0.62..0.69).contains(&share), "{width}: {share}");
        assert!(queue.left() > main.right() && queue.top() == main.top(), "{width}: {queue:?} {main:?}");
        assert!(watch.top() > queue.bottom() && recent.top() > watch.bottom(), "{width}");
        assert_eq!([watch.left(), recent.left()], [queue.left(); 2]);
        // Judulnya terlihat tanpa menggulir, dan mulai jendela standar juga baris pertamanya. Huruf uji lebih lebar
        // daripada huruf sistem, jadi di sini lebih banyak baris yang terlipat.
        let seen = px(if width < 1280. { 42. } else { 96. });
        assert!(recent.top() + seen < px(height), "{width}×{height}: aktivitas mulai di {:?}", recent.top());
    }

    window.cx.simulate_resize(size(px(1280.), px(800.)));
    let before = place(&mut window, "aktivitas");
    window.click("tampil-daftar");
    window.settle();
    assert_eq!(place(&mut window, "aktivitas").origin, before.origin, "tinggi denah tidak ikut menentukan");

    window.cx.simulate_resize(size(px(720.), px(560.)));
    let order = ["kantor", "antrean", "monitoring", "aktivitas"].map(|id| place(&mut window, id));
    assert!(order.windows(2).all(|pair| pair[0].bottom() <= pair[1].top()), "{order:?}");
}

/// Melipat Monitoring hanya melipat Monitoring, dan aktivitas langsung mengisi tempatnya.
#[gpui::test]
fn folding_the_monitor_lets_the_activity_move_up(cx: &mut TestAppContext) {
    let mut window = office(cx);
    window.back.pass(1_000);
    window.wait_for("RAM perangkat: ");
    let (watch, recent) = (place(&mut window, "monitoring"), place(&mut window, "aktivitas"));
    window.click("monitoring-tampil");
    window.settle();
    window.assert_hidden("RAM perangkat: ");
    assert!(window.has("antrean"), "antreannya tidak ikut terlipat");
    let (folded, moved) = (place(&mut window, "monitoring"), place(&mut window, "aktivitas"));
    assert_eq!(folded.top(), watch.top());
    assert!(folded.size.height < px(90.), "{folded:?}");
    assert!(recent.top() - moved.top() > px(100.), "{recent:?} menjadi {moved:?}");
    window.click("monitoring-tampil");
    window.wait_for("RAM perangkat: ");
}

/// Permintaan yang menunggu bisa ditemukan dan dibuka dari kartunya sendiri, di jendela mana pun.
#[gpui::test]
fn a_waiting_result_is_reviewed_from_its_own_card(cx: &mut TestAppContext) {
    let mut window = crew(cx);
    let first = board(&window).tasks[0].clone();
    window.back.app.start_task(&first.id, first.version, None, &[], &new_id()).unwrap();
    until("hasil siap ditinjau", || board(&window).tasks[0].status == TaskStatus::Review);
    window.click("menu-kantor");
    window.wait(Screen::Workspace);
    window.wait_for("1 menunggu");
    window.wait_for("Hasil dari Raka");
    window.wait_for("Tinjau hasil: Brief promosi");
    window.click("persiapan-nanti");
    for (width, height) in [(720., 560.), (960., 640.), (1024., 768.), (1280., 800.), (1440., 900.)] {
        window.cx.simulate_resize(size(px(width), px(height)));
        let (card, review) = (place(&mut window, "antrean"), place(&mut window, "antrean-hasil-0"));
        assert!(
            card.contains(&review.origin) && card.contains(&review.bottom_right()),
            "{width}: {review:?}"
        );
        assert!(review.bottom() <= px(height), "{width}×{height}: tombol tinjau di {review:?}");
        let office = place(&mut window, "kantor");
        assert!(card.left() > office.right() || card.bottom() <= office.top(), "{width}: di dekat header");
    }
    // Permintaan yang sama tidak punya tombol utama kedua di ringkasan agennya.
    window.click("agen-raka");
    window.wait_for("Agen terpilih: Raka");
    assert!(!window.has("buka-tugas") && !window.has("beri-tugas"));
    window.click("antrean-hasil-0");
    window.wait(Screen::Tasks);
    window.wait_for("Tugas terpilih: Brief promosi");
    assert!(window.has("setujui"), "kliknya membuka rincian, bukan menyetujui");
    assert_eq!(board(&window).tasks[0].status, TaskStatus::Review);
}

/// Tidak ada yang melewati tepi jendela, juga dengan nama yang panjang dan agen yang banyak.
#[gpui::test]
fn long_names_and_many_agents_stay_inside(cx: &mut TestAppContext) {
    let mut window = Window::signed_in(cx);
    window
        .create("Kampanye kopi susu gula aren untuk seluruh gerai di Jawa Timur dan Bali sampai akhir tahun");
    let app = window.back.app.clone();
    let role = opened(&window).office.agents[0].role_key.clone();
    for sprite in ["tessa", "bayu", "luma", "raka", "mira"] {
        let name = "Wulandari Kusumaningrum Prawirodirdjo";
        app.create_agent(&AgentDraft { name, role_key: &role, sprite }, &new_id()).unwrap();
    }
    window.wait_for("15 agen");
    for (width, height) in [(720., 560.), (1024., 768.), (1280., 800.), (1440., 900.)] {
        window.cx.simulate_resize(size(px(width), px(height)));
        for view in ["tampil-daftar", "tampil-denah"] {
            window.click(view);
            window.settle();
            for id in ["menu-ruang", "kantor", "antrean", "monitoring", "aktivitas", "inspektur", "jeda"] {
                let found = place(&mut window, id);
                assert!(
                    found.left() >= px(80.) && found.right() <= px(width),
                    "{id} pada {width}: {found:?}"
                );
            }
        }
    }
}

#[gpui::test]
fn monitoring_names_its_units_and_admits_what_it_cannot_read(cx: &mut TestAppContext) {
    let mut window = office(cx);
    window.back.pass(1_000);
    window.wait_for("Diperbarui pukul");
    window.wait_for("RAM perangkat: ");
    window.wait_for("Disk tersedia untuk ruang kerja: ");
    // Baru satu cuplikan, jadi bagian CPU belum bisa dihitung.
    window.wait_for("CPU COSMUS: Mengukur…");
    // Yang berjalan di ruang kerja dan yang bekerja di perangkat disebut dengan cakupannya.
    window.wait_for("Eksekusi, tugas dan otomasi ruang kerja ini: 0 berjalan, 0 antre");
    window.wait_for("Pekerja latar, layanan COSMUS di perangkat ini: ");
    window.wait_for("Token kerja, sejak ruang kerja dibuat: 0");
    window.back.pass(20_000);
    if cfg!(not(target_os = "macos")) {
        // Bebannya belum bisa dibaca di sini, dan layarnya harus mengatakannya.
        return window.wait_for("CPU COSMUS: Data belum tersedia");
    }
    window.wait_for("CPU COSMUS: ");
    until("bagian CPU terbaca", || {
        let seen = window.seen();
        !seen.contains("CPU COSMUS: Mengukur…") && !seen.contains("CPU COSMUS: Data belum tersedia")
    });
}

/// Pilihan yang terbuka ditutup dengan Escape, dan fokusnya kembali ke tombolnya.
#[gpui::test]
fn the_role_choice_works_from_the_keyboard(cx: &mut TestAppContext) {
    let mut window = crew(cx);
    window.click("tambah-agen");
    window.click("peran");
    window.cx.simulate_input("qa");
    window.press("escape");
    window.settle();
    assert!(!window.has("peran-0"));
    let (label, _) = window.focused().unwrap();
    assert_eq!(label, "Peran: Pilih peran");
    window.press("enter");
    window.cx.simulate_input("qa");
    window.cx.simulate_keystrokes("tab");
    window.press("enter");
    window.wait_for("Peran: QA");
    let (label, _) = window.focused().unwrap();
    assert_eq!(label, "Peran: QA");
}
