//! Layar COSMUS: keadaan dan tindakannya. Gambarnya ada di `screens.rs`.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

#[cfg(not(feature = "pilot"))]
use cosmus_app_core::Revocation;
use cosmus_app_core::{
    AppError, AppService, Ask, CloudPreview, ControlPreview, DeviceSettings, LOGIN_TIME, LoginAttempt,
    MissionPreview, NewModel, NewPrice, NewService, OfficeView, Part, Theme, ToolChoice, View, VigilPreview,
    connector_act, cost::CostLimits, cost_limits_act, managing_team, new_id, whole_workspace,
};
use cosmus_presence::{Act, PresenceError, Purpose, Reason};
use gpui::{
    Context, Entity, FocusHandle, Focusable, Subscription, Task, Window, WindowAppearance,
    WindowBackgroundAppearance, prelude::*,
};
use secrecy::SecretString;
use tokio::{
    runtime::Handle,
    task::{AbortHandle, JoinHandle},
};

use crate::{
    attention::Herald,
    check_up::CheckUp,
    connections, consent,
    control::{self, StepAsk},
    conversation::Dialogue,
    costs,
    desk::Desk,
    feed::{Feed, Reading, Snapshot, System, Unlock},
    float::Float,
    flows::{self, NewGrant},
    guide::GuideDesk,
    intro::Intro,
    missions::{self, CallAsk},
    office::{Asked, Calls, OfficePanel},
    recovery::{self, Replacing, Trouble},
    removal, safekeeping, sending, services, telegram,
    text::{self, Notice, Tone},
    text_field::{Kind, Submitted, TextField},
    tour::Tour,
    vigils,
    voice::VoiceDesk,
    widgets::Scroll,
};

/// Input dicatat paling sering sekali dalam selang ini.
const INPUT_EVERY: Duration = Duration::from_secs(5);
/// Selang keterangan seperti `5 menit lalu` di Kantor diperbarui.
const CLOCK: Duration = Duration::from_secs(60);
/// Selama ESAS belum menjawab di layar masuk.
const PROBE_AGAIN: Duration = Duration::from_secs(15);
const TITLE_CHARS: usize = 160;
const PIN_CHARS: usize = 64;
const PHRASE_CHARS: usize = 256;

/// Keterangan build untuk layar masuk.
#[derive(Debug, Clone)]
pub struct About {
    pub server: String,
    pub version: &'static str,
    pub is_development: bool,
}

pub struct Services {
    pub app: Arc<AppService>,
    pub system: Arc<dyn System>,
    pub runtime: Handle,
    pub about: About,
    pub far_stop: FarStop,
    /// Pintasan **Bicara** berlaku dari aplikasi mana pun.
    pub hears_from_afar: bool,
    /// Menyembunyikan jendelanya tanpa menutup aplikasinya.
    pub put_away: fn(&mut Window, &mut gpui::App),
}

/// Cara menghentikan otomasi saat jendela COSMUS tertutup aplikasi lain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FarStop {
    MenuAndShortcut,
    /// Pintasannya sudah dipakai aplikasi lain.
    MenuOnly,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// Penyimpanan tidak bisa dibaca.
    Broken,
    Browser,
    /// Perkenalan sistem.
    Intro,
    SignIn,
    /// Langkah uji coba sebelum lisensinya aktif, dan sesudah berakhir.
    #[cfg(feature = "pilot")]
    Onboarding,
    Locked,
    /// Persiapan wajib. Menu lainnya terbuka sesudah ini selesai.
    Guide,
    Workspace,
    /// Semua yang menunggu keputusan pengguna ini.
    Queue,
    Crew,
    Tasks,
    Workflows,
    Inbox,
    Knowledge,
    History,
    Usage,
    Models,
    Home,
    Settings,
    #[cfg(feature = "pilot")]
    Legal,
}

impl Screen {
    /// Tidak ada ruang kerja yang boleh terlihat di sini.
    pub(crate) fn is_outside(self) -> bool {
        #[cfg(feature = "pilot")]
        if self == Self::Onboarding {
            return true;
        }
        matches!(self, Self::Locked | Self::SignIn | Self::Broken)
    }
}

/// Halaman yang dipilih di rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    /// Kantor dari ruang kerja yang terbuka, atau daftar ruang kerja.
    Office,
    /// Dibuka dari header dan dari Kantor, tanpa tombol sendiri di rail.
    Queue,
    /// Halaman-halaman ini hanya ada selama ruang kerja terbuka.
    Crew,
    Tasks,
    /// Otomasi. Di uji coba isinya hanya jadwal, dibuka dari Tugas tanpa tombol sendiri di rail.
    Workflows,
    Inbox,
    Knowledge,
    History,
    Usage,
    Models,
    Settings,
    /// Dibuka dari Pengaturan.
    #[cfg(feature = "pilot")]
    Legal,
}

/// Kantor milik ruang kerja yang sedang terbuka. Hilang bersama ruang kerjanya, juga saat terkunci.
pub(crate) struct OpenOffice {
    workspace_id: String,
    pub panel: Entity<OfficePanel>,
    _asked: Subscription,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Connection {
    Checking,
    Reachable,
    Unreachable,
}

/// Tujuan sebuah login di browser.
pub(crate) enum Goal {
    SignIn,
    SwitchAccount,
    Unlock,
    SetPin(SecretString),
    Export(SecretString, PathBuf),
    /// `true` bila ruang kerja yang masih ada boleh diganti.
    Restore(SecretString, PathBuf, bool),
    /// ID ruang kerja dan penggantinya.
    Replace(String, Replacing),
    /// ID ruang kerja dan nama yang diketik.
    DeleteWorkspace(String, String),
    AllowCloud,
    Connect(NewModel),
    Price(NewPrice),
    CostLimits(CostLimits),
    Send(Arc<CloudPreview>),
    Approve(Arc<Ask>),
    /// Satu sesi Kendali AI.
    Control(Arc<ControlPreview>),
    /// Satu langkah yang ditanyakan sesi itu.
    AllowStep(Arc<StepAsk>),
    /// Satu pantauan layar.
    Vigil(Arc<VigilPreview>),
    /// Connector baru.
    Service(NewService),
    /// ID connector dan alat yang boleh jalan sendiri.
    Tools(String, Vec<ToolChoice>),
    /// Satu pekerjaan dengan connector.
    Mission(Arc<MissionPreview>),
    /// Satu panggilan yang ditanyakan pekerjaan itu.
    AllowCall(Arc<CallAsk>),
    Grant(NewGrant),
    Release,
    /// ID koneksi bot.
    PairChat(String),
    /// ID pairing yang diizinkan menjawab run baca-saja.
    TrustChat(String),
    /// ID pairing yang diizinkan mengelola tim.
    ManageTeam(String),
}

pub(crate) struct Waiting {
    pub headline: &'static str,
    pub since: Instant,
    url: String,
    /// Yang ditunggu login akun COSMUS, bukan masuk ke layanan lain.
    pub is_account: bool,
    /// Melepasnya menghentikan percobaan dan menutup listener.
    _attempt: AbortOnDrop,
    _tasks: [Task<()>; 2],
}

/// Permintaan membuat ruang kerja. Mengulang isi yang sama memakai kunci yang sama, sehingga tidak menghasilkan dua.
#[derive(Clone)]
struct Creation {
    tenant: String,
    title: String,
    key: String,
}

pub(crate) struct AbortOnDrop(pub(crate) AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub struct Shell {
    pub(crate) feed: Arc<Feed>,
    pub(crate) about: About,
    pub(crate) far_stop: FarStop,
    pub(crate) hears_from_afar: bool,
    pub(crate) reading: Reading,
    pub(crate) waiting: Option<Waiting>,
    /// Pekerjaan yang sedang berjalan. Tombol lain menunggu sampai selesai.
    pub(crate) busy: Option<&'static str>,
    pub(crate) notice: Option<Notice>,
    pub(crate) connection: Connection,
    pub(crate) has_account_panel: bool,
    pub(crate) page: Page,
    pub(crate) office: Option<OpenOffice>,
    pub(crate) desk: Option<Desk>,
    pub(crate) intro: Option<Intro>,
    /// Perkenalannya sudah selesai atau dilewati sejak aplikasi dibuka.
    pub(crate) was_introduced: bool,
    pub(crate) guide: Option<GuideDesk>,
    pub(crate) tour: Option<Tour>,
    /// Persiapan dan turnya sudah selesai, atau ditinggalkan, sejak aplikasi dibuka.
    pub(crate) was_set_up: bool,
    pub(crate) leaves_guide: bool,
    pub(crate) was_toured: bool,
    /// Desktop terlihat di belakang jendela.
    pub(crate) is_glass: bool,
    /// Tombol jendela macOS berada di dalam header.
    pub(crate) has_lights: bool,
    /// Yang ingin dilihat, selama pembacaannya belum selesai.
    pub(crate) next_view: Option<View>,
    pub(crate) is_looking: bool,
    /// Ukuran jendela saat terakhir digambar.
    pub(crate) width: f32,
    pub(crate) height: f32,
    /// Monitoring di Kantor dilipat, dan aktivitas mengisi tempatnya.
    pub(crate) folds_monitor: bool,
    pub(crate) has_workspace_menu: bool,
    /// Tombol menu ruang kerja, dan pilihan pertama di dalam menunya.
    pub(crate) menu_button: FocusHandle,
    pub(crate) menu_choice: FocusHandle,
    /// Kartu persiapan disembunyikan sampai COSMUS dibuka lagi.
    pub(crate) hides_setup: bool,
    is_window_visible: bool,
    pub(crate) phrase: Entity<TextField>,
    pub(crate) phrase_again: Entity<TextField>,
    pub(crate) restore_phrase: Entity<TextField>,
    pub(crate) is_restoring: bool,
    /// Cadangan boleh mengambil tempat ruang kerja yang masih ada.
    pub(crate) is_replacing: bool,
    pub(crate) trouble: Option<Trouble>,
    pub(crate) replacing: Option<Replacing>,
    pub(crate) title: Entity<TextField>,
    pub(crate) pin: Entity<TextField>,
    #[cfg(feature = "pilot")]
    pub(crate) pilot: crate::pilot::PilotDesk,
    chosen_tenant: Option<String>,
    creation: Option<Creation>,
    pub(crate) runtime: Handle,
    pub(crate) focus: FocusHandle,
    pub(crate) scroll: Scroll,
    last_input: Option<Instant>,
    probe: Option<Task<()>>,
    pub(crate) herald: Herald,
    /// Panel di atas aplikasi lain, selama ada yang berjalan di sana.
    pub(crate) float: Option<Float>,
    pub(crate) voice: VoiceDesk,
    /// Percakapan suara yang sedang terbuka.
    pub(crate) dialogue: Option<Dialogue>,
    pub(crate) check_up: CheckUp,
    _heart: AbortOnDrop,
    _tasks: Vec<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Shell {
    pub fn new(services: Services, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Services { app, system, runtime, about, far_stop, hears_from_afar, put_away } = services;
        let feed = Arc::new(Feed::new(app, system));
        let title = cx.new(|cx| {
            TextField::new(
                "nama-ruang",
                Kind::Text,
                "Nama ruang kerja",
                "Nama ruang kerja baru",
                TITLE_CHARS,
                cx,
            )
        });
        let pin = cx.new(|cx| TextField::new("pin", Kind::Pin, "PIN", "PIN, minimal 6 angka", PIN_CHARS, cx));
        let mut phrase =
            |id, label| cx.new(|cx| TextField::new(id, Kind::Passphrase, label, label, PHRASE_CHARS, cx));
        let phrases = [
            phrase("frasa", "Frasa sandi, minimal 12 karakter"),
            phrase("frasa-ulang", "Ulangi frasa sandi"),
            phrase("frasa-pulih", "Frasa sandi cadangan"),
        ];
        let [phrase, phrase_again, restore_phrase] = phrases;
        let this = cx.weak_entity();
        // Dicegat sebelum diproses. Tombol yang punya fungsi sendiri, seperti Tab, tidak sampai ke pendengar biasa.
        let keys = cx.intercept_keystrokes(move |_, _, cx| {
            let _ = this.update(cx, |shell, cx| {
                shell.scroll.follow_focus();
                shell.saw_input(cx);
            });
        });
        let subscriptions = vec![
            keys,
            cx.subscribe_in(&title, window, |shell, _, _: &Submitted, window, cx| shell.create(window, cx)),
            cx.subscribe_in(&pin, window, |shell, _, _: &Submitted, window, cx| shell.submit_pin(window, cx)),
            cx.subscribe_in(&phrase_again, window, |shell, _, _: &Submitted, window, cx| {
                shell.make_backup(window, cx);
            }),
            cx.subscribe_in(&restore_phrase, window, |shell, _, _: &Submitted, window, cx| {
                shell.restore(window, cx);
            }),
            cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
            cx.observe_window_visibility(window, |shell, visibility, _, cx| {
                shell.is_window_visible = visibility.is_visible();
                shell.sync_load();
                cx.notify();
            }),
            cx.observe_window_activation(window, Self::sync_notices_on_return),
            // Tombol yang difokus bisa hilang dari layar. Pintasan, terutama penghentian, harus tetap bekerja.
            cx.on_focus_lost(window, |shell, window, cx| shell.focus.focus(window, cx)),
        ];

        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let stays = this.read_with(cx, |shell, _| shell.keeps_running()).unwrap_or(false);
            if stays {
                put_away(window, cx);
            }
            !stays
        });

        // Hanya membuka halaman. Tidak ada keputusan yang bisa diambil dari pemberitahuannya.
        let (this, handle) = (cx.weak_entity(), window.window_handle());
        cx.on_system_notification_response(move |response, cx| {
            let _ = handle.update(cx, |_, window, cx| {
                this.update(cx, |shell, cx| shell.follow_notice(&response, window, cx))
            });
        });

        let mut readings = feed.subscribe();
        let showing = cx.spawn_in(window, async move |this, cx| {
            while readings.changed().await.is_ok() {
                let reading = readings.borrow_and_update().clone();
                if this.update_in(cx, |shell, window, cx| shell.show(reading, window, cx)).is_err() {
                    break;
                }
            }
        });
        let watched = feed.clone();
        let heart = AbortOnDrop(runtime.spawn(watched.watch()).abort_handle());

        let aging = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(CLOCK).await;
                let aged = this.update(cx, |shell: &mut Self, cx| {
                    if shell.is_window_visible && shell.screen() == Screen::Workspace {
                        cx.notify();
                    }
                });
                if aged.is_err() {
                    return;
                }
            }
        });

        let focus = cx.focus_handle();
        focus.focus(window, cx);
        #[cfg(feature = "pilot")]
        let pilot = crate::pilot::PilotDesk::new(&feed.app, window, cx);
        let mut shell = Self {
            reading: feed.latest(),
            feed,
            about,
            far_stop,
            hears_from_afar,
            waiting: None,
            busy: None,
            notice: None,
            connection: Connection::Checking,
            has_account_panel: false,
            page: Page::Office,
            office: None,
            desk: None,
            intro: None,
            was_introduced: false,
            guide: None,
            tour: None,
            was_set_up: false,
            leaves_guide: false,
            was_toured: false,
            is_glass: false,
            has_lights: false,
            next_view: None,
            is_looking: false,
            width: 0.,
            height: 0.,
            folds_monitor: false,
            has_workspace_menu: false,
            menu_button: cx.focus_handle(),
            menu_choice: cx.focus_handle(),
            hides_setup: false,
            is_window_visible: window.is_visible(),
            phrase,
            phrase_again,
            restore_phrase,
            is_restoring: false,
            is_replacing: false,
            trouble: None,
            replacing: None,
            title,
            pin,
            #[cfg(feature = "pilot")]
            pilot,
            chosen_tenant: None,
            creation: None,
            runtime,
            focus,
            scroll: Scroll::default(),
            last_input: None,
            probe: None,
            herald: Herald::default(),
            float: None,
            voice: VoiceDesk::default(),
            dialogue: None,
            check_up: CheckUp::default(),
            _heart: heart,
            _tasks: vec![showing, aging],
            _subscriptions: subscriptions,
        };
        shell.apply_theme(cx);
        shell.fit_to_os(window, cx);
        shell.sync_intro(window, cx);
        if let Some(focus) = shell.intro_focus() {
            focus.focus(window, cx);
        }
        shell.sync_guide(cx);
        shell.sync_tour(window, cx);
        shell.sync_office(window, cx);
        shell.sync_desk(window, cx);
        shell.sync_load();
        shell.sync_shelf();
        shell.probe_if_signed_out(cx);
        shell.ask_voice(cx);
        shell
    }

    /// Pemilik perangkat meminta COSMUS tetap menyala saat jendelanya ditutup.
    fn keeps_running(&self) -> bool {
        self.snapshot().is_some_and(|snapshot| snapshot.settings.keep_running)
    }

    /// Bagian yang ditahan profil ini tidak ditawarkan di layar. Intinya menolaknya juga.
    pub(crate) fn offers(&self, part: Part) -> bool {
        self.feed.app.offers(part)
    }

    /// Keadaan yang tidak terbaca dianggap berhenti, sama seperti gerbangnya.
    pub(crate) fn is_automation_stopped(&self) -> bool {
        self.snapshot().is_none_or(|snapshot| snapshot.automation.is_stopped)
    }

    pub fn screen(&self) -> Screen {
        let Ok(snapshot) = &self.reading else { return Screen::Broken };
        if self.waiting.is_some() {
            Screen::Browser
        } else if self.intro.is_some() {
            Screen::Intro
        } else if !snapshot.status.state.is_live() {
            #[cfg(feature = "pilot")]
            return Screen::Onboarding;
            #[cfg(not(feature = "pilot"))]
            Screen::SignIn
        } else if snapshot.status.lock.is_some() {
            Screen::Locked
        } else {
            match self.page {
                // Lisensi, bukti persetujuan, dan penghapusan data peserta tetap bisa dibuka selama panduan.
                #[cfg(feature = "pilot")]
                Page::Settings => Screen::Settings,
                #[cfg(feature = "pilot")]
                Page::Legal => Screen::Legal,
                _ if self.guide.is_some() => Screen::Guide,
                #[cfg(not(feature = "pilot"))]
                Page::Settings => Screen::Settings,
                _ if snapshot.opened.is_none() => Screen::Home,
                Page::Office => Screen::Workspace,
                Page::Queue => Screen::Queue,
                Page::Crew => Screen::Crew,
                Page::History => Screen::History,
                Page::Tasks => Screen::Tasks,
                Page::Workflows => Screen::Workflows,
                Page::Inbox => Screen::Inbox,
                Page::Knowledge => Screen::Knowledge,
                Page::Usage => Screen::Usage,
                Page::Models => Screen::Models,
            }
        }
    }

    pub fn is_busy(&self) -> bool {
        self.busy.is_some() || self.is_looking
    }

    /// Nama yang sedang diketik untuk ruang kerja baru.
    pub fn draft_title(&self, cx: &gpui::App) -> String {
        self.title.read(cx).text().to_owned()
    }

    pub(crate) fn snapshot(&self) -> Option<&Snapshot> {
        self.reading.as_ref().ok()
    }

    /// Organisasi yang dipilih, atau yang pertama. Dengan satu organisasi tidak ada yang perlu dipilih.
    pub(crate) fn tenant(&self) -> Option<&cosmus_app_core::Tenant> {
        let tenants = &self.snapshot()?.tenants;
        let chosen = self.chosen_tenant.as_ref();
        chosen.and_then(|id| tenants.iter().find(|tenant| tenant.id == *id)).or_else(|| tenants.first())
    }

    pub(crate) fn show(&mut self, reading: Reading, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.screen();
        let account = |reading: &Reading| reading.as_ref().ok().and_then(|s| s.status.session_id.clone());
        let is_other_session = account(&self.reading) != account(&reading);
        let theme = self.theme();
        self.reading = reading;
        if self.theme() != theme {
            self.apply_theme(cx);
        }
        self.fit_to_os(window, cx);
        self.enter(before, is_other_session, window, cx);
        self.drop_stale_consent(window, cx);
        self.drop_stale_control(window, cx);
        self.drop_stale_vigil(window, cx);
        self.drop_stale_mission(window, cx);
        self.sync_notices(window, cx);
        self.sync_float(window, cx);
        self.sync_voice(window, cx);
        cx.notify();
    }

    fn sync_notices_on_return(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Mikrofon hanya menyala selama jendelanya di depan.
        if !window.is_window_active() {
            self.drop_talk(cx);
        } else if !self.voice.is_ready() {
            // Izinnya bisa baru dinyalakan di Pengaturan Sistem.
            self.ask_voice(cx);
        }
        // Percakapannya pindah antara bilah di jendela ini dan panel di atas aplikasi lain.
        self.sync_talk_panel(window, cx);
        self.sync_notices(window, cx);
    }

    // Tema

    pub(crate) fn theme(&self) -> Theme {
        self.snapshot().map_or(Theme::System, |snapshot| snapshot.settings.theme)
    }

    /// Bingkai jendela ikut tema. Warna isinya dipilih saat menggambar.
    fn apply_theme(&self, cx: &mut Context<Self>) {
        cx.set_window_appearance(match self.theme() {
            Theme::System => None,
            Theme::Light => Some(WindowAppearance::Light),
            Theme::Dark => Some(WindowAppearance::Dark),
        });
    }

    /// Mengikuti pengaturan transparansi dan gerakan milik OS, juga bila diubah selama COSMUS terbuka.
    fn fit_to_os(&mut self, window: &Window, cx: &mut Context<Self>) {
        cx.set_reduce_motion(self.reduces_motion());
        let Some(is_glass) = self.snapshot().map(|snapshot| snapshot.is_glass) else { return };
        if std::mem::replace(&mut self.is_glass, is_glass) != is_glass {
            window.set_background_appearance(if is_glass {
                WindowBackgroundAppearance::Blurred
            } else {
                WindowBackgroundAppearance::Opaque
            });
        }
    }

    /// Diminta OS, atau dipilih untuk ruang kerja yang terbuka.
    pub(crate) fn reduces_motion(&self) -> bool {
        self.snapshot().is_some_and(|snapshot| {
            let here = snapshot.opened.as_ref().is_some_and(|opened| opened.office.preferences.reduce_motion);
            snapshot.reduces_motion || here
        })
    }

    // Kantor

    /// Menyediakan panel untuk ruang kerja yang terbuka, dan membuangnya begitu ruang kerja itu tertutup.
    fn sync_office(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_shown = self.screen() == Screen::Workspace;
        let Some(snapshot) = self.reading.as_ref().ok().filter(|_| self.waiting.is_none()) else {
            self.office = None;
            return;
        };
        let Some(opened) = &snapshot.opened else {
            self.office = None;
            return;
        };
        if self.office.as_ref().is_none_or(|office| office.workspace_id != opened.id) {
            let panel = cx.new(|cx| OfficePanel::new(opened, window, cx));
            let asked =
                cx.subscribe_in(&panel, window, |shell, _, asked: &Asked, window, cx| match asked.clone() {
                    Asked::View(view) => {
                        let current = shell.opened().map(|opened| opened.office.preferences);
                        if let Some(current) = current {
                            shell.show_office_as(view, current.reduce_motion, window, cx);
                        }
                    }
                    Asked::Task { project_id, task_id } => shell.open_task(project_id, task_id, window, cx),
                    Asked::Start { task_id } => shell.start_from_office(&task_id, window, cx),
                    Asked::NewTask { agent_id } => shell.give_task(agent_id, window, cx),
                    Asked::Agent { agent_id } => shell.open_agent(agent_id, window, cx),
                });
            self.office = Some(OpenOffice { workspace_id: opened.id.clone(), panel, _asked: asked });
        }
        if let Some(office) = &self.office {
            let reduces = snapshot.reduces_motion;
            let calls = Calls { waiting: self.agents_waiting(opened), ready: self.agents_ready(opened) };
            office.panel.update(cx, |panel, cx| panel.sync(opened, reduces, is_shown, calls, cx));
        }
    }

    /// Beban perangkat hanya dibaca layar selama kartunya terlihat, dan selain itu lebih jarang diukur.
    fn sync_load(&self) {
        let is_shown = self.screen() == Screen::Workspace && !self.folds_monitor;
        self.feed.app.watch_load(is_shown && self.is_window_visible);
        if self.feed.show_load(is_shown) {
            let feed = self.feed.clone();
            self.runtime.spawn_blocking(move || feed.refresh());
        }
    }

    /// Selama terlipat, bebannya juga tidak diukur untuk layar ini.
    pub(crate) fn fold_monitor(&mut self, cx: &mut Context<Self>) {
        self.folds_monitor = !self.folds_monitor;
        self.sync_load();
        cx.notify();
    }

    pub(crate) fn show_office_as(
        &mut self,
        view: OfficeView,
        reduce_motion: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let work = move |app: &AppService| app.show_office_as(view, reduce_motion);
        self.act("Menyimpan pilihan…", work, |_, _, _, _| {}, window, cx);
    }

    // Pengaturan

    pub(crate) fn turn_to(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.screen();
        self.page = page;
        // Orangnya pergi ke tempat lain, misalnya dari pemberitahuan. Turnya ditawarkan lagi saat COSMUS dibuka nanti.
        self.pause_tour();
        self.enter(before, false, window, cx);
        cx.notify();
    }

    pub(crate) fn change_settings(
        &mut self,
        settings: DeviceSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let work = move |app: &AppService| app.change_device_settings(&settings);
        self.act("Menyimpan pengaturan…", work, |_, _, _, _| {}, window, cx);
    }

    /// Merapikan yang tertinggal dari layar sebelumnya, terutama saat baru terkunci atau berganti akun.
    pub(crate) fn enter(
        &mut self,
        before: Screen,
        is_other_session: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_intro(window, cx);
        if is_other_session {
            self.herald.wanted = None;
        }
        if self.screen().is_outside() {
            self.page = Page::Office;
        }
        self.turn_to_wanted();
        let is_closed = self.snapshot().is_some_and(|snapshot| snapshot.opened.is_none());
        #[cfg(feature = "pilot")]
        let is_closed = is_closed && self.page != Page::Legal;
        if is_closed && self.page != Page::Settings {
            self.page = Page::Office;
        }
        self.sync_guide(cx);
        self.sync_tour(window, cx);
        self.sync_office(window, cx);
        self.sync_desk(window, cx);
        self.sync_load();
        self.sync_shelf();
        let now = self.screen();
        if now == before && !is_other_session {
            return;
        }
        self.has_account_panel = false;
        self.has_workspace_menu = false;
        self.notice = None;
        self.scroll.to_top();
        // Yang tampil selalu baru diperiksa, dan yang sedang berjalan dibuang.
        self.check_up = CheckUp::default();
        if is_other_session || now.is_outside() {
            self.title.update(cx, |field, cx| field.clear(window, cx));
            self.creation = None;
        }
        if is_other_session {
            self.chosen_tenant = None;
        }
        if let Some(desk) = &mut self.desk {
            desk.sending = None;
            desk.asking = None;
            desk.flows.leave();
            desk.inbox.leave();
            desk.bot.leave();
            desk.crew.leave();
            desk.services.leave();
            desk.guests.leave();
            desk.phrases.leave();
        }
        #[cfg(feature = "pilot")]
        self.pilot.leave(window, cx);
        let keys = self.desk.iter().flat_map(|desk| {
            let [token, client_secret] = desk.services.secrets();
            [&desk.link.key, &desk.bot.token, token, client_secret]
        });
        for secret in
            [&self.pin, &self.phrase, &self.phrase_again, &self.restore_phrase].into_iter().chain(keys)
        {
            secret.update(cx, |field, cx| field.clear(window, cx));
        }
        (self.is_restoring, self.is_replacing) = (false, false);
        self.forget_trouble();
        if now == Screen::Locked && matches!(self.unlock_way(), Unlock::Pin { .. }) {
            self.pin.focus_handle(cx).focus(window, cx);
        } else if let Some(focus) = self.intro_focus().filter(|_| now == Screen::Intro) {
            focus.focus(window, cx);
        } else if let Some(focus) = self.tour_focus() {
            focus.focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        self.probe_if_signed_out(cx);
    }

    /// Daftar model hanya dibaca selama ada yang menampilkannya.
    pub(crate) fn sync_shelf(&self) {
        if self.feed.show_shelf(self.screen() == Screen::Models || self.guides_model()) {
            let feed = self.feed.clone();
            self.runtime.spawn_blocking(move || feed.refresh());
        }
    }

    /// Mencatat bahwa pengguna masih di depan layar.
    pub(crate) fn saw_input(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if self.last_input.is_none_or(|last| now - last >= INPUT_EVERY) {
            self.last_input = Some(now);
            self.feed.app.input();
        }
    }

    // Pekerjaan di latar

    pub(crate) fn run<T: Send + 'static>(
        &mut self,
        busy: &'static str,
        work: impl FnOnce(&Feed) -> T + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let feed = self.feed.clone();
        self.begin_work(
            busy,
            |runtime| {
                runtime.spawn_blocking(move || {
                    let result = work(&feed);
                    feed.refresh();
                    result
                })
            },
            then,
            window,
            cx,
        );
    }

    pub(crate) fn run_async<T: Send + 'static, F: Future<Output = T> + Send + 'static>(
        &mut self,
        busy: &'static str,
        work: impl FnOnce(Arc<Feed>) -> F + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let feed = self.feed.clone();
        self.begin_work(
            busy,
            |runtime| {
                runtime.spawn(async move {
                    let result = work(feed.clone()).await;
                    feed.refresh();
                    result
                })
            },
            then,
            window,
            cx,
        );
    }

    fn begin_work<T: 'static>(
        &mut self,
        busy: &'static str,
        start: impl FnOnce(&Handle) -> JoinHandle<T>,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(busy);
        self.notice = None;
        cx.notify();
        let job = start(&self.runtime);
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.busy = None;
                let latest = shell.feed.latest();
                shell.show(latest, window, cx);
                match result {
                    Ok(result) => then(shell, result, window, cx),
                    Err(_) => shell.notice = Some(text::crashed()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn note(&mut self, error: &AppError) {
        self.notice = Some(text::app_error(error));
    }

    // Koneksi pada layar masuk

    fn probe_if_signed_out(&mut self, cx: &mut Context<Self>) {
        if self.screen() == Screen::SignIn {
            self.probe(cx);
        } else {
            self.probe = None;
        }
    }

    /// Memeriksa ESAS, dan mengulanginya hanya selama belum terjawab.
    pub(crate) fn probe(&mut self, cx: &mut Context<Self>) {
        self.connection = Connection::Checking;
        cx.notify();
        let (app, runtime) = (self.feed.app.clone(), self.runtime.clone());
        self.probe = Some(cx.spawn(async move |this, cx| {
            loop {
                let app = app.clone();
                let is_reachable =
                    runtime.spawn(async move { app.is_server_reachable().await }).await.unwrap_or(false);
                let found = if is_reachable { Connection::Reachable } else { Connection::Unreachable };
                let shown = this.update(cx, |shell, cx| {
                    shell.connection = found;
                    cx.notify();
                });
                if shown.is_err() || is_reachable {
                    return;
                }
                cx.background_executor().timer(PROBE_AGAIN).await;
            }
        }));
    }

    // Login lewat browser

    pub(crate) fn sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_browser(Goal::SignIn, window, cx);
    }

    pub(crate) fn switch_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_browser(Goal::SwitchAccount, window, cx);
    }

    pub(crate) fn unlock_in_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_browser(Goal::Unlock, window, cx);
    }

    pub(crate) fn open_browser(&mut self, goal: Goal, window: &mut Window, cx: &mut Context<Self>) {
        // Uji coba tidak punya login di browser, jadi hanya verifikasi macOS yang bisa menjadi bukti kehadiran.
        if cfg!(feature = "pilot") {
            self.notice = Some(text::presence_error(PresenceError::Unavailable));
            cx.notify();
            return;
        }
        let (begin, headline) = match &goal {
            Goal::SignIn => (Begin::SignIn, "Masuk dengan akun SSO Anda di browser yang baru terbuka."),
            Goal::SwitchAccount => {
                (Begin::SwitchAccount, "Masuk dengan akun yang ingin dipakai di browser yang baru terbuka.")
            }
            Goal::Unlock => (
                Begin::Again(Purpose::UnlockApp.into()),
                "Buktikan diri Anda lagi di browser untuk membuka kunci.",
            ),
            Goal::SetPin(_) => (
                Begin::Again(Purpose::SetLockPin.into()),
                "Buktikan diri Anda lagi di browser untuk menyimpan PIN.",
            ),
            Goal::Export(..) => (
                Begin::Again(Purpose::ExportBackup.into()),
                "Buktikan diri Anda lagi di browser untuk membuat cadangan.",
            ),
            Goal::Restore(..) => (
                Begin::Again(Purpose::RestoreBackup.into()),
                "Buktikan diri Anda lagi di browser untuk memulihkan cadangan.",
            ),
            Goal::Replace(..) => (
                Begin::Again(Purpose::RestoreBackup.into()),
                "Buktikan diri Anda lagi di browser untuk mengganti isi ruang kerja.",
            ),
            Goal::DeleteWorkspace(id, _) => (
                Begin::Again(removal::act(id)),
                "Buktikan diri Anda lagi di browser untuk menghapus ruang kerja ini.",
            ),
            Goal::AllowCloud => (
                Begin::Again(whole_workspace()),
                "Buktikan diri Anda lagi di browser untuk mengizinkan model cloud.",
            ),
            Goal::Connect(new) => {
                (Begin::Again(new.act()), "Buktikan diri Anda lagi di browser untuk menghubungkan model ini.")
            }
            Goal::Price(new) => {
                (Begin::Again(new.act()), "Buktikan diri Anda lagi di browser untuk menyimpan harga ini.")
            }
            Goal::CostLimits(limits) => (
                Begin::Again(cost_limits_act(*limits)),
                "Buktikan diri Anda lagi di browser untuk menyimpan batas biaya ini.",
            ),
            Goal::Send(preview) => (
                Begin::Again(preview.act()),
                "Buktikan diri Anda lagi di browser untuk mengirim isi yang baru saja Anda baca.",
            ),
            Goal::Approve(ask) => (
                Begin::Again(consent::act(ask)),
                "Buktikan diri Anda lagi di browser untuk menyetujui yang baru saja Anda baca.",
            ),
            Goal::Control(preview) => (
                Begin::Again(preview.act()),
                "Buktikan diri Anda lagi di browser untuk memulai sesi AI yang baru saja Anda baca.",
            ),
            Goal::AllowStep(ask) => (
                Begin::Again(ask.act()),
                "Buktikan diri Anda lagi di browser untuk mengizinkan langkah yang baru saja Anda baca.",
            ),
            Goal::Vigil(preview) => (
                Begin::Again(preview.act()),
                "Buktikan diri Anda lagi di browser untuk memulai pantauan yang baru saja Anda baca.",
            ),
            Goal::Service(new) => (
                Begin::Again(new.act()),
                "Buktikan diri Anda lagi di browser untuk menghubungkan connector ini.",
            ),
            Goal::Tools(id, _) => (
                Begin::Again(connector_act(id)),
                "Buktikan diri Anda lagi di browser untuk mengizinkan alat itu jalan sendiri.",
            ),
            Goal::Mission(preview) => (
                Begin::Again(preview.act()),
                "Buktikan diri Anda lagi di browser untuk memulai pekerjaan yang baru saja Anda baca.",
            ),
            Goal::AllowCall(ask) => (
                Begin::Again(ask.act()),
                "Buktikan diri Anda lagi di browser untuk mengizinkan panggilan yang baru saja Anda baca.",
            ),
            Goal::Grant(new) => (
                Begin::Again(new.act()),
                "Buktikan diri Anda lagi di browser untuk mengizinkan aplikasi ini.",
            ),
            Goal::Release => (
                Begin::Again(Purpose::ReleaseStop.into()),
                "Buktikan diri Anda lagi di browser untuk mengizinkan otomasi berjalan lagi.",
            ),
            Goal::PairChat(id) => (
                Begin::Again(telegram::act(id)),
                "Buktikan diri Anda lagi di browser untuk memasangkan chat Telegram.",
            ),
            Goal::TrustChat(id) => (
                Begin::Again(telegram::act(id)),
                "Buktikan diri Anda lagi di browser untuk mengizinkan chat ini menjawab run baca-saja.",
            ),
            Goal::ManageTeam(id) => (
                Begin::Again(managing_team(id)),
                "Buktikan diri Anda lagi di browser untuk mengizinkan chat ini mengelola tim.",
            ),
        };
        self.run_async(
            "Menyiapkan login…",
            async move |feed: Arc<Feed>| match begin {
                Begin::SignIn => feed.app.begin_sign_in().await,
                Begin::SwitchAccount => feed.app.begin_switch_account().await,
                Begin::Again(act) => feed.app.begin_relogin(act).await,
            },
            move |shell, attempt, window, cx| match attempt {
                Ok(attempt) => shell.wait_for_browser(goal, headline, attempt, window, cx),
                Err(error) => shell.note(&error),
            },
            window,
            cx,
        );
    }

    fn wait_for_browser(
        &mut self,
        goal: Goal,
        headline: &'static str,
        attempt: LoginAttempt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let url = attempt.url().to_string();
        let feed = self.feed.clone();
        let is_leaving = matches!(goal, Goal::DeleteWorkspace(..));
        let job = self.runtime.spawn(async move {
            let result = match goal {
                Goal::SignIn | Goal::SwitchAccount => feed.app.finish_sign_in(attempt).await,
                Goal::Unlock => feed.app.unlock_with_login(attempt).await,
                Goal::Export(phrase, path) => {
                    let purpose = Purpose::ExportBackup;
                    return feed
                        .confirmed(attempt, purpose, move |feed, proof| {
                            safekeeping::export(feed, &phrase, &path, proof)
                        })
                        .await;
                }
                Goal::Restore(phrase, path, replaces) => {
                    let purpose = Purpose::RestoreBackup;
                    return feed
                        .confirmed(attempt, purpose, move |feed, proof| {
                            safekeeping::restore(feed, &phrase, &path, proof, replaces)
                        })
                        .await;
                }
                Goal::Replace(id, with) => {
                    let purpose = Purpose::RestoreBackup;
                    let work = move |feed: &Feed, proof| recovery::replace(feed, &id, &with, proof);
                    return feed.confirmed(attempt, purpose, work).await;
                }
                Goal::DeleteWorkspace(id, name) => {
                    let act = removal::act(&id);
                    let work = move |feed: &Feed, proof| removal::delete_workspace(feed, &id, &name, proof);
                    return feed.confirmed(attempt, act, work).await;
                }
                Goal::AllowCloud => {
                    return feed.confirmed(attempt, whole_workspace(), connections::allow).await;
                }
                Goal::Connect(new) => {
                    let act = new.act();
                    let work = move |feed: &Feed, proof| connections::connect(feed, &new, proof);
                    return feed.confirmed(attempt, act, work).await;
                }
                Goal::Price(new) => {
                    let act = new.act();
                    let work = move |feed: &Feed, proof| costs::set_price(feed, &new, proof);
                    return feed.confirmed(attempt, act, work).await;
                }
                Goal::CostLimits(limits) => {
                    let work = move |feed: &Feed, proof| costs::set_limits(feed, limits, proof);
                    return feed.confirmed(attempt, cost_limits_act(limits), work).await;
                }
                Goal::Send(preview) => {
                    let act = preview.act();
                    let work = move |feed: &Feed, proof| sending::deliver(feed, &preview, proof);
                    return feed.confirmed(attempt, act, work).await;
                }
                Goal::Approve(ask) => {
                    let act = consent::act(&ask);
                    let work = move |feed: &Feed, proof| consent::approve(feed, &ask, Some(proof));
                    return feed.confirmed(attempt, act, work).await;
                }
                Goal::Control(preview) => {
                    let act = preview.act();
                    let work = move |feed: &Feed, proof| control::start(feed, &preview, proof);
                    return feed.confirmed(attempt, act, work).await;
                }
                Goal::AllowStep(ask) => {
                    let act = ask.act();
                    let work = move |feed: &Feed, proof| control::allow(feed, &ask, proof);
                    return feed.confirmed(attempt, act, work).await;
                }
                Goal::Vigil(preview) => {
                    let act = preview.act();
                    let work = move |feed: &Feed, proof| vigils::start(feed, &preview, proof);
                    return feed.confirmed(attempt, act, work).await;
                }
                Goal::Service(new) => {
                    let act = new.act();
                    let work = move |feed: &Feed, proof| services::connect(feed, &new, proof);
                    return feed.confirmed(attempt, act, work).await;
                }
                Goal::Tools(id, choices) => {
                    let act = connector_act(&id);
                    let work = move |feed: &Feed, proof| services::choose(feed, &id, &choices, Some(proof));
                    return feed.confirmed(attempt, act, work).await;
                }
                Goal::Mission(preview) => {
                    let act = preview.act();
                    let work = move |feed: &Feed, proof| missions::start(feed, &preview, proof);
                    return feed.confirmed(attempt, act, work).await;
                }
                Goal::AllowCall(ask) => {
                    let act = ask.act();
                    let work = move |feed: &Feed, proof| missions::allow(feed, &ask, proof);
                    return feed.confirmed(attempt, act, work).await;
                }
                Goal::Grant(new) => {
                    let act = new.act();
                    let work = move |feed: &Feed, proof| flows::grant(feed, &new, proof);
                    return feed.confirmed(attempt, act, work).await;
                }
                Goal::Release => {
                    return feed.confirmed(attempt, Purpose::ReleaseStop, flows::release).await;
                }
                Goal::PairChat(id) => {
                    let act = telegram::act(&id);
                    let work = move |feed: &Feed, proof| telegram::pair(feed, &id, proof);
                    return feed.confirmed(attempt, act, work).await;
                }
                Goal::TrustChat(id) => {
                    let act = telegram::act(&id);
                    let work = move |feed: &Feed, proof| telegram::trust(feed, &id, proof);
                    return feed.confirmed(attempt, act, work).await;
                }
                Goal::ManageTeam(id) => {
                    let act = managing_team(&id);
                    let work = move |feed: &Feed, proof| telegram::hand_over(feed, &id, proof);
                    return feed.confirmed(attempt, act, work).await;
                }
                Goal::SetPin(pin) => {
                    return feed
                        .app
                        .set_pin_with_login(&pin, attempt)
                        .await
                        .map(|()| {
                            Some(Notice::new(
                                Tone::Good,
                                "PIN tersimpan. Pakai PIN ini saat COSMUS terkunci.",
                            ))
                        })
                        .map_err(text::pin_error);
                }
            };
            feed.refresh();
            result.map(|()| None).map_err(|error| text::app_error(&error))
        });
        self.await_browser((url, headline), (true, is_leaving), job, window, cx);
    }

    /// Membuka alamatnya, lalu menunggu `job` yang selesai sesudah browser kembali. Meninggalkan layarnya menghentikan
    /// percobaannya.
    pub(crate) fn await_browser(
        &mut self,
        (url, headline): (String, &'static str),
        (is_account, is_leaving): (bool, bool),
        job: JoinHandle<Result<Option<Notice>, Notice>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.open_url(&url);
        let abort = AbortOnDrop(job.abort_handle());
        let finishing = cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.leave_browser(window, cx);
                if is_leaving && matches!(result, Ok(Ok(_))) {
                    shell.turn_to(Page::Office, window, cx);
                }
                shell.notice = match result {
                    Ok(Ok(notice)) => notice,
                    Ok(Err(notice)) => Some(notice),
                    Err(_) => Some(text::crashed()),
                };
                cx.activate(true);
            });
        });
        let ticking = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        let before = self.screen();
        self.waiting = Some(Waiting {
            headline,
            since: cx.background_executor().now(),
            url,
            is_account,
            _attempt: abort,
            _tasks: [finishing, ticking],
        });
        self.enter(before, false, window, cx);
    }

    /// Alamat yang sama, karena percobaannya masih berjalan.
    pub(crate) fn reopen_browser(&self, cx: &mut Context<Self>) {
        if let Some(waiting) = &self.waiting {
            cx.open_url(&waiting.url);
        }
    }

    pub(crate) fn cancel_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_browser(window, cx);
    }

    fn leave_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.screen();
        self.waiting = None;
        self.reading = self.feed.latest();
        self.enter(before, false, window, cx);
        cx.notify();
    }

    // Kunci

    pub(crate) fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let work = |feed: &Feed| {
            let reason = Reason::new("membuka kunci aplikasi").map_err(text::presence_error)?;
            let proof =
                feed.system.confirm(Purpose::UnlockApp.into(), &reason).map_err(text::presence_error)?;
            feed.app.unlock(proof).map_err(|error| text::app_error(&error))?;
            // Uji coba punya satu ruang kerja, jadi tidak ada yang perlu dipilih.
            #[cfg(feature = "pilot")]
            feed.app.enter_office().map_err(|error| text::app_error(&error))?;
            Ok(())
        };
        self.run("Menunggu verifikasi…", work, |shell, result, _, _| shell.notice = result.err(), window, cx);
    }

    /// Kolom PIN dipakai untuk membuka kunci, dan di rincian akun untuk membuat PIN.
    pub(crate) fn submit_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let pin = self.pin.update(cx, |field, cx| field.take_secret(window, cx));
        if self.screen() == Screen::Locked {
            let work = move |feed: &Feed| feed.app.unlock_with_pin(&pin).map_err(text::pin_error);
            self.run("Memeriksa PIN…", work, |shell, result, _, _| shell.notice = result.err(), window, cx);
        } else if cosmus_app_core::is_valid_pin(&pin) {
            self.open_browser(Goal::SetPin(pin), window, cx);
        } else {
            self.notice = Some(text::pin_error(cosmus_app_core::PinError::Invalid));
            cx.notify();
        }
    }

    pub(crate) fn lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Langsung di sini, tanpa menunggu pekerjaan lain selesai.
        self.feed.app.lock();
        self.feed.refresh();
        let latest = self.feed.latest();
        self.notice = None;
        self.show(latest, window, cx);
    }

    // Akun

    /// Fokus masuk ke menunya saat dibuka, dan kembali ke tombolnya saat ditutup.
    pub(crate) fn toggle_workspace_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.has_workspace_menu = !self.has_workspace_menu;
        let next = if self.has_workspace_menu { &self.menu_choice } else { &self.menu_button };
        next.clone().focus(window, cx);
        cx.notify();
    }

    pub(crate) fn toggle_account(&mut self, cx: &mut Context<Self>) {
        self.has_account_panel = !self.has_account_panel;
        cx.notify();
    }

    pub(crate) fn needs_pin(&self) -> bool {
        !self.feed.system.can_confirm()
    }

    #[cfg(not(feature = "pilot"))]
    pub(crate) fn verify(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let work = async |feed: Arc<Feed>| feed.app.verify().await;
        let then = |shell: &mut Self, result: Result<_, AppError>, _: &mut Window, _: &mut Context<Self>| {
            if let Err(error) = result {
                shell.note(&error);
            }
        };
        self.run_async("Memeriksa ke SSO-AUTH…", work, then, window, cx);
    }

    #[cfg(not(feature = "pilot"))]
    pub(crate) fn sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let work = async |feed: Arc<Feed>| feed.app.sign_out().await;
        let then = |shell: &mut Self, result, _: &mut Window, _: &mut Context<Self>| match result {
            Ok(Revocation::Done) => {}
            Ok(Revocation::Queued) => {
                shell.notice = Some(Notice::new(
                    Tone::Info,
                    "Token perangkat ini dicabut di SSO-AUTH begitu koneksi kembali.",
                ));
            }
            Err(error) => shell.note(&error),
        };
        self.run_async("Keluar…", work, then, window, cx);
    }

    // Ruang kerja

    pub(crate) fn choose_tenant(&mut self, id: String, cx: &mut Context<Self>) {
        self.chosen_tenant = Some(id);
        self.notice = None;
        cx.notify();
    }

    pub(crate) fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tenant) = self.tenant().map(|tenant| tenant.id.clone()) else { return };
        let title = self.draft_title(cx);
        let same = self.creation.take().filter(|last| last.tenant == tenant && last.title == title);
        let creation = same.unwrap_or_else(|| Creation { tenant, title, key: new_id() });
        self.creation = Some(creation.clone());
        let work = move |feed: &Feed| {
            let id = feed.app.create_workspace(&creation.tenant, &creation.title, &creation.key)?;
            feed.app.open_workspace(&id)
        };
        let then =
            |shell: &mut Self, result: Result<_, AppError>, window: &mut Window, cx: &mut Context<Self>| {
                match result {
                    Ok(_) => {
                        shell.creation = None;
                        shell.title.update(cx, |field, cx| field.clear(window, cx));
                    }
                    Err(error) => shell.note(&error),
                }
            };
        self.run("Membuat ruang kerja…", work, then, window, cx);
    }

    #[cfg(not(feature = "pilot"))]
    pub(crate) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run("Menutup ruang kerja…", |feed| feed.app.close_workspace(), |_, (), _, _| {}, window, cx);
    }

    pub(crate) fn time_left(&self, cx: &Context<Self>) -> Duration {
        self.waiting.as_ref().map_or(Duration::ZERO, |waiting| {
            LOGIN_TIME.saturating_sub(cx.background_executor().now() - waiting.since)
        })
    }

    pub(crate) fn unlock_way(&self) -> Unlock {
        self.snapshot().map_or(Unlock::BrowserOnly, |snapshot| snapshot.unlock)
    }
}

/// Cara memulai login untuk sebuah [`Goal`].
enum Begin {
    SignIn,
    SwitchAccount,
    Again(Act),
}
