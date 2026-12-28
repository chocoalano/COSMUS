//! T111: membaca semua percakapan di jendela yang ditata seperti aplikasi obrolan sungguhan. Jendelanya milik tes ini
//! sendiri.
//!
//! Dengan `COSMUS_UJI_KLIK=1` jendela yang sama juga dibuka sebagai program terpisah, lalu dibaca dan diklik seperti
//! aplikasi lain. Penunjuknya sungguh bergerak, jadi itu hanya untuk mesin yang tidak sedang dipakai orang.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    if terbuka::is_open("percakapan_macos") {
        obrolan::run(macos::check_all);
    }
}

#[cfg(target_os = "macos")]
#[path = "../../approval/tests/common/mod.rs"]
mod gates;
#[cfg(target_os = "macos")]
mod obrolan;
#[cfg(target_os = "macos")]
mod terbuka;

#[cfg(target_os = "macos")]
mod macos {
    use std::{
        cell::{Cell, RefCell},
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
        obrolan::{CHATS, NEWEST, SHOW_ONLY, WIDE, answer, chat_of, messages},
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
        fn other(menu: &str) -> Self {
            let mut program = process::Command::new(env::current_exe().unwrap())
                .args([SHOW_ONLY, menu])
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
            let other = Stage::other("");
            thread::sleep(Duration::from_secs(1));
            let desktop = other.desktop();
            println!(
                "izin {:?} {:?} {:?}",
                desktop.permission(),
                desktop.screen_permission(),
                desktop.input_permission()
            );
            has_passed &= check_on("program lain", &other);
            let replies: [Check; 5] = [
                ("sends_exactly_what_was_shown", |stage| sends_a_reply(stage, true)),
                ("sends_to_a_field_the_app_names", |stage| sends_a_reply(stage, false)),
                ("leaves_what_the_person_was_writing", leaves_what_the_person_was_writing),
                ("sends_nothing_to_a_name_that_is_not_there", sends_nothing_to_a_name_that_is_not_there),
                ("a_person_who_types_stops_the_reply", a_person_who_types_stops_the_reply),
            ];
            has_passed &=
                replies.map(|check| passes(check, "program lain", &other)).into_iter().all(|is_ok| is_ok);
            drop(other);
            let wide = Stage::other(WIDE);
            thread::sleep(Duration::from_secs(1));
            let below: [Check; 4] = [
                ("lists_every_conversation_in_view", lists_every_conversation_in_view),
                ("reads_a_conversation_below_the_window", reads_a_conversation_below_the_window),
                ("replies_to_a_conversation_below_the_window", |stage| {
                    replies_below_the_window(stage, BELOW, &CHATS[BELOW].0.to_lowercase());
                }),
                ("replies_to_a_name_typed_without_its_emoji", |stage| {
                    replies_below_the_window(stage, WITH_EMOJI, "sopir malang");
                }),
            ];
            has_passed &=
                below.map(|check| passes(check, "menu lebar", &wide)).into_iter().all(|is_ok| is_ok);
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
        let checks: [Check; 5] = [
            ("lists_every_conversation_in_view", lists_every_conversation_in_view),
            ("reads_rows_the_app_calls_buttons", |stage| {
                reads_every_conversation(stage, true, Clarity::Full)
            }),
            ("reads_rows_the_app_says_nothing_about", |stage| {
                reads_every_conversation(stage, false, Clarity::Full)
            }),
            ("reads_on_after_a_person_used_the_device", reads_on_after_a_person_used_the_device),
            (
                "does_nothing_while_a_person_keeps_using_the_device",
                does_nothing_while_a_person_keeps_using_it,
            ),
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

    /// Tidak tampil sebelum daftarnya digulir.
    const BELOW: usize = 12;
    const WITH_EMOJI: usize = 13;

    /// Keluhan 27 Desember 2026: percakapan yang belum tampil tidak pernah ketemu, karena yang digulir menu di sebelah
    /// kiri daftarnya. Namanya ditulis seperti orang mengetik.
    fn reads_a_conversation_below_the_window(stage: &Stage) {
        stage.start(true);
        let desktop = stage.desktop();
        assert!(!names(&desktop).iter().any(|name| chat_of(name) == Some(BELOW)), "belum tampil");
        let names = vec![CHATS[BELOW].0.to_lowercase()];
        let tour = Action::ScreenTour { window: None, names, way: Way::Up, pages: 3 };
        let outcome = desktop.perform(World::of(tour).authorize().unwrap(), &|| true);
        let Outcome::Read(text) = outcome else { panic!("{outcome:?}, klik {:?}", stage.clicked()) };
        assert_eq!(stage.clicked(), [BELOW]);
        let newest = messages(BELOW).pop().unwrap();
        assert!(text.lines().any(|line| looks_same(line, &newest)), "{text}");
    }

    fn replies_below_the_window(stage: &Stage, index: usize, name: &str) {
        stage.start(true);
        let outcome = reply(stage, name);
        assert_eq!((outcome, stage.ask("terkirim")), (Outcome::Verified, format!("{index}: {REPLY}")));
    }

    const REPLY: &str = "Baik, stok kopinya saya cek sore ini.";

    fn reply(stage: &Stage, name: &str) -> Outcome {
        let reply = Action::ScreenReply { window: None, name: name.into(), value: REPLY.into() };
        stage.desktop().perform(World::of(reply).authorize().unwrap(), &|| true)
    }

    /// Hanya di program lain, di mesin yang tidak dipakai orang: ketikannya sungguhan.
    fn sends_a_reply(stage: &Stage, are_buttons: bool) {
        stage.start(are_buttons);
        let before = stage.desktop().counted_input();
        let outcome = reply(stage, "Tim Gudang Surabaya");
        let after = stage.desktop().counted_input();
        // Dari sinilah masukan orangnya dibedakan: OS menghitung klik COSMUS, dan tidak menghitung ketikannya.
        assert!(after.0 > before.0, "kliknya tidak dihitung: {before:?} {after:?}");
        assert_eq!(after.1, before.1, "ketikannya ikut dihitung");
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

    /// Ketikan orangnya tidak pernah bercampur dengan pesan yang dikirim.
    fn a_person_who_types_stops_the_reply(stage: &Stage) {
        stage.start(true);
        let (desktop, has_typed) = (stage.desktop(), Cell::new(false));
        let type_once_it_writes = || {
            if !has_typed.get() && !stage.ask("kolom").is_empty() {
                has_typed.set(true);
                desktop.pretend_a_key();
            }
            true
        };
        let name = "Tim Gudang Surabaya".to_owned();
        let reply = Action::ScreenReply { window: None, name, value: REPLY.into() };
        let outcome = desktop.perform(World::of(reply).authorize().unwrap(), &type_once_it_writes);
        assert!(has_typed.get(), "{outcome:?}");
        assert_eq!(outcome, Outcome::NotDone(BridgeError::PersonActive));
        assert_eq!((stage.ask("terkirim"), stage.ask("kolom")), (String::new(), String::new()));
    }

    fn reads_on_after_a_person_used_the_device(stage: &Stage) {
        stage.start(true);
        let desktop = stage.desktop();
        let names: Vec<_> = names(&desktop).into_iter().take(3).collect();
        let tour = Action::ScreenTour { window: None, names, way: Way::Up, pages: 3 };
        let has_typed = Cell::new(false);
        let type_after_the_first = || {
            if !has_typed.get() && !stage.clicked().is_empty() {
                has_typed.set(true);
                desktop.pretend_a_key();
            }
            true
        };
        let outcome = desktop.perform(World::of(tour).authorize().unwrap(), &type_after_the_first);
        let Outcome::Read(text) = outcome else { panic!("{outcome:?}, klik {:?}", stage.clicked()) };
        assert!(has_typed.get());
        for (chat, part) in text.split("## ").skip(1).enumerate() {
            let missing = messages(chat).into_iter().rev().take(NEWEST);
            let missing: Vec<_> =
                missing.filter(|text| !part.lines().any(|line| looks_same(line, text))).collect();
            assert!(missing.is_empty(), "{missing:?} tidak ada di\n{part}");
        }
    }

    fn does_nothing_while_a_person_keeps_using_it(stage: &Stage) {
        stage.start(true);
        let desktop = stage.desktop();
        let names = names(&desktop);
        let tour = Action::ScreenTour { window: None, names, way: Way::Up, pages: 3 };
        let keep_typing = || {
            desktop.pretend_a_key();
            true
        };
        let outcome = desktop.perform(World::of(tour).authorize().unwrap(), &keep_typing);
        assert_eq!(outcome, Outcome::NotDone(BridgeError::PersonActive));
        assert!(stage.clicked().is_empty());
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
