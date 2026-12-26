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
    window.wait_for("Menambah agen");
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

/// Dua pertiga untuk agen dan sepertiga untuk antrean dan monitoring. Tanpa panel itu, kantornya memenuhi halaman.
#[gpui::test]
fn the_office_grid_follows_the_window(cx: &mut TestAppContext) {
    let mut window = office(cx);
    window.cx.simulate_resize(size(px(1440.), px(900.)));
    let (main, side) = (place(&mut window, "kantor"), place(&mut window, "monitoring"));
    let share = main.size.width / (main.size.width + side.size.width);
    assert!((0.64..0.69).contains(&share), "{share}");
    assert!(side.left() > main.right());
    assert!(place(&mut window, "aktivitas").top() > main.bottom());
    window.click("monitoring-tampil");
    window.settle();
    assert!(!window.has("monitoring") && !window.has("antrean"));
    let alone = place(&mut window, "kantor");
    assert!(alone.size.width > main.size.width + side.size.width);
    window.click("monitoring-tampil");
    window.settle();

    window.cx.simulate_resize(size(px(720.), px(560.)));
    let order = ["kantor", "antrean", "monitoring", "aktivitas"].map(|id| place(&mut window, id));
    assert!(order.windows(2).all(|pair| pair[0].bottom() <= pair[1].top()), "{order:?}");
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
    window.back.pass(20_000);
    if cfg!(not(target_os = "macos")) {
        // Bebannya belum bisa dibaca di sini, dan layarnya harus mengatakannya.
        return window.wait_for("CPU COSMUS: Tidak tersedia");
    }
    window.wait_for("CPU COSMUS: ");
    until("bagian CPU terbaca", || {
        let seen = window.seen();
        !seen.contains("CPU COSMUS: Mengukur…") && !seen.contains("CPU COSMUS: Tidak tersedia")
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
