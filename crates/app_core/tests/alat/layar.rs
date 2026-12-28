//! Desktop tiruan. Seperti yang asli, efeknya hanya lewat `ApprovedStep`, dan setiap efek tercatat.

use std::{
    collections::BTreeMap,
    sync::{Mutex, MutexGuard, OnceLock},
    thread,
    time::Duration,
};

use cosmus_approval::{
    Action, App, ApprovedStep, Around, Control, ControlKind, Frame, Mark, SeenApp, SeenElement, Signer, Spot,
};
use cosmus_domain::automation::Platform;
use cosmus_platform_bridge::{
    BridgeError, Clarity, Desktop, FoundApp, NativeDesktop, OsSession, Outcome, Permission, is_same_file,
};

pub struct Screen {
    pub permission: Permission,
    pub session: OsSession,
    pub signer: Option<Signer>,
    pub copies: usize,
    pub is_developer_tool: bool,
    /// Nama aplikasi pertama, yang identitasnya [`editor`].
    pub editor_name: String,
    /// Label kontrol dan isinya.
    pub fields: BTreeMap<String, String>,
    pub is_secret: bool,
    pub matches: usize,
    /// Yang ditandai untuk orangnya, dan apakah tandanya masih ada.
    pub pointed: Vec<Action>,
    pub is_pointing: bool,
    pub effects: Vec<Action>,
    /// Akhir yang dilaporkan, bila bukan yang sebenarnya.
    pub end: Option<Outcome>,
    /// Efeknya terjadi, tetapi jawabannya tidak pernah datang selama ini `true`.
    pub hangs: bool,
    /// Pekerjaan yang tergantung itu berhenti karena izinnya dicabut.
    pub has_let_go: bool,
    /// Dijalankan tepat sebelum efeknya, sesudah semua gerbang.
    pub before_effect: Option<Box<dyn FnOnce() + Send>>,
    pub asked_permission: usize,
    pub screen_permission: Permission,
    pub asked_screen: usize,
    pub input_permission: Permission,
    /// Berapa kali pengenal tulisannya diuji.
    pub reader_checks: usize,
    /// Tulisan yang terlihat di jendelanya.
    pub marks: Vec<String>,
    /// Nama di daftar percakapannya.
    pub talks: Vec<String>,
    /// Letak tulisan yang ditunjuk.
    pub spot: Spot,
    /// Tempat tombolnya dan tulisan di sana.
    pub around: Around,
    /// Tombol yang ditekan Enter di jendelanya.
    pub enters: Option<String>,
    /// Pengenal tulisan milik OS sedang tidak bekerja.
    pub is_unreadable: bool,
    /// Hanya pengenal cadangannya yang bekerja.
    pub is_rough: bool,
    /// Berapa kali target sebuah langkah dicari.
    pub searches: usize,
    /// Berapa kali jendelanya dilihat untuk menyusun langkah.
    pub looks: usize,
    /// Aplikasinya menyebutkan kontrolnya lewat aksesibilitas.
    pub has_controls: bool,
    /// Aplikasi pertamanya sebuah browser.
    pub is_browser: bool,
    /// Kontrol lain yang disebutkan aplikasinya, misalnya daftar pilihan atau yang berada di sebuah situs.
    pub extra: Vec<Control>,
    /// Berapa kali aplikasi kedua, [`ledger`], terbuka.
    pub ledgers: usize,
    /// Isi jendelanya untuk rekaman. Kosong selama kolom rahasianya terlihat.
    pub picture: Option<Vec<u8>>,
    /// Berapa kali jendelanya difoto.
    pub shots: usize,
    /// Dijalankan selagi jendelanya difoto.
    pub during_shot: Option<Box<dyn FnOnce() + Send>>,
    /// Platformnya tidak punya adapter, jadi izinnya tidak akan pernah ada.
    pub has_no_adapter: bool,
}

#[derive(Default)]
pub struct FakeDesktop {
    screen: Mutex<Screen>,
    /// Bila diisi, jendelanya sungguh dilihat dan diklik. Yang tiruan tinggal nama aplikasinya.
    real: OnceLock<NativeDesktop>,
}

pub fn editor() -> App {
    App {
        platform: Platform::MacOs,
        id: "com.contoh.editor".into(),
        signer: Signer::Team("ABCDE12345".into()),
    }
}

/// Aplikasi kedua, yang belum terbuka sampai tesnya membukanya. Isinya sama dengan yang pertama.
pub fn ledger() -> App {
    App { id: "com.contoh.buku".into(), ..editor() }
}

pub fn control(kind: ControlKind, label: &str) -> Control {
    Control { kind, identifier: None, label: Some(label.into()), window: None, origin: None }
}

impl Default for Screen {
    fn default() -> Self {
        let fields = [("Isi", "isi lama"), ("Judul", ""), ("Kirim", "")];
        Self {
            permission: Permission::Granted,
            session: OsSession::Interactive,
            signer: Some(editor().signer),
            copies: 1,
            is_developer_tool: false,
            editor_name: "Editor kerja".into(),
            fields: fields.map(|(label, text)| (label.into(), text.into())).into(),
            is_secret: false,
            matches: 1,
            effects: Vec::new(),
            pointed: Vec::new(),
            is_pointing: false,
            end: None,
            hangs: false,
            has_let_go: false,
            before_effect: None,
            asked_permission: 0,
            screen_permission: Permission::Granted,
            asked_screen: 0,
            input_permission: Permission::Granted,
            reader_checks: 0,
            marks: Vec::new(),
            talks: Vec::new(),
            spot: Spot { window: 1, size: (800, 600), at: (120, 80) },
            around: Around { frame: Frame::Window, texts: vec!["Laporan".into()] },
            enters: Some("Simpan".into()),
            is_unreadable: false,
            is_rough: false,
            searches: 0,
            looks: 0,
            has_controls: true,
            is_browser: false,
            extra: Vec::new(),
            ledgers: 0,
            picture: Some(b"jendela kerja".to_vec()),
            shots: 0,
            during_shot: None,
            has_no_adapter: false,
        }
    }
}

impl Screen {
    /// Identitas aplikasi pertama.
    pub fn first(&self) -> App {
        if self.is_browser { App { id: "com.google.Chrome".into(), ..editor() } } else { editor() }
    }
}

impl FakeDesktop {
    pub fn screen(&self) -> MutexGuard<'_, Screen> {
        self.screen.lock().unwrap()
    }

    pub fn become_real(&self, desktop: NativeDesktop) {
        self.real.set(desktop).expect("baru sekali");
    }

    /// Kembali ke keadaan semula. Catatan efeknya tetap ada.
    pub fn reset(&self) {
        let mut screen = self.screen();
        let effects = std::mem::take(&mut screen.effects);
        *screen = Screen { effects, ..Screen::default() };
    }

    pub fn effects(&self) -> Vec<Action> {
        self.screen().effects.clone()
    }
}

impl Desktop for FakeDesktop {
    fn is_supported(&self) -> bool {
        !self.screen().has_no_adapter
    }

    fn permission(&self) -> Permission {
        self.real.get().map_or_else(|| self.screen().permission, Desktop::permission)
    }

    fn request_permission(&self) {
        self.screen().asked_permission += 1;
    }

    fn screen_permission(&self) -> Permission {
        self.real.get().map_or_else(|| self.screen().screen_permission, Desktop::screen_permission)
    }

    fn request_screen_permission(&self) {
        self.screen().asked_screen += 1;
    }

    fn input_permission(&self) -> Permission {
        self.real.get().map_or_else(|| self.screen().input_permission, Desktop::input_permission)
    }

    fn check_reader(&self) -> Result<Clarity, BridgeError> {
        if let Some(real) = self.real.get() {
            return real.check_reader();
        }
        let mut screen = self.screen();
        screen.reader_checks += 1;
        match (screen.is_unreadable, screen.is_rough) {
            (true, _) => Err(BridgeError::Unreadable),
            (_, true) => Ok(Clarity::ReadingOnly),
            _ => Ok(Clarity::Full),
        }
    }

    fn session(&self) -> OsSession {
        self.real.get().map_or_else(|| self.screen().session, Desktop::session)
    }

    fn running(&self) -> Vec<FoundApp> {
        let screen = self.screen();
        let first = screen.first();
        let app = |id: &str, name: &str| FoundApp {
            name: name.into(),
            app: App { id: id.into(), ..editor() },
            is_developer_tool: screen.is_developer_tool,
        };
        let mut running = vec![
            app(&first.id, &screen.editor_name),
            app("com.apple.Terminal", "Terminal"),
            app("com.contoh.aneh", "Editor\u{202E}palsu"),
        ];
        if screen.ledgers > 0 {
            running.push(app(&ledger().id, "Buku besar"));
        }
        running
    }

    fn app(&self, app: &App) -> Option<SeenApp> {
        let screen = self.screen();
        let copies = [(screen.first(), screen.copies), (ledger(), screen.ledgers)];
        let (_, copies) = copies.into_iter().find(|(known, _)| known.id == app.id)?;
        Some(SeenApp { signer: screen.signer.clone(), copies, is_developer_tool: screen.is_developer_tool })
    }

    fn point(&self, _: &App, action: &Action) -> Result<(), BridgeError> {
        let mut screen = self.screen();
        screen.pointed.push(action.clone());
        screen.is_pointing = true;
        Ok(())
    }

    fn unpoint(&self) {
        self.screen().is_pointing = false;
    }

    fn element(&self, app: &App, action: &Action) -> Option<SeenElement> {
        if let Some(real) = self.real.get() {
            return real.element(app, action);
        }
        let mut screen = self.screen();
        screen.searches += 1;
        let needed = if action.is_on_screen() { screen.screen_permission } else { screen.permission };
        if needed == Permission::Missing {
            return None;
        }
        if let Action::OpenFile { file } = action {
            return Some(SeenElement { matches: 1, can_do: is_same_file(file), ..SeenElement::default() });
        }
        // Sebuah pintasan tidak menyebutkan nama butir menunya.
        let is_shortcut = matches!(action, Action::Shortcut { .. });
        let label = if is_shortcut { Some("Simpan") } else { action.label() }.map(ToOwned::to_owned);
        let is_there = label.as_ref().is_none_or(|label| {
            if let Action::ScreenDrag { to, .. } = action {
                screen.marks.contains(label) && screen.marks.contains(&to.text)
            } else if action.is_on_screen() {
                screen.marks.contains(label)
            } else if matches!(action, Action::Menu { .. } | Action::Shortcut { .. }) {
                true
            } else {
                let is_listed = |control: &Control| Some(control) == action.control();
                screen.fields.contains_key(label) || screen.extra.iter().any(is_listed)
            }
        });
        Some(SeenElement {
            matches: if is_there { screen.matches } else { 0 },
            is_secret: screen.is_secret,
            can_do: true,
            label,
            window: Some("Laporan".into()),
            around: Some(screen.around.clone()),
            spot: action.mark().map(|_| screen.spot),
            enters: screen.enters.clone(),
            origin: action.control().and_then(|control| control.origin.clone()),
        })
    }

    fn controls(&self, app: &App) -> Result<Vec<Control>, BridgeError> {
        if let Some(real) = self.real.get() {
            return real.controls(app);
        }
        let kind = |label: &str| match label {
            "Isi" => ControlKind::TextArea,
            "Kirim" => ControlKind::Button,
            _ => ControlKind::TextField,
        };
        let screen = self.screen();
        if !screen.has_controls {
            return Err(BridgeError::TargetUnavailable);
        }
        let own = screen.fields.keys().map(|label| control(kind(label), label));
        Ok(own.chain(screen.extra.iter().cloned()).collect())
    }

    fn marks(&self, app: &App) -> Result<Vec<Mark>, BridgeError> {
        if let Some(real) = self.real.get() {
            return real.marks(app);
        }
        let mut screen = self.screen();
        screen.looks += 1;
        if screen.is_unreadable {
            return Err(BridgeError::Unreadable);
        }
        Ok(screen.marks.iter().map(|text| Mark { text: text.clone(), window: None }).collect())
    }

    fn talks(&self, app: &App) -> Result<Vec<Mark>, BridgeError> {
        if let Some(real) = self.real.get() {
            return real.talks(app);
        }
        let mut screen = self.screen();
        screen.looks += 1;
        if screen.is_unreadable {
            return Err(BridgeError::Unreadable);
        }
        Ok(screen.talks.iter().map(|text| Mark { text: text.clone(), window: None }).collect())
    }

    fn picture(&self, _: &App) -> Result<Vec<u8>, BridgeError> {
        let mut screen = self.screen();
        screen.shots += 1;
        let (picture, meanwhile) = (screen.picture.clone(), screen.during_shot.take());
        drop(screen);
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
        picture.ok_or(BridgeError::Forbidden)
    }

    fn perform(&self, step: ApprovedStep, may_go_on: &dyn Fn() -> bool) -> Outcome {
        if let Some(real) = self.real.get() {
            self.screen().effects.push(step.scope().step.action.clone());
            return real.perform(step, may_go_on);
        }
        let before = self.screen().before_effect.take();
        if let Some(before) = before {
            before();
        }
        if !may_go_on() {
            return Outcome::NotDone(BridgeError::Withdrawn);
        }
        let action = step.scope().step.action.clone();
        let mut screen = self.screen();
        if let Action::SetText { control, value } = &action {
            screen.fields.insert(control.label.clone().unwrap(), value.clone());
        }
        let read = match &action {
            Action::Read { control } => screen.fields.get(control.label.as_ref().unwrap()).cloned(),
            Action::ScreenRead { .. } => Some(screen.marks.join("\n")),
            _ => None,
        };
        screen.effects.push(action);
        let end = screen.end.clone();
        drop(screen);
        while self.screen().hangs {
            thread::sleep(Duration::from_millis(5));
            // Seperti yang asli, izinnya ditanyakan lagi sebelum tiap potongan ketikan.
            if !may_go_on() {
                self.screen().has_let_go = true;
                return Outcome::Partial;
            }
        }
        end.unwrap_or_else(|| read.map_or(Outcome::Verified, Outcome::Read))
    }
}
