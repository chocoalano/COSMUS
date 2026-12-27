//! Seluruh rantai laporan dari Telegram dengan jendela sungguhan: perintah di chat, jendela obrolan milik program lain
//! dibaca dan diklik, modelnya menulis, dan laporannya sampai di chat. Lalu satu balasan diketik dan dikirim ke
//! percakapan yang diminta sesudah tombolnya ditekan. Yang tiruan hanya server Telegram, akun, dan modelnya. AC-07,
//! AC-38. T111, T121, T126.
//!
//! Penunjuknya sungguh bergerak, jadi hanya berjalan bila `COSMUS_UJI_JENDELA` menunjuk program `obrolan`, di mesin yang
//! tidak sedang dipakai orang.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    macos::run();
}

#[cfg(target_os = "macos")]
mod alat;

#[cfg(target_os = "macos")]
mod macos {
    use std::{
        env,
        ffi::OsString,
        io::{BufRead, BufReader, Lines, Write},
        panic::{AssertUnwindSafe, catch_unwind},
        process::{self, Child, ChildStdin, ChildStdout, Stdio},
        sync::{Arc, Mutex},
        thread,
        time::Duration,
    };

    use cosmus_ai_gateway::{Counted, InferenceGateway, Model, Reply, Request, Simulator};
    use cosmus_app_core::{Allowance, Confirmation, automation::ActionKey, managing_team};
    use cosmus_platform_bridge::NativeDesktop;
    use cosmus_presence::{Act, Proof, Purpose};
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

    use super::alat::{
        Desk, Device,
        layar::editor,
        telegram::{FakeTelegram, OWNER, TOKEN},
    };

    /// Perintah pengguna pada 27 Desember 2026, apa adanya.
    const ORDER: &str = "/task Mira coba buka aplikasi whatsapp dan periksa semua chat pada semua group dan laporkan \
                         semua ringkasan percakapan nya sekarang.";
    /// Nama yang sungguh diberikan macOS untuk WhatsApp.
    const NAME: &str = "\u{200E}WhatsApp";
    const REPORT: &str = "Laporan dari";
    const ANSWER: &str = "/task Raka coba balas pesan whatsapp untuk Tim Gudang Surabaya";
    /// Perintah pengguna sesudahnya, dengan nama yang diketik seadanya. Percakapannya belum tampil di daftarnya, dan menu
    /// di sebelah kiri daftar itu lebar.
    const BELOW: &str = "/task Raka balas pesan whatsapp untuk sopir malang.";
    const WORDS: &str = "Baik, stok kopinya saya cek sore ini.";
    const SHOWN: &str = "Balasan untuk Tim Gudang Surabaya di WhatsApp";
    /// Pesan terbaru di percakapan pertama dan ketujuh. Nomornya ditentukan jendela tiruannya.
    const NEWEST: [&str; 2] = ["Sudah saya kirim berkas 123", "Sudah saya kirim berkas 723"];

    pub fn run() {
        let Some(program) = env::var_os("COSMUS_UJI_JENDELA").filter(|program| !program.is_empty()) else {
            println!("rantai_macos: dilewati, karena COSMUS_UJI_JENDELA tidak diisi");
            return;
        };
        let mtm = MainThreadMarker::new().expect("tes ini berjalan di thread utama");
        let ns_app = NSApplication::sharedApplication(mtm);
        ns_app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        thread::spawn(move || {
            let mut has_passed = true;
            for (name, rows) in [("rows_are_buttons", "tombol"), ("rows_say_nothing", "polos")] {
                let runtime = tokio::runtime::Runtime::new().unwrap();
                let chain = || runtime.block_on(an_order_becomes_a_report(&program, rows));
                let is_ok = catch_unwind(AssertUnwindSafe(chain)).is_ok();
                println!(
                    "test an_order_becomes_a_report ({name}) ... {}",
                    if is_ok { "ok" } else { "GAGAL" }
                );
                has_passed &= is_ok;
            }
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let chain = || runtime.block_on(a_reply_reaches_a_chat_below_the_window(&program));
            let is_ok = catch_unwind(AssertUnwindSafe(chain)).is_ok();
            println!(
                "test a_reply_reaches_a_chat_below_the_window ... {}",
                if is_ok { "ok" } else { "GAGAL" }
            );
            has_passed &= is_ok;
            println!("rantai_macos: {}", if has_passed { "ok" } else { "GAGAL" });
            process::exit(i32::from(!has_passed));
        });
        // Letak jendela di layar hanya bisa ditanyakan ke thread utama.
        ns_app.run();
    }

    struct Talks {
        program: Child,
        to: ChildStdin,
        from: Lines<BufReader<ChildStdout>>,
    }

    impl Talks {
        #[expect(clippy::disallowed_types, reason = "proses kedua berperan sebagai aplikasi obrolannya")]
        fn open(program: &OsString, menu: &str, rows: &str) -> Self {
            let mut program = process::Command::new(program)
                .args(["jendela", menu])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let (to, from) = (program.stdin.take().unwrap(), program.stdout.take().unwrap());
            let mut talks = Self { program, to, from: BufReader::new(from).lines() };
            thread::sleep(Duration::from_secs(1));
            assert_eq!(talks.ask(rows), "siap");
            talks
        }

        fn ask(&mut self, question: &str) -> String {
            writeln!(self.to, "{question}").unwrap();
            self.from.next().expect("programnya masih berjalan").unwrap()
        }
    }

    impl Drop for Talks {
        fn drop(&mut self) {
            let _ = self.program.kill();
            let _ = self.program.wait();
        }
    }

    /// Menulis berapa percakapan yang sampai kepadanya, dan mengingat isinya.
    struct Writer {
        inner: Simulator,
        heard: Mutex<Vec<String>>,
    }

    impl InferenceGateway for Writer {
        fn models(&self) -> Vec<Model> {
            self.inner.models()
        }
        fn count_tokens<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Counted<'a> {
            self.inner.count_tokens(model_ref, request)
        }
        fn generate<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Reply<'a> {
            self.heard.lock().unwrap().push(request.prompt.clone());
            let is_check = request.prompt.contains("Hasil yang harus diperiksa");
            let is_reply = request.system.contains("BALASAN:") || request.prompt.contains("BALASAN:");
            let count = request.prompt.lines().filter(|line| line.starts_with("## ")).count();
            let made = self.inner.generate(model_ref, request);
            Box::pin(async move {
                let mut made = made.await;
                made.text = Ok(match (is_check, is_reply) {
                    (true, _) => "LAYAK".into(),
                    (_, true) => format!("BALASAN: {WORDS}"),
                    _ => format!("{REPORT} {count} percakapan."),
                });
                made
            })
        }
    }

    fn proof(act: impl Into<Act>) -> Confirmation {
        Confirmation::Os(Proof::for_test(act, Duration::ZERO))
    }

    async fn told(telegram: &FakeTelegram, text: &str, seconds: u64) -> String {
        for _ in 0..seconds * 10 {
            if let Some(found) = telegram.texts(OWNER).iter().rev().find(|sent| sent.contains(text)) {
                return found.clone();
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("“{text}” tidak pernah dikirim: {:#?}", telegram.texts(OWNER));
    }

    /// Aplikasinya sudah boleh dibaca dan dibalas dari chat, dan orangnya pergi: COSMUS terkunci, Mac-nya tidak.
    async fn ready(talks: &Talks) -> (Desk, FakeTelegram, Arc<Writer>) {
        let telegram = FakeTelegram::start();
        let writer = Arc::new(Writer { inner: Simulator::new(Duration::ZERO), heard: Mutex::default() });
        let device = Device::with_team(writer.clone(), telegram.base(), None).await;
        device.screen.screen().editor_name = NAME.into();
        device.screen.become_real(NativeDesktop::for_process(editor(), editor().signer, talks.program.id()));
        let desk = Desk::on(device).await;
        // Jam aplikasinya berjalan seperti jam sungguhan.
        let clock = desk.device.clock.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(200)).await;
                clock.step(200);
            }
        });
        desk.project();
        let app = &desk.device.app;

        app.connect_bot(&TOKEN.into()).await.unwrap();
        let bot = desk.board().telegram.bot.clone().unwrap().id;
        app.begin_pairing(&bot, proof(Act::on(Purpose::PairTelegram, &bot))).unwrap();
        let code = desk.board().telegram.pairing.clone().unwrap().code;
        telegram.say(OWNER, &format!("/start {code}"), app.now_ms());
        desk.until(|board| {
            board.telegram.pairing.as_ref().is_some_and(|pairing| pairing.candidate.is_some())
        })
        .await;
        app.confirm_pairing(OWNER).unwrap();
        told(&telegram, "terpasang", 15).await;
        let chat = desk.board().telegram.bot.clone().unwrap().chat.unwrap().id;
        app.allow_chat_team(&chat, proof(managing_team(&chat))).unwrap();
        app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
        let id = app.register_named("WhatsApp").await.unwrap().expect("sedang terbuka");
        let allowance = Allowance { actions: ActionKey::PLANNABLE, reads_on_request: true };
        app.enable_target(&id, 1, allowance, proof(Act::on(Purpose::GrantTarget, &id))).await.unwrap();
        app.lock();
        (desk, telegram, writer)
    }

    async fn an_order_becomes_a_report(program: &OsString, rows: &str) {
        let mut talks = Talks::open(program, "", rows);
        let (desk, telegram, writer) = ready(&talks).await;
        let app = &desk.device.app;
        telegram.say(OWNER, ORDER, app.now_ms());
        let report = told(&telegram, REPORT, 420).await;
        println!("{report}\nklik: {}", talks.ask("klik"));
        let heard = writer.heard.lock().unwrap().join("\n");
        for text in NEWEST {
            assert!(heard.contains(text), "“{text}” tidak sampai ke modelnya:\n{heard}");
        }

        // Percakapan lain yang terbuka lebih dulu, jadi yang dikirimi harus dibuka COSMUS sendiri.
        assert_eq!(talks.ask(rows), "siap");
        telegram.say(OWNER, ANSWER, app.now_ms());
        one_press_sends(&mut talks, &telegram, SHOWN).await;
        told(&telegram, "Balasan terkirim ke Tim Gudang Surabaya", 120).await;
        assert_eq!(talks.ask("terkirim"), format!("1: {WORDS}"));
    }

    async fn a_reply_reaches_a_chat_below_the_window(program: &OsString) {
        let mut talks = Talks::open(program, "lebar", "tombol");
        let (desk, telegram, _) = ready(&talks).await;
        telegram.say(OWNER, BELOW, desk.device.app.now_ms());
        one_press_sends(&mut talks, &telegram, "Balasan untuk sopir malang di WhatsApp").await;
        told(&telegram, "Balasan terkirim ke sopir malang", 120).await;
        assert_eq!(talks.ask("terkirim"), format!("13: {WORDS}"));
    }

    async fn one_press_sends(talks: &mut Talks, telegram: &FakeTelegram, title: &str) {
        let shown = told(telegram, title, 240).await;
        assert!(shown.contains(WORDS), "{shown}");
        assert_eq!(talks.ask("terkirim"), "", "belum ada yang dikirim sebelum tombolnya ditekan");
        let keys = telegram.keys(title);
        assert_eq!(keys[0].0, "Kirim");
        telegram.press(OWNER, &keys[0].1);
    }
}
