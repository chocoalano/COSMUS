//! Halaman Kendali AI, Pantau layar, Suara, Agen coding, dan Connectors. Jendelanya jendela uji yang digambar sungguhan,
//! jadi tombolnya ditekan lewat namanya seperti di tes.

use std::{collections::VecDeque, path::Path, sync::Mutex};

use cosmus_ai_gateway::{Answer, Counted, InferenceGateway, Model, Reply, Request, Simulator};
use cosmus_app_core::{Hearing, ToolChoice, connector_act};
use cosmus_domain::connector::{CallStatus, ToolUse};
use cosmus_guest_door::{Ask, Call, Hello, Mouth};

use super::*;
use common::{
    mcp::{Answer as Said, Mcp},
    window::Window,
};

const GOAL: &str = "Catat stok hari ini di Editor kerja, lalu laporkan isinya.";
const DONE: &str = r#"{"selesai":"Stok 40 sudah tercatat di kolom Isi."}"#;
/// Kontrolnya bernomor menurut abjad: Isi, Judul, Kirim.
const FILL: &str = r#"{"langkah":[{"aksi":"isi","nomor":1,"teks":"Stok kopi susu: 40 gelas"}]}"#;
const SEND: &str = r#"{"langkah":[{"aksi":"tekan","nomor":3}]}"#;
const SEARCH: &str = r#"{"panggil":[{"nomor":1,"isian":{"q":"rapat"}}]}"#;
const NOTE: &str = r#"{"panggil":[{"nomor":2,"isian":{"q":"Rapat jam 9.\nJangan lupa membawa laporan."}}]}"#;
const PICTURE: &[u8] = include_bytes!("../../tests/gambar/jendela-1.jpg");

/// Model yang menjawab giliran demi giliran.
struct Pilot {
    inner: Simulator,
    answers: Mutex<VecDeque<&'static str>>,
}

impl InferenceGateway for Pilot {
    fn models(&self) -> Vec<Model> {
        self.inner.models()
    }
    fn count_tokens<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Counted<'a> {
        self.inner.count_tokens(model_ref, request)
    }
    fn generate<'a>(&'a self, _: &'a str, _: &'a Request) -> Reply<'a> {
        let text = self.answers.lock().unwrap().pop_front().unwrap_or(DONE).to_owned();
        Box::pin(async move { Answer { text: Ok(text), partial: None, usage: None } })
    }
}

fn answering(answers: &[&'static str]) -> std::sync::Arc<Pilot> {
    let answers = Mutex::new(answers.to_vec().into());
    std::sync::Arc::new(Pilot { inner: Simulator::new(Duration::ZERO), answers })
}

fn proof(act: impl Into<Act>) -> Confirmation {
    Confirmation::Os(Proof::for_test(act, Duration::ZERO))
}

/// Nama satu bagian dan yang memotretnya.
type Part = (&'static str, fn(&Album));

struct Album<'a> {
    folder: &'a Path,
}

impl Album<'_> {
    /// Terang, gelap, dan sempit. Yang tinggi menampilkan seluruh halamannya.
    fn page(&self, window: &mut Window, name: &str, height: f32) {
        for (width, theme, end) in
            [(1280., Theme::Light, ""), (1280., Theme::Dark, "-gelap"), (720., Theme::Light, "-720")]
        {
            let app = window.back.app.clone();
            let settings = DeviceSettings { theme, is_calm: true, ..app.device_settings().unwrap() };
            app.change_device_settings(&settings).unwrap();
            until("temanya berganti", || {
                _ = window.seen();
                cosmus_desktop::theme::now().is_dark == (theme == Theme::Dark)
            });
            window.cx.simulate_resize(size(px(width), px(height)));
            self.shoot(window, &format!("{name}{end}"));
        }
        window.cx.simulate_resize(size(px(1280.), px(900.)));
        window.settle();
    }

    fn shoot(&self, window: &mut Window, name: &str) {
        for _ in 0..30 {
            window.cx.executor().advance_clock(Duration::from_millis(40));
            window.cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }
        window.settle();
        self.save(window.cx, name);
    }

    fn save(&self, cx: &mut VisualTestContext, name: &str) {
        let image = cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            window.render_to_image()
        });
        image.unwrap().save(self.folder.join(format!("{name}.png"))).unwrap();
        println!("{name}");
    }
}

fn opened<'a>(back: Backstage, cx: &'a mut TestAppContext) -> Window<'a> {
    back.sign_in(|a| a.userinfo["tenants"] = tenants(&["Alfa Sentosa"]));
    let id = back.app.create_workspace("Alfa Sentosa", "Kampanye kopi", &new_id()).unwrap();
    back.app.open_workspace(&id).unwrap();
    back.app.create_project("Kampanye", &new_id()).unwrap();
    let mut window = Window::open(back, cx);
    window.wait(Screen::Workspace);
    window
}

/// Halaman aplikasi dengan Editor kerja yang sudah diizinkan untuk `keys`.
fn permitted(window: &mut Window, keys: &[ActionKey]) {
    window.click("menu-otomasi");
    window.wait(Screen::Workflows);
    window.click("lepas-otomasi");
    window.wait_for("Otomasi siap");
    window.click("cari-aplikasi");
    window.click("daftarkan-0");
    for key in keys {
        window.click(format!("aksi-{}", key.as_str()).leak());
    }
    window.click("izinkan-aplikasi");
    window.wait_for("Editor kerja diizinkan");
}

fn accept(window: &mut Window, id: &'static str) {
    window.cx.executor().advance_clock(Duration::from_millis(800));
    window.cx.run_until_parked();
    for _ in 0..40 {
        if window.seen().contains("Semua isi sudah terlihat") {
            break;
        }
        window.click("lanjut-baca");
    }
    window.click(id);
    window.settle();
}

fn parked(window: &mut Window, what: &str, mut done: impl FnMut(&Window) -> bool) {
    until(what, || {
        window.cx.run_until_parked();
        done(window)
    });
    window.settle();
}

fn board(window: &Window) -> std::sync::Arc<cosmus_app_core::Board> {
    window.back.app.opened().unwrap().unwrap().board
}

const CHANGING: &[ActionKey] = &[ActionKey::SetText, ActionKey::Invoke];

fn control_pages(album: &Album) {
    drawing(|cx| {
        let window = &mut opened(Backstage::with_model(answering(&[FILL, SEND, DONE])), cx);
        permitted(window, CHANGING);
        album.page(window, "60-kendali-kartu", 1300.);
        window.click("rekam-sesi");
        parked(window, "sakelarnya menyala", |window| board(window).records);
        window.back.screen.screen().picture = Some(PICTURE.to_vec());
        window.fill("tujuan-kendali", GOAL);
        window.click("tinjau-kendali");
        window.wait_for("Izinkan AI bekerja di Editor kerja?");
        album.page(window, "61-kendali-persetujuan", 1500.);
        album.page(window, "61b-kendali-persetujuan-pendek", 900.);
        accept(window, "mulai-kendali");
        window.wait_for("Menunggu jawaban Anda");
        album.page(window, "62-kendali-bertanya", 1500.);
        panel(album, window, "63-panel-bertanya");
        window.click("tinjau-langkah");
        window.wait_for("Hanya langkah ini yang Anda izinkan");
        album.page(window, "64-kendali-langkah", 1100.);
        accept(window, "izinkan-langkah");
        parked(window, "sesinya berakhir", |window| board(window).controls.iter().all(|run| !run.is_running));
        window.click("putaran-0");
        window.click("lihat-rekaman");
        album.page(window, "65-kendali-selesai", 2000.);
        window.click("menu-kantor");
        window.wait(Screen::Workspace);
        album.page(window, "66-kantor-sesudah", 900.);
        window.click("menu-pengetahuan");
        window.wait(Screen::Knowledge);
        album.page(window, "67-pengetahuan", 1100.);
    });
    drawing(|cx| {
        let window = &mut opened(Backstage::with_model(answering(&[SEND, DONE])), cx);
        permitted(window, &[]);
        window.click("cara-1");
        window.fill("tujuan-kendali", GOAL);
        window.click("tinjau-kendali");
        window.wait_for("Izinkan AI memandu Anda di Editor kerja?");
        accept(window, "mulai-kendali");
        window.wait_for("Giliran Anda");
        album.page(window, "68-panduan-giliran", 1300.);
        panel(album, window, "69-panel-giliran");
    });
}

fn panel(album: &Album, window: &mut Window, name: &str) {
    until("panelnya terbuka", || window.panel().is_some());
    let mut panel = window.panel().unwrap();
    for _ in 0..20 {
        panel.executor().advance_clock(Duration::from_millis(40));
        panel.run_until_parked();
    }
    album.save(&mut panel, name);
}

fn watching(album: &Album) {
    drawing(|cx| {
        let window = &mut opened(Backstage::new(), cx);
        window.back.screen.screen().marks = vec!["Membangun paket 1".into()];
        permitted(window, &[]);
        window.click("bagian-pantau");
        window.click("pantau-lihat");
        window.wait_for("Jendela yang sedang terbuka");
        window.fill("tulisan-pantauan", "selesai\ngagal");
        album.page(window, "70-pantau-kartu", 1300.);
        window.click("tinjau-pantauan");
        window.wait_for("Pantau Editor kerja?");
        album.page(window, "71-pantau-persetujuan", 1300.);
        accept(window, "mulai-pantauan");
        parked(window, "dilihat pertama kali", |window| {
            board(window).vigils.iter().any(|one| one.looks == 1)
        });
        album.page(window, "72-pantau-berjalan", 1100.);
        window.back.screen.screen().marks.push("Membangun selesai dalam 40 detik".into());
        window.back.pass(15_000);
        window.wait_for("Terpenuhi");
        album.page(window, "73-pantau-terpenuhi", 1100.);
    });
}

fn services(album: &Album) {
    drawing(|cx| {
        let mcp = Mcp::start();
        mcp.state().token = Some("token-uji".into());
        let model = answering(&[SEARCH, NOTE, DONE]);
        let window = &mut opened(Backstage::with_connector(model, mcp.base.clone()), cx);
        window.click("menu-pengaturan");
        window.wait(Screen::Settings);
        window.click("tambah-connector");
        window.fill("nama-connector", "Catatan");
        window.fill("alamat-connector", "https://catatan.contoh.example/mcp");
        window.click("masuk-token");
        window.fill("token-connector", "token-uji");
        window.click("tambah-agen-coding");
        window.fill("nama-agen-coding", "Claude Code");
        window.click("ke-atur-connectors");
        album.page(window, "83-connector-isian", 1300.);
        window.click("simpan-agen-coding");
        window.click("hubungkan-connector");
        window.wait_for("Daftar alatnya sudah dibaca");
        window.click("ke-atur-connectors");
        album.page(window, "84-connector-alat", 1300.);

        let app = window.back.app.clone();
        let id = board(window).connectors[0].id.clone();
        let choice = |name: &str, choice| {
            let tools = board(window).connectors[0].tools.clone();
            let tool = tools.into_iter().find(|known| known.tool.name == name).unwrap().tool;
            ToolChoice { name: name.into(), digest: tool.digest(), choice }
        };
        let choices = [choice("search_notes", ToolUse::Runs), choice("send_note", ToolUse::Ask)];
        app.choose_tools(&id, &choices, Some(proof(connector_act(&id)))).unwrap();
        mcp.says([Said::Text("Rapat jam 9 di ruang Melati.".into()), Said::Text("Tersimpan.".into())]);
        window.click("menu-otomasi");
        window.wait(Screen::Workflows);
        window.click("lepas-otomasi");
        window.wait_for("Otomasi siap");
        album.page(window, "85-otomasi-dengan-connector", 900.);
        window.click("kerja-connector-baru");
        window.fill("tujuan-connector", "Cari catatan rapat, lalu ringkas isinya.");
        album.page(window, "85b-connector-kerja", 1500.);
        window.click("tinjau-connector");
        window.wait_for("Izinkan AI bekerja dengan Catatan?");
        album.page(window, "85c-connector-persetujuan", 1500.);
        accept(window, "mulai-connector");
        parked(window, "panggilan ditanyakan", |window| {
            let runs = &board(window).missions;
            runs.iter().any(|run| run.calls.iter().any(|call| call.status == CallStatus::Waiting))
        });
        window.wait_for("Menunggu jawaban Anda");
        album.page(window, "86-connector-bertanya", 1500.);
        window.click("tinjau-panggilan");
        album.page(window, "87-connector-panggilan", 1100.);
        accept(window, "izinkan-panggilan");
        parked(window, "berakhir", |window| board(window).missions.iter().all(|run| !run.is_running));
        window.click("jawaban-1");
        album.page(window, "88-connector-selesai", 1800.);
    });
}

fn guests(album: &Album) {
    drawing(|cx| {
        let window = &mut opened(Backstage::new(), cx);
        permitted(window, CHANGING);
        window.click("menu-pengaturan");
        window.wait(Screen::Settings);
        window.click("tambah-agen-coding");
        window.fill("nama-agen-coding", "Claude Code");
        window.click("simpan-agen-coding");
        window.wait_for("tempel perintahnya di terminal");
        let guests = window.back.app.guests().unwrap();
        let (guest, socket) = (guests.known[0].id.clone(), guests.door.unwrap().socket);
        until("pintunya terbuka", || std::os::unix::net::UnixStream::connect(&socket).is_ok());
        let start = Ask::StartSession {
            app: "Editor kerja".into(),
            goal: GOAL.into(),
            steps: Some(7),
            minutes: Some(4),
        };
        let kept = window.back.runtime.block_on(async {
            let (read, write) = tokio::net::UnixStream::connect(socket).await.unwrap().into_split();
            let mut mouth = Mouth::new(write);
            mouth.say(&Hello { guest }).await.unwrap();
            mouth.say(&Call { id: 1, what: start }).await.unwrap();
            (read, mouth)
        });
        window.wait_for("Persetujuan · 1");
        album.page(window, "90-agen-coding-menunggu", 560.);
        window.click("persetujuan");
        window.wait_for("Izinkan Claude Code bekerja di Editor kerja?");
        album.page(window, "90-agen-coding-persetujuan", 1500.);
        drop(kept);
    });
}

fn voice(album: &Album) {
    drawing(|cx| {
        let window = &mut opened(Backstage::new(), cx);
        window.click("menu-tugas");
        window.wait(Screen::Tasks);
        window.click("tugas-baru");
        window.click("bicara-instruksi");
        parked(window, "mikrofonnya terbuka", |window| window.back.voice.is_listening());
        window.back.voice.says("Tulis promosi kopi susu gula aren untuk akhir pekan.");
        window.wait_for("Tulis promosi kopi susu");
        album.page(window, "95-suara-mendengarkan", 1200.);
    });
}

/// Satu percakapan suara dari belum siap sampai jawabannya, di tiap ukuran, lalu panelnya di atas aplikasi lain.
fn conversation(album: &Album) {
    const ANSWER: &str = "Akhir pekan lebih manis dengan kopi susu gula aren. Beli dua, hemat dua puluh persen, \
                          Sabtu dan Minggu sampai jam sembilan malam.";
    for (width, theme, end) in
        [(1280., Theme::Light, ""), (1280., Theme::Dark, "-gelap"), (720., Theme::Light, "-720")]
    {
        drawing(|cx| {
            let back = Backstage::with_model(answering(&[ANSWER]));
            back.voice.state().hearing = Hearing::Unprepared;
            let window = &mut opened(back, cx);
            let app = window.back.app.clone();
            let settings = DeviceSettings { theme, is_calm: true, ..app.device_settings().unwrap() };
            app.change_device_settings(&settings).unwrap();
            window.cx.simulate_resize(size(px(width), px(800.)));
            window.click("percakapan");
            window.wait_for("Suara belum siap");
            album.shoot(window, &format!("96-percakapan-1-belum-siap{end}"));
            window.click("percakapan-siapkan");
            window.wait_for("Suara sudah siap");
            album.shoot(window, &format!("96-percakapan-2-siap{end}"));
            window.click("percakapan-bicara");
            parked(window, "mikrofonnya terbuka", |window| window.back.voice.is_listening());
            album.shoot(window, &format!("96-percakapan-3-mendengarkan{end}"));
            window.back.voice.says("Tulis promosi kopi susu gula aren untuk akhir pekan");
            window.wait_for("Tulis promosi kopi susu");
            window.click("percakapan-bicara");
            window.wait_for("Sebentar lagi dikerjakan");
            album.shoot(window, &format!("96-percakapan-4-konfirmasi{end}"));
            parked(window, "mengulang", |window| window.back.voice.is_reading());
            cosmus_voice::Voice::hush(&*window.back.voice);
            window.wait_for("Menjawab");
            album.shoot(window, &format!("96-percakapan-5-jawaban{end}"));
            window.cx.deactivate_window();
            window.wait_in_panel("Menjawab");
            let mut panel = window.panel().expect("panelnya terbuka");
            album.save(&mut panel, &format!("96-percakapan-6-panel{end}"));
        });
    }
}

/// Halaman Otomasi dari awal: memilih pekerjaan, memilih aplikasi, dan bagian-bagian aplikasinya.
fn front(album: &Album) {
    drawing(|cx| {
        let window = &mut opened(Backstage::new(), cx);
        window.click("menu-otomasi");
        window.wait(Screen::Workflows);
        album.page(window, "50-otomasi-awal", 900.);
        window.click("lepas-otomasi");
        window.wait_for("Otomasi siap");
        window.click("kerja-di-tambah");
        window.wait_for("com.contoh.editor");
        album.page(window, "51-otomasi-pilih-aplikasi", 900.);
        window.click("daftarkan-0");
        window.wait_for("Belum diizinkan");
        album.page(window, "52-otomasi-izin-pertama", 1500.);
        window.click("aksi-ui.set_text");
        window.click("izinkan-aplikasi");
        window.wait_for("Editor kerja diizinkan");
        album.page(window, "53-otomasi-kendali", 900.);
        window.click("bagian-pantau");
        album.page(window, "54-otomasi-pantau", 900.);
        window.click("bagian-rencana");
        album.page(window, "55-otomasi-rencana", 900.);
        window.click("bagian-izin");
        album.page(window, "56-otomasi-izin", 1500.);
        window.click("semua-pekerjaan");
        album.page(window, "57-otomasi-siap", 900.);
    });
}

/// Pengaturan dengan daftar isinya, seperti yang terlihat di jendela biasa dan seluruhnya.
fn settings(album: &Album) {
    drawing(|cx| {
        let window = &mut opened(Backstage::new(), cx);
        window.click("menu-pengaturan");
        window.wait(Screen::Settings);
        album.page(window, "80-pengaturan", 900.);
        window.click("ke-atur-telegram");
        window.settle();
        album.shoot(window, "81-pengaturan-dituju");
        window.cx.simulate_resize(size(px(1280.), px(4200.)));
        album.shoot(window, "82-pengaturan-seluruhnya");
    });
}

/// `only` memilih satu bagian: otomasi, kendali, pantau, pengaturan, connector, coding, suara, atau percakapan.
pub fn all(folder: &Path, only: Option<&str>) {
    let album = Album { folder };
    let parts: [Part; 8] = [
        ("otomasi", front),
        ("kendali", control_pages),
        ("pantau", watching),
        ("pengaturan", settings),
        ("connector", services),
        ("coding", guests),
        ("suara", voice),
        ("percakapan", conversation),
    ];
    for (name, part) in parts {
        if only.is_none_or(|only| only == name) {
            part(&album);
        }
    }
}
