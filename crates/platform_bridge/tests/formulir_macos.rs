//! Mengendalikan aplikasi uji yang berjalan di proses lain, lalu bertanya kepada aplikasi itu apa yang benar-benar
//! diterimanya, sebelum dan sesudah tiap langkah.
//!
//! Dengan `COSMUS_UJI_KLIK=1` jendelanya sungguh difokuskan, diklik, dan diketik, jadi itu hanya untuk mesin yang tidak
//! sedang dipakai orang. Tanpa itu, yang diuji hanya bahwa tidak ada yang sampai selama izinnya belum ada atau layarnya
//! terkunci.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    formulir::run(macos::check_all);
}

#[cfg(target_os = "macos")]
mod formulir;
#[cfg(target_os = "macos")]
#[path = "../../approval/tests/common/mod.rs"]
mod gates;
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
        time::{Duration, Instant},
    };

    use cosmus_approval::{Action, Control, ControlKind, Expect, Mark, Place, SeenElement, Stroke};
    use cosmus_domain::automation::{TYPED_CHARS, VALUE_CHARS};
    use cosmus_platform_bridge::{
        BridgeError, Clarity, Desktop, NativeDesktop, OsSession, Outcome, Permission,
    };

    use super::{
        formulir::{
            ARCHIVE, BOARD, CARD, DONE, FORM, NAME_ID, NOTE, NOTE_ID, PRINT, QUIET, SAVE, SAVE_ID, SHOW_ONLY,
            STATUS_ID, answer, in_one_line, may_take_over, on_main_within,
        },
        gates::{World, app},
        terbuka,
    };

    /// Jendela yang diperiksa: milik proses ini, atau milik program lain yang disuruh lewat masukannya.
    enum Stage {
        Own,
        Other(RefCell<Child>, RefCell<(ChildStdin, Lines<BufReader<ChildStdout>>)>),
    }

    impl Stage {
        #[expect(clippy::disallowed_types, reason = "proses kedua berperan sebagai aplikasi lain")]
        fn other(how: &str) -> Self {
            let mut program = process::Command::new(env::current_exe().unwrap())
                .args([SHOW_ONLY, how])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let (to, from) = (program.stdin.take().unwrap(), program.stdout.take().unwrap());
            Self::Other(RefCell::new(program), RefCell::new((to, BufReader::new(from).lines())))
        }

        fn ask(&self, question: &str) -> String {
            let Self::Other(_, talk) = self else { return answer(question) };
            let (to, from) = &mut *talk.borrow_mut();
            writeln!(to, "{question}").unwrap();
            from.next().expect("programnya masih berjalan").unwrap()
        }

        /// Jendelanya seperti baru, dan catatannya kosong.
        fn start(&self) {
            self.ask("mulai");
            thread::sleep(Duration::from_millis(700));
            self.ask("lupakan");
            assert_eq!(self.received(), NOTHING);
        }

        /// Klik dan ketukan yang sampai ke jendelanya, lalu yang terjadi karenanya.
        fn received(&self) -> String {
            format!("{}: {}", self.ask("masukan"), self.ask("jurnal"))
        }

        fn written(&self, window: &str, id: &str) -> String {
            self.ask(&format!("isi {window} {id}"))
        }

        fn desktop(&self) -> NativeDesktop {
            match self {
                Self::Own => NativeDesktop::for_own_window(app(), app().signer),
                Self::Other(program, _) => {
                    NativeDesktop::for_process(app(), app().signer, program.borrow().id())
                }
            }
        }

        fn stop(&self) {
            if let Self::Other(program, _) = self {
                let _ = program.borrow_mut().kill();
                let _ = program.borrow_mut().wait();
            }
        }
    }

    impl Drop for Stage {
        fn drop(&mut self) {
            self.stop();
        }
    }

    /// Yang diterima aplikasi yang tidak disentuh.
    const NOTHING: &str = "0 klik, 0 ketukan: ";

    type Check = (&'static str, fn(&Stage));

    pub fn check_all() {
        let desktop = NativeDesktop::for_process(app(), app().signer, 0);
        println!(
            "izin {:?} {:?} {:?}, layar {:?}",
            desktop.permission(),
            desktop.screen_permission(),
            desktop.input_permission(),
            desktop.session()
        );
        let is_allowed = desktop.permission() == Permission::Granted
            && desktop.screen_permission() == Permission::Granted
            && desktop.session() == OsSession::Interactive;
        // Dari thread lain, kolom yang diubah selagi thread utama menatanya membuat keduanya saling menunggu.
        let mut has_passed = !terbuka::is_open("formulir_macos, jendela sendiri")
            || on_main_within(Duration::from_secs(60), |_| {
                passes_all(&BY_NAME, "jendela sendiri", &Stage::Own)
            });
        if !is_allowed {
            has_passed &= passes(&NOTHING_ARRIVES, "program lain", &Stage::other(QUIET));
        }
        if may_take_over() {
            let other = Stage::other("");
            has_passed &= passes_all(&BY_NAME, "program lain", &other);
            has_passed &= passes_all(&BY_FOCUS, "program lain", &other);
            wait_for_the_reader();
            has_passed &= passes_all(&BY_HAND, "program lain", &other);
            has_passed &= passes(&QUIT, "program lain", &other);
        }
        println!("formulir_macos: {}", if has_passed { "ok" } else { "GAGAL" });
        process::exit(i32::from(!has_passed));
    }

    const NOTHING_ARRIVES: Check =
        ("nothing_arrives_while_locked_or_without_permission", nothing_arrives_while_it_is_not_allowed);
    const QUIT: Check = ("a_program_that_quit_is_not_replaced", a_program_that_quit_is_not_replaced);

    /// Lewat kontrol yang disebutkan aplikasinya. Mouse, papan ketik, dan fokusnya tidak disentuh.
    const BY_NAME: [Check; 6] = [
        ("a_press_reaches_exactly_one_button", a_press_reaches_exactly_one_button),
        ("a_long_text_arrives_whole", a_long_text_arrives_whole),
        ("a_button_that_changed_its_name_is_not_pressed", a_button_that_changed_its_name_is_not_pressed),
        ("a_window_with_a_twin_is_not_touched", a_window_with_a_twin_is_not_touched),
        ("a_window_that_closed_is_not_replaced", a_window_that_closed_is_not_replaced),
        ("a_field_that_turned_secret_stays_empty", a_field_that_turned_secret_stays_empty),
    ];

    /// Mengambil fokusnya tanpa membaca layarnya.
    const BY_FOCUS: [Check; 2] = [
        ("focus_moves_to_the_window_that_was_named", focus_moves_to_the_window_that_was_named),
        ("keys_from_cosmus_are_not_counted", keys_from_cosmus_are_not_counted),
    ];

    /// Menggerakkan mousenya dan mengetik di tempat yang terbaca. Hanya di program lain, seperti di COSMUS.
    const BY_HAND: [Check; 5] = [
        ("a_click_lands_on_the_text_that_was_read", a_click_lands_on_the_text_that_was_read),
        ("typed_text_arrives_whole", typed_text_arrives_whole),
        ("a_card_is_dragged_to_the_other_side", a_card_is_dragged_to_the_other_side),
        ("buttons_that_traded_places_are_not_clicked", buttons_that_traded_places_are_not_clicked),
        ("typing_stops_once_the_focus_moved", typing_stops_once_the_focus_moved),
    ];

    fn passes_all(checks: &[Check], place: &str, stage: &Stage) -> bool {
        checks.iter().filter(|check| !passes(check, place, stage)).count() == 0
    }

    fn passes((name, check): &Check, place: &str, stage: &Stage) -> bool {
        let started = Instant::now();
        let is_ok = catch_unwind(AssertUnwindSafe(|| check(stage))).is_ok();
        let word = if is_ok { "ok" } else { "GAGAL" };
        println!("test {name} ({place}) ... {word} ({} ms)", started.elapsed().as_millis());
        is_ok
    }

    /// Untuk biner baru, macOS menyiapkan dulu pengenalnya yang teliti, dan hanya itu yang boleh menentukan kliknya.
    fn wait_for_the_reader() {
        let started = Instant::now();
        while NativeDesktop::default().check_reader() != Ok(Clarity::Full) {
            assert!(started.elapsed() < Duration::from_secs(200), "pengenal tulisan macOS belum siap");
        }
    }

    fn control(kind: ControlKind, id: &str, window: &str) -> Control {
        Control { kind, identifier: Some(id.into()), label: None, window: Some(window.into()), origin: None }
    }

    fn press(name: &str, window: &str, shows: Option<&str>) -> Action {
        let status = control(ControlKind::Text, STATUS_ID, window);
        let button = Control { label: Some(name.into()), ..control(ControlKind::Button, SAVE_ID, window) };
        Action::Invoke {
            control: button,
            expect: shows.map(|text| Expect { control: status, text: text.into() }),
        }
    }

    fn mark(text: &str, window: &str) -> Mark {
        Mark { text: text.into(), window: Some(window.into()) }
    }

    fn type_note(value: &str) -> Action {
        Action::ScreenType { mark: mark(NOTE, FORM), place: Place::Below, value: value.into() }
    }

    /// Gambarnya sesekali terlambat diberikan OS, dan itu berarti belum ada yang dilakukan.
    fn retried<T>(ask: impl Fn() -> Option<T>) -> T {
        for _ in 0..5 {
            if let Some(answer) = ask() {
                return answer;
            }
            thread::sleep(Duration::from_millis(500));
        }
        panic!("layarnya tidak terbaca");
    }

    fn perform(stage: &Stage, action: &Action) -> Outcome {
        retried(|| {
            let step = World::of(action.clone()).authorize().unwrap();
            let outcome = stage.desktop().perform(step, &|| true);
            (outcome != Outcome::NotDone(BridgeError::TargetUnavailable)).then_some(outcome)
        })
    }

    /// Mengubah jendelanya sesudah langkahnya disetujui: saat izinnya ditanya untuk ke-`at` kalinya.
    fn perform_while_it_changes(stage: &Stage, action: Action, at: usize, change: &str) -> Outcome {
        let asked = Cell::new(0);
        let step = World::of(action).authorize().unwrap();
        let outcome = stage.desktop().perform(step, &|| {
            asked.set(asked.get() + 1);
            if asked.get() == at {
                assert_eq!(stage.ask(change), "siap");
            }
            true
        });
        assert!(asked.get() >= at, "jendelanya tidak sempat berubah: {outcome:?}");
        outcome
    }

    /// Sesudah kontrolnya ditemukan, dan sebelum ditekan atau diisi.
    const ONCE_FOUND: usize = 2;

    /// Tepat [`VALUE_CHARS`] karakter, dengan baris baru dan huruf di luar ASCII.
    fn long_text() -> String {
        let rows = (1..).map(|n| format!("Baris {n}: kopi 40 kg, teh é 12 dus, 🚚 日本\n"));
        let mut text: Vec<char> = rows.take(500).flat_map(|row| row.chars().collect::<Vec<_>>()).collect();
        text.truncate(VALUE_CHARS - 5);
        text.iter().collect::<String>() + "akhir"
    }

    /// Tepat [`TYPED_CHARS`] karakter dalam satu baris.
    fn typed_text() -> String {
        let words = (1..).map(|n| format!("nomor {n} é 🚚, "));
        let mut text: Vec<char> = words.take(200).flat_map(|word| word.chars().collect::<Vec<_>>()).collect();
        text.truncate(TYPED_CHARS - 5);
        text.iter().collect::<String>() + "akhir"
    }

    fn focus_moves_to_the_window_that_was_named(stage: &Stage) {
        // Di awal bisa masih aplikasi lain yang di depan: macOS tidak membiarkan sebuah program maju sendiri.
        stage.start();
        for title in [ARCHIVE, FORM] {
            let outcome = perform(stage, &Action::Focus { window: Some(title.into()) });
            assert_eq!((outcome, stage.ask("depan")), (Outcome::Verified, title.to_owned()));
        }
        assert_eq!(stage.received(), format!("{NOTHING}depan {ARCHIVE} | depan {FORM}"));
    }

    /// Dari sinilah ketikan orangnya dikenali selagi COSMUS mengetik: hanya ketikan orangnya yang dihitung OS.
    fn keys_from_cosmus_are_not_counted(stage: &Stage) {
        stage.start();
        let window = Some(FORM.to_owned());
        assert_eq!(perform(stage, &Action::Focus { window }), Outcome::Verified);
        let field = control(ControlKind::TextField, NAME_ID, FORM);
        let key = Action::Key { control: field, stroke: Stroke::Tab, expect: None };
        let mut world = World::of(key.clone());
        world.element = Some(stage.desktop().element(&app(), &key).unwrap());
        let before = stage.desktop().counted_input();
        let outcome = stage.desktop().perform(world.authorize().unwrap(), &|| true);
        assert_eq!(outcome, Outcome::Verified);
        thread::sleep(Duration::from_millis(600));
        assert_eq!(stage.desktop().counted_input(), before);
        stage.desktop().pretend_a_key();
        assert_ne!(stage.desktop().counted_input(), before);
    }

    /// Tombol dengan nama dan penanda yang sama ada di dua jendela.
    fn a_press_reaches_exactly_one_button(stage: &Stage) {
        stage.start();
        let outcome = perform(stage, &press(SAVE, ARCHIVE, Some("Tersimpan 1 kali")));
        assert_eq!((outcome, stage.ask("jurnal")), (Outcome::Verified, format!("klik {ARCHIVE}/{SAVE}")));
        assert_eq!(stage.written(ARCHIVE, STATUS_ID), "Tersimpan 1 kali");
        assert_eq!(stage.written(FORM, STATUS_ID), "Belum disimpan");
    }

    fn a_click_lands_on_the_text_that_was_read(stage: &Stage) {
        stage.start();
        let press = Action::ScreenPress { mark: mark(PRINT, FORM), expect: Some("Tercetak 1 kali".into()) };
        let outcome = perform(stage, &press);
        let received = format!("1 klik, 0 ketukan: klik {FORM}/{PRINT}");
        assert_eq!((outcome, stage.received()), (Outcome::Verified, received));
    }

    fn a_long_text_arrives_whole(stage: &Stage) {
        stage.start();
        let text = long_text();
        assert_eq!((text.chars().count(), stage.written(FORM, NOTE_ID)), (VALUE_CHARS, String::new()));
        let write =
            Action::SetText { control: control(ControlKind::TextArea, NOTE_ID, FORM), value: text.clone() };
        assert_eq!(perform(stage, &write), Outcome::Verified);
        assert!(stage.written(FORM, NOTE_ID) == in_one_line(&text), "isinya berbeda");
    }

    fn typed_text_arrives_whole(stage: &Stage) {
        stage.start();
        let text = typed_text();
        assert_eq!((text.chars().count(), stage.written(FORM, NOTE_ID)), (TYPED_CHARS, String::new()));
        assert_eq!(perform(stage, &type_note(&text)), Outcome::Verified);
        assert_eq!(stage.written(FORM, NOTE_ID), text);
        let received = stage.received();
        assert!(received.starts_with("1 klik, ") && !received.contains(" 0 ketukan"), "{received}");
        assert!(received.ends_with(": ") && stage.written(FORM, NAME_ID).is_empty(), "{received}");
    }

    fn a_card_is_dragged_to_the_other_side(stage: &Stage) {
        stage.start();
        let (from, to) = (mark(CARD, BOARD), mark(DONE, BOARD));
        let outcome = perform(stage, &Action::ScreenDrag { from, to, expect: None });
        // Tanpa tanda yang ditunggu, COSMUS tidak mengaku berhasil. Yang membuktikannya aplikasinya sendiri.
        assert_eq!(outcome, Outcome::Uncertain);
        let events = stage.ask("jurnal");
        assert!(events.ends_with(&format!("angkat {CARD} | taruh {CARD} di {DONE}")), "{events}");
    }

    fn a_button_that_changed_its_name_is_not_pressed(stage: &Stage) {
        stage.start();
        let outcome = perform_while_it_changes(stage, press(SAVE, FORM, None), ONCE_FOUND, "ganti-nama");
        assert_eq!(outcome, Outcome::NotDone(BridgeError::Moved));
        untouched(stage);
    }

    fn a_window_with_a_twin_is_not_touched(stage: &Stage) {
        stage.start();
        let outcome = perform_while_it_changes(stage, press(SAVE, FORM, None), 1, "kembaran");
        assert_eq!(outcome, Outcome::NotDone(BridgeError::Ambiguous));
        untouched(stage);
    }

    /// Tombol yang sama masih ada di jendela lain, dan tidak pernah menjadi gantinya.
    fn a_window_that_closed_is_not_replaced(stage: &Stage) {
        for at in [1, ONCE_FOUND] {
            stage.start();
            let outcome = perform_while_it_changes(stage, press(SAVE, FORM, None), at, "tutup");
            assert!(matches!(outcome, Outcome::NotDone(_)), "{outcome:?}");
            let received = stage.received();
            assert!(received.starts_with(NOTHING) && !received.contains("klik Formulir"), "{received}");
            assert!(!received.contains("klik Arsip"), "{received}");
        }
    }

    fn a_field_that_turned_secret_stays_empty(stage: &Stage) {
        for at in [1, ONCE_FOUND] {
            stage.start();
            let control = control(ControlKind::TextField, NAME_ID, FORM);
            let write = Action::SetText { control, value: "Ani".into() };
            let outcome = perform_while_it_changes(stage, write, at, "rahasia");
            assert!(matches!(outcome, Outcome::NotDone(_)), "{outcome:?}");
            assert_eq!(stage.written(FORM, NAME_ID), "");
            untouched(stage);
        }
    }

    /// Yang disetujui adalah tulisan di tempat yang terlihat saat itu.
    fn buttons_that_traded_places_are_not_clicked(stage: &Stage) {
        stage.start();
        let action = Action::ScreenPress { mark: mark(SAVE, FORM), expect: None };
        let seen: SeenElement = retried(|| stage.desktop().element(&app(), &action));
        assert_eq!((seen.matches, seen.spot.is_some()), (1, true));
        let mut world = World::of(action);
        world.asked_spot = seen.spot;
        world.element = Some(seen);
        let step = world.authorize().unwrap();
        assert_eq!(stage.ask("tukar-tempat"), "siap");
        assert_eq!(stage.desktop().perform(step, &|| true), Outcome::NotDone(BridgeError::Moved));
        untouched(stage);
    }

    fn typing_stops_once_the_focus_moved(stage: &Stage) {
        stage.start();
        let (text, has_moved) = (typed_text(), Cell::new(false));
        let step = World::of(type_note(&text)).authorize().unwrap();
        let outcome = stage.desktop().perform(step, &|| {
            if !has_moved.get() && !stage.written(FORM, NOTE_ID).is_empty() {
                has_moved.set(true);
                assert_eq!(stage.ask("pindah-fokus"), "siap");
            }
            true
        });
        assert_eq!((outcome, has_moved.get()), (Outcome::Partial, true));
        let note = stage.written(FORM, NOTE_ID);
        assert!(text.starts_with(&note) && note.len() < text.len(), "{note}");
        assert_eq!(stage.written(FORM, NAME_ID), "", "sisanya tidak masuk ke kolom lain");
    }

    fn a_program_that_quit_is_not_replaced(stage: &Stage) {
        stage.start();
        stage.stop();
        let step = World::of(press(SAVE, FORM, None)).authorize().unwrap();
        let outcome = stage.desktop().perform(step, &|| true);
        assert!(matches!(outcome, Outcome::NotDone(_)), "{outcome:?}");
    }

    fn untouched(stage: &Stage) {
        assert_eq!(stage.received(), NOTHING);
    }

    /// Persetujuannya sah, tetapi izin macOS-nya belum ada atau layarnya terkunci. Aplikasinya sendiri yang ditanya.
    fn nothing_arrives_while_it_is_not_allowed(stage: &Stage) {
        stage.start();
        let name = control(ControlKind::TextField, NAME_ID, FORM);
        let (from, to) = (mark(CARD, BOARD), mark(DONE, BOARD));
        for action in [
            Action::Focus { window: Some(ARCHIVE.into()) },
            press(SAVE, FORM, None),
            Action::SetText { control: name.clone(), value: "Ani".into() },
            Action::Read { control: name },
            Action::ScreenRead { window: Some(FORM.into()) },
            Action::ScreenPress { mark: mark(SAVE, FORM), expect: None },
            Action::ScreenDrag { from, to, expect: None },
            type_note("Kopi 40 kg"),
        ] {
            let desktop = stage.desktop();
            let outcome = desktop.perform(World::of(action.clone()).authorize().unwrap(), &|| true);
            let reasons: &[BridgeError] = if desktop.session() == OsSession::Interactive {
                &[BridgeError::PermissionMissing, BridgeError::ScreenPermissionMissing]
            } else {
                &[BridgeError::Withdrawn]
            };
            assert!(
                reasons.iter().any(|reason| outcome == Outcome::NotDone(*reason)),
                "{action:?}: {outcome:?}"
            );
        }
        assert_eq!(
            (stage.written(FORM, NAME_ID), stage.written(FORM, NOTE_ID)),
            (String::new(), String::new())
        );
        untouched(stage);
    }
}
