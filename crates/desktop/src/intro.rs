//! Perkenalan sistem: satu pembuka dan tiga babak, sebelum layar masuk yang pertama.
//!
//! Isinya hanya menjelaskan. Tidak ada data yang dibaca, tidak ada yang dikirim, dan tidak ada tombol yang menyetujui
//! sesuatu. Agen di babak pertama memakai simulasi kantor yang sama, jadi tidak pernah memanggil model.

use std::time::{Duration, Instant};

use cosmus_app_core::Part;
use cosmus_office_sim::{Motion, Office};
use gpui::{
    AnyElement, Context, Div, FocusHandle, FontWeight, KeyBinding, Rgba, Role, SharedString, Task, Window,
    actions, div, linear_color_stop, linear_gradient, prelude::*, px, relative,
};

use crate::{
    office,
    rain::{Calm, hash, rain},
    screens::window_strip,
    shell::Shell,
    theme::{self, NEON},
    widgets::{self, Control, Icon, Look, button, icon},
};

const LAST: usize = 3;
const FRAME: Duration = Duration::from_millis(33);
/// Selama babaknya baru masuk, gambarnya lebih sering supaya geserannya halus.
const SMOOTH: Duration = Duration::from_millis(16);
const ENTRY: Duration = Duration::from_millis(1900);
const ASLEEP: Duration = Duration::from_secs(1);
/// Saat gerakan dikurangi, semua yang bergerak diam pada detik ini.
const STILL: f32 = 7.;
/// Isi pill di atas hujan. GPUI hanya bisa memburamkan yang di belakang jendela, jadi pillnya dibuat lebih pekat supaya
/// tulisannya tetap terbaca.
const PILL: Rgba = Rgba { r: 0.06, g: 0.085, b: 0.068, a: 0.88 };

/// Ada di `Cargo.toml` proyek ini, kecuali SSO-AUTH yang melayani loginnya.
const BUILT_WITH: &[&str] = if cfg!(feature = "pilot") {
    &["Rust", "GPUI", "SQLCipher", "llama.cpp"]
} else {
    &["Rust", "GPUI", "SQLCipher", "llama.cpp", "SSO-AUTH"]
};
/// Urutannya sama dengan docs/06-security.md.
const GATES: [&str; 12] = [
    "Otomasi diizinkan",
    "Sesi segar",
    "Tidak terkunci",
    "Peran sesuai",
    "Rencana utuh",
    "Langkah utuh",
    "Jawaban Anda",
    "Bukti kehadiran",
    "Aplikasi cocok",
    "Kontrol cocok",
    "Satu run aktif",
    "Sekali pakai",
];
/// Gerbang yang menunggu orangnya.
const ASKS: usize = 6;
const SECRETS: [&str; 5] = [
    "Rencana kuartal pertama",
    "Harga kopi susu Rp18.000",
    "Catatan rapat hari Senin",
    "Draf balasan pelanggan",
    "Anggaran iklan bulan Mei",
];

#[cfg(target_os = "macos")]
pub(crate) const VAULT: &str = "Keychain";
#[cfg(target_os = "windows")]
pub(crate) const VAULT: &str = "Credential Manager";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) const VAULT: &str = "Secret Service";

struct Chapter {
    menu: &'static str,
    title: &'static str,
    body: &'static str,
    points: [&'static str; 3],
}

const CHAPTERS: [Chapter; LAST] = [
    Chapter {
        menu: "Kantor",
        title: "Agen Anda bekerja di kantor yang hidup",
        body: "Planner menyusun, Coder mengerjakan, QA memeriksa. Pilih agen di denah, beri tugas, lalu tinjau \
               hasilnya.",
        points: [
            "Gerak agen dihitung di perangkat, 0 token",
            "Denah dan daftar menampilkan agen yang sama",
            "XP bertambah hanya saat Anda menyetujui hasil",
        ],
    },
    Chapter {
        menu: "Persetujuan",
        title: "Tidak ada aksi tanpa jawaban Anda",
        body: if cfg!(feature = "pilot") {
            "Agen menyusun draf dan usulan. Anda membaca hasilnya, lalu memutuskan. Dua belas gerbang ini menjaga \
             tindakan di aplikasi lain, yang masih ditahan selama uji coba."
        } else {
            "Sebelum menyentuh aplikasi lain, setiap langkah melewati dua belas gerbang. Anda membaca nilai \
             persisnya, lalu memutuskan."
        },
        points: [
            "Tidak ada tombol “Setujui semua”",
            if cfg!(feature = "pilot") {
                "Agen tidak mengirim atau menerbitkan apa pun"
            } else {
                "Pengiriman ke model cloud selalu ditinjau dulu"
            },
            if cfg!(feature = "pilot") {
                "Hasil baru selesai setelah Anda menyetujuinya"
            } else if cfg!(target_os = "macos") {
                "Tekan ⌘. untuk menghentikan otomasi kapan saja"
            } else {
                "Tekan Ctrl+. untuk menghentikan otomasi kapan saja"
            },
        ],
    },
    Chapter {
        menu: "Data",
        title: "Data terkunci di perangkat Anda",
        body: if cfg!(feature = "pilot") {
            "Ruang kerja disimpan terenkripsi, dan kuncinya dijaga Keychain. Uji coba ini dibuka dengan lisensi, \
             tanpa akun."
        } else {
            "Ruang kerja disimpan terenkripsi, dan kuncinya dijaga penyimpanan kunci sistem. Masuk dengan akun \
             SSO-AUTH."
        },
        points: [
            if cfg!(feature = "pilot") {
                "Pekerjaan lokal berjalan tanpa internet"
            } else {
                "Pekerjaan lokal bisa offline sampai 7 hari"
            },
            "Model lokal berjalan di perangkat ini",
            "COSMUS terkunci sendiri saat Anda pergi",
        ],
    },
];

actions!(perkenalan, [NextChapter, PreviousChapter]);

pub fn bind_keys(cx: &mut gpui::App) {
    let context = Some("Perkenalan");
    cx.bind_keys([
        KeyBinding::new("right", NextChapter, context),
        KeyBinding::new("left", PreviousChapter, context),
    ]);
}

pub(crate) struct Intro {
    /// 0 adalah pembukanya.
    chapter: usize,
    began: Instant,
    turned: Instant,
    ticked: Instant,
    /// Sesi saat perkenalannya dibuka. Begitu sesinya berganti, perkenalannya ditutup.
    session_id: Option<String>,
    office: Office,
    next: FocusHandle,
    _ticker: Task<()>,
}

/// Waktu untuk satu gambar, dalam detik.
#[derive(Clone, Copy)]
struct Moment {
    since_began: f32,
    since_turned: f32,
    is_still: bool,
}

impl Moment {
    /// Seberapa jauh sesuatu sudah masuk, 0 sampai 1, melambat di ujungnya.
    fn entered(self, after: f32, takes: f32) -> f32 {
        ease(self.since_turned, after, takes)
    }

    /// Kedipan lembut, 0 sampai 1, satu putaran tiap dua detik.
    fn pulse(self) -> f32 {
        if self.is_still { 1. } else { 0.5 + 0.5 * (self.since_began * std::f32::consts::PI).cos() }
    }

    /// Bagian teks yang sudah diketik.
    fn typed(self, text: &str, after: f32) -> String {
        const PER_SECOND: f32 = 34.;
        text.chars().take(((self.since_turned - after).max(0.) * PER_SECOND) as usize).collect()
    }
}

fn ease(since: f32, after: f32, takes: f32) -> f32 {
    1. - (1. - ((since - after) / takes).clamp(0., 1.)).powi(3)
}

/// Ukuran yang mengikuti jendela, dari 720×560 sampai layar penuh.
#[derive(Clone, Copy)]
struct Fit {
    width: f32,
    height: f32,
    is_wide: bool,
    is_roomy: bool,
}

impl Fit {
    fn new(width: f32, height: f32) -> Self {
        Self { width, height, is_wide: width >= 1000., is_roomy: width >= 1100. && height >= 720. }
    }

    fn pick(self, small: f32, wide: f32, roomy: f32) -> f32 {
        if self.is_roomy {
            roomy
        } else if self.is_wide {
            wide
        } else {
            small
        }
    }

    fn side(self) -> f32 {
        self.pick(28., 44., 64.)
    }
}

impl Shell {
    /// Membuka perkenalan di perangkat yang belum pernah melihatnya, dan menutupnya saat terkunci atau berganti sesi.
    pub(crate) fn sync_intro(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot() else {
            self.intro = None;
            return;
        };
        let status = &snapshot.status;
        let is_over = |intro: &Intro| status.lock.is_some() || status.session_id != intro.session_id;
        let is_first = !status.state.is_live() && !snapshot.has_seen_intro && !self.was_introduced;
        if self.intro.as_ref().is_some_and(is_over) {
            self.intro = None;
        }
        if is_first && self.intro.is_none() {
            self.begin_intro(window, cx);
        }
    }

    pub(crate) fn play_intro(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.screen();
        self.begin_intro(window, cx);
        self.enter(before, false, window, cx);
        cx.notify();
    }

    fn begin_intro(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let ticker = cx.spawn_in(window, async move |this, cx| {
            while let Ok(wait) = this.read_with(cx, |shell, cx| shell.intro_wait(cx)) {
                cx.background_executor().timer(wait).await;
                if this.update_in(cx, |shell, window, cx| shell.tick_intro(window, cx)).is_err() {
                    return;
                }
            }
        });
        self.intro = Some(Intro {
            chapter: 0,
            began: now,
            turned: now,
            ticked: now,
            session_id: self.snapshot().and_then(|snapshot| snapshot.status.session_id.clone()),
            office: office::cast(),
            next: cx.focus_handle(),
            _ticker: ticker,
        });
    }

    fn intro_wait(&self, cx: &gpui::App) -> Duration {
        match &self.intro {
            Some(intro) if !self.reduces_motion() => {
                let is_entering = cx.background_executor().now() - intro.turned < ENTRY;
                if is_entering { SMOOTH } else { FRAME }
            }
            _ => ASLEEP,
        }
    }

    fn tick_intro(&mut self, window: &Window, cx: &mut Context<Self>) {
        let is_moving = window.is_visible() && !self.reduces_motion();
        let Some(intro) = &mut self.intro else { return };
        let now = cx.background_executor().now();
        let elapsed = now - intro.ticked;
        intro.ticked = now;
        if is_moving {
            intro.office.advance(elapsed.min(ASLEEP));
            cx.notify();
        }
    }

    fn turn_chapter(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(intro) = &mut self.intro else { return };
        if to > LAST {
            self.leave_intro(window, cx);
            return;
        }
        (intro.chapter, intro.turned) = (to, cx.background_executor().now());
        intro.next.focus(window, cx);
        cx.notify();
    }

    /// Selesai atau dilewati. Keduanya berarti sudah dilihat.
    pub(crate) fn leave_intro(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.screen();
        if self.intro.take().is_none() {
            return;
        }
        let is_recorded = self.snapshot().is_some_and(|snapshot| snapshot.has_seen_intro);
        if !std::mem::replace(&mut self.was_introduced, true) && !is_recorded {
            let feed = self.feed.clone();
            self.runtime.spawn_blocking(move || {
                // Bila tidak tersimpan, perkenalannya tampil sekali lagi saat COSMUS dibuka berikutnya.
                let _ = feed.app.intro_was_seen();
                feed.refresh();
            });
        }
        self.enter(before, false, window, cx);
        cx.notify();
    }

    /// Fokus awal perkenalan, supaya Enter langsung melanjutkannya.
    pub(crate) fn intro_focus(&self) -> Option<&FocusHandle> {
        self.intro.as_ref().map(|intro| &intro.next)
    }

    // Gambar

    pub(crate) fn intro_screen(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(intro) = &self.intro else { return div().into_any_element() };
        let now = cx.background_executor().now();
        let is_still = self.reduces_motion();
        let moment = if is_still {
            Moment { since_began: STILL, since_turned: 60., is_still }
        } else {
            Moment {
                since_began: (now - intro.began).as_secs_f32(),
                since_turned: (now - intro.turned).as_secs_f32(),
                is_still,
            }
        };
        let area = window.viewport_size();
        let fit = Fit::new(area.width.into(), area.height.into());
        let is_opening = intro.chapter == 0;
        // Hujannya menderas sebentar saat babaknya berganti, lalu mundur ke belakang isi.
        let surge = if is_still || is_opening { 0. } else { 1. - moment.entered(0., 1.1) };
        let (strength, calm) = if is_opening {
            let reach = [fit.pick(0.54, 0.48, 0.44), 0.46];
            (0.62 * moment.entered(0., 1.4), Calm { center: [0.5, 0.52], reach })
        } else {
            // Kolom teksnya di kiri.
            (0.26 + 0.44 * surge, Calm { center: [0.27, 0.56], reach: [0.44, 0.62] })
        };
        div()
            .id("perkenalan")
            .key_context("Perkenalan")
            .on_action(cx.listener(|shell, _: &NextChapter, window, cx| {
                // Babak terakhir hanya ditutup lewat tombolnya, supaya panah tidak mengeluarkan orang tanpa sengaja.
                let to = shell.intro.as_ref().map_or(0, |intro| intro.chapter + 1);
                shell.turn_chapter(to.min(LAST), window, cx);
            }))
            .on_action(cx.listener(|shell, _: &PreviousChapter, window, cx| {
                let to = shell.intro.as_ref().map_or(0, |intro| intro.chapter.saturating_sub(1));
                shell.turn_chapter(to, window, cx);
            }))
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(NEON.page)
            .child(sky())
            .child(rain(moment.since_began + 4., strength, Some(calm)))
            .when(surge > 0., |screen| screen.child(ripple(1. - surge, fit)))
            .child(window_strip(cx))
            .child(if is_opening {
                self.opening(intro, moment, fit, cx)
            } else {
                self.chapter(intro, moment, fit, 1. / window.scale_factor(), cx)
            })
            .child(self.intro_bar(intro, moment, fit, cx))
            .into_any_element()
    }

    fn intro_bar(&self, intro: &Intro, moment: Moment, fit: Fit, cx: &mut Context<Self>) -> Div {
        let entered = if moment.is_still { 1. } else { ease(moment.since_began, 0., 0.8) };
        let is_stopped = self.snapshot().is_some_and(|snapshot| snapshot.automation.is_stopped);
        let mark = fit.pick(20., 26., 30.);
        let brand = div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .p(px(mark * 0.36))
                    .rounded(px(theme::RADIUS_BUTTON))
                    .bg(Rgba { r: 0.02, g: 0.13, b: 0.05, a: 0.94 })
                    .border_1()
                    .border_color(neon(0.3))
                    .shadow(vec![theme::glow(NEON.focus, 0.16, 18.)])
                    .child(icon(Icon::Terminal, mark, NEON.focus)),
            )
            .child(
                div()
                    .flex()
                    .font_family(theme::MONO)
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(mark))
                    .child(widgets::text("merek", "COSMUS"))
                    .child(div().text_color(neon(0.25 + 0.75 * moment.pulse())).child("_")),
            );
        let tabs = CHAPTERS.iter().enumerate().map(|(index, chapter)| {
            let is_current = intro.chapter == index + 1;
            button(
                format!("babak-{}", index + 1),
                chapter.menu,
                Look::Plain,
                true,
                cx.listener(move |shell, _, window, cx| shell.turn_chapter(index + 1, window, cx)),
            )
            .role(Role::Tab)
            .aria_selected(is_current)
            .rounded_full()
            .text_size(px(15.))
            .text_color(if is_current { NEON.foreground } else { NEON.muted_foreground })
            .when(is_current, |tab| tab.bg(neon(0.14)))
        });
        let tabs: Vec<_> = tabs.collect();
        let skip = button(
            "lewati",
            "Lewati",
            Look::Secondary,
            true,
            cx.listener(|shell, _, window, cx| shell.leave_intro(window, cx)),
        );
        let stop = if fit.is_wide { "Hentikan otomasi" } else { "Hentikan" };
        let can_stop = !is_stopped && self.offers(Part::Apps);
        div()
            .absolute()
            .top(px(fit.pick(34., 34., 36.) - 20. * (1. - entered)))
            .left_0()
            .w_full()
            .px(px(fit.side()))
            .flex()
            .items_center()
            .justify_between()
            .opacity(entered)
            .child(brand)
            .when(fit.is_wide, |bar| {
                bar.child(
                    glass_pill()
                        .id("babak")
                        .role(Role::TabList)
                        .aria_label("Babak perkenalan")
                        .occlude()
                        .p_1()
                        .flex()
                        .gap_1()
                        .children(tabs),
                )
            })
            .child(
                div()
                    .flex()
                    .gap_3()
                    .occlude()
                    .when(can_stop, |side| side.child(self.stop_button(stop, true, cx).rounded_full()))
                    .child(pill(skip, 40., 14.)),
            )
    }

    fn opening(&self, intro: &Intro, moment: Moment, fit: Fit, cx: &mut Context<Self>) -> AnyElement {
        const LINES: [&str; 2] = ["Bangunkan", "kantor AI Anda"];
        let start = button(
            "mulai",
            "> Initialize System",
            Look::Plain,
            true,
            cx.listener(|shell, _, window, cx| shell.turn_chapter(1, window, cx)),
        )
        .aria_label("Initialize System, mulai perkenalan")
        .focused_by(&intro.next);
        let size = fit.pick(48., 64., 80.);
        let lit = moment.entered(0.6, 0.8);
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(fit.side()))
            .pt(px(fit.pick(56., 64., 72.)))
            .child(
                enter(moment.entered(0.2, 1.), 30.)
                    .id("judul")
                    .role(Role::Heading)
                    .aria_level(1)
                    .aria_label(LINES.join(" "))
                    .flex()
                    .flex_col()
                    .items_center()
                    .children(LINES.map(|line| glowing(line, size, 0.05))),
            )
            .child(
                enter(moment.entered(0.4, 1.), 30.)
                    .mt(px(fit.pick(18., 22., 28.)))
                    .max_w(px(fit.pick(540., 620., 672.)))
                    .text_center()
                    .font_family(theme::MONO)
                    .text_size(px(fit.pick(15., 17., 20.)))
                    .line_height(relative(1.6))
                    .text_color(NEON.muted_foreground)
                    .child(widgets::text(
                        "ajakan",
                        "Beri tugas, tinjau hasilnya, lalu putuskan. Agen AI bekerja dari perangkat Anda, dan tidak \
                         bertindak tanpa persetujuan.",
                    )),
            )
            .child(
                enter(lit, 14.)
                    .mt(px(fit.pick(28., 34., 44.)))
                    .occlude()
                    .child(neon_pill(start, fit.pick(52., 56., 64.), fit.pick(17., 19., 22.), lit)),
            )
            .when(fit.height >= 620., |screen| {
                let entered = moment.entered(0.8, 1.);
                screen.child(
                    div()
                        .absolute()
                        .bottom(px(fit.pick(26., 32., 44.)))
                        .left_0()
                        .w_full()
                        .flex()
                        .justify_center()
                        .opacity(entered)
                        .child(
                            div()
                                .id("dibangun")
                                .flex()
                                .items_center()
                                .gap(px(fit.pick(20., 34., 44.)))
                                .opacity(0.6)
                                .hover(|row| row.opacity(1.))
                                .text_size(px(fit.pick(13., 15., 17.)))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(Rgba { r: 0.82, g: 0.835, b: 0.86, a: 1. })
                                .child(
                                    div()
                                        .font_family(theme::MONO)
                                        .font_weight(FontWeight::NORMAL)
                                        .text_size(px(12.))
                                        .text_color(NEON.muted_foreground)
                                        .child(widgets::text("dibangun-label", "Dibangun dengan")),
                                )
                                .children(BUILT_WITH.iter().map(|name| widgets::text(name, *name))),
                        ),
                )
            })
            .into_any_element()
    }

    fn chapter(
        &self,
        intro: &Intro,
        moment: Moment,
        fit: Fit,
        pixel: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chapter = &CHAPTERS[intro.chapter - 1];
        let index = intro.chapter;
        let is_last = index == LAST;
        let gap = fit.pick(28., 40., 64.);
        let inner = (fit.width - 2. * fit.side()).min(1240.);
        // Gambarnya tidak boleh mendorong tombolnya keluar dari jendela yang pendek.
        let shown = ((inner - gap) * 0.54).min((fit.height - 210.) * 1.55);
        let told = (inner - gap - shown).min(500.);
        let kicker = format!("> 0{index} / 0{LAST} · {}", chapter.menu.to_lowercase());

        let points = chapter.points.iter().enumerate().map(|(place, point)| {
            enter(moment.entered(0.5 + 0.1 * place as f32, 0.6), 12.)
                .flex()
                .gap_3()
                .text_size(px(fit.pick(13., 14., 15.)))
                .line_height(px(fit.pick(19., 21., 23.)))
                .child(div().flex_none().font_family(theme::MONO).text_color(NEON.focus).child(">"))
                .child(div().min_w_0().child(widgets::text(point, *point)))
        });
        let back = button(
            "babak-kembali",
            "Kembali",
            Look::Secondary,
            true,
            cx.listener(move |shell, _, window, cx| shell.turn_chapter(index - 1, window, cx)),
        );
        let is_replay = intro.session_id.is_some();
        let label = match (is_last, is_replay) {
            (false, _) => "Lanjut",
            (true, false) if cfg!(feature = "pilot") => "Lanjut ke uji coba",
            (true, false) => "Masuk ke COSMUS",
            (true, true) => "Kembali ke COSMUS",
        };
        let next = button(
            "babak-lanjut",
            format!("> {label}"),
            Look::Plain,
            true,
            cx.listener(move |shell, _, window, cx| shell.turn_chapter(index + 1, window, cx)),
        )
        .aria_label(label)
        .focused_by(&intro.next);
        let steps = (1..=LAST).map(|step| {
            let is_done = step <= index;
            div()
                .w(px(if step == index { 34. } else { 16. }))
                .h(px(4.))
                .rounded_full()
                .bg(if is_done { NEON.focus } else { NEON.input })
                .when(step == index, |bar| bar.shadow(vec![theme::glow(NEON.focus, 0.5, 8.)]))
        });
        let height = fit.pick(42., 44., 48.);
        let lit = moment.entered(0.7, 0.7);
        let words = div()
            .w(px(told))
            .flex_none()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(22.))
                    .flex()
                    .font_family(theme::MONO)
                    .text_size(px(fit.pick(12., 13., 14.)))
                    .text_color(NEON.focus)
                    .child(moment.typed(&kicker, 0.))
                    .child(div().opacity(moment.pulse()).child("_")),
            )
            .child(
                enter(moment.entered(0.12, 0.8), 26.)
                    .id("judul")
                    .role(Role::Heading)
                    .aria_level(1)
                    .aria_label(chapter.title)
                    .mt_2()
                    .text_size(px(fit.pick(27., 34., 42.)))
                    .line_height(relative(1.14))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(chapter.title),
            )
            .child(
                enter(moment.entered(0.28, 0.8), 20.)
                    .mt(px(fit.pick(12., 16., 20.)))
                    .text_size(px(fit.pick(14., 15., 17.)))
                    .line_height(relative(1.55))
                    .text_color(NEON.muted_foreground)
                    .child(widgets::text("isi-babak", chapter.body)),
            )
            .child(
                div()
                    .mt(px(fit.pick(14., 18., 24.)))
                    .flex()
                    .flex_col()
                    .gap(px(fit.pick(6., 8., 10.)))
                    .children(points),
            )
            .child(
                enter(lit, 10.)
                    .mt(px(fit.pick(20., 26., 36.)))
                    .flex()
                    .items_center()
                    .gap_3()
                    .occlude()
                    .child(neon_pill(next, height, fit.pick(14., 15., 16.), lit))
                    .child(pill(back, height, fit.pick(14., 14., 15.))),
            )
            .child(div().mt(px(fit.pick(16., 22., 28.))).flex().gap_2().children(steps));

        let picture = match index {
            1 => floor(&intro.office, moment, shown, pixel),
            2 => gates(moment, shown),
            _ => vault(moment, shown),
        };
        div()
            .id("isi-perkenalan")
            .role(Role::Group)
            .aria_label(format!("Perkenalan, babak {index} dari {LAST}: {}", chapter.menu))
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(gap))
            .px(px(fit.side()))
            .pt(px(fit.pick(72., 76., 84.)))
            .child(words)
            .child(enter(moment.entered(0.2, 1.), 34.).w(px(shown)).flex_none().child(picture))
            .into_any_element()
    }
}

fn neon(alpha: f32) -> Rgba {
    Rgba { a: alpha, ..NEON.focus }
}

/// Bergeser naik sejauh `rise` sambil muncul.
fn enter(entered: f32, rise: f32) -> Div {
    div().relative().top(px((1. - entered) * rise)).opacity(entered)
}

/// Cahaya hijau gelap dari atas, dan dua bola cahaya di belakangnya.
pub(crate) fn sky() -> Div {
    let top = Rgba { r: 5. / 255., g: 21. / 255., b: 5. / 255., a: 0.8 };
    let gradient =
        linear_gradient(180., linear_color_stop(top, 0.), linear_color_stop(Rgba { a: 0., ..top }, 1.));
    let orb = |alpha| div().absolute().rounded_full().shadow(vec![theme::glow(NEON.focus, alpha, 130.)]);
    div()
        .absolute()
        .size_full()
        .child(div().absolute().top_0().w_full().h(relative(0.5)).bg(gradient))
        .child(orb(0.07).w(relative(0.45)).h(relative(0.4)).top(relative(-0.2)).left(relative(-0.1)))
        .child(orb(0.05).w(relative(0.36)).h(relative(0.36)).top(relative(0.1)).right(relative(-0.12)))
}

/// Lingkaran cahaya yang melebar dari tengah saat babaknya berganti.
fn ripple(part: f32, fit: Fit) -> Div {
    let size = 80. + part * fit.width * 1.3;
    div().absolute().size_full().flex().items_center().justify_center().child(
        div()
            .flex_none()
            .size(px(size))
            .rounded_full()
            .border_2()
            .border_color(neon(0.4 * (1. - part)))
            .shadow(vec![theme::glow(NEON.focus, 0.1 * (1. - part), 60.)]),
    )
}

/// GPUI tidak punya bayangan teks, jadi cahayanya dibuat dari salinan redup di sekeliling hurufnya. Salinannya tidak
/// punya ID, sehingga tidak ikut dibacakan.
fn glowing(line: &'static str, size: f32, alpha: f32) -> Div {
    let rings = [(0.045, 8), (0.09, 10), (0.15, 12)];
    let copies = rings.into_iter().enumerate().flat_map(|(ring, (reach, count))| {
        (0..count).map(move |step| {
            let (y, x) = (step as f32 / count as f32 * std::f32::consts::TAU).sin_cos();
            div()
                .absolute()
                .left(px(x * reach * size))
                .top(px(y * reach * size))
                .text_color(neon(alpha / (1. + ring as f32 * 0.7)))
                .child(line)
        })
    });
    div()
        .relative()
        .text_size(px(size))
        .line_height(relative(1.1))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .children(copies)
        .child(line)
}

fn glass_pill() -> Div {
    div().rounded_full().bg(PILL).border_1().border_color(NEON.input).shadow(theme::lift(16.))
}

fn pill(control: Control, height: f32, size: f32) -> Control {
    let control = control.h(px(height)).px(px(height * 0.55)).rounded_full().bg(PILL);
    control.text_size(px(size)).shadow(theme::lift(16.))
}

/// Tombol utama. Cahayanya menyala bersama kemunculannya.
fn neon_pill(control: Control, height: f32, size: f32, lit: f32) -> Control {
    let mut shadows = theme::lift(16.);
    shadows.push(theme::glow(NEON.focus, 0.24 * lit, 30.));
    control
        .h(px(height))
        .px(px(height * 0.62))
        .rounded_full()
        .bg(neon(0.07))
        .border_1()
        .border_color(neon(0.45))
        .text_color(NEON.focus)
        .font_family(theme::MONO)
        .text_size(px(size))
        .shadow(shadows)
}

/// Bingkai kaca untuk gambar tiap babak.
fn frame(name: &'static str, status: impl Into<SharedString>, about: String, inner: impl IntoElement) -> Div {
    let mut shadows = theme::lift(30.);
    shadows.push(theme::glow(NEON.focus, 0.13, 46.));
    let bar = div()
        .flex()
        .justify_between()
        .gap_3()
        .font_family(theme::MONO)
        .text_size(px(12.))
        .text_color(NEON.muted_foreground)
        .child(name)
        .child(div().text_color(NEON.focus).child(status.into()));
    div().w_full().child(
        div()
            .id("gambar-babak")
            .role(Role::Image)
            .aria_label(about)
            .w_full()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .rounded(px(theme::RADIUS_PANEL))
            .bg(NEON.card)
            .border_1()
            .border_color(NEON.border)
            .shadow(shadows)
            .child(bar)
            .child(inner),
    )
}

fn floor(office: &Office, moment: Moment, width: f32, pixel: f32) -> Div {
    let motion = if moment.is_still { Motion::Reduced } else { Motion::Full };
    let scene = office::scene(office, motion, width - 34., pixel);
    // Garis pemindai yang turun setiap lima detik.
    let sweep = (moment.since_turned / 5.).fract();
    let line = div()
        .absolute()
        .left_0()
        .w_full()
        .h(relative(0.12))
        .top(relative(sweep * 1.2 - 0.12))
        .border_b_1()
        .border_color(neon(0.45))
        .bg(linear_gradient(180., linear_color_stop(neon(0.), 0.), linear_color_stop(neon(0.09), 1.)));
    let about = "Denah kantor virtual dengan agen yang berpindah ruang".to_owned();
    let scene = scene.when(!moment.is_still, |scene| scene.child(line));
    frame("kantor-virtual", "0 token", about, scene)
}

/// Jumlah gerbang yang sudah dilewati, dan apakah sedang menunggu orangnya. Berulang setiap sembilan detik.
fn passed(seconds: f32) -> (usize, bool) {
    const EACH: f32 = 0.3;
    const WAITS: f32 = 2.8;
    let now = seconds % 9.;
    let asked = ASKS as f32 * EACH;
    if now < asked {
        ((now / EACH) as usize, false)
    } else if now < asked + WAITS {
        (ASKS, true)
    } else {
        ((ASKS + 1 + ((now - asked - WAITS) / EACH) as usize).min(GATES.len()), false)
    }
}

fn gates(moment: Moment, width: f32) -> Div {
    const GAP: f32 = 8.;
    let (done, is_asking) =
        if moment.is_still { (ASKS, true) } else { passed((moment.since_turned - 0.9).max(0.)) };
    // Di jendela sempit dua kolom, dengan nomor di sebelah namanya, supaya nama gerbangnya tidak terpotong.
    let is_narrow = width < 480.;
    let across = if is_narrow { 2. } else { 3. };
    let cell = ((width - 34. - (across - 1.) * GAP) / across).floor();
    let cells = GATES.iter().enumerate().map(|(index, name)| {
        let (is_open, is_waiting) = (index < done, is_asking && index == ASKS);
        let warm = |alpha| Rgba { a: alpha, ..NEON.warning };
        let (edge, fill, color) = match (is_open, is_waiting) {
            (true, _) => (neon(0.45), neon(0.1), NEON.foreground),
            (_, true) => (warm(0.45 + 0.5 * moment.pulse()), warm(0.12), NEON.foreground),
            _ => (NEON.input, NEON.background, NEON.muted_foreground),
        };
        div()
            .w(px(cell))
            .map(
                |cell| if is_narrow { cell.flex().gap_2().px_2().py(px(8.)) } else { cell.px_3().py(px(9.)) },
            )
            .rounded(px(theme::RADIUS_BUTTON))
            .border_1()
            .border_color(edge)
            .bg(fill)
            .text_size(px(if is_narrow { 12. } else { 13. }))
            .line_height(px(17.))
            .text_color(color)
            .child(
                div()
                    .font_family(theme::MONO)
                    .text_size(px(11.))
                    .text_color(if is_open { NEON.focus } else { NEON.muted_foreground })
                    .child(format!("{:02}", index + 1)),
            )
            .child(div().min_w_0().truncate().child(*name))
    });
    let cells = div().flex().flex_wrap().gap(px(GAP)).children(cells);
    let status = if is_asking {
        "menunggu jawaban Anda".to_owned()
    } else if done == GATES.len() {
        "dijalankan satu kali".to_owned()
    } else {
        format!("{done} dari {}", GATES.len())
    };
    let about = format!("Contoh dua belas gerbang sebelum sebuah aksi: {}", GATES.join(", "));
    frame("contoh gerbang", status, about, cells)
}

/// Bagian isi yang sudah tersandi, 0 sampai 1. Berulang setiap delapan detik.
fn sealed(seconds: f32) -> f32 {
    let now = seconds % 8.;
    if now < 6.8 { ((now - 1.6) / 1.8).clamp(0., 1.) } else { 1. - (now - 6.8) / 1.2 }
}

/// Baris yang sebagian hurufnya sudah menjadi sandi.
fn scrambled(line: &str, row: usize, sealed: f32, seconds: f32) -> (String, String) {
    const DIGITS: &[u8] = b"0123456789abcdef";
    let count = line.chars().count();
    // Setiap baris menyusul baris di atasnya.
    let part = (sealed * 1.5 - row as f32 * 0.125).clamp(0., 1.);
    let edge = (part * count as f32).round() as usize;
    let hidden = (0..edge).map(|place| {
        // Yang dekat dengan tepinya masih berubah-ubah.
        let turn = if edge - place < 5 && edge < count { (seconds * 14.) as u32 } else { 0 };
        char::from(DIGITS[hash([row as u32, place as u32, turn]) as usize % DIGITS.len()])
    });
    (hidden.collect(), line.chars().skip(edge).collect())
}

fn vault(moment: Moment, width: f32) -> Div {
    let part = if moment.is_still { 0.5 } else { sealed((moment.since_turned - 0.6).max(0.)) };
    let size = if width < 420. { 14. } else { 17. };
    let rows = SECRETS.iter().enumerate().map(|(row, line)| {
        let (hidden, open) = scrambled(line, row, part, moment.since_turned);
        div()
            .flex()
            .gap_4()
            .child(div().text_color(Rgba { a: 0.45, ..NEON.muted_foreground }).child(format!("{}", row + 1)))
            .child(
                div()
                    .flex()
                    .child(div().text_color(NEON.focus).child(hidden))
                    .child(div().text_color(NEON.foreground).child(open)),
            )
    });
    let rows = div()
        .p_4()
        .rounded(px(theme::RADIUS_BUTTON))
        .bg(NEON.background)
        .font_family(theme::MONO)
        .text_size(px(size))
        .line_height(relative(1.9))
        .whitespace_nowrap()
        .overflow_hidden()
        .children(rows);
    let key = div()
        .flex()
        .items_center()
        .gap_3()
        .text_size(px(13.))
        .text_color(NEON.muted_foreground)
        .child(icon(Icon::Lock, 18., NEON.focus))
        .child(format!("Kunci dijaga {VAULT}"));
    let status = if part >= 1. { "terenkripsi" } else { "SQLCipher" };
    let about = format!("Contoh isi ruang kerja yang berubah menjadi sandi. Kuncinya dijaga {VAULT}.");
    frame("contoh isi", status, about, div().flex().flex_col().gap_3().child(rows).child(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gates_always_stop_for_the_person() {
        let mut seen = Vec::new();
        for step in 0..900 {
            let state = passed(step as f32 / 100.);
            if seen.last() != Some(&state) {
                seen.push(state);
            }
        }
        let mut wanted: Vec<_> = (0..ASKS).map(|done| (done, false)).collect();
        wanted.push((ASKS, true));
        wanted.extend((ASKS + 1..=GATES.len()).map(|done| (done, false)));
        assert_eq!(seen, wanted);
    }

    #[test]
    fn a_sealed_line_shows_none_of_its_letters() {
        assert_eq!((sealed(0.), sealed(5.)), (0., 1.));
        for (row, line) in SECRETS.iter().enumerate() {
            let count = line.chars().count();
            assert_eq!(scrambled(line, row, 0., 1.), (String::new(), (*line).to_owned()));
            let (hidden, open) = scrambled(line, row, 1., 1.);
            assert_eq!((hidden.len(), open.as_str()), (count, ""), "{line}");
            let (hidden, open) = scrambled(line, row, 0.6, 1.);
            assert_eq!(
                hidden.chars().count() + open.chars().count(),
                count,
                "barisnya tidak berubah panjang"
            );
        }
    }

    #[test]
    fn what_enters_starts_hidden_and_ends_in_place() {
        assert_eq!((ease(0., 0.2, 1.), ease(1.2, 0.2, 1.), ease(60., 0.8, 1.)), (0., 1., 1.));
    }
}
