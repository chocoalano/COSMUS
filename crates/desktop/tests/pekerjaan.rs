//! Tugas, pengetahuan, pemakaian, dan cadangan dari sudut pengguna.
//! AC-04, AC-05, AC-06, AC-10, AC-11, AC-15, AC-16, AC-42.

mod common;

use std::{fs, path::PathBuf, sync::Arc, sync::atomic::Ordering::SeqCst, time::Duration};

use common::{Backstage, lokal::has_runtime, rencana::Planner, until, window::Window};
use cosmus_ai_gateway::{NoModel, Simulator};
use cosmus_app_core::{Board, rules::TaskStatus};
use cosmus_desktop::Screen;
use cosmus_presence::Purpose;
use cosmus_storage_sqlite::{Binding, Workspace};
use gpui::{TestAppContext, px, size};

const PHRASE: &str = "kopi hujan lampu 27 sepeda";

/// Ruang kerja terbuka di halaman Tugas.
fn tasks(back: Backstage, cx: &mut TestAppContext) -> Window<'_> {
    let mut window = Window::open(back, cx);
    window.sign_in(|_| {});
    window.create("Studio");
    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    window
}

fn board(window: &Window) -> Arc<Board> {
    window.back.app.opened().unwrap().unwrap().board
}

fn task_is(window: &mut Window, title: &str, status: TaskStatus) {
    until(&format!("{title} menjadi {status:?}"), || {
        window.cx.run_until_parked();
        board(window).tasks.iter().any(|task| task.title == title && task.status == status)
    });
    window.settle();
}

fn project(window: &mut Window) {
    window.fill("nama-proyek", "Kampanye");
    window.click("buat-proyek");
    window.wait_for("Belum ada tugas");
}

/// Tugas baru untuk Raka.
fn task(window: &mut Window, title: &str, kind: &'static str, instructions: &str) {
    window.click("tugas-baru");
    window.fill("judul-tugas", title);
    window.fill("instruksi", instructions);
    window.click(kind);
    window.click("agen-0");
    window.click("simpan-tugas");
    window.wait_for(&format!("Tugas terpilih: {title}"));
}

/// Tanda lulus M3: brief, naskah, lalu checklist lokal, semuanya lewat layar.
#[gpui::test]
fn the_example_is_finished_from_the_screen(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    window.click("proyek-contoh");
    window.wait_for("Contoh: promosi kopi");
    for (row, title) in
        [("tugas-0", "Brief promosi"), ("tugas-1", "Naskah promosi"), ("tugas-2", "Checklist tayang")]
    {
        window.click(row);
        window.wait_for(&format!("Tugas terpilih: {title}"));
        window.click("jalankan");
        task_is(&mut window, title, TaskStatus::Review);
        window.wait_for("Menunggu tinjauan");
        if title == "Checklist tayang" {
            window.wait_for("Siap dijadwalkan. COSMUS tidak menerbitkan apa pun.");
        } else {
            window.wait_for("Contoh dari simulator. Tidak ada model yang dipanggil.");
        }
        window.click("setujui");
        task_is(&mut window, title, TaskStatus::Approved);
        window.wait_for("Hasilnya disetujui.");
    }

    window.click("menu-pemakaian");
    window.wait(Screen::Usage);
    for shown in ["1.100", "500", "1.600", "420 masuk + 210 keluar", "0 token", "simulator-cosmus · Simulasi"]
    {
        window.wait_for(shown);
    }
    window.click("rute-rules");
    window.assert_hidden("420 masuk + 210 keluar");
    window.wait_for("Checklist tayang");
    window.click("rute-gguf");
    window.assert_hidden("Checklist tayang");
    window.wait_for("420 masuk + 210 keluar");

    window.click("menu-kantor");
    window.wait_for("Token kerja, sejak ruang kerja dibuat: 1.600");
    // Tingkat dan XP ada di profil agennya, bukan di ringkasan Kantor.
    window.click("agen-raka");
    window.wait_for("Agen terpilih: Raka");
    window.assert_hidden("XP");
    window.click("kelola-agen");
    window.wait_for("Tingkat 1 · 15 XP");
}

/// AC-40. Riwayat yang diubah di luar COSMUS diumumkan, dan cadangan baru ditolak.
#[gpui::test]
fn an_edited_audit_is_announced(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    project(&mut window);
    window.click("menu-kantor");
    window.wait(Screen::Workspace);
    assert!(!window.has("audit-rusak"));
    let opened = window.back.app.opened().unwrap().unwrap();
    window.leave();
    window.wait(Screen::Home);
    let binding =
        Binding { workspace_id: opened.id, issuer: window.back.esas.issuer(), tenant_id: "t-1".into() };
    Workspace::open(&window.back.data, &*window.back.vault, &binding)
        .unwrap()
        .connection()
        .execute_batch(
            "DROP TRIGGER audit_no_update; UPDATE audit_events SET action = 'x' WHERE sequence = 1",
        )
        .unwrap();

    window.click("buka-0");
    window.wait(Screen::Workspace);
    window.wait_for("Riwayat keamanan ruang kerja ini tidak utuh");
    window.click("menu-pengaturan");
    window.wait_for("Tidak utuh");
}

/// AC-04.
#[gpui::test]
fn a_task_is_written_checked_and_archived(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    project(&mut window);
    window.click("tugas-baru");
    window.click("simpan-tugas");
    window.wait_for("Nama atau judul harus diisi");
    window.fill("judul-tugas", "Brief");
    window.click("simpan-tugas");
    window.wait_for("Tugas terpilih: Brief");
    window.wait_for("Lengkapi instruksi dan agennya");
    assert!(!window.has("jalankan"), "draf belum bisa dijalankan");

    window.click("ubah-tugas");
    window.fill("instruksi", "Baris satu");
    window.press("enter");
    window.cx.simulate_input("baris dua");
    window.click("agen-0");
    window.click("simpan-tugas");
    task_is(&mut window, "Brief", TaskStatus::Ready);
    assert_eq!(board(&window).tasks[0].instructions, "Baris satu\nbaris dua");

    task(&mut window, "Periksa", "jenis-checklist", "cari: kopi");
    window.click("ubah-tugas");
    window.click("prasyarat-0");
    window.click("simpan-tugas");
    window.wait_for("Menunggu disetujui: Brief");
    assert!(!window.has("jalankan"), "prasyaratnya belum disetujui");
    // Keduanya milik baris Brief di daftar: namanya dan statusnya. Rincian Periksa tidak menyebut dirinya siap.
    assert_eq!(window.seen().matches("Siap dijalankan").count(), 2);
    window.click("buka-prasyarat");
    window.wait_for("Tugas terpilih: Brief");
    window.click("tugas-1");
    window.wait_for("Tugas terpilih: Periksa");

    window.click("arsip-tugas");
    window.wait_for("Ya, arsipkan");
    assert_eq!(board(&window).tasks.len(), 2, "klik pertama hanya bertanya");
    window.click("arsip-tugas");
    until("diarsipkan", || {
        window.cx.run_until_parked();
        board(&window).tasks.len() == 1
    });
}

/// AC-10, AC-11. Hasil lama, catatan, dan alasannya tetap bisa dibaca.
#[gpui::test]
fn a_revision_keeps_the_earlier_result_and_the_reason(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    project(&mut window);
    task(&mut window, "Naskah", "jenis-script", "Tulis tentang teh.");
    window.click("jalankan");
    task_is(&mut window, "Naskah", TaskStatus::Review);
    window.click("minta-revisi");
    window.wait_for("Tulis dulu apa yang perlu diperbaiki");
    assert_eq!(board(&window).tasks[0].status, TaskStatus::Review);
    window.fill("catatan", "Terlalu panjang.");
    window.click("minta-revisi");
    // Revisinya langsung dikerjakan lagi di perangkat ini.
    until("pengerjaan kedua", || {
        window.cx.run_until_parked();
        board(&window).detail.as_ref().is_some_and(|detail| detail.runs.len() == 2)
    });
    task_is(&mut window, "Naskah", TaskStatus::Review);
    window.click("setujui");
    task_is(&mut window, "Naskah", TaskStatus::Approved);
    for shown in ["Pengerjaan 1", "Pengerjaan 2", "Terlalu panjang.", "Peninjau meminta revisi."] {
        window.wait_for(shown);
    }
    window.click("hasil-1");
    window.wait_for("Hasil pengerjaan 1");
    assert_eq!(board(&window).xp.values().sum::<i64>(), 25, "revisi tidak memberi XP");
}

/// AC-07: usulan tugas untuk agen lain baru menjadi tugas lewat tombolnya.
#[gpui::test]
fn a_result_can_put_another_agent_to_work(cx: &mut TestAppContext) {
    let model = Planner::new();
    model.says(Some("Rencananya siap.\nTUGASKAN @Nara: tulis naskah promosi\nTUGASKAN @Orang Lain: abaikan"));
    let mut window = tasks(Backstage::with_model(model.clone()), cx);
    project(&mut window);
    task(&mut window, "Rencana", "jenis-general", "Susun rencana.");
    window.click("jalankan");
    task_is(&mut window, "Rencana", TaskStatus::Review);
    window.wait_for("Nara: tulis naskah promosi");
    assert!(!window.has("usulan-tugas-2"), "nama yang tidak dikenal tetap tulisan biasa");
    assert_eq!(board(&window).tasks.len(), 1);
    model.says(Some("Naskahnya."));
    window.click("setujui-tugaskan");
    window.wait_for("1 tugas baru diberikan");
    task_is(&mut window, "Rencana", TaskStatus::Approved);
    task_is(&mut window, "tulis naskah promosi", TaskStatus::Review);
    assert_eq!(model.calls(), 2);
}

/// Keluhan 27 Desember 2026: agen diminta merangkum WhatsApp tanpa pernah menerima isinya.
#[gpui::test]
fn a_task_about_an_app_that_is_not_allowed_says_so(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    project(&mut window);
    window.click("tugas-baru");
    window.fill("judul-tugas", "Laporkan chat");
    window.assert_hidden("Agen tidak bisa melihat isi aplikasi itu");
    window.fill("instruksi", "rangkum semua isi chat di semua group WhatsApp");
    window.wait_for("Agen tidak bisa melihat isi aplikasi itu");
    assert!(!window.has("baca-dulu"));

    // Hasilnya pun mengatakannya, dan tidak menawarkan pembacaan yang belum bisa dilakukan.
    window.click("agen-0");
    window.click("simpan-tugas");
    window.wait_for("Bahan belum ada. WhatsApp belum diizinkan");
    window.click("jalankan");
    task_is(&mut window, "Laporkan chat", TaskStatus::Review);
    window.wait_for("Bahan belum ada. WhatsApp belum diizinkan");
    assert!(!window.has("baca-lanjutkan"));
    window.click("izinkan-dulu");
    window.wait(Screen::Workflows);
}

/// Jawaban yang bukan hasil tidak bisa disetujui. Catatannya langsung mengerjakan tugas yang sama.
#[gpui::test]
fn an_agent_that_is_stuck_asks_instead_of_offering_approval(cx: &mut TestAppContext) {
    let model = Planner::new();
    model.says(Some("BELUM BISA: harga bulan ini tidak ada."));
    let mut window = tasks(Backstage::with_model(model.clone()), cx);
    project(&mut window);
    task(&mut window, "Daftar harga", "jenis-general", "Susun daftar harga.");
    window.click("jalankan");
    task_is(&mut window, "Daftar harga", TaskStatus::Review);
    window.wait_for("Agennya belum bisa menyelesaikan tugas ini.");
    window.wait_for("Butuh bantuan Anda");
    assert!(!window.has("setujui") && !window.has("setujui-kerjakan"));
    // Kantor mengatakan hal yang sama, dan barisnya membuka tugasnya.
    window.click("menu-kantor");
    window.wait_for(" butuh bantuan Anda");
    window.wait_for("Butuh bantuan Anda");
    window.click("antrean-hasil-0");
    model.says(Some("Kopi 18.000 per cangkir."));
    window.fill("catatan", "Harganya 18.000.");
    window.click("minta-revisi");
    window.wait_for("Kopi 18.000 per cangkir.");
    assert!(window.has("setujui"));
}

/// Yang belum siap punya satu tombol masing-masing, dan yang sudah beres tidak ditanyakan lagi.
#[gpui::test]
fn the_office_says_what_is_still_missing(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    window.click("menu-kantor");
    window.wait_for("Siapkan tim Anda");
    assert!(!window.has("siap-model"), "modelnya sudah ada");
    for id in ["siap-aplikasi", "siap-telegram", "siap-berjalan"] {
        assert!(window.has(id), "{id}");
    }
    window.click("siap-berjalan");
    window.wait_for("Otomasi boleh berjalan.");
    assert!(!window.has("siap-berjalan") && !window.has("izinkan-berjalan"));
    // Bagian Telegram ada di bawah model cloud. Tombolnya membawa orang langsung ke sana.
    window.click("siap-telegram");
    window.settle();
    let token = window.cx.debug_bounds("token-bot").unwrap();
    let page = window.cx.debug_bounds("halaman").unwrap();
    assert!(page.contains(&token.origin) && token.bottom() <= page.bottom(), "{token:?} di luar {page:?}");
    window.click("menu-kantor");
    window.click("persiapan-nanti");
    window.assert_hidden("Siapkan tim Anda");
}

/// Keluhan 27 Desember 2026: rencana yang disetujui tidak ditindaklanjuti.
#[gpui::test]
fn an_approved_plan_is_carried_out_from_the_screen(cx: &mut TestAppContext) {
    let model = Planner::new();
    model.says(Some("Rencana: kumpulkan bahan, lalu tulis."));
    let mut window = tasks(Backstage::with_model(model.clone()), cx);
    project(&mut window);
    task(&mut window, "Rencana promosi", "jenis-general", "Susun rencana.");
    window.click("jalankan");
    task_is(&mut window, "Rencana promosi", TaskStatus::Review);
    window.wait_for("Setujui hasil menutup tugas ini.");
    assert!(!window.has("bahan-belum-ada") && !window.has("kerjakan-isi"));

    model.says(Some("Promosinya sudah ditulis."));
    window.click("setujui-kerjakan");
    window.wait_for("Disetujui. Ini tugas lanjutannya");
    task_is(&mut window, "Rencana promosi", TaskStatus::Approved);
    task_is(&mut window, "Kerjakan: Rencana promosi", TaskStatus::Review);
    window.wait_for("Promosinya sudah ditulis.");
    assert_eq!((board(&window).tasks.len(), model.calls()), (2, 2));

    // Yang hanya disetujui berhenti di situ, dan masih bisa dilanjutkan sesudahnya.
    window.click("setujui");
    task_is(&mut window, "Kerjakan: Rencana promosi", TaskStatus::Approved);
    window.wait_for("Tugas ini sudah selesai.");
    assert_eq!((board(&window).tasks.len(), model.calls()), (2, 2));
    window.click("kerjakan-isi");
    until("tugas ketiga", || {
        window.cx.run_until_parked();
        board(&window).tasks.len() == 3 && model.calls() == 3
    });
}

/// AC-06, AC-15.
#[gpui::test]
fn an_excerpt_is_picked_in_a_document_and_named_with_the_result(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    project(&mut window);
    task(&mut window, "Brief", "jenis-brief", "Ringkas bahannya.");
    window.click("tambah-cuplikan");
    window.wait(Screen::Knowledge);
    window.wait_for("Belum ada dokumen");

    let path = window.back.data.join("catatan.md");
    fs::write(&path, "Harga kopi Rp18.000.\nRahasia dapur.").unwrap();
    pick(&mut window, "impor", Some(path.clone()));
    window.click("dokumen-0");
    window.wait_for("Harga kopi Rp18.000.");
    window.click("pakai-cuplikan");
    window.wait_for("Pilih teksnya dulu");
    window.click("bacaan");
    window.press("secondary-up");
    window.press("shift-end");
    window.click("pakai-cuplikan");
    window.wait(Screen::Tasks);
    window.wait_for("catatan, versi 1, karakter 1 sampai 20");
    window.click("jalankan");
    task_is(&mut window, "Brief", TaskStatus::Review);
    let run = board(&window).detail.as_ref().unwrap().runs[0].clone();
    assert_eq!(run.sources[0].text, "Harga kopi Rp18.000.");
    assert!(!run.result.unwrap().contains("Rahasia dapur"), "hanya cuplikan yang dikirim");

    // Versi baru tidak mengubah yang sudah dipakai.
    fs::write(&path, "Harga kopi Rp20.000.").unwrap();
    window.click("menu-pengetahuan");
    pick(&mut window, "impor-versi", Some(path));
    window.wait_for("Harga kopi Rp20.000.");
    // Hasilnya sedang ditinjau, jadi bahannya tidak bisa ditambah lagi.
    window.click("bacaan");
    window.press("secondary-a");
    window.click("pakai-cuplikan");
    window.settle();
    assert_eq!(window.screen(), Screen::Knowledge);
    window.click("versi-1");
    window.wait_for("Harga kopi Rp18.000.");
    window.fill("cari", "20.000");
    window.press("enter");
    window.wait_for("Pencarian mencocokkan awal kata");
    window.click("hapus-cari");
    window.fill("cari", "Rp20.000");
    window.press("enter");
    window.wait_for("1 temuan");
    window.click("temuan-0");
    window.wait_for("Harga kopi Rp20.000.");
    window.click("menu-tugas");
    window.wait_for("catatan, versi 1, karakter 1 sampai 20");
}

/// Hasil yang disetujui tersimpan sebagai pengetahuan. Tugas berikutnya merujuknya, sampai orangnya mematikannya.
#[gpui::test]
fn approved_work_is_shown_as_knowledge_and_can_be_left_out(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    project(&mut window);
    task(&mut window, "Harga kopi susu", "jenis-brief", "Tulis harga kopi susu.");
    window.click("ubah-tugas");
    window.wait_for("atau pengetahuan yang membahas hal yang sama");
    window.click("simpan-tugas");
    window.click("jalankan");
    task_is(&mut window, "Harga kopi susu", TaskStatus::Review);
    window.click("setujui");
    task_is(&mut window, "Harga kopi susu", TaskStatus::Approved);

    window.click("menu-pengetahuan");
    window.wait_for("Dari hasil tugas · Versi 1");
    window.wait_for("Tugas yang dimulai tanpa cuplikan merujuknya sendiri.");
    let used = |window: &Window| board(window).detail.as_ref().unwrap().runs[0].sources.len();
    window.click("menu-tugas");
    task(&mut window, "Promosi kopi susu", "jenis-brief", "Sebut harga kopi susu.");
    window.click("jalankan");
    task_is(&mut window, "Promosi kopi susu", TaskStatus::Review);
    window.wait_for("Harga kopi susu, versi 1");
    assert_eq!(used(&window), 1);

    window.click("menu-pengetahuan");
    window.click("rujuk-hasil");
    window.wait_for("Model hanya menerima cuplikan yang Anda pilih.");
    assert!(!board(&window).recalls);
    window.click("menu-tugas");
    task(&mut window, "Brosur kopi susu", "jenis-brief", "Sebut harga kopi susu.");
    window.click("ubah-tugas");
    window.wait_for("Instruksi ini dikirim ke model bersama cuplikan yang Anda pilih.");
    window.click("simpan-tugas");
    window.click("jalankan");
    task_is(&mut window, "Brosur kopi susu", TaskStatus::Review);
    assert_eq!(used(&window), 0);
}

fn pick(window: &mut Window, id: &'static str, path: Option<PathBuf>) {
    window.click(id);
    until("dialog berkas", || {
        window.cx.run_until_parked();
        window.cx.did_prompt_for_paths()
    });
    window.cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && !options.multiple);
        path.map(|path| vec![path])
    });
    window.settle();
}

#[gpui::test]
fn a_file_that_is_not_text_is_refused_with_a_reason(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    project(&mut window);
    window.click("menu-pengetahuan");
    pick(&mut window, "impor", None);
    assert!(!window.has("pesan"), "membatalkan dialog bukan kesalahan");
    let path = window.back.data.join("foto.png");
    fs::write(&path, [0, 159, 146, 150]).unwrap();
    pick(&mut window, "impor", Some(path));
    window.wait_for("Pilih PDF, .docx, .xlsx, .md, atau .txt");
    let path = window.back.data.join("laporan.docx");
    fs::write(&path, "bukan dokumen").unwrap();
    pick(&mut window, "impor", Some(path));
    window.wait_for("isinya bukan jenis yang tertulis di namanya");
    assert!(board(&window).documents.is_empty());
}

/// D3: hasil bacaannya langsung tampil, bersama yang perlu diketahui tentangnya.
#[cfg(target_os = "macos")]
#[gpui::test]
fn an_imported_pdf_is_shown_with_what_was_read(cx: &mut TestAppContext) {
    const PAGE: &str = "BT /F 12 Tf 60 700 Td (Harga kertas Rp52.000 per rim) Tj ET";
    let mut window = tasks(Backstage::new(), cx);
    project(&mut window);
    window.click("menu-pengetahuan");
    let path = window.back.data.join("harga.pdf");
    let pdf = format!(
        "%PDF-1.7\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
         3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Contents 5 0 R/Resources<</Font<</F 4 0 R>>>>>>endobj\n\
         4 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj\n5 0 obj<</Length {}>>stream\n{PAGE}\n\
         endstream endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n",
        PAGE.len()
    );
    fs::write(&path, pdf).unwrap();
    pick(&mut window, "impor", Some(path));
    window.wait_for("1 halaman PDF terbaca.");
    window.wait_for("Harga kertas Rp52.000 per rim");
}

/// D3: hasil dan tabelnya bisa dipakai di luar COSMUS tanpa menyalin.
#[gpui::test]
fn a_result_and_its_table_are_saved_where_the_person_chooses(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    project(&mut window);
    task(&mut window, "Stok", "jenis-brief", "| Barang | Jumlah |\n| --- | --- |\n| Kertas | 40 |");
    window.click("jalankan");
    task_is(&mut window, "Stok", TaskStatus::Review);
    let file = window.back.data.join("stok.md");
    save_with(&mut window, "simpan-hasil", None);
    assert!(!window.has("pesan"), "membatalkan dialog bukan kesalahan");
    save_with(&mut window, "simpan-hasil", Some(&file));
    window.wait_for("Hasil tersimpan ke file.");
    assert!(fs::read_to_string(&file).unwrap().contains("| Kertas | 40 |"));
    let table = window.back.data.join("stok.csv");
    save_with(&mut window, "simpan-tabel-0", Some(&table));
    until("tabelnya tersimpan", || {
        window.settle();
        table.exists()
    });
    assert_eq!(fs::read_to_string(&table).unwrap(), "\u{FEFF}\"Barang\",\"Jumlah\"\r\n\"Kertas\",\"40\"\r\n");
    assert!(!window.has("simpan-tabel-1"));
}

/// AC-05. Tanpa model, aturan lokal tetap bekerja.
#[gpui::test]
fn without_a_model_only_checklists_run(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::with_model(Arc::new(NoModel)), cx);
    project(&mut window);
    task(&mut window, "Brief", "jenis-brief", "Tulis.");
    window.wait_for("Belum ada model AI di perangkat ini");
    assert!(!window.has("jalankan"), "tombol yang tidak bisa ditekan tidak menjelaskan apa pun");
    window.click("pasang-model");
    window.wait(Screen::Models);
    window.wait_for(if has_runtime() {
        "Model yang disarankan untuk komputer ini"
    } else {
        "Runtime model belum tersedia untuk platform ini"
    });
    window.click("menu-tugas");
    window.click("hubungkan-cloud");
    window.wait(Screen::Models);
    assert_in_page(&mut window, "penyedia-anthropic");
    window.click("menu-tugas");
    task(&mut window, "Periksa", "jenis-checklist", "Lihat naskahnya");
    window.click("jalankan");
    task_is(&mut window, "Periksa", TaskStatus::Review);
    window.wait_for("Periksa sendiri: Lihat naskahnya");
}

#[track_caller]
fn assert_in_page(window: &mut Window, id: &'static str) {
    window.settle();
    let part = window.cx.debug_bounds(id).unwrap_or_else(|| panic!("{id} tidak tampil"));
    let page = window.cx.debug_bounds("halaman").unwrap();
    assert!(page.contains(&part.origin) && part.bottom() <= page.bottom(), "{id} {part:?} di luar {page:?}");
}

/// Keluhan 27 Desember 2026: tugas yang siap tidak bisa dijalankan dari Kantor.
#[gpui::test]
fn ready_tasks_are_started_from_the_office(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    project(&mut window);
    task(&mut window, "Brief", "jenis-brief", "Tulis.");
    task(&mut window, "Periksa", "jenis-checklist", "Lihat naskahnya");
    window.click("ubah-tugas");
    window.click("prasyarat-0");
    window.click("simpan-tugas");
    window.wait_for("Menunggu disetujui: Brief");
    window.click("menu-kantor");
    window.wait_for("1 siap");
    window.wait_for("1 tugas lain menunggu tugas sebelumnya disetujui.");
    window.wait_for("di perangkat ini");
    window.click("mulai-0");
    task_is(&mut window, "Brief", TaskStatus::Review);
    assert_eq!(window.screen(), Screen::Workspace, "orangnya tetap di Kantor");
    window.wait_for("Raka mulai mengerjakan Brief.");
    assert!(!window.has("mulai-0"), "yang tersisa masih menunggu");
}

/// Agen yang dipilih di denah punya tombol yang sama, juga untuk proyek yang tidak sedang dibuka di Tugas.
#[gpui::test]
fn the_chosen_agent_starts_its_task_on_the_spot(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    project(&mut window);
    task(&mut window, "Brief", "jenis-brief", "Tulis.");
    window.click("proyek-baru");
    window.fill("nama-proyek", "Lain");
    window.click("buat-proyek");
    window.wait_for("Belum ada tugas");
    window.click("menu-kantor");
    window.click("agen-raka");
    window.wait_for("Agen terpilih: Raka");
    window.click("jalankan-agen");
    window.wait_for("Raka mulai mengerjakan Brief.");
    until("hasilnya menunggu ditinjau", || {
        window.cx.run_until_parked();
        board(&window).assignments.values().any(|work| work.status == TaskStatus::Review)
    });
    window.settle();
    assert_eq!(window.screen(), Screen::Workspace);
    assert!(!window.has("jalankan-agen"));
}

/// Tanpa model, Kantor menyebut yang kurang dan membawa orangnya ke sana. Checklist tetap langsung berjalan.
#[gpui::test]
fn the_office_leads_to_the_missing_model(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::with_model(Arc::new(NoModel)), cx);
    project(&mut window);
    task(&mut window, "Brief", "jenis-brief", "Tulis.");
    task(&mut window, "Periksa", "jenis-checklist", "Lihat naskahnya");
    window.click("menu-kantor");
    window.wait_for("2 siap");
    window.wait_for("Belum ada model yang bisa mengerjakan tugas ini.");
    window.click("pasang-model");
    window.wait(Screen::Models);
    window.click("menu-kantor");
    window.click("hubungkan-cloud");
    window.wait(Screen::Models);
    window.wait_for("1. Pilih layanan AI");
    window.click("menu-kantor");
    assert!(!window.has("mulai-0") && window.has("mulai-1"), "hanya checklist yang bisa berjalan");
    window.click("mulai-1");
    // Hasilnya masuk antrean di atas kartu ini, jadi letak tombolnya baru tetap sesudah itu.
    window.wait_for("Tinjau hasil: Periksa");
    window.click("buka-siap-0");
    window.wait_for("Tugas terpilih: Brief");
    assert_eq!(window.screen(), Screen::Tasks);
}

/// Tugas yang bahannya belum dibaca tidak dimulai diam-diam: halamannya terbuka dengan penjelasannya.
#[gpui::test]
fn a_task_without_its_material_is_opened_instead_of_started(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    project(&mut window);
    task(&mut window, "Laporkan chat", "jenis-general", "rangkum semua isi chat di semua group WhatsApp");
    window.click("menu-kantor");
    window.click("mulai-0");
    window.wait_for("Bahan belum ada. WhatsApp belum diizinkan");
    assert_eq!(window.screen(), Screen::Tasks);
    assert_eq!(board(&window).tasks[0].status, TaskStatus::Ready);
}

/// AC-12: yang hanya boleh melihat tidak ditawari tombol yang akan ditolak.
#[gpui::test]
fn a_viewer_is_not_offered_to_start(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    project(&mut window);
    task(&mut window, "Brief", "jenis-brief", "Tulis.");
    let id = window.back.app.opened().unwrap().unwrap().id;
    let binding = Binding { workspace_id: id, issuer: window.back.esas.issuer(), tenant_id: "t-1".into() };
    let storage = Workspace::open(&window.back.data, &*window.back.vault, &binding).unwrap();
    let sql = "INSERT INTO workspace_members VALUES ('lain', 'i', 's', 'Budi', 'owner', 1, 0);
               UPDATE workspace_members SET role = 'viewer' WHERE principal_id <> 'lain';";
    storage.connection().execute_batch(sql).unwrap();
    window.click("menu-kantor");
    window.leave();
    window.click("buka-0");
    window.wait(Screen::Workspace);
    window.wait_for("1 siap");
    window.click("agen-raka");
    window.settle();
    assert!(!window.has("mulai-0") && !window.has("jalankan-agen"));
    assert!(window.has("buka-siap-0"));
}

/// Kerja yang sedang berjalan bisa dihentikan, dan pemakaiannya jujur tidak diketahui.
#[gpui::test]
fn a_running_task_can_be_stopped(cx: &mut TestAppContext) {
    let slow = Arc::new(Simulator::new(Duration::from_secs(600)));
    let mut window = tasks(Backstage::with_model(slow), cx);
    project(&mut window);
    task(&mut window, "Brief", "jenis-brief", "Tulis.");
    window.click("jalankan");
    task_is(&mut window, "Brief", TaskStatus::Running);
    window.click("menu-kantor");
    window.click("agen-raka");
    window.wait_for("Menyusun brief");
    window.click("buka-tugas");
    window.wait(Screen::Tasks);
    window.click("batalkan-run");
    task_is(&mut window, "Brief", TaskStatus::Ready);
    window.wait_for("Dibatalkan");
    window.wait_for("Tidak diketahui");
}

/// Yang sedang ditulis tidak tampil di layar kunci dan tidak hilang karenanya.
#[gpui::test]
fn a_lock_hides_the_work_but_keeps_the_draft(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    project(&mut window);
    task(&mut window, "Rahasia judul", "jenis-brief", "Rahasia isi");
    window.click("tugas-baru");
    window.fill("judul-tugas", "Rahasia draf");
    window.back.app.lock();
    window.wait(Screen::Locked);
    window.assert_hidden("Rahasia");
    window.click("buka-kunci");
    until("terbuka", || window.screen() != Screen::Locked);
    window.click("menu-tugas");
    window.wait_for("Rahasia draf");

    window.back.app.close_workspace();
    window.click("menu-pengaturan");
    window.click("menu-kantor");
    window.wait(Screen::Home);
    window.assert_hidden("Rahasia");
    assert!(!window.has("menu-tugas"), "tanpa ruang kerja tidak ada halaman tugas");
}

/// AC-42.
#[gpui::test]
fn a_backup_is_offered_made_and_restored(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    project(&mut window);
    window.click("menu-kantor");
    window.wait_for("Cadangan belum dibuat");
    window.click("ke-cadangan");
    window.wait(Screen::Settings);
    let file = window.back.data.join("studio.cosmus");
    let refused = [("pendek", "pendek", "paling sedikit 12"), (PHRASE, "kopi hujan", "tidak sama")];
    for (phrase, again, reason) in refused {
        window.fill("frasa", phrase);
        window.fill("frasa-ulang", again);
        window.click("buat-cadangan");
        window.wait_for(reason);
        assert!(!window.cx.did_prompt_for_new_path(), "{reason}");
    }
    window.fill("frasa", PHRASE);
    window.fill("frasa-ulang", PHRASE);
    window.assert_hidden(PHRASE);
    window.back.os.refuses.store(true, SeqCst);
    save(&mut window, &file);
    window.wait_for("Verifikasi dibatalkan atau gagal");
    assert!(!file.exists(), "tanpa verifikasi tidak ada file");

    window.back.os.refuses.store(false, SeqCst);
    window.fill("frasa", PHRASE);
    window.fill("frasa-ulang", PHRASE);
    save(&mut window, &file);
    window.wait_for("Cadangan tersimpan");
    assert!(file.exists());
    assert_eq!(window.back.os.asked.lock().unwrap().last(), Some(&Purpose::ExportBackup.into()));

    // Folder datanya hilang, misalnya karena perangkatnya rusak.
    let id = window.back.app.opened().unwrap().unwrap().id;
    window.click("menu-kantor");
    window.assert_hidden("belum punya cadangan");
    window.leave();
    window.wait(Screen::Home);
    fs::remove_dir_all(window.back.data.join("workspaces").join(&id)).unwrap();
    window.click("pulihkan");
    window.fill("frasa-pulih", "kopi hujan lampu 28 sepeda");
    pick(&mut window, "pilih-cadangan", Some(file.clone()));
    window.wait_for("Frasa sandinya salah, atau file ini rusak.");
    window.fill("frasa-pulih", PHRASE);
    pick(&mut window, "pilih-cadangan", Some(file));
    window.wait_for("dipulihkan");
    assert_eq!(window.back.os.asked.lock().unwrap().last(), Some(&Purpose::RestoreBackup.into()));
    window.click("buka-0");
    window.wait(Screen::Workspace);
    window.click("menu-tugas");
    window.wait_for("Kampanye");
}

fn save(window: &mut Window, file: &std::path::Path) {
    save_with(window, "buat-cadangan", Some(file));
}

fn save_with(window: &mut Window, button: &'static str, file: Option<&std::path::Path>) {
    window.click(button);
    until("dialog simpan", || {
        window.cx.run_until_parked();
        window.cx.did_prompt_for_new_path()
    });
    window.cx.simulate_new_path_selection(|_| file.map(ToOwned::to_owned));
    window.settle();
}

/// Laptop yang ditinggal lalu terkunci tidak menyimpan frasa yang sudah diketik untuk orang berikutnya.
#[gpui::test]
fn locking_forgets_a_passphrase_that_was_typed(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    window.click("menu-pengaturan");
    window.fill("frasa", PHRASE);
    window.fill("frasa-ulang", PHRASE);
    lock_and_unlock(&mut window, Screen::Workspace);
    window.click("menu-pengaturan");
    window.click("buat-cadangan");
    window.wait_for("paling sedikit 12");
    assert!(!window.cx.did_prompt_for_new_path());

    window.click("menu-kantor");
    window.leave();
    window.wait(Screen::Home);
    window.click("pulihkan");
    window.fill("frasa-pulih", PHRASE);
    lock_and_unlock(&mut window, Screen::Home);
    window.click("pulihkan");
    window.click("pilih-cadangan");
    window.wait_for("Ketik frasa sandi cadangannya dulu.");
}

fn lock_and_unlock(window: &mut Window, back_to: Screen) {
    window.click("kunci");
    window.wait(Screen::Locked);
    window.click("buka-kunci");
    window.wait(back_to);
}

/// Untuk perangkat tanpa verifikasi OS, buktinya login ulang di browser.
#[gpui::test]
fn without_os_verification_the_browser_confirms_a_backup(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    window.back.os.can_confirm.store(false, SeqCst);
    window.click("menu-pengaturan");
    window.fill("frasa", PHRASE);
    window.fill("frasa-ulang", PHRASE);
    let file = window.back.data.join("studio.cosmus");
    save(&mut window, &file);
    window.finish_login(|_| {});
    window.wait_for("Cadangan tersimpan");
    assert!(file.exists());
}

#[gpui::test]
fn a_backup_can_be_declined_and_xp_can_be_hidden(cx: &mut TestAppContext) {
    let mut window = Window::signed_in(cx);
    window.create("Studio");
    window.click("menu-agen");
    window.wait_for("Tingkat 1 · 0 XP");
    window.click("menu-kantor");
    window.click("tanpa-cadangan");
    until("tawaran hilang", || {
        window.cx.run_until_parked();
        !window.has("tanpa-cadangan")
    });
    window.click("menu-pengaturan");
    window.wait_for("Anda memilih tanpa cadangan");
    window.wait_for("Memilih tanpa cadangan");
    window.click("tampilkan-xp");
    window.settle();
    window.click("menu-agen");
    window.wait(Screen::Crew);
    window.assert_hidden("XP");
}

const SMALL: gpui::Size<gpui::Pixels> = size(px(960.), px(640.));
/// Tepi bawah bilah atas, bersama jaraknya ke tepi jendela.
const HEADER: gpui::Pixels = px(62.);

/// Yang difokus lewat papan ketik selalu terlihat, juga di halaman yang lebih panjang dari jendelanya.
#[gpui::test]
fn keyboard_focus_stays_in_view(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    window.cx.simulate_resize(SMALL);
    window.click("menu-model");
    window.wait(Screen::Models);
    window.choose_cloud();
    every_control_is_reached(&mut window, 40, &["Claude", "Kunci API", "Hubungkan"]);
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    every_control_is_reached(&mut window, 60, &["Terang", "Ulangi frasa sandi", "Buat cadangan"]);
}

#[track_caller]
fn every_control_is_reached(window: &mut Window, tabs: usize, wanted: &[&str]) {
    let mut names = Vec::new();
    for key in std::iter::repeat_n("tab", tabs).chain(std::iter::repeat_n("shift-tab", tabs)) {
        window.press(key);
        let Some((name, place)) = window.focused() else { continue };
        assert!(place.top() >= px(0.) && place.bottom() <= SMALL.height, "{name} di {place:?}");
        let is_covered = place.left() > px(80.) && place.top() < HEADER && place.bottom() > HEADER;
        assert!(!is_covered, "{name} tertutup header: {place:?}");
        names.push(name);
    }
    for name in wanted {
        assert!(names.iter().any(|known| known == name), "{name} tidak bisa dicapai: {names:?}");
    }
}

/// Tawaran cadangan membawa pengguna ke kolomnya, bukan hanya ke halamannya.
#[gpui::test]
fn the_backup_offer_leads_to_its_field(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    window.cx.simulate_resize(SMALL);
    window.click("menu-kantor");
    window.wait(Screen::Workspace);
    window.click("ke-cadangan");
    window.wait(Screen::Settings);
    let (name, place) = window.focused().expect("kolomnya difokus");
    assert_eq!(name, "Frasa sandi, minimal 12 karakter");
    assert!(place.top() >= HEADER && place.bottom() <= SMALL.height, "{place:?}");
}

/// Alasan penolakan terlihat walaupun halamannya sedang digulir.
#[gpui::test]
fn a_refusal_is_seen_from_the_end_of_a_page(cx: &mut TestAppContext) {
    let mut window = tasks(Backstage::new(), cx);
    window.cx.simulate_resize(SMALL);
    window.click("menu-kantor");
    window.click("ke-cadangan");
    window.wait(Screen::Settings);
    window.cx.simulate_input("pendek");
    window.press("tab");
    window.cx.simulate_input("pendek");
    window.press("enter");
    window.settle();
    window.cx.run_until_parked();
    let bounds = window.cx.debug_bounds("pesan").expect("alasan ditampilkan");
    assert!(bounds.top() >= px(56.) && bounds.bottom() <= SMALL.height, "{bounds:?}");
}
