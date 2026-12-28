//! Gambar tiap layar. Tidak ada keputusan di sini: semuanya dibaca dari [`Shell`].

use std::time::Duration;

use cosmus_app_core::{LockReason, OpenedWorkspace, Part, Status, WorkspaceEntry, rules::Ability};
use cosmus_presence::PresenceError;
use gpui::{
    Animation, AnimationExt, AnyElement, ClickEvent, Context, Div, FontWeight, KeyBinding, MouseButton,
    MouseDownEvent, Role, SharedString, Stateful, Window, actions, div, ease_out_quint, prelude::*, px,
};

use crate::{
    feed::{Snapshot, Unlock},
    office::{GAP, content_width, split},
    shell::{Connection, Page, Screen, Shell},
    text::{self, Notice, Tone},
    theme,
    widgets::{
        self, Control, Icon, Look, MARGIN, button, chip, fact, heading, icon, mono, muted, notice, panel,
        title,
    },
};

/// Sesudah ini layar menunggu menjelaskan kemungkinan 2FA.
const HINT_AFTER: Duration = Duration::from_secs(60);
/// Jarak bilah atas dan sidebar ke tepi jendela.
const EDGE: f32 = 10.;
const BAR: f32 = 52.;
/// Tempat bilah atas, bersama jaraknya ke tepi jendela.
pub(crate) const HEADER: f32 = EDGE + BAR;
/// Di bawah lebar jendela ini sidebar memakai ikon dengan label kecil di bawahnya.
const ROOMY: f32 = 1200.;
/// Di bawah lebar jendela ini tombol otomasi di header memakai satu kata.
const SNUG: f32 = 920.;
/// Di bawah lebar jendela ini header memakai label pendek, supaya semua tombolnya tetap terlihat.
pub(crate) const TIGHT: f32 = 1120.;
/// Tempat yang dipakai tombol persetujuan di header selama ada yang menunggu.
const APPROVALS: f32 = 180.;
/// Tempat yang dipakai tombol bicara di header.
const TALK: f32 = 110.;
/// Di bawah tinggi jendela ini menu di rail dirapatkan.
const SHORT: f32 = 680.;
/// Ruang untuk tiga tombol jendela macOS, yang berada di dalam header.
const LIGHTS: f32 = 84.;
/// Lama halaman memudar masuk.
const TURN: Duration = Duration::from_millis(180);
/// Nama akun di header. Lengkapnya ada di rincian akun.
const NAME_CHARS: usize = 24;
/// Nama ruang kerja di bawah judul. Lengkapnya ada di menunya.
const PLACE_CHARS: usize = 48;

/// Tidak ada di uji coba, yang hanya punya jadwal.
const AUTOMATION: &str = "menu-otomasi";
/// ID menu di rail, dari atas ke bawah, selama ruang kerja terbuka.
const MENUS: [&str; 10] = [
    "menu-kantor",
    "menu-agen",
    "menu-tugas",
    AUTOMATION,
    "menu-inbox",
    "menu-pengetahuan",
    "menu-riwayat",
    "menu-pemakaian",
    "menu-model",
    "menu-pengaturan",
];

/// Tempat sidebar, bersama jaraknya ke tepi jendela.
pub(crate) fn rail(window: f32) -> f32 {
    EDGE + if window < ROOMY { 94. } else { 152. }
}

actions!(cosmus, [NextField, PreviousField, Dismiss, StopAutomation, Quit]);

pub fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        KeyBinding::new("tab", NextField, None),
        KeyBinding::new("shift-tab", PreviousField, None),
        KeyBinding::new("escape", Dismiss, None),
        KeyBinding::new(shortcut!("."), StopAutomation, None),
        KeyBinding::new(shortcut!("q"), Quit, None),
    ]);
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let screen = self.screen();
        #[cfg(feature = "pilot")]
        let is_onboarding = screen == Screen::Onboarding;
        #[cfg(not(feature = "pilot"))]
        let is_onboarding = false;
        theme::apply(if screen == Screen::Intro {
            &theme::NEON
        } else if is_onboarding {
            &theme::PILOT_DARK
        } else {
            theme::palette(self.theme(), window.appearance(), self.is_glass)
        });
        self.has_lights = cfg!(target_os = "macos") && !window.is_fullscreen();
        self.width = window.viewport_size().width.into();
        self.height = window.viewport_size().height.into();
        self.before_drawing_voice();
        self.before_drawing_conversation();
        let drawn = div()
            .id("cosmus")
            .role(Role::Application)
            .aria_label("COSMUS")
            .track_focus(&self.focus)
            .on_action(cx.listener(|shell, _: &NextField, window, cx| {
                if !shell.tab_in_tour(true, window, cx) {
                    window.focus_next(cx);
                }
            }))
            .on_action(cx.listener(|shell, _: &PreviousField, window, cx| {
                if !shell.tab_in_tour(false, window, cx) {
                    window.focus_prev(cx);
                }
            }))
            .on_action(cx.listener(|shell, _: &Dismiss, window, cx| {
                if shell.has_workspace_menu {
                    shell.toggle_workspace_menu(window, cx);
                } else if shell.has_account_panel {
                    shell.toggle_account(cx);
                } else if shell.close_picker(window, cx) {
                    cx.notify();
                } else if shell.screen() == Screen::Browser {
                    shell.cancel_browser(window, cx);
                } else if shell.screen() == Screen::Intro {
                    shell.leave_intro(window, cx);
                } else if shell.tour.is_some() && !shell.screen().is_outside() {
                    shell.end_tour(Page::Office, window, cx);
                } else {
                    shell.close_sending(window, cx);
                    shell.close_consent(window, cx);
                    shell.close_control(window, cx);
                    shell.close_vigil(window, cx);
                    shell.close_mission(window, cx);
                }
            }))
            .on_action(cx.listener(|shell, _: &StopAutomation, window, cx| shell.stop_automation(window, cx)))
            .capture_any_mouse_down(cx.listener(|shell, _, _, cx| {
                shell.scroll.stay();
                shell.saw_input(cx);
            }))
            .on_mouse_move(cx.listener(|shell, _, _, cx| shell.saw_input(cx)))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(theme::wash())
            .text_color(theme::now().foreground)
            .text_size(px(14.))
            .child(match screen {
                Screen::Broken => self.broken(cx),
                Screen::Browser => self.browser(cx),
                Screen::Intro => self.intro_screen(window, cx),
                Screen::SignIn => self.sign_in_screen(cx),
                #[cfg(feature = "pilot")]
                Screen::Onboarding => self.onboarding(cx),
                #[cfg(feature = "pilot")]
                Screen::Legal => self.signed_in(cx),
                Screen::Locked => self.locked(cx),
                Screen::Guide
                | Screen::Workspace
                | Screen::Queue
                | Screen::Crew
                | Screen::History
                | Screen::Tasks
                | Screen::Workflows
                | Screen::Inbox
                | Screen::Knowledge
                | Screen::Usage
                | Screen::Models
                | Screen::Home
                | Screen::Settings => self.signed_in(cx),
            });
        self.after_drawing_voice(cx);
        self.after_drawing_conversation(cx);
        drawn
    }
}

impl Shell {
    /// Layar tanpa rail: satu kolom di tengah, dengan keterangan build di bawahnya.
    fn centered(&self, content: Div, cx: &mut Context<Self>) -> AnyElement {
        // Bila keadaannya tidak terbaca, tombolnya tetap ada.
        let is_stopped = self.snapshot().is_some_and(|snapshot| snapshot.automation.is_stopped);
        let can_stop = !is_stopped && self.offers(Part::Apps);
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p_8()
            .child(widgets::aurora())
            .child(window_strip(cx))
            .child(
                panel()
                    .p_8()
                    .w(px(504.))
                    .shadow(theme::lift(40.))
                    .child(content.w_full().flex().flex_col().gap_6())
                    .with_animation("layar", Animation::new(TURN * 2).with_easing(ease_out_quint()), slide),
            )
            .child(
                div()
                    .occlude()
                    .absolute()
                    .top_6()
                    .right_6()
                    .flex()
                    .items_center()
                    .gap_4()
                    .when(can_stop, |corner| corner.child(self.stop_button("Hentikan otomasi", true, cx)))
                    .when(self.about.is_development, |corner| corner.child(development_mark())),
            )
            .into_any_element()
    }

    /// Selalu hidup selama otomasi belum berhenti, juga saat ada pekerjaan lain yang berjalan.
    pub(crate) fn stop_button(
        &self,
        label: &'static str,
        is_enabled: bool,
        cx: &mut Context<Self>,
    ) -> Control {
        button(
            "hentikan-otomasi",
            label,
            Look::Secondary,
            is_enabled,
            cx.listener(|shell, _, window, cx| shell.stop_automation(window, cx)),
        )
        .aria_label("Hentikan otomasi")
        .h(px(36.))
    }

    fn broken(&self, cx: &mut Context<Self>) -> AnyElement {
        let message = self.reading.as_ref().err().cloned().unwrap_or_default();
        self.centered(
            div()
                .child(title("judul", "Data tidak bisa dibuka"))
                .child(notice("pesan", &Notice::new(Tone::Danger, message)))
                .child(muted("aman", "COSMUS tidak mengubah atau menghapus data Anda.")),
            cx,
        )
    }

    fn sign_in_screen(&self, cx: &mut Context<Self>) -> AnyElement {
        let is_ready = self.busy.is_none();
        let closed = self.snapshot().and_then(|snapshot| text::closed(&snapshot.status));
        let is_new = closed.is_none();
        let (connection, needs_help) = match self.connection {
            Connection::Checking => (Notice::new(Tone::Info, "Memeriksa…"), false),
            Connection::Reachable => (Notice::new(Tone::Good, "Terhubung"), false),
            Connection::Unreachable => (Notice::new(Tone::Attention, "Tidak bisa dihubungi"), true),
        };
        let help = if is_new {
            "Login pertama di perangkat ini memerlukan koneksi ke SSO-AUTH. Sesudah itu COSMUS bisa dipakai offline \
             sampai 7 hari."
        } else {
            "Masuk memerlukan koneksi ke SSO-AUTH."
        };
        self.centered(
            div()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(title("judul", "COSMUS"))
                        .child(muted("ajakan", "Masuk dengan akun yang sama seperti HRMS.")),
                )
                .children(closed.as_ref().map(|closed| notice("alasan", closed)))
                .children(self.notice.as_ref().map(|message| notice("pesan", message)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            button(
                                "masuk",
                                self.busy.unwrap_or("Masuk dengan akun SSO"),
                                Look::Primary,
                                is_ready,
                                cx.listener(|shell, _, window, cx| shell.sign_in(window, cx)),
                            )
                            .w_full(),
                        )
                        .child(
                            button(
                                "akun-lain",
                                "Pakai akun lain",
                                Look::Plain,
                                is_ready,
                                cx.listener(|shell, _, window, cx| shell.switch_account(window, cx)),
                            )
                            .w_full(),
                        ),
                )
                .child(
                    panel()
                        .shadow(Vec::new())
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(fact("server", "Server SSO", mono("server-nilai", &self.about.server)))
                        .child(fact("koneksi", "Koneksi", chip("koneksi-nilai", &connection)))
                        .child(fact("versi", "Versi", mono("versi-nilai", self.about.version)))
                        .when(needs_help, |panel| {
                            panel.child(muted("bantuan", help)).child(
                                button(
                                    "periksa",
                                    "Periksa lagi",
                                    Look::Secondary,
                                    true,
                                    cx.listener(|shell, _, _, cx| shell.probe(cx)),
                                )
                                .w_full(),
                            )
                        }),
                )
                .child(
                    button(
                        "lihat-perkenalan",
                        "Lihat perkenalan sistem",
                        Look::Plain,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.play_intro(window, cx)),
                    )
                    .w_full(),
                ),
            cx,
        )
    }

    fn browser(&self, cx: &mut Context<Self>) -> AnyElement {
        let left = self.time_left(cx);
        let headline = self.waiting.as_ref().map_or("", |waiting| waiting.headline);
        let is_account = self.waiting.as_ref().is_some_and(|waiting| waiting.is_account);
        let is_slow = is_account && cosmus_app_core::LOGIN_TIME - left >= HINT_AFTER;
        self.centered(
            div()
                .child(title("judul", "Lanjutkan di browser"))
                .child(muted("ajakan", headline))
                .child(panel().p_4().child(fact("sisa", "Sisa waktu", mono("sisa-nilai", &text::clock(left)))))
                .when(is_slow, |screen| {
                    screen.child(notice(
                        "bantuan-2fa",
                        &Notice::new(
                            Tone::Info,
                            "Bila browser berhenti di halaman akun, SSO-AUTH meminta Anda memasang verifikasi dua \
                             langkah. Selesaikan di sana, lalu tekan Buka browser lagi.",
                        ),
                    ))
                })
                .child(
                    div()
                        .flex()
                        .gap_3()
                        .child(
                            button(
                                "buka-lagi",
                                "Buka browser lagi",
                                Look::Primary,
                                true,
                                cx.listener(|shell, _, _, cx| shell.reopen_browser(cx)),
                            )
                            .flex_1(),
                        )
                        .child(
                            button(
                                "batal",
                                "Batal",
                                Look::Secondary,
                                true,
                                cx.listener(|shell, _, window, cx| shell.cancel_browser(window, cx)),
                            )
                            .flex_1(),
                        ),
                ),
            cx,
        )
    }

    fn locked(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(snapshot) = self.snapshot() else { return self.broken(cx) };
        let status = &snapshot.status;
        let automation = if snapshot.automation.is_stopped { "Berhenti" } else { "Belum berhenti" };
        let account = status.account.as_ref().map(|account| account.name.clone()).unwrap_or_default();
        let is_ready = self.busy.is_none();
        let unlock = |id, label: &'static str, look, cx: &mut Context<Self>| {
            button(
                id,
                self.busy.unwrap_or(label),
                look,
                is_ready,
                cx.listener(|shell, _, window, cx| {
                    if shell.unlock_way() == Unlock::System {
                        shell.unlock(window, cx);
                    } else {
                        shell.unlock_in_browser(window, cx);
                    }
                }),
            )
            .w_full()
        };
        let ways = div().flex().flex_col().gap_3();
        let ways = match snapshot.unlock {
            Unlock::System => ways.child(unlock("buka-kunci", "Buka kunci", Look::Primary, cx)),
            Unlock::Pin { left } => ways
                .child(self.pin.clone())
                .child(
                    button(
                        "buka-pin",
                        self.busy.unwrap_or("Buka kunci dengan PIN"),
                        Look::Primary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.submit_pin(window, cx)),
                    )
                    .w_full(),
                )
                .child(muted("sisa-pin", format!("Sisa {left} percobaan PIN.")))
                .child(unlock("buka-browser", "Buka kunci lewat browser", Look::Secondary, cx)),
            Unlock::BrowserOnly if cfg!(feature = "pilot") => ways
                .child(notice("tanpa-verifikasi", &text::presence_error(PresenceError::Unavailable)))
                .child(unlock("buka-kunci", "Coba lagi", Look::Primary, cx)),
            Unlock::BrowserOnly => ways
                .child(unlock("buka-browser", "Buka kunci lewat browser", Look::Primary, cx))
                .child(muted("perlu-koneksi", "Cara ini memerlukan koneksi ke SSO-AUTH.")),
        };
        self.centered(
            div()
                .child(div().flex().flex_col().gap_2().child(title("judul", "COSMUS terkunci")).child(muted(
                    "alasan",
                    text::lock(
                        status.lock.unwrap_or(LockReason::Started),
                        snapshot.settings.lock_after_minutes,
                    ),
                )))
                .child(
                    panel()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(fact("akun", "Akun", widgets::text("akun-nilai", account)))
                        .child(fact("sesi", "Sesi", chip("sesi-nilai", &self.session_label())))
                        .when(self.offers(Part::Apps), |facts| {
                            facts.child(fact(
                                "otomasi",
                                "Otomasi",
                                widgets::text("otomasi-nilai", automation),
                            ))
                        })
                        // Orang yang mematikan pemberitahuan juga tidak ingin jumlahnya terbaca di sini.
                        .children(
                            text::waiting(snapshot.attention.waiting)
                                .filter(|_| snapshot.settings.notifies)
                                .map(|waiting| {
                                    fact(
                                        "menunggu",
                                        "Menunggu Anda",
                                        widgets::text("menunggu-nilai", waiting),
                                    )
                                }),
                        ),
                )
                .children(self.notice.as_ref().map(|message| notice("pesan", message)))
                .child(ways.when(!cfg!(feature = "pilot"), |ways| {
                    ways.child(
                        button(
                            "ganti-akun",
                            "Ganti akun",
                            Look::Plain,
                            is_ready,
                            cx.listener(|shell, _, window, cx| shell.switch_account(window, cx)),
                        )
                        .w_full(),
                    )
                })),
            cx,
        )
    }

    fn signed_in(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(snapshot) = self.snapshot() else { return self.broken(cx) };
        let screen = self.screen();
        let page = match (&snapshot.opened, screen) {
            (_, Screen::Settings) => self.settings_page(snapshot, cx),
            #[cfg(feature = "pilot")]
            (_, Screen::Legal) => self.legal_page(cx),
            (Some(opened), Screen::Guide) => self.guide_page(snapshot, opened, cx),
            (Some(opened), Screen::Queue) => self.queue_page(opened, cx),
            (Some(opened), Screen::Crew) => self.crew_page(opened, cx),
            (Some(opened), Screen::History) => self.history_page(opened, cx),
            (Some(opened), Screen::Tasks) => self.tasks_page(opened, cx),
            (Some(opened), Screen::Workflows) => self.workflows_page(snapshot, opened, cx),
            (Some(opened), Screen::Inbox) => self.inbox_page(snapshot, opened, cx),
            (Some(opened), Screen::Knowledge) => self.knowledge_page(&opened.board, cx),
            (Some(opened), Screen::Usage) => self.usage_page(&opened.board, cx),
            (Some(_), Screen::Models) => self.models_page(snapshot, cx),
            (Some(opened), _) => self.workspace(opened, cx),
            (None, _) => self.home(snapshot, cx),
        };
        let page = div().flex_1().min_h_0().w_full().flex().flex_col().child(page);
        // Isi yang harus dibaca sebelum disetujui tidak pernah memudar atau bergeser.
        let page = if self.shown_review().is_some() {
            page.into_any_element()
        } else {
            let turn = Animation::new(TURN).with_easing(ease_out_quint());
            // Hanya memudar. Menggeser tata letaknya mengacaukan penggulir yang mengikuti fokus papan ketik.
            let fade = |page: Div, part| page.opacity(part);
            page.with_animation(("halaman", screen as usize), turn, fade).into_any_element()
        };
        let is_guided = self.guide.is_some();
        let rail = (!is_guided).then(|| self.rail(snapshot, cx));
        let back = (is_guided && screen != Screen::Guide).then(|| self.back_to_guide(cx));
        let has_automation = self.offers(cosmus_app_core::Part::Apps);
        let menus: Vec<_> = MENUS.into_iter().filter(|menu| has_automation || *menu != AUTOMATION).collect();
        let tour = self.tour_card(&menus, self.menu_row(), cx);
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .child(widgets::aurora())
            .child(self.header(snapshot, cx))
            .child(
                div().flex_1().min_h_0().flex().children(rail).child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .children(self.strip(cx))
                        .children(back)
                        // Pesan berada di luar area gulir supaya selalu terlihat. Selama rincian akun terbuka, pesannya
                        // tampil di sana.
                        .children(self.notice.as_ref().filter(|_| !self.has_account_panel).map(|message| {
                            div().flex_none().px(px(MARGIN)).pt(px(MARGIN)).child(notice("pesan", message))
                        }))
                        .children(self.reading_bar(cx))
                        .children(self.conversation_bar(cx))
                        .children(
                            snapshot.opened.as_ref().and_then(|opened| self.standing_notices(opened, cx)),
                        )
                        .child(page),
                ),
            )
            .children(tour)
            .when(self.has_account_panel, |screen| screen.child(self.account_panel(snapshot, cx)))
            .into_any_element()
    }

    /// Baris tipis di atas halaman, hanya di profil uji coba.
    #[cfg(feature = "pilot")]
    fn strip(&self, cx: &mut Context<Self>) -> Option<Div> {
        Some(self.trial_strip(cx))
    }

    #[cfg(not(feature = "pilot"))]
    fn strip(&self, _: &mut Context<Self>) -> Option<Div> {
        None
    }

    /// Siapa yang membenarkan sesinya: SSO-AUTH, atau lisensi uji coba.
    #[cfg(not(feature = "pilot"))]
    fn session_label(&self) -> Notice {
        self.snapshot()
            .map_or_else(|| Notice::new(Tone::Info, ""), |snapshot| text::session(&snapshot.status))
    }

    fn menu_height(&self) -> f32 {
        match (self.width >= ROOMY, self.height < SHORT) {
            (true, false) => 44.,
            // Sepuluh menu tetap terlihat semuanya di jendela terpendek, 560 dp.
            (true, true) => 42.,
            (false, true) => 43.,
            (false, false) => 56.,
        }
    }

    /// Jarak dari satu menu ke menu berikutnya.
    fn menu_row(&self) -> f32 {
        self.menu_height() + if self.height < SHORT { 4. } else { 8. }
    }

    fn rail(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let palette = theme::now();
        let is_open = snapshot.opened.is_some();
        let unread = snapshot.opened.as_ref().map_or(0, |opened| opened.board.inbox.unread);
        let is_roomy = self.width >= ROOMY;
        // Di jendela yang pendek semua menunya tetap terlihat tanpa menggulir.
        let is_short = self.height < SHORT;
        let height = self.menu_height();
        let toured = self.toured_menu();
        let has_automation = self.offers(cosmus_app_core::Part::Apps);
        let item = |id: &'static str, mark, label: &'static str, page, cx: &mut Context<Self>| {
            let is_within = |outer, inner| page == outer && self.page == inner;
            let is_current = self.page == page
                || (!has_automation && is_within(Page::Tasks, Page::Workflows))
                || is_within(Page::Office, Page::Queue);
            let color = if is_current { palette.focus } else { palette.muted_foreground };
            button(
                id,
                label,
                Look::Plain,
                true,
                cx.listener(move |shell, _, window, cx| shell.turn_to(page, window, cx)),
            )
            .role(Role::Tab)
            .aria_selected(is_current)
            .w_full()
            .h(px(height))
            .text_color(palette.foreground)
            // Ikonnya ditambahkan sesudah label, tetapi tampil lebih dulu.
            .map(|item| {
                if is_roomy {
                    item.px(px(10.)).flex_row_reverse().justify_start().gap(px(10.))
                } else {
                    item.px_0().flex_col_reverse().gap(px(if is_short { 1. } else { 4. })).text_size(px(11.))
                }
            })
            // Yang sedang terbuka ditandai bidangnya dan tebal hurufnya, bukan hanya warnanya.
            .when(is_current, |item| item.bg(palette.tint).font_weight(FontWeight::SEMIBOLD))
            .when(toured == Some(id), |item| item.border_2().border_color(palette.focus))
            .child(icon(mark, 20., color))
        };
        let menus = widgets::bar()
            .id("menu")
            .role(Role::TabList)
            .aria_label("Menu utama")
            .size_full()
            .rounded(px(theme::RADIUS_BAR))
            .p(px(if is_roomy { 8. } else { 5. }))
            .flex()
            .flex_col()
            .gap(px(if is_short { 4. } else { 8. }))
            .child(item("menu-kantor", Icon::Office, "Kantor", Page::Office, cx))
            .when(is_open, |rail| {
                rail.child(item("menu-agen", Icon::Agents, "Agen", Page::Crew, cx))
                    .child(item("menu-tugas", Icon::Tasks, "Tugas", Page::Tasks, cx))
                    .when(has_automation, |rail| {
                        rail.child(item(AUTOMATION, Icon::App, "Otomasi", Page::Workflows, cx))
                    })
                    .child(item("menu-inbox", Icon::Inbox, "Kotak masuk", Page::Inbox, cx).when(
                        unread > 0,
                        |item| {
                            item.aria_label(format!("Kotak masuk, {} belum dibaca", text::count(unread)))
                                .child(badge(unread))
                        },
                    ))
                    .child(item("menu-pengetahuan", Icon::Knowledge, "Pengetahuan", Page::Knowledge, cx))
                    .child(item("menu-riwayat", Icon::History, "Riwayat", Page::History, cx))
                    .child(item("menu-pemakaian", Icon::Usage, "Pemakaian", Page::Usage, cx))
                    .child(item("menu-model", Icon::Models, "Model AI", Page::Models, cx))
            })
            .child(item("menu-pengaturan", Icon::Settings, "Pengaturan", Page::Settings, cx));
        div().w(px(rail(self.width))).h_full().flex_none().pl(px(EDGE)).pt(px(EDGE)).pb(px(EDGE)).child(menus)
    }

    /// Tombol akun hanya menyebut sesinya bila ada yang perlu diketahui. Lengkapnya selalu dibacakan.
    fn account_words(&self, name: &str, status: &Notice, is_tight: bool) -> String {
        let limit = if is_tight { NAME_CHARS / 2 } else { NAME_CHARS };
        let short = if name.chars().count() > limit {
            format!("{}…", name.chars().take(limit).collect::<String>().trim_end())
        } else {
            name.to_owned()
        };
        if cfg!(not(feature = "pilot")) && status.tone == Tone::Good {
            short
        } else if is_tight {
            status.text.clone()
        } else {
            format!("{short} · {}", status.text)
        }
    }

    fn header(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.session_label();
        let name = snapshot.status.account.as_ref().map(|account| account.name.clone()).unwrap_or_default();
        let waiting = self.waiting_flows().count()
            + self.waiting_controls().count()
            + self.waiting_calls().count()
            + self.guest_requests().len();
        // Di Kantor dan di daftarnya sendiri, tiap permintaan sudah punya tombolnya.
        let is_listed = matches!(self.screen(), Screen::Guide | Screen::Workspace | Screen::Queue);
        let is_asking = waiting > 0 && !is_listed;
        // Tombol yang tidak selalu ada mengurangi tempat untuk yang lain, jadi labelnya memendek lebih awal.
        let taken =
            if is_asking { APPROVALS } else { 0. } + if self.offers_conversation() { TALK } else { 0. };
        let room = self.width - taken;
        let (is_tight, is_snug) = (room < TIGHT, room < SNUG);
        let is_stopped = snapshot.automation.is_stopped;
        let has_automation = self.offers(Part::Apps);
        // Satu tombol, sesuai keadaannya. Klik kedua dari klik ganda pada tombol berhenti jatuh di tombol ini, dan tidak
        // boleh meminta izin berjalan.
        // Selama panduan belum ada yang bisa dijalankan, jadi yang tersisa hanya menghentikan.
        let is_guided = self.guide.is_some();
        let release =
            (has_automation && is_stopped && !is_guided && self.may(Ability::ReleaseStop)).then(|| {
                button(
                    "izinkan-berjalan",
                    if is_snug { "Aktifkan" } else { "Aktifkan otomasi" },
                    Look::Secondary,
                    self.busy.is_none(),
                    cx.listener(|shell, event: &ClickEvent, window, cx| {
                        if event.click_count() < 2 {
                            shell.release_automation(window, cx);
                        }
                    }),
                )
                .aria_label("Otomasi berhenti. Aktifkan otomasi")
                .h(px(36.))
            });
        let stop = if is_snug { "Hentikan" } else { "Hentikan otomasi" };
        let stop = (has_automation && !is_stopped).then(|| self.stop_button(stop, true, cx));
        // Di jendela sempit, tombolnya sudah mengatakan apakah otomasinya berhenti.
        let automation = (has_automation && (!is_snug || release.is_none() && stop.is_none()))
            .then(|| text::automation(is_stopped, snapshot.automation.readiness));
        let full = format!("{name} · {}", status.text);
        let account = self.account_words(&name, &status, is_tight);
        let first = is_asking.then(|| self.waiting_flows().next().map(|flow| flow.id.clone()));
        let approvals = first.map(|flow| {
            let step = self.waiting_controls().next().map(|(_, step)| step.id.clone());
            let call = self.waiting_calls().next().map(|(_, call)| call.id.clone());
            let request = self.guest_requests().first().map(|request| request.id.clone());
            button(
                "persetujuan",
                format!("Persetujuan · {waiting}"),
                Look::Primary,
                self.busy.is_none(),
                cx.listener(move |shell, _, window, cx| {
                    // Satu permintaan langsung dibuka. Lebih dari satu dipilih dulu dari daftarnya.
                    match (&flow, &step, &call, &request) {
                        _ if waiting > 1 => shell.turn_to(Page::Queue, window, cx),
                        (Some(run_id), ..) => shell.open_consent(run_id.clone(), window, cx),
                        (_, Some(step), ..) => shell.open_control_step(step, window, cx),
                        (_, _, Some(call), _) => shell.open_call(call, window, cx),
                        (.., Some(request)) => shell.open_guest_request(request, window, cx),
                        (None, None, None, None) => {}
                    }
                }),
            )
            .h(px(36.))
        });
        // Permintaan yang menunggu dan tombol berhenti tetap bertulisan. Yang ikonnya sudah jelas cukup ikonnya.
        let is_crowded = is_snug && is_asking;
        let bar = widgets::bar()
            .size_full()
            .rounded(px(theme::RADIUS_BAR))
            .pl(px(if self.has_lights { LIGHTS } else { 20. }))
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(if is_tight { 8. } else { 12. }))
            // Di jendela sempit, tempatnya dipakai tombol jendela macOS.
            .when(!(is_snug && self.has_lights), |header| {
                header.child(
                    window_drag(div().id("merek-area"), cx)
                        .h_full()
                        .flex()
                        .items_center()
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(18.))
                        .text_color(theme::now().focus)
                        .child(widgets::text("merek", "COSMUS")),
                )
            })
            .when(self.about.is_development, |header| {
                header.child(if is_tight { development("Dev") } else { development_mark() })
            })
            .child(window_drag(div().id("geser-jendela"), cx).flex_1().h_full())
            .children(approvals)
            .children(automation.map(|automation| {
                div()
                    .flex_none()
                    .text_size(px(14.))
                    .text_color(theme::now().muted_foreground)
                    .child(widgets::text("otomasi", automation))
            }))
            .children(self.conversation_button(is_crowded, cx).map(|talk| talk.h(px(36.))))
            .children(release)
            .children(stop)
            .child(
                button(
                    "akun",
                    account,
                    Look::Secondary,
                    true,
                    cx.listener(|shell, _, _, cx| shell.toggle_account(cx)),
                )
                .aria_label(full)
                .aria_expanded(self.has_account_panel)
                // Titiknya ditambahkan sesudah label, tetapi tampil di depannya.
                .flex_row_reverse()
                .gap_2()
                .h(px(36.))
                .child(div().size(px(8.)).flex_none().rounded_full().bg(status.tone.color())),
            )
            .child(
                widgets::folding_button(
                    "kunci",
                    Icon::Lock,
                    "Kunci",
                    is_crowded,
                    Look::Secondary,
                    cx.listener(|shell, _, window, cx| shell.lock(window, cx)),
                )
                .h(px(36.)),
            );
        div().h(px(HEADER)).flex_none().px(px(EDGE)).pt(px(EDGE)).child(bar)
    }

    fn account_panel(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> impl IntoElement {
        let status = &snapshot.status;
        let (name, email) = status
            .account
            .as_ref()
            .map(|account| (account.name.clone(), account.email.clone().unwrap_or_default()))
            .unwrap_or_default();
        panel()
            .id("panel-akun")
            .debug_selector(|| "panel-akun".into())
            .role(Role::Group)
            .aria_label("Rincian akun")
            .occlude()
            .absolute()
            .top(px(HEADER + 8.))
            .right(px(EDGE))
            .w(px(340.))
            .p_4()
            .bg(theme::now().raised)
            .shadow(theme::lift(36.))
            .flex()
            .flex_col()
            .gap_3()
            .child(heading("akun-nama", name))
            .child(muted("akun-email", email))
            .child(chip("akun-sesi", &self.session_label()))
            .children(self.notice.as_ref().map(|message| notice("pesan", message)))
            .map(|panel| self.account_actions(panel, status, cx))
    }

    #[cfg(feature = "pilot")]
    fn account_actions(&self, panel: Stateful<Div>, _: &Status, cx: &mut Context<Self>) -> Stateful<Div> {
        panel
            .child(muted(
                "akun-rincian",
                "Peserta uji coba, tanpa akun SSO. Lisensi dan buktinya ada di Pengaturan.",
            ))
            .child(button(
                "ke-uji-coba",
                "Buka Pengaturan",
                Look::Secondary,
                self.busy.is_none(),
                cx.listener(|shell, _, window, cx| shell.turn_to(Page::Settings, window, cx)),
            ))
    }

    #[cfg(not(feature = "pilot"))]
    fn account_actions(
        &self,
        panel: Stateful<Div>,
        status: &Status,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let is_ready = self.busy.is_none();
        panel
            .child(muted("akun-rincian", text::session_detail(status)))
            .when(status.needs_sign_in, |panel| {
                panel.child(button(
                    "masuk-ulang",
                    "Masuk ulang",
                    Look::Primary,
                    is_ready,
                    cx.listener(|shell, _, window, cx| shell.sign_in(window, cx)),
                ))
            })
            .child(button(
                "verifikasi",
                self.busy.unwrap_or("Verifikasi sekarang"),
                Look::Secondary,
                is_ready,
                cx.listener(|shell, _, window, cx| shell.verify(window, cx)),
            ))
            .when(self.needs_pin(), |panel| {
                panel
                    .child(muted(
                        "pin-bantuan",
                        "Perangkat ini tidak punya verifikasi OS. PIN membuka kunci COSMUS saat offline.",
                    ))
                    .child(self.pin.clone())
                    .child(button(
                        "simpan-pin",
                        "Simpan PIN",
                        Look::Secondary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.submit_pin(window, cx)),
                    ))
            })
            .child(button(
                "keluar",
                "Keluar dari COSMUS",
                Look::Secondary,
                is_ready,
                cx.listener(|shell, _, window, cx| shell.sign_out(window, cx)),
            ))
    }

    fn home(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> AnyElement {
        let Some(tenant) = self.tenant() else {
            return self
                .scroll
                .body()
                .child(muted("tanpa-organisasi", "Tidak ada organisasi yang memberi akses."))
                .into_any_element();
        };
        let is_ready = self.busy.is_none();
        let (here, lost): (Vec<_>, Vec<_>) = snapshot
            .workspaces
            .iter()
            .filter(|entry| !entry.has_access || entry.tenant_id == tenant.id)
            .partition(|entry| entry.has_access);
        let tenants = snapshot.tenants.iter().enumerate().map(|(index, item)| {
            let (id, is_chosen) = (item.id.clone(), item.id == tenant.id);
            button(
                format!("organisasi-{index}"),
                item.name.clone(),
                if is_chosen { Look::Secondary } else { Look::Plain },
                true,
                cx.listener(move |shell, _, _, cx| shell.choose_tenant(id.clone(), cx)),
            )
            .aria_selected(is_chosen)
            .w_full()
            .justify_start()
        });
        let tenants: Vec<_> = tenants.collect();
        let is_empty = here.is_empty();
        let rows =
            here.into_iter().enumerate().map(|(index, entry)| self.row(index, entry, cx)).collect::<Vec<_>>();

        self.scroll
            .body()
            .flex()
            .gap_8()
            .child(
                div()
                    .w(px(240.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(heading("organisasi", "Organisasi").mb_2())
                    .children(tenants),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(title("judul", "Ruang kerja"))
                    .child(muted("organisasi-aktif", format!("Milik {}. Hanya akun Anda yang bisa membukanya.", tenant.name)))
                    .children(self.feed.app.sync_service().map(|service| {
                        notice("sinkronisasi", &text::sync_warning(service))
                    }))
                    .child(
                        div().flex().gap_3().child(self.title.clone()).child(button(
                            "buat",
                            self.busy.unwrap_or("Buat ruang kerja"),
                            Look::Primary,
                            is_ready,
                            cx.listener(|shell, _, window, cx| shell.create(window, cx)),
                        )),
                    )
                    .children(self.trouble_panel(cx))
                    .when(is_empty, |list| {
                        list.child(
                            panel().child(muted("kosong", "Belum ada ruang kerja di sini. Beri nama, lalu buat yang pertama.")),
                        )
                    })
                    .children(rows)
                    .when(!lost.is_empty(), |list| {
                        list.child(heading("dicabut", "Akses dicabut").mt_4())
                            .child(muted(
                                "dicabut-bantuan",
                                "Organisasinya tidak lagi memberi Anda akses. Datanya tetap tersimpan terenkripsi.",
                            ))
                            .children(lost.iter().enumerate().map(|(index, entry)| lost_row(index, entry)))
                    })
                    .child(self.restore_section(cx))
                    .child(self.find_offer(cx)),
            )
            .into_any_element()
    }

    fn row(&self, index: usize, entry: &WorkspaceEntry, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = entry.id.clone();
        let label = if entry.is_ready { "Buka" } else { "Lanjutkan pembuatan" };
        workspace_row(entry, format!("ruang-{index}")).child(
            button(
                format!("buka-{index}"),
                label,
                Look::Secondary,
                self.busy.is_none(),
                cx.listener(move |shell, _, window, cx| shell.open(id.clone(), window, cx)),
            )
            .aria_label(format!("{label} {}", entry.title)),
        )
    }

    /// Kantor di delapan dari dua belas kolom, dan antrean, monitoring, serta aktivitas di sisanya. Tiap kolom bertumpuk
    /// sendiri, jadi aktivitas tidak menunggu denahnya selesai. Di jendela sempit semuanya satu kolom, dan yang menunggu
    /// keputusan naik ke dekat header.
    fn office_grid(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Div {
        let office = self.office.as_ref().map(|office| office.panel.clone());
        let setup = self.setup_card(opened, cx);
        let column = || div().flex().flex_col().gap(px(GAP));
        match split(content_width(self.width)) {
            Some((main, side)) => {
                let (queue, watch, recent) = self.watch_cards(opened, side, cx);
                let ready = self.ready_card(opened, side, cx);
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(px(GAP))
                    .child(column().w(px(main)).flex_none().children(setup).children(office))
                    .child(
                        column()
                            .w(px(side))
                            .flex_none()
                            .child(queue)
                            .children(ready)
                            .child(watch)
                            .child(recent),
                    )
            }
            None => {
                let (queue, watch, recent) = self.watch_cards(opened, content_width(self.width), cx);
                let ready = self.ready_card(opened, content_width(self.width), cx);
                let is_waiting = self.waits_for_me(opened) > 0;
                let (above, below) = if is_waiting { (Some(queue), None) } else { (None, Some(queue)) };
                let page = column().w_full().children(above).children(setup).children(office);
                page.children(ready).children(below).child(watch).child(recent)
            }
        }
    }

    /// Nama ruang kerja dan peran penggunanya. Yang jarang dipakai ada di menunya.
    #[cfg(not(feature = "pilot"))]
    fn workspace_menu(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Div {
        let palette = theme::now();
        let place = place(&opened.title, &opened.role);
        let menu = || {
            panel()
                .id("menu-ruang-isi")
                .role(Role::Group)
                .aria_label("Menu ruang kerja")
                .occlude()
                .absolute()
                .top(px(34.))
                .left_0()
                .w(px(300.))
                .p_3()
                .bg(palette.raised)
                .shadow(theme::lift(36.))
                .flex()
                .flex_col()
                .gap_2()
                // Klik di luar hanya menutup menunya, tidak menekan yang ada di bawahnya.
                .on_mouse_down_out(cx.listener(|shell, _, window, cx| {
                    shell.toggle_workspace_menu(window, cx);
                    cx.stop_propagation();
                }))
                .child(widgets::line("ruang-nama", opened.title.clone()).font_weight(FontWeight::SEMIBOLD))
                .child(muted("milik", format!("{} · peran Anda {}", opened.tenant_name, role(&opened.role))))
                .child(
                    widgets::icon_button(
                        "tutup",
                        Icon::Close,
                        "Tutup ruang kerja",
                        Look::Secondary,
                        self.busy.is_none(),
                        cx.listener(|shell, _, window, cx| shell.close(window, cx)),
                    )
                    .focused_by(&self.menu_choice)
                    .w_full(),
                )
        };
        let trigger = button(
            "menu-ruang",
            place,
            Look::Plain,
            true,
            cx.listener(|shell, _, window, cx| shell.toggle_workspace_menu(window, cx)),
        )
        .focused_by(&self.menu_button)
        .aria_label(format!("Ruang kerja {} · {}", opened.title, office_role(&opened.role)))
        .aria_expanded(self.has_workspace_menu)
        .h(px(28.))
        .px_2()
        .gap_1()
        .text_size(px(15.))
        .text_color(palette.focus)
        .child(icon(if self.has_workspace_menu { Icon::Up } else { Icon::Down }, 16., palette.focus));
        div()
            .relative()
            .flex()
            // Tulisannya sejajar dengan judul di atasnya.
            .ml(px(-8.))
            .child(trigger)
            .when(self.has_workspace_menu, |area| area.child(gpui::deferred(menu())))
    }

    /// Uji coba hanya punya satu ruang kerja, jadi tidak ada tempat lain untuk dituju.
    #[cfg(feature = "pilot")]
    fn workspace_menu(&self, opened: &OpenedWorkspace, _: &mut Context<Self>) -> Div {
        muted("menu-ruang", place(&opened.title, &opened.role))
            .text_size(px(15.))
            .text_color(theme::now().focus)
    }

    fn workspace(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> AnyElement {
        self.scroll
            .body()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .child(
                div()
                    .child(title("judul", "Kantor").text_size(px(30.)).line_height(px(36.)))
                    .child(self.workspace_menu(opened, cx)),
            )
            .children(Self::audit_warning(&opened.board))
            .children(self.bot_warning(&opened.board, cx))
            .children(self.backup_offer(&opened.board, cx))
            .child(self.office_grid(opened, cx))
            .into_any_element()
    }
}

/// `Rencana kuartal pertama · Pemilik`, dipendekkan supaya tidak pernah lebih lebar dari jendelanya.
fn place(title: &str, role: &str) -> String {
    let title = if title.chars().count() > PLACE_CHARS {
        format!("{}…", title.chars().take(PLACE_CHARS).collect::<String>().trim_end())
    } else {
        title.to_owned()
    };
    format!("{title} · {}", office_role(role))
}

/// Peran dengan huruf besar di depannya.
fn office_role(name: &str) -> String {
    let mut letters = role(name).chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// Memudar masuk sambil naik sedikit. Saat gerakan dikurangi, GPUI langsung memakai akhirnya.
fn slide(content: Div, part: f32) -> Div {
    content.relative().top(px((1. - part) * 8.)).opacity(part)
}

/// Di macOS, menekan bagian ini memindahkan jendelanya. Jangan dipasang di bawah tombol tanpa `occlude`, karena klik
/// pada tombolnya ikut memindahkan jendela.
fn window_drag(area: Stateful<Div>, cx: &mut Context<Shell>) -> Stateful<Div> {
    if !cfg!(target_os = "macos") {
        return area;
    }
    area.on_mouse_down(
        MouseButton::Left,
        cx.listener(|_, event: &MouseDownEvent, window, _| {
            if event.click_count == 2 { window.titlebar_double_click() } else { window.start_window_move() }
        }),
    )
}

/// Pengganti bilah judul di layar tanpa header.
pub(crate) fn window_strip(cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    window_drag(div().id("geser-jendela"), cx).absolute().top_0().left_0().w_full().h(px(32.))
}

fn workspace_row(entry: &WorkspaceEntry, id: String) -> Stateful<Div> {
    let id = SharedString::from(id);
    div()
        .id(id.clone())
        .debug_selector(|| id.to_string())
        .role(Role::Group)
        .aria_label(entry.title.clone())
        .w_full()
        .px_4()
        .py_3()
        .flex()
        .items_center()
        .gap_4()
        .rounded(px(theme::RADIUS_PANEL))
        .bg(theme::now().card)
        .border_1()
        .border_color(theme::now().border)
        .shadow(theme::lift(12.))
        .child(div().flex_1().min_w_0().truncate().text_size(px(15.)).child(entry.title.clone()))
}

fn lost_row(index: usize, entry: &WorkspaceEntry) -> impl IntoElement {
    workspace_row(entry, format!("dicabut-{index}"))
        .aria_label(format!("{}, {}", entry.title, entry.tenant_name))
        .text_color(theme::now().muted_foreground)
        .child(div().flex_none().child(entry.tenant_name.clone()))
}

fn role(role: &str) -> &str {
    if role == "owner" { "pemilik" } else { role }
}

fn development_mark() -> Div {
    development("Pengembangan")
}

fn development(label: &'static str) -> Div {
    div()
        .px_2()
        .py_1()
        .rounded(px(theme::RADIUS_BUTTON))
        .border_1()
        .border_color(theme::now().warning)
        .text_size(px(12.))
        .child(widgets::text("pengembangan", label))
}

/// Jumlah di sudut sebuah menu. Labelnya sudah menyebutkannya, jadi tidak dibacakan dua kali.
fn badge(count: usize) -> Div {
    let palette = theme::now();
    let shown = if count > 99 { "99+".into() } else { count.to_string() };
    div()
        .absolute()
        .top_1()
        .right_1()
        .min_w(px(18.))
        .h(px(18.))
        .px(px(5.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(palette.primary)
        .text_color(palette.primary_foreground)
        .text_size(px(11.))
        .child(shown)
}
