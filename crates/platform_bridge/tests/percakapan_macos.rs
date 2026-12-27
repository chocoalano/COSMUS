//! T111: membaca semua percakapan di jendela yang ditata seperti aplikasi obrolan sungguhan. Jendelanya milik tes ini
//! sendiri.
//!
//! Dengan `COSMUS_UJI_KLIK=1` jendela yang sama juga dibuka sebagai program terpisah, lalu dibaca dan diklik seperti
//! aplikasi lain. Penunjuknya sungguh bergerak, jadi itu hanya untuk mesin yang tidak sedang dipakai orang.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    obrolan::run(macos::check_all);
}

#[cfg(target_os = "macos")]
#[path = "../../approval/tests/common/mod.rs"]
mod gates;
#[cfg(target_os = "macos")]
mod obrolan;

#[cfg(target_os = "macos")]
mod macos {
    use std::{
        cell::RefCell,
        env,
        io::{BufRead, BufReader, Lines, Write},
        panic::{AssertUnwindSafe, catch_unwind},
        process::{self, Child, ChildStdin, ChildStdout, Stdio},
        thread,
        time::Duration,
    };

    use cosmus_approval::{Action, Way, looks_same};
    use cosmus_platform_bridge::{BridgeError, Clarity, Desktop, NativeDesktop, Outcome, unread_reason};

    use super::{
        gates::{World, app},
        obrolan::{NEWEST, SHOW_ONLY, answer, chat_of, messages},
    };

    /// Baris yang tampil utuh, juga di layar yang lebih pendek dari jendelanya.
    const IN_VIEW: usize = 7;

    /// Jendela yang diperiksa: milik proses ini, atau milik program lain yang disuruh lewat masukannya.
    enum Stage {
        Own,
        Other(Child, RefCell<(ChildStdin, Lines<BufReader<ChildStdout>>)>),
    }

    impl Stage {
        #[expect(clippy::disallowed_types, reason = "proses kedua berperan sebagai aplikasi lain")]
        fn other() -> Self {
            let mut program = process::Command::new(env::current_exe().unwrap())
                .arg(SHOW_ONLY)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let (to, from) = (program.stdin.take().unwrap(), program.stdout.take().unwrap());
            Self::Other(program, RefCell::new((to, BufReader::new(from).lines())))
        }

        fn ask(&self, question: &str) -> String {
            let Self::Other(_, talk) = self else { return answer(question) };
            let (to, from) = &mut *talk.borrow_mut();
            writeln!(to, "{question}").unwrap();
            from.next().expect("programnya masih berjalan").unwrap()
        }

        /// Daftarnya kembali ke atas, dan percakapan terakhir yang terbuka.
        fn start(&self, are_buttons: bool) {
            assert_eq!(self.ask(if are_buttons { "tombol" } else { "polos" }), "siap");
            thread::sleep(Duration::from_millis(400));
        }

        fn clicked(&self) -> Vec<usize> {
            self.ask("klik").split_whitespace().map(|index| index.parse().unwrap()).collect()
        }

        fn desktop(&self) -> NativeDesktop {
            match self {
                Self::Own => NativeDesktop::for_own_window(app(), app().signer),
                Self::Other(program, _) => NativeDesktop::for_process(app(), app().signer, program.id()),
            }
        }
    }

    impl Drop for Stage {
        fn drop(&mut self) {
            if let Self::Other(program, _) = self {
                let _ = program.kill();
                let _ = program.wait();
            }
        }
    }

    pub fn check_all() {
        thread::sleep(Duration::from_millis(500));
        let mut has_passed = check_on("jendela sendiri", &Stage::Own);
        if env::var("COSMUS_UJI_KLIK").is_ok_and(|value| value == "1") {
            let other = Stage::other();
            thread::sleep(Duration::from_secs(1));
            let desktop = other.desktop();
            println!(
                "izin {:?} {:?} {:?}",
                desktop.permission(),
                desktop.screen_permission(),
                desktop.input_permission()
            );
            has_passed &= check_on("program lain", &other);
            let replies: [Check; 4] = [
                ("sends_exactly_what_was_shown", |stage| sends_a_reply(stage, true)),
                ("sends_to_a_field_the_app_names", |stage| sends_a_reply(stage, false)),
                ("leaves_what_the_person_was_writing", leaves_what_the_person_was_writing),
                ("sends_nothing_to_a_name_that_is_not_there", sends_nothing_to_a_name_that_is_not_there),
            ];
            has_passed &=
                replies.map(|check| passes(check, "program lain", &other)).into_iter().all(|is_ok| is_ok);
        }
        // Sesudah ini pembaca cadangannya tetap dipakai.
        Stage::Own.desktop().prefer_quick_reader();
        let spare: Check = ("reads_with_the_spare_reader", |stage| {
            reads_every_conversation(stage, true, Clarity::ReadingOnly)
        });
        has_passed &= passes(spare, "jendela sendiri", &Stage::Own);
        println!("percakapan_macos: {}", if has_passed { "ok" } else { "GAGAL" });
        process::exit(i32::from(!has_passed));
    }

    type Check = (&'static str, fn(&Stage));

    fn check_on(place: &str, stage: &Stage) -> bool {
        let checks: [Check; 3] = [
            ("lists_every_conversation_in_view", lists_every_conversation_in_view),
            ("reads_rows_the_app_calls_buttons", |stage| {
                reads_every_conversation(stage, true, Clarity::Full)
            }),
            ("reads_rows_the_app_says_nothing_about", |stage| {
                reads_every_conversation(stage, false, Clarity::Full)
            }),
        ];
        checks.map(|check| passes(check, place, stage)).into_iter().all(|is_ok| is_ok)
    }

    fn passes((name, check): Check, place: &str, stage: &Stage) -> bool {
        let is_ok = catch_unwind(AssertUnwindSafe(|| check(stage))).is_ok();
        println!("test {name} ({place}) ... {}", if is_ok { "ok" } else { "GAGAL" });
        is_ok
    }

    /// Nama di daftarnya seperti yang dilihat COSMUS. Gambarnya sesekali terlambat diberikan OS.
    fn names(desktop: &NativeDesktop) -> Vec<String> {
        for _ in 0..5 {
            match desktop.talks(&app()) {
                Ok(talks) => return talks.into_iter().map(|mark| mark.text).collect(),
                Err(BridgeError::TargetUnavailable) => {}
                Err(error) => panic!("{error:?}"),
            }
        }
        panic!("layarnya tidak terbaca");
    }

    fn lists_every_conversation_in_view(stage: &Stage) {
        stage.start(true);
        let names = names(&stage.desktop());
        let found: Vec<_> = names.iter().map(|name| chat_of(name)).collect();
        assert!(found.len() >= IN_VIEW, "yang ditemukan {names:?}");
        assert_eq!(found, (0..found.len()).map(Some).collect::<Vec<_>>(), "{names:?}");
    }

    const REPLY: &str = "Baik, stok kopinya saya cek sore ini.";

    fn reply(stage: &Stage, name: &str) -> Outcome {
        let reply = Action::ScreenReply { window: None, name: name.into(), value: REPLY.into() };
        stage.desktop().perform(World::of(reply).authorize().unwrap(), &|| true)
    }

    /// Hanya di program lain, di mesin yang tidak dipakai orang: ketikannya sungguhan.
    fn sends_a_reply(stage: &Stage, are_buttons: bool) {
        stage.start(are_buttons);
        let outcome = reply(stage, "Tim Gudang Surabaya");
        let sent = stage.ask("terkirim");
        assert_eq!(
            (outcome, sent),
            (Outcome::Verified, format!("1: {REPLY}")),
            "kolom {}",
            stage.ask("kolom")
        );
        assert_eq!(stage.ask("kolom"), "");
    }

    fn leaves_what_the_person_was_writing(stage: &Stage) {
        stage.start(true);
        assert_eq!(stage.ask("kolom sebentar ya, saya"), "siap");
        let outcome = reply(stage, "Tim Gudang Surabaya");
        assert_eq!(outcome, Outcome::NotDone(BridgeError::Occupied));
        assert_eq!((stage.ask("terkirim"), stage.ask("kolom")), (String::new(), "sebentar ya, saya".into()));
    }

    fn sends_nothing_to_a_name_that_is_not_there(stage: &Stage) {
        stage.start(true);
        let outcome = reply(stage, "Tim Gudang Malang");
        assert!(matches!(outcome, Outcome::NotDone(_)), "{outcome:?}");
        assert_eq!((stage.ask("terkirim"), stage.ask("kolom")), (String::new(), String::new()));
    }

    /// Pembaca cadangan sering salah huruf di layar biasa, termasuk di judul yang membuktikan percakapannya terbuka. Yang
    /// dituntut darinya: sebagian besar percakapan terbaca dan pesannya bisa dikenali dari nomornya, dan yang tidak
    /// terbaca disebut begitu. Tidak pernah ada percakapan yang kurang tanpa keterangan.
    fn reads_every_conversation(stage: &Stage, are_buttons: bool, clarity: Clarity) {
        stage.start(are_buttons);
        let desktop = stage.desktop();
        let mut names = names(&desktop);
        names.truncate(10);
        let tour = Action::ScreenTour { window: None, names: names.clone(), way: Way::Up, pages: 3 };
        let outcome = desktop.perform(World::of(tour).authorize().unwrap(), &|| true);
        let clicked = stage.clicked();
        let Outcome::Read(text) = outcome else { panic!("{outcome:?}, klik {clicked:?}, nama {names:?}") };
        let parts: Vec<&str> = text.split("## ").skip(1).collect();
        let (mut wrong, mut unread) = (Vec::new(), 0);
        for (at, (name, part)) in names.iter().zip(&parts).enumerate() {
            let body = part.split_once('\n').map_or("", |(_, body)| body).trim();
            if clarity == Clarity::ReadingOnly && unread_reason(body).is_some() {
                unread += 1;
                continue;
            }
            // Namanya sendiri bisa salah huruf di pembaca cadangan, jadi yang dipakai adalah baris yang diklik.
            let chat = match clarity {
                Clarity::Full => chat_of(name).expect("namanya milik sebuah percakapan"),
                Clarity::ReadingOnly => clicked[at],
            };
            let has = |text: &str| match clarity {
                Clarity::Full => part.lines().any(|line| looks_same(line, text)),
                Clarity::ReadingOnly => part.contains(text.rsplit_once(' ').unwrap().1),
            };
            let missing = messages(chat).iter().rev().take(NEWEST).filter(|text| !has(text)).count();
            let most = if clarity == Clarity::Full { 0 } else { NEWEST / 2 };
            if missing > most {
                wrong.push(format!("{name}: {missing} pesan tidak ada\n{part}"));
            }
        }
        assert!(wrong.is_empty() && parts.len() == names.len(), "klik {clicked:?}\n{}", wrong.join("\n"));
        println!("tidak terbaca dan disebut begitu: {unread} dari {}", names.len());
        assert!(unread * 3 <= names.len(), "{text}");
        assert_eq!(clicked, (0..clicked.len()).collect::<Vec<_>>());
        assert!(clicked.len() + unread >= names.len(), "klik {clicked:?}");
    }
}
