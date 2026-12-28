//! Uji coba macOS tanpa SSO, dari sudut peserta. Aturannya di `docs/12-pilot-macos.md`.

mod common;

use std::{sync::atomic::Ordering::SeqCst, time::Duration};

use common::{
    Backstage,
    lokal::Rig,
    sso::perangkat::{DAY, MINUTE},
    uji_coba::{TERMS, config},
    until,
    window::Window,
};
use cosmus_app_core::{
    Confirmation, new_id,
    pilot::{Delivery, Legal, Stage},
};
use cosmus_desktop::Screen;
use cosmus_presence::{Proof, Purpose};
use gpui::{TestAppContext, px, size};

const LICENSE: &str = "pilot/lisensi";

fn stage(window: &Window<'_>) -> Stage {
    window.back.app.pilot_status().unwrap().stage
}

fn has_license(window: &Window<'_>) -> bool {
    window.back.vault.entries.lock().unwrap().contains_key(LICENSE)
}

fn fill_identity(window: &mut Window<'_>) {
    window.wait_for("Coba kantor AI Anda di Mac ini");
    window.click("mulai-uji-coba");
    window.fill("nama-peserta", "Sitti Rahma");
    window.click("sebagai-organisasi");
    window.fill("nama-organisasi", "PT Contoh Sentosa");
    window.fill("kapasitas", "Manajer Operasional");
    window.click("simpan-identitas");
    window.wait_for("Baca, lalu putuskan");
}

fn agree(window: &mut Window<'_>) {
    window.click("setuju-syarat");
    window.click("baca-privasi");
    window.click("setuju");
    window.wait_for("Simpan dan kirim bukti Anda");
}

/// PDF disimpan lewat dialog OS ke folder uji.
fn save_pdf(window: &mut Window<'_>, name: &str) -> std::path::PathBuf {
    let path = window.back.data.join(name);
    window.click("simpan-pdf");
    until("dialog simpan", || {
        window.cx.run_until_parked();
        window.cx.did_prompt_for_new_path()
    });
    let chosen = path.clone();
    window.cx.simulate_new_path_selection(move |_| Some(chosen));
    window.settle();
    path
}

fn activate(window: &mut Window<'_>, code: &str) {
    window.click("kode-lisensi");
    window.cx.simulate_input(code);
    window.click("aktifkan");
    window.settle();
}

/// Lompatan jam dan aplikasi yang dibuka ulang selalu mengunci. Sesudah macOS memastikan orangnya, Kantor terbuka.
fn unlock(window: &mut Window<'_>) {
    window.wait(Screen::Locked);
    window.click("buka-kunci");
    window.wait(Screen::Workspace);
}

/// Tanpa pembaca layar dan tanpa cloud, yang wajib di uji coba hanya model di Mac ini. Lisensi dan pengaturannya tetap
/// bisa dibuka selama panduan, supaya peserta bisa membaca syaratnya atau mengakhiri uji cobanya.
#[gpui::test]
fn the_guide_asks_a_participant_only_for_a_model(cx: &mut TestAppContext) {
    let rig = Rig::default();
    rig.hub.then(rig.serves(0));
    let back = Backstage::unguided(rig);
    back.licensed(14);
    let mut window = Window::open(back, cx);
    window.wait(Screen::Guide);
    window.wait_for("0 dari 1 langkah selesai");
    for held in ["cara-cloud", "langkah-siap-aplikasi", "langkah-siap-layar", "menu-tugas", "menu-model"] {
        assert!(!window.has(held), "{held}");
    }
    assert!(!window.has("lihat-pekerjaan"), "ada model yang muat, jadi langkahnya bisa diselesaikan");
    window.click("akun");
    window.click("ke-uji-coba");
    window.wait(Screen::Settings);
    window.click("kembali-panduan");
    window.wait(Screen::Guide);

    window.click("unduh-kecil");
    window.wait_for("COSMUS siap bekerja");
    window.assert_hidden("Telegram, supaya hasil");
    window.click("mulai-bekerja");
    window.wait_for("Tur menu, 1 dari 8");
    window.click("tur-lewati");
    window.wait(Screen::Workspace);
    assert!(window.has("menu-tugas"));
}

/// Mac yang tidak muat model apa pun tidak ditahan di langkah yang tidak bisa diselesaikan.
#[gpui::test]
fn a_mac_too_small_for_any_model_is_not_held_by_the_guide(cx: &mut TestAppContext) {
    let rig = Rig::default();
    rig.device.lock().unwrap().ram_total = Some(1 << 28);
    rig.device.lock().unwrap().ram_available = Some(1 << 27);
    rig.device.lock().unwrap().disk_free = Some(1 << 10);
    let back = Backstage::unguided(rig);
    back.licensed(14);
    let mut window = Window::open(back, cx);
    window.wait(Screen::Guide);
    window.wait_for("Tidak ada model di katalog yang muat");
    window.assert_hidden("Pakai Cloud");
    window.click("lihat-pekerjaan");
    window.wait(Screen::Workspace);
    assert!(window.has("menu-tugas"));
    assert!(!window.back.app.guide().unwrap().is_set_up, "panduannya kembali saat dibuka lagi");
}

/// Alur lengkapnya: identitas, syarat, PDF, WhatsApp, lisensi, lalu Kantor. Tidak ada browser atau SSO di dalamnya.
#[gpui::test]
fn a_participant_reaches_the_office_without_an_account(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    assert_eq!(window.screen(), Screen::Onboarding);
    fill_identity(&mut window);

    // Naskahnya punya versi dan tanggal, dan tidak ada yang tercentang sejak awal.
    window.wait_for("Versi 1.0, berlaku sejak 9 Januari 2027");
    window.click("setuju");
    window.settle();
    assert_eq!(stage(&window), Stage::Terms, "tanpa centang tidak ada persetujuan");
    window.click("setuju-syarat");
    window.click("setuju");
    window.settle();
    assert_eq!(stage(&window), Stage::Terms, "satu centang belum cukup");
    window.click("setuju-syarat");
    agree(&mut window);
    assert_eq!(stage(&window), Stage::Evidence);

    // Mengirim menunggu PDF-nya tersimpan.
    window.click("kirim-bukti");
    window.settle();
    assert!(!window.has("buka-whatsapp"));
    let pdf = save_pdf(&mut window, "bukti.pdf");
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-1."));
    window.wait_for("PDF tersimpan, belum dikirim");

    // Penerima dan pesannya tampil sebelum WhatsApp dibuka.
    window.click("kirim-bukti");
    window.wait_for("Pemilik Contoh");
    window.wait_for("+447700900123");
    let id = window.back.app.pilot_status().unwrap().consent.unwrap().id;
    window.wait_for(&format!("dengan ID {id}"));
    assert!(window.back.os.links.lock().unwrap().is_empty());
    window.click("buka-whatsapp");
    window.wait_for("Menunggu konfirmasi");
    let links = window.back.os.links.lock().unwrap().clone();
    assert!(links[0].starts_with("https://wa.me/447700900123?text="), "{links:?}");
    assert!(links[0].contains(&id) && !links[0].contains("Sitti"), "{links:?}");

    let code = window.back.issue("LIC-1", 14);
    activate(&mut window, &code);
    window.wait(Screen::Workspace);
    window.wait_for("Denah kantor");
    window.wait_for("Berlaku sampai");
    window.wait_for("Uji coba · sisa 14 hari");
    assert!(has_license(&window));
    window.assert_hidden("SSO");
    window.assert_hidden(&code);
    assert!(window.cx.opened_url().is_none(), "tidak ada browser yang dibuka");
}

/// Isian yang salah dijelaskan, dan yang sudah terbukti selesai tidak diulang sesudah aplikasi dibuka lagi.
#[gpui::test]
fn progress_survives_a_restart(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    window.click("mulai-uji-coba");
    window.fill("nama-peserta", "S");
    window.click("simpan-identitas");
    window.wait_for("Nama harus 2 sampai 80 huruf Latin.");
    window.fill("nama-peserta", "itti");
    window.click("sebagai-organisasi");
    window.click("simpan-identitas");
    window.wait_for("Isi nama organisasi dan kapasitas Anda");
    window.click("sebagai-pribadi");
    window.click("simpan-identitas");
    window.wait_for("Baca, lalu putuskan");

    window.reopen();
    window.wait_for("Baca, lalu putuskan");
    agree(&mut window);
    save_pdf(&mut window, "bukti.pdf");
    window.click("kirim-bukti");
    window.click("buka-whatsapp");
    window.wait_for("Menunggu konfirmasi");

    window.reopen();
    window.wait_for("Menunggu konfirmasi");
    assert_eq!(window.back.app.pilot_status().unwrap().delivery, Delivery::AwaitingConfirmation);
}

#[gpui::test]
fn declining_keeps_everything_closed_and_can_be_reconsidered(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    fill_identity(&mut window);
    window.click("tolak");
    window.wait_for("Anda tidak menyetujui syaratnya");
    assert_eq!(stage(&window), Stage::Declined);
    assert!(!window.has("kode-lisensi"));
    window.click("baca-lagi");
    agree(&mut window);
    assert_eq!(stage(&window), Stage::Evidence);
}

/// Yang gagal disebut gagal, dan bisa diulang tanpa membuat bukti kedua.
#[gpui::test]
fn failed_saving_and_sending_can_be_retried(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    fill_identity(&mut window);
    agree(&mut window);
    let id = window.back.app.pilot_status().unwrap().consent.unwrap().id;
    save_pdf(&mut window, "folder-yang-tidak-ada/bukti.pdf");
    window.wait_for("File gagal ditulis");
    window.wait_for("PDF terakhir gagal disimpan");
    let first = std::fs::read(save_pdf(&mut window, "satu.pdf")).unwrap();
    let second = std::fs::read(save_pdf(&mut window, "dua.pdf")).unwrap();
    assert_eq!(first, second, "bukti yang sama diekspor sebagai file yang sama");

    window.back.os.refuses_links.store(true, SeqCst);
    window.click("kirim-bukti");
    window.click("buka-whatsapp");
    window.wait_for("WhatsApp tidak bisa dibuka di perangkat ini");
    window.wait_for("WhatsApp gagal dibuka");
    window.back.os.refuses_links.store(false, SeqCst);
    window.click("buka-whatsapp");
    window.wait_for("Menunggu konfirmasi");
    assert_eq!(window.back.app.pilot_status().unwrap().consent.unwrap().id, id);
}

#[gpui::test]
fn a_missing_recipient_is_said_and_nothing_is_opened(cx: &mut TestAppContext) {
    let mut back = Backstage::new();
    back.pilot.owner = None;
    back.restart();
    let mut window = Window::open(back, cx);
    window.wait_for("Penerima bukti di WhatsApp belum diisi.");
    fill_identity(&mut window);
    agree(&mut window);
    window.wait_for("Nomor WhatsApp penerima belum dikonfigurasi");
    assert!(!window.has("kirim-bukti"));
    window.wait_for("dukungan@contoh.id");
}

/// Naskah yang masih punya penanda kosong tidak bisa disetujui.
#[gpui::test]
fn an_incomplete_text_stops_the_trial_before_it_begins(cx: &mut TestAppContext) {
    let mut back = Backstage::new();
    back.pilot.facts.remove("BIAYA");
    back.restart();
    let mut window = Window::open(back, cx);
    window.wait_for("Naskah syarat uji coba belum lengkap.");
    window.click("mulai-uji-coba");
    window.settle();
    assert!(!window.has("nama-peserta"));
}

#[gpui::test]
fn a_refused_license_opens_nothing_and_says_why(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    fill_identity(&mut window);
    agree(&mut window);
    let code = window.back.issue("LIC-1", 14);
    activate(&mut window, "bukan-lisensi");
    window.wait_for("Ini bukan lisensi COSMUS");
    let last = if code.ends_with('A') { 'B' } else { 'A' };
    activate(&mut window, &format!("{}{last}", &code[..code.len() - 1]));
    until("lisensi palsu ditolak", || {
        let seen = window.seen();
        seen.contains("tidak sah") || seen.contains("Ini bukan lisensi COSMUS")
    });
    assert!(!has_license(&window));
    assert_eq!(window.screen(), Screen::Onboarding);

    // Berkas yang diterima lewat chat, dengan baris baru di tengahnya.
    let file = window.back.data.join("lisensi.txt");
    let (head, tail) = code.split_at(60);
    std::fs::write(&file, format!("{head}\n{tail}\n")).unwrap();
    window.click("impor-lisensi");
    until("dialog buka", || {
        window.cx.run_until_parked();
        window.cx.did_prompt_for_paths()
    });
    window.cx.simulate_path_prompt_response(move |_| Some(vec![file]));
    window.wait(Screen::Workspace);
}

/// Masa aktif habis selagi Kantor terbuka: layarnya menutup sendiri, dan lisensinya hilang dari vault.
#[gpui::test]
fn the_trial_ends_while_the_office_is_open(cx: &mut TestAppContext) {
    let back = Backstage::new();
    back.licensed(2);
    let mut window = Window::open(back, cx);
    window.wait(Screen::Workspace);
    window.wait_for("Uji coba · sisa 2 hari");
    window.back.clock.step(2 * DAY);
    window.back.app.tick(false);
    window.wait(Screen::Onboarding);
    window.wait_for("Masa uji coba berakhir");
    window.wait_for("Dihapus ");
    window.wait_for("dukungan@contoh.id");
    assert!(!has_license(&window));
    window.assert_hidden("Denah kantor");

    // Lisensi yang sama tidak bisa dipakai lagi, dan yang baru membuka Kantor yang sama.
    let code = window.back.issue("LIC-2", 7);
    activate(&mut window, &code);
    unlock(&mut window);
    window.wait_for("Uji coba · sisa 7 hari");
}

#[gpui::test]
fn work_can_be_taken_out_or_erased_after_the_end(cx: &mut TestAppContext) {
    let back = Backstage::new();
    back.licensed(1);
    back.clock.step(DAY);
    back.app.tick(false);
    let mut window = Window::open(back, cx);
    window.wait_for("Masa uji coba berakhir");

    let file = window.back.data.join("kerja.json");
    window.click("ekspor-kerja");
    until("dialog simpan", || {
        window.cx.run_until_parked();
        window.cx.did_prompt_for_new_path()
    });
    let chosen = file.clone();
    window.cx.simulate_new_path_selection(move |_| Some(chosen));
    window.wait_for("tugas diekspor");
    assert!(std::fs::read_to_string(&file).unwrap().contains("cosmus/data-kerja/v1"));

    window.click("hapus-kerja");
    window.wait_for("tidak bisa dikembalikan");
    window.back.os.refuses.store(true, SeqCst);
    window.click("ya-hapus-kerja");
    window.wait_for("Verifikasi dibatalkan atau gagal.");
    window.back.os.refuses.store(false, SeqCst);
    window.click("ya-hapus-kerja");
    window.wait_for("Data kerja dihapus dari perangkat ini");
    save_pdf(&mut window, "masih-ada.pdf");
    window.wait_for("PDF tersimpan.");
}

/// Data kerja yang dihapus selagi lisensinya berlaku diganti Kantor baru yang kosong.
#[gpui::test]
fn erasing_work_during_the_trial_opens_an_empty_office(cx: &mut TestAppContext) {
    let back = Backstage::new();
    back.licensed(14);
    back.app.create_project("Kampanye Kopi", &new_id()).unwrap();
    let mut window = Window::open(back, cx);
    window.wait(Screen::Workspace);
    let old = window.back.app.opened().unwrap().unwrap();
    assert_eq!(old.board.projects.len(), 1);

    window.click("menu-pengaturan");
    window.click("hapus-kerja");
    window.click("ya-hapus-kerja");
    window.wait_for("Data kerja dihapus dari perangkat ini");
    let new = window.back.app.opened().unwrap().unwrap();
    assert_ne!(new.id, old.id);
    assert!(new.board.projects.is_empty());
    assert!(has_license(&window), "lisensinya tetap berlaku");
}

/// Bagian yang ditahan tidak muncul di halaman mana pun, tetapi Pengaturan menyebutkannya terus terang.
#[gpui::test]
fn held_parts_are_named_once_and_offered_nowhere(cx: &mut TestAppContext) {
    let back = Backstage::new();
    back.licensed(14);
    back.app.create_project("Kampanye", &new_id()).unwrap();
    let mut window = Window::open(back, cx);
    window.wait(Screen::Workspace);
    for page in ["menu-kantor", "menu-tugas", "menu-inbox", "menu-pemakaian", "menu-model", "menu-pengaturan"]
    {
        window.click(page);
        for held in [
            "hentikan-otomasi",
            "rute-cloud",
            "token-bot",
            "ke-atur-telegram",
            "cara-cloud",
            "penyedia-anthropic",
            "tambah-connector",
            "ke-atur-connectors",
            "ke-atur-agen-coding",
            "menu-otomasi",
        ] {
            assert!(!window.has(held), "{held} masih ada di {page}");
        }
    }
    window.wait_for(
        "Ditahan selama uji coba: membaca dan mengendalikan aplikasi lain, Kalender dan Pengingat, bot",
    );
    window.wait_for("connectors ke layanan lain");
    window.click("menu-inbox");
    window.assert_hidden("Kalender");
    // Di balik tombol ini hanya ada jadwal tugas.
    window.click("menu-tugas");
    window.click("ke-workflow");
    window.wait_for("Belum ada jadwal. Buat dari sebuah tugas.");
    for held in [
        "workflow-baru",
        "cari-aplikasi",
        "lepas-otomasi",
        "minta-izin",
        "hentikan-otomasi",
        "kerja-connector-baru",
        "kerja-di-tambah",
        "pantau-di-tambah",
        "hubungkan-layanan",
    ] {
        assert!(!window.has(held), "{held} masih ada di halaman jadwal");
    }
    window.assert_hidden("Workflow");
    window.click("menu-riwayat");
    window.wait_for("Semua jenis");
    window.assert_hidden("Otomasi aplikasi");
    window.assert_hidden("Telegram");
}

/// Tugas berulang tetap tersedia: dibuat dari sebuah tugas, lalu dikerjakan sendiri di perangkat ini.
#[gpui::test]
fn a_task_repeats_by_itself_during_the_trial(cx: &mut TestAppContext) {
    let back = Backstage::new();
    back.licensed(14);
    back.app.create_project("Kampanye", &new_id()).unwrap();
    let mut window = Window::open(back, cx);
    window.wait(Screen::Workspace);
    window.click("menu-tugas");
    window.click("tugas-baru");
    window.fill("judul-tugas", "Cek harga");
    window.fill("instruksi", "cari: harga");
    window.click("jenis-checklist");
    window.click("agen-0");
    window.click("simpan-tugas");
    window.wait_for("Tugas terpilih: Cek harga");
    window.click("jadwalkan-tugas");
    window.wait(Screen::Workflows);
    window.wait_for("hasilnya menunggu tinjauan Anda");
    window.assert_hidden("workflow");
    let at = (window.back.app.now_ms() / MINUTE + 3) % 1_440;
    for (id, text) in
        [("jadwal-jam", format!("{:02}.{:02}", at / 60, at % 60)), ("jadwal-zona", "UTC".into())]
    {
        window.click(id);
        window.press("secondary-a");
        window.cx.simulate_input(&text);
    }
    window.click("simpan-jadwal");
    window.wait_for("Belum pernah berjalan");
    window.back.pass(4 * MINUTE);
    window.wait_for("Dikerjakan di perangkat ini");
    let board = window.back.app.opened().unwrap().unwrap().board;
    assert_eq!(board.tasks.len(), 2, "tugas asalnya tetap ada");
}

/// Jam yang mundur menahan fiturnya tanpa menghapus lisensi, dan pulih begitu jamnya dibetulkan.
#[gpui::test]
fn a_clock_set_back_holds_the_trial(cx: &mut TestAppContext) {
    let back = Backstage::new();
    back.licensed(14);
    let mut window = Window::open(back, cx);
    window.wait(Screen::Workspace);
    window.back.clock.set_back(DAY);
    window.back.app.tick(false);
    window.wait(Screen::Onboarding);
    window.wait_for("Jam perangkat mundur");
    assert!(has_license(&window));
    window.back.clock.set_back(-DAY);
    window.click("periksa-lisensi");
    unlock(&mut window);
}

/// Naskah yang disetujui bisa dibaca lagi selama uji coba, walaupun build-nya sudah memuat versi baru.
#[gpui::test]
fn the_agreed_text_stays_readable_after_a_new_version(cx: &mut TestAppContext) {
    let mut back = Backstage::new();
    back.licensed(14);
    let privacy = "# Privasi\n\nNaskah privasi kedua.";
    back.pilot.legal = Some(Legal { version: "2.0", terms: "# Syarat\n\nNaskah kedua.", privacy, ..TERMS });
    back.restart();
    let mut window = Window::open(back, cx);
    unlock(&mut window);
    window.click("menu-pengaturan");
    window.wait_for("Ada versi baru syarat uji coba");
    window.click("buka-legal");
    window.wait(Screen::Legal);
    window.wait_for("Versi 1.0, berlaku sejak");
    window.click("naskah-privasi");
    window.wait_for("Pemberitahuan Privasi");
    window.click("baca-versi-baru");
    window.wait_for("Naskah kedua.");
    window.click("setuju-syarat");
    window.click("baca-privasi");
    window.click("setuju");
    window.settle();
    let status = window.back.app.pilot_status().unwrap();
    assert_eq!(status.consent.unwrap().terms_version, "2.0");
    assert_eq!(status.stage, Stage::Active, "lisensi yang lama tetap berlaku");
}

/// Layar kunci dan rincian akun tidak menawarkan SSO, dan membuka kunci memakai verifikasi macOS.
#[gpui::test]
fn the_lock_uses_macos_and_never_a_browser(cx: &mut TestAppContext) {
    let back = Backstage::new();
    back.licensed(14);
    let mut window = Window::open(back, cx);
    window.wait(Screen::Workspace);
    window.click("akun");
    window.wait_for("Peserta uji coba, tanpa akun SSO");
    assert!(!window.has("keluar") && !window.has("verifikasi"));
    window.click("kunci");
    window.wait(Screen::Locked);
    window.assert_hidden("Ganti akun");
    window.back.os.can_confirm.store(false, SeqCst);
    window.back.app.tick(false);
    window.press("tab");
    window.back.os.can_confirm.store(true, SeqCst);
    window.click("buka-kunci");
    window.wait(Screen::Workspace);
    assert!(window.cx.opened_url().is_none());
}

/// Ukuran terkecil yang didukung, standar, dan lebar: setiap langkah bisa diselesaikan.
#[gpui::test]
fn every_step_fits_every_supported_window(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    let areas =
        [(720., 560.), (1280., 800.), (1920., 1080.)].map(|(width, height)| size(px(width), px(height)));
    window.cx.simulate_resize(areas[0]);
    fill_identity(&mut window);
    for area in areas {
        window.cx.simulate_resize(area);
        window.click("ubah-identitas");
        window.wait_for("Siapa yang mencoba?");
        window.click("simpan-identitas");
        window.wait_for("Baca, lalu putuskan");
    }
    window.cx.simulate_resize(areas[0]);
    agree(&mut window);
    save_pdf(&mut window, "bukti.pdf");
    window.click("kirim-bukti");
    window.click("batal-kirim");
    let code = window.back.issue("LIC-1", 14);
    activate(&mut window, &code);
    window.wait(Screen::Workspace);
}

/// Dari halaman pertama sampai formulirnya, tanpa tetikus.
#[gpui::test]
fn the_onboarding_works_from_the_keyboard(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    window.wait_for("Mulai Uji Coba");
    let mut reached = Vec::new();
    for _ in 0..6 {
        window.press("tab");
        let Some((label, _)) = window.focused() else { continue };
        if label == "Mulai Uji Coba" {
            break;
        }
        reached.push(label);
    }
    window.press("enter");
    window.wait_for("Siapa yang mencoba?");
    window.cx.simulate_input("Sitti Rahma");
    window.press("enter");
    window.wait_for("Baca, lalu putuskan");
    window.press("end");
    window.settle();
    assert_eq!(stage(&window), Stage::Terms, "terlewati: {reached:?}");
}

/// Cadangan memulihkan pekerjaan, bukan lisensinya.
#[gpui::test]
fn a_restored_backup_brings_no_license_back(cx: &mut TestAppContext) {
    let back = Backstage::new();
    back.licensed(1);
    let file = back.data.join("kantor.cosmus");
    let phrase = secrecy::SecretString::from("kopi susu gula aren hangat");
    let proof = |purpose| Confirmation::Os(Proof::for_test(purpose, Duration::ZERO));
    back.app.export_backup(&phrase, &file, proof(Purpose::ExportBackup)).unwrap();
    back.clock.step(DAY + MINUTE);
    back.app.tick(false);
    let restored = back.app.restore_backup(&file, &phrase, proof(Purpose::RestoreBackup), true);
    assert!(restored.is_err(), "sesudah berakhir, cadangan tidak membuka apa pun");
    let mut window = Window::open(back, cx);
    window.wait_for("Masa uji coba berakhir");
    assert!(!has_license(&window));
    assert_eq!(config().facts.len(), 10);
}
