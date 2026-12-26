//! Layar profil uji coba: `cargo run -p cosmus-desktop --features pilot --example gambar -- <folder> uji-coba`.
//! Nama, nomor, dan penyelenggaranya contoh.

use cosmus_app_core::{Planned, PlannedTask, Repeat, Timing, pilot::Consented, rules::Template};

use super::*;

const DAY: i64 = common::sso::perangkat::DAY;

fn small() -> Size<gpui::Pixels> {
    size(px(720.), px(560.))
}

fn areas() -> [(Size<gpui::Pixels>, &'static str); 3] {
    [(wide(), "1280"), (small(), "720"), (size(px(1920.), px(1080.)), "1920")]
}

impl Camera {
    fn each(&mut self, back: &Backstage, name: &str) {
        for (area, width) in areas() {
            let window = self.open(back, area);
            self.shoot_later(window, &format!("{name}-{width}"));
        }
    }
}

pub fn trial(camera: &mut Camera) {
    let back = Backstage::new();
    camera.each(&back, "40-sambutan");

    let window = camera.open(&back, wide());
    camera.tab(window, 1);
    camera.press(window, "enter");
    camera.cx.simulate_input(window.into(), "Sitti Rahma Wulandari Kusumaningrum");
    camera.tab(window, 2);
    camera.press(window, "enter");
    camera.shoot_later(window, "41-identitas");

    let app = &back.app;
    app.save_participant("UND-7", "Sitti Rahma", "PT Contoh Sentosa", "Manajer Operasional").unwrap();
    camera.each(&back, "42-syarat");
    let shown = app.pilot_config().unwrap().documents().unwrap();
    app.decide_terms(Consented::Declined, &shown).unwrap();
    camera.each(&back, "43-ditolak");
    let evidence = app.decide_terms(Consented::Accepted, &shown).unwrap();
    app.save_evidence(&evidence, &back.data.join("bukti.pdf")).unwrap();
    camera.each(&back, "44-bukti");
    let window = camera.open(&back, wide());
    camera.tab(window, 4);
    camera.press(window, "enter");
    camera.shoot_later(window, "45-sebelum-kirim");
    app.chat_was_opened(&evidence, true).unwrap();
    camera.each(&back, "46-menunggu");

    app.activate_license(&back.issue("LIC-1", 14)).unwrap();
    office(camera, &back);

    back.clock.step(14 * DAY);
    app.tick(false);
    camera.each(&back, "49-berakhir");

    let mut unready = Backstage::new();
    unready.pilot = cosmus_app_core::pilot::PilotConfig::default();
    unready.restart();
    let window = camera.open(&unready, wide());
    camera.shoot_later(window, "50-belum-siap");
}

fn office(camera: &mut Camera, back: &Backstage) {
    let app = &back.app;
    let window = camera.open(back, wide());
    camera.wait(window, Screen::Workspace);
    camera.shoot_later(window, "47-kantor-kosong");
    app.create_example(&new_id()).unwrap();
    let board = || app.opened().unwrap().unwrap().board;
    let first = board().tasks[0].clone();
    app.start_task(&first.id, first.version, None, &[], &new_id()).unwrap();
    until("hasil siap ditinjau", || board().tasks[0].status == TaskStatus::Review);
    let role = cosmus_app_core::RoleDraft {
        name: "Penulis konten media sosial",
        description: "Menyusun naskah singkat untuk media sosial.",
        instructions: "Tulis dengan bahasa yang hangat.",
    };
    let role = app.create_role(&role, &new_id()).unwrap();
    let names = [("Wulandari Kusumaningrum Prawirodirdjo", "tessa"), ("Bima", "bayu")];
    for (name, sprite) in names {
        app.create_agent(&cosmus_app_core::AgentDraft { name, role_key: &role, sprite }, &new_id()).unwrap();
    }
    camera.each(back, "47-kantor");
    let task = Planned::Task(PlannedTask {
        title: "Rangkuman harga pesaing".into(),
        instructions: "Rangkum perubahan harga pesaing dari catatan minggu ini.".into(),
        agent_id: first.agent_id.clone(),
        template: Template::Checklist,
        sources: Vec::new(),
    });
    let weekly = Timing::new(Repeat::Weekly(vec![1, 4]), 8, 30, "Asia/Jakarta").unwrap();
    app.create_schedule(&board().projects[0].id, &task, &weekly, true, &new_id()).unwrap();
    // Dari awal layar Tugas: header, sembilan menu, lalu tombol Jadwal.
    let window = camera.open(back, wide());
    camera.turn_to(window, Screen::Tasks);
    camera.shoot_later(window, "48-tugas");
    camera.tab(window, 12);
    camera.press(window, "enter");
    camera.wait(window, Screen::Workflows);
    camera.shoot_later(window, "48-jadwal");
    for (screen, name) in [
        (Screen::Crew, "48-agen"),
        (Screen::History, "48-riwayat"),
        (Screen::Settings, "48-pengaturan"),
        (Screen::Models, "48-model"),
    ] {
        let window = camera.open(back, wide());
        camera.turn_to(window, screen);
        camera.shoot_later(window, name);
    }
    let settings = DeviceSettings { theme: Theme::Light, ..app.device_settings().unwrap() };
    app.change_device_settings(&settings).unwrap();
    let window = camera.open(back, wide());
    camera.shoot_later(window, "48-kantor-terang");
    app.change_device_settings(&DeviceSettings { theme: Theme::Dark, ..settings }).unwrap();
    app.lock();
    let window = camera.open(back, wide());
    camera.shoot_later(window, "48-terkunci");
    app.unlock(Proof::for_test(Purpose::UnlockApp, Duration::ZERO)).unwrap();
}
