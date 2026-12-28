//! Persiapan wajib di perangkat yang baru memakai COSMUS. Selama belum selesai, hanya halaman ini yang terbuka, bersama
//! **Hentikan otomasi**, **Kunci**, dan akunnya. Tiap langkah diperiksa COSMUS sendiri, bukan dicentang orangnya.
//!
//! Panduannya tidak punya wewenang. Izin tetap diberikan lewat dialog macOS dan pembuktian diri yang sama seperti di
//! halaman lain, dan catatan bahwa ia selesai tidak membuka apa pun.

use std::sync::Arc;

use cosmus_app_core::{AppError, AppGrant, FoundApp, GuidePart, OpenedWorkspace, Part, spelled};
use gpui::{AnyElement, Context, Div, FontWeight, Role, Stateful, Window, div, prelude::*, px};

use crate::{
    feed::{Feed, Snapshot},
    flows::{NewGrant, first_terms},
    models::can_have_local,
    setup::Step,
    shell::{Page, Shell},
    text::{self, Notice, Tone},
    theme,
    widgets::{self, Icon, Look, button, choice_row, heading, line, muted, panel, pill, section, title},
};

/// Di bawah lebar jendela ini daftar langkahnya berada di atas isinya.
const WIDE: f32 = 1000.;
const COLUMN: f32 = 300.;

/// Panduan yang sedang terbuka. Hilang saat terkunci, dan muncul lagi di langkah yang belum selesai.
pub(crate) struct GuideDesk {
    /// Langkah yang dibuka orangnya. Kosong berarti langkah pertama yang belum selesai.
    chosen: Option<Step>,
    /// Yang belum selesai saat terakhir dilihat.
    open: Vec<Step>,
    /// Aplikasi yang sedang berjalan, sesudah dicari.
    found: Option<Vec<FoundApp>>,
    /// Aplikasi yang akan diizinkan. Sudah terdaftar, tetapi masih mati.
    picked: Option<String>,
}

/// Penjelasan dan cara mengerjakan satu langkah.
struct Lesson {
    why: &'static str,
    how: &'static [&'static str],
}

impl Step {
    /// Nama pendek untuk daftar langkah.
    const fn short(self) -> &'static str {
        match self {
            Self::Model => "Model AI",
            Self::Apps => "Satu aplikasi",
            Self::Controls => "Izin Aksesibilitas",
            Self::Screen => "Izin Perekaman Layar",
            Self::Telegram | Self::Run => self.name(),
        }
    }

    const fn headline(self) -> &'static str {
        match self {
            Self::Model => "Beri agen Anda model AI",
            Self::Apps => "Pilih satu aplikasi untuk dibaca agen",
            Self::Controls => "Izinkan COSMUS membuka dan menggulir aplikasi",
            Self::Screen => "Izinkan COSMUS membaca tulisan di layar",
            Self::Telegram | Self::Run => self.name(),
        }
    }

    const fn lesson(self) -> Lesson {
        match self {
            Self::Model => Lesson {
                why: "Model AI adalah otak agen. Tanpa itu, tugas yang Anda beri tidak akan pernah dikerjakan. Pilih \
                      satu cara di bawah. Keduanya bisa dipakai bersama, dan bisa diganti kapan saja.",
                how: &[],
            },
            Self::Apps => Lesson {
                why: "Agen bekerja dari isi aplikasi Anda, misalnya merangkum percakapan WhatsApp. COSMUS hanya bisa \
                      membaca aplikasi yang Anda pilih sendiri. Aplikasi lain bisa ditambah atau dicabut nanti.",
                how: &[
                    "Buka dulu aplikasinya di komputer ini, misalnya WhatsApp.",
                    "Tekan Cari aplikasi yang terbuka, lalu pilih satu dari daftarnya.",
                    "Baca akibatnya, tekan Izinkan, lalu buktikan bahwa ini Anda.",
                ],
            },
            Self::Controls => Lesson {
                why: "macOS melarang aplikasi menyentuh aplikasi lain sebelum pemiliknya mengizinkan. Dengan izin ini, \
                      agen bisa membuka percakapan, menggulir, dan menekan tombol yang Anda setujui.",
                how: &[
                    "Tekan Minta izin. macOS membuka Pengaturan Sistem di bagian Privasi & Keamanan, Aksesibilitas \
                     (Accessibility).",
                    "Nyalakan sakelar COSMUS. Bila belum ada di daftar, tekan tanda tambah lalu pilih COSMUS.",
                    "Kembali ke sini. Langkah ini selesai sendiri begitu izinnya terbaca.",
                ],
            },
            Self::Screen => Lesson {
                why: "Banyak aplikasi hanya menampilkan isinya sebagai gambar. Dengan izin ini, COSMUS bisa membaca \
                      tulisannya. Gambarnya dibaca di komputer ini, lalu langsung dilepas.",
                how: &[
                    "Tekan Minta izin. macOS membuka Pengaturan Sistem di bagian Privasi & Keamanan, Perekaman Layar \
                     (Screen & System Audio Recording).",
                    "Nyalakan sakelar COSMUS. Bila belum ada di daftar, tekan tanda tambah lalu pilih COSMUS.",
                    "Bila macOS meminta COSMUS ditutup dan dibuka lagi, setujui. Panduan ini melanjutkan dari sini.",
                ],
            },
            Self::Telegram | Self::Run => Lesson { why: self.why(), how: &[] },
        }
    }
}

impl Shell {
    /// Membuka panduan bila ada langkah wajib yang belum selesai, dan mencatatnya selesai bila semuanya memang sudah ada.
    pub(crate) fn sync_guide(&mut self, cx: &mut Context<Self>) {
        let is_here = self.snapshot().is_some_and(|snapshot| {
            snapshot.status.state.is_live() && snapshot.status.lock.is_none() && snapshot.opened.is_some()
        });
        let is_over = self.was_set_up || self.leaves_guide;
        if !is_here || is_over || self.snapshot().is_some_and(|snapshot| snapshot.guide.is_set_up) {
            self.guide = None;
            return;
        }
        let required = self.required_steps();
        if required.is_empty() {
            // Peran ini tidak bisa menyelesaikan apa pun, jadi tidak ada gunanya ditahan. Pemiliknya tetap dipandu.
            self.guide = None;
            return;
        }
        let open: Vec<Step> = required.into_iter().filter(|step| !self.has_done(*step)).collect();
        match &mut self.guide {
            None if open.is_empty() => self.finish_guide(cx),
            None => self.guide = Some(GuideDesk { chosen: None, open, found: None, picked: None }),
            Some(guide) if guide.open != open => (guide.chosen, guide.open) = (None, open),
            Some(_) => {}
        }
    }

    fn finish_guide(&mut self, cx: &mut Context<Self>) {
        self.guide = None;
        self.was_set_up = true;
        self.record(GuidePart::Setup);
        cx.notify();
    }

    /// Bila tidak tersimpan, panduannya diperiksa sekali lagi saat COSMUS dibuka berikutnya.
    pub(crate) fn record(&self, part: GuidePart) {
        let feed = self.feed.clone();
        self.runtime.spawn_blocking(move || {
            let _ = feed.app.guide_finished(part);
            feed.refresh();
        });
    }

    /// Langkah yang tampil. `None` berarti semuanya selesai.
    fn shown_step(&self) -> Option<Step> {
        let guide = self.guide.as_ref()?;
        guide.chosen.or_else(|| guide.open.first().copied())
    }

    /// Daftar model sedang tampil di panduan.
    pub(crate) fn guides_model(&self) -> bool {
        self.shown_step() == Some(Step::Model)
    }

    fn open_step(&mut self, step: Step, cx: &mut Context<Self>) {
        if let Some(guide) = &mut self.guide {
            guide.chosen = Some(step);
        }
        self.notice = None;
        self.scroll.to_top();
        self.sync_shelf();
        cx.notify();
    }

    fn start_working(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_guide(cx);
        self.turn_to(Page::Office, window, cx);
    }

    /// Pekerjaan yang sudah ada sebelum panduan ini tidak pernah disandera. Panduannya kembali saat COSMUS dibuka lagi.
    fn leave_guide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leaves_guide = true;
        self.turn_to(Page::Office, window, cx);
    }

    fn find_first_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let work = async |feed: Arc<Feed>| feed.app.running_apps().await;
        let then =
            |shell: &mut Self, found: Result<_, AppError>, _: &mut Window, _: &mut Context<Self>| match (
                found,
                &mut shell.guide,
            ) {
                (Ok(found), Some(guide)) => (guide.found, guide.picked) = (Some(found), None),
                (Err(error), _) => shell.note(&error),
                _ => {}
            };
        self.run_async("Mencari aplikasi…", work, then, window, cx);
    }

    /// Mendaftarkan aplikasinya dalam keadaan mati, lalu menampilkan akibat mengizinkannya.
    fn pick_first_app(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let work = async move |feed: Arc<Feed>| feed.app.register_app(&id).await;
        let then = |shell: &mut Self, id: Result<_, AppError>, _: &mut Window, _: &mut Context<Self>| match (
            id,
            &mut shell.guide,
        ) {
            (Ok(id), Some(guide)) => guide.picked = Some(id),
            (Err(error), _) => shell.note(&error),
            _ => {}
        };
        self.run_async("Menyiapkan…", work, then, window, cx);
    }

    // Gambar

    pub(crate) fn guide_page(
        &self,
        snapshot: &Snapshot,
        opened: &OpenedWorkspace,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let steps = self.required_steps();
        let done = steps.iter().filter(|step| self.has_done(**step)).count();
        let is_wide = self.width >= WIDE;
        let head = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(title("judul", "Siapkan COSMUS").text_size(px(30.)).line_height(px(36.)))
            .child(muted(
                "panduan-ajakan",
                if done == steps.len() {
                    "Semua langkah sudah selesai. Tekan Mulai bekerja untuk membuka menu lainnya."
                } else {
                    "Selesaikan langkah berikut supaya agen bisa bekerja. Menu lainnya terbuka sesudah itu."
                },
            ))
            .child(line("panduan-jumlah", format!("{done} dari {} langkah selesai", steps.len())))
            .child(widgets::progress("Kemajuan persiapan", percent(done, steps.len())));
        let shown = self.shown_step();
        let list = self.step_list(&steps, shown, is_wide, cx);
        let body = match shown {
            Some(step) => self.step_body(step, snapshot, opened, cx),
            None => self.ready_body(&steps, cx),
        };
        let page = if is_wide {
            let side = div().w(px(COLUMN)).flex_none().flex().flex_col().gap_5().child(head).child(list);
            div()
                .w_full()
                .max_w(px(1180.))
                .mx_auto()
                .flex()
                .items_start()
                .gap(px(28.))
                .child(side.child(self.ways_away(snapshot, opened, cx)))
                .child(div().flex_1().min_w_0().child(body))
        } else {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_4()
                .child(head)
                .child(list)
                .child(body)
                .child(self.ways_away(snapshot, opened, cx))
        };
        self.scroll.body().child(page).into_any_element()
    }

    fn step_list(
        &self,
        steps: &[Step],
        shown: Option<Step>,
        is_wide: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = theme::now();
        let rows = steps.iter().enumerate().map(|(index, step)| {
            let (step, is_done) = (*step, self.has_done(*step));
            let is_shown = shown == Some(step);
            let state = match (is_done, is_shown) {
                (true, _) => "Selesai",
                (false, true) => "Sedang dikerjakan",
                (false, false) => "Belum",
            };
            let label = format!("Langkah {}, {}. {state}", index + 1, step.short());
            let mark = div()
                .size(px(26.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .map(|mark| {
                    if is_done {
                        mark.bg(palette.tint).child(widgets::icon(Icon::Done, 16., palette.focus))
                    } else if is_shown {
                        mark.bg(palette.primary)
                            .text_color(palette.primary_foreground)
                            .child((index + 1).to_string())
                    } else {
                        mark.border_1().border_color(palette.input).child((index + 1).to_string())
                    }
                });
            let words = div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(14.))
                        .when(is_shown, |name| name.font_weight(FontWeight::SEMIBOLD))
                        .child(step.short()),
                )
                .when(is_wide, |words| {
                    words.child(div().text_size(px(12.)).text_color(palette.muted_foreground).child(state))
                });
            choice_row(
                format!("langkah-{}", step.id()),
                label,
                is_shown,
                true,
                cx.listener(move |shell, _, _, cx| shell.open_step(step, cx)),
            )
            .flex_row()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .when(!is_wide, |row| row.w_auto())
            .child(mark)
            .child(words)
        });
        let rows: Vec<_> = rows.collect();
        div()
            .id("langkah-persiapan")
            .role(Role::List)
            .aria_label("Langkah persiapan")
            .flex()
            .gap_2()
            .map(|list| if is_wide { list.flex_col() } else { list.flex_wrap() })
            .children(rows)
    }

    fn step_body(
        &self,
        step: Step,
        snapshot: &Snapshot,
        opened: &OpenedWorkspace,
        cx: &mut Context<Self>,
    ) -> Div {
        let Lesson { why, how } = step.lesson();
        let is_done = self.has_done(step);
        let state = if is_done {
            Notice::new(Tone::Good, "Selesai")
        } else {
            Notice::new(Tone::Attention, "Belum selesai")
        };
        let rows = how.iter().enumerate().map(|(index, text)| numbered(index, text));
        let intro = panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(
                        heading("langkah-judul", step.headline()).text_size(px(20.)).flex_1().min_w(px(240.)),
                    )
                    .child(pill("langkah-keadaan", &state)),
            )
            .child(line("langkah-sebab", why).max_w(px(760.)))
            .when(!how.is_empty() && !is_done, |intro| {
                intro.child(
                    div()
                        .id("langkah-cara")
                        .role(Role::List)
                        .aria_label("Caranya")
                        .flex()
                        .flex_col()
                        .gap_3()
                        .children(rows.collect::<Vec<_>>()),
                )
            });
        let body = div().w_full().flex().flex_col().gap_4();
        match step {
            Step::Model => body.child(intro).children(self.model_ways(snapshot, true, cx)),
            Step::Apps => {
                let names = opened.board.targets.iter().filter(|target| target.is_enabled);
                let names: Vec<_> = names.map(|target| spelled(&target.name).into_owned()).collect();
                if is_done {
                    body.child(
                        intro.child(line("aplikasi-siap", format!("Sudah diizinkan: {}.", names.join(", ")))),
                    )
                } else {
                    let search = self.search_button(cx);
                    body.child(intro.child(search)).children(self.first_app_panel(cx))
                }
            }
            Step::Controls | Step::Screen => {
                let intro = intro.when(!is_done, |intro| {
                    intro.child(self.permission_button(step, cx)).children(self.about.is_development.then(|| {
                        muted(
                            "izin-pengembangan",
                            "Versi pengembangan: buka COSMUS.app, bukan dari terminal. Izin yang diberikan kepada \
                             terminal tidak berlaku untuk COSMUS.",
                        )
                    }))
                });
                body.child(intro)
            }
            Step::Telegram | Step::Run => body.child(intro),
        }
    }

    fn search_button(&self, cx: &mut Context<Self>) -> Div {
        let has_list = self.guide.as_ref().is_some_and(|guide| guide.found.is_some());
        div().flex().child(button(
            "cari-aplikasi",
            self.busy.unwrap_or(if has_list { "Cari lagi" } else { "Cari aplikasi yang terbuka" }),
            if has_list { Look::Secondary } else { Look::Primary },
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.find_first_app(window, cx)),
        ))
    }

    fn permission_button(&self, step: Step, cx: &mut Context<Self>) -> Div {
        div().flex().child(button(
            step.id(),
            self.busy.unwrap_or("Minta izin"),
            Look::Primary,
            self.busy.is_none(),
            cx.listener(move |shell, _, window, cx| {
                if step == Step::Controls {
                    shell.request_permission(window, cx);
                } else {
                    shell.request_screen_permission(window, cx);
                }
            }),
        ))
    }

    /// Daftar aplikasi yang sedang berjalan, atau akibat mengizinkan yang dipilih.
    fn first_app_panel(&self, cx: &mut Context<Self>) -> Option<Div> {
        let guide = self.guide.as_ref()?;
        if let Some(target) = guide.picked.as_deref().and_then(|id| self.target(id)) {
            return Some(self.first_grant(target, cx));
        }
        let found = guide.found.as_ref()?;
        let rows = found.iter().enumerate().map(|(index, found)| {
            let (id, name) = (found.app.id.clone(), spelled(&found.name).into_owned());
            let about = format!("{} · {}", found.app.id, text::signer(&found.app.signer));
            div()
                .id(("aplikasi", index))
                .role(Role::ListItem)
                .aria_label(name.clone())
                .py_3()
                .border_t_1()
                .border_color(theme::now().border)
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(220.))
                        .child(line("nama", name.clone()).text_size(px(15.)))
                        .child(muted("asal", about).text_size(px(12.))),
                )
                .child(
                    button(
                        format!("pilih-aplikasi-{index}"),
                        "Pilih",
                        Look::Secondary,
                        self.busy.is_none(),
                        cx.listener(move |shell, _, window, cx| {
                            shell.pick_first_app(id.clone(), window, cx);
                        }),
                    )
                    .aria_label(format!("Pilih {name}")),
                )
        });
        let rows: Vec<_> = rows.collect();
        let list = section("aplikasi-judul", "Aplikasi yang sedang terbuka");
        Some(if rows.is_empty() {
            list.child(line(
                "aplikasi-kosong",
                "Belum ada aplikasi yang bisa dipilih. Buka aplikasinya dulu, misalnya WhatsApp, lalu tekan Cari lagi.",
            ))
        } else {
            list.child(muted(
                "aplikasi-bantuan",
                "Nama bisa ditiru, jadi cocokkan pembuatnya. Terminal, pengelola password, dan pengaturan sistem \
                 sengaja tidak ditawarkan.",
            ))
            .child(
                div().id("aplikasi-daftar").role(Role::List).aria_label("Aplikasi").flex().flex_col().children(rows),
            )
        })
    }

    fn first_grant(&self, target: &AppGrant, cx: &mut Context<Self>) -> Div {
        let name = spelled(&target.name).into_owned();
        let grant = NewGrant::to_start(target, self.offers(Part::Telegram));
        let back = button(
            "aplikasi-lain",
            "Pilih aplikasi lain",
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(|shell, _, _, cx| {
                if let Some(guide) = &mut shell.guide {
                    guide.picked = None;
                }
                cx.notify();
            }),
        );
        let card = panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(heading("izin-judul", format!("Izinkan agen membaca {name}?")))
            .child(muted(
                "izin-identitas",
                format!("{} · {}", target.app.id, text::signer(&target.app.signer)),
            ));
        let Some(grant) = grant else {
            return card
                .child(line("izin-tidak-bisa", "Aplikasi ini tidak bisa dibaca COSMUS. Pilih aplikasi lain."))
                .child(div().flex().child(back));
        };
        let terms = first_terms(target, grant.is_direct());
        let allow = button(
            "izinkan-aplikasi",
            self.busy.map_or_else(|| format!("Izinkan {name}"), Into::into),
            Look::Primary,
            self.busy.is_none(),
            cx.listener(move |shell, _, window, cx| shell.permit(grant.clone(), window, cx)),
        );
        card.child(line("izin-akibat", terms).max_w(px(760.)))
            .child(muted(
                "izin-batas",
                "Hanya untuk membaca. Mengisi, menekan, dan mengirim tidak ikut diizinkan. Izinnya bisa diubah atau \
                 dicabut kapan saja di Tugas, Workflow dan jadwal.",
            ))
            .child(div().flex().flex_wrap().gap_3().child(allow).child(back))
    }

    /// Semua langkah wajib sudah selesai. Orangnya sendiri yang membuka menu lainnya.
    fn ready_body(&self, steps: &[Step], cx: &mut Context<Self>) -> Div {
        let rows = steps.iter().enumerate().map(|(index, step)| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(widgets::icon(Icon::Done, 18., theme::now().focus))
                .child(line(("siap", index), step.short()))
        });
        let later: &[&str] = if self.offers(Part::Telegram) {
            &[
                "Telegram, supaya hasil dan persetujuan sampai ke ponsel Anda.",
                "Cadangan terenkripsi, supaya pekerjaan Anda bisa dipulihkan.",
            ]
        } else {
            &["Cadangan terenkripsi, supaya pekerjaan Anda bisa dipulihkan."]
        };
        let later = later
            .iter()
            .enumerate()
            .map(|(index, text)| line(("nanti", index), *text).text_color(theme::now().muted_foreground));
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(heading("panduan-siap", "COSMUS siap bekerja").text_size(px(22.)).line_height(px(30.)))
            .child(div().flex().flex_col().gap_2().children(rows.collect::<Vec<_>>()))
            .child(line("panduan-lanjut", "Sesudah ini ada tur singkat yang menunjukkan kegunaan tiap menu."))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(line("panduan-nanti", "Boleh diatur nanti di Pengaturan:"))
                    .children(later.collect::<Vec<_>>()),
            )
            .child(div().flex().child(button(
                "mulai-bekerja",
                "Mulai bekerja",
                Look::Primary,
                true,
                cx.listener(|shell, _, window, cx| shell.start_working(window, cx)),
            )))
    }

    /// Jalan keluar yang tidak melewati langkah wajib: membuka pekerjaan lama, atau menutup ruang kerjanya, misalnya
    /// untuk memulihkan cadangan. Yang tidak mungkin punya model tidak ditahan oleh langkah modelnya.
    fn ways_away(&self, snapshot: &Snapshot, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Div {
        let has_work = !opened.board.tasks.is_empty() || !opened.board.workflows.is_empty();
        let is_stuck = !self.offers(Part::Cloud)
            && !self.has_done(Step::Model)
            && snapshot.shelf.as_ref().is_some_and(|shelf| !can_have_local(shelf));
        let ways = div().flex().flex_wrap().gap_2();
        let ways = ways.when(has_work || is_stuck, |ways| {
            ways.child(button(
                "lihat-pekerjaan",
                if has_work { "Buka pekerjaan yang sudah ada" } else { "Lanjut tanpa model" },
                Look::Secondary,
                true,
                cx.listener(|shell, _, window, cx| shell.leave_guide(window, cx)),
            ))
        });
        #[cfg(not(feature = "pilot"))]
        let ways = ways.child(button(
            "tutup",
            "Tutup ruang kerja",
            Look::Plain,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.close(window, cx)),
        ));
        ways
    }

    /// Di profil uji coba, halaman lisensi dan datanya bisa dibuka selama panduan. Ini jalan pulangnya.
    pub(crate) fn back_to_guide(&self, cx: &mut Context<Self>) -> Div {
        div().flex_none().px(px(widgets::MARGIN)).pt(px(widgets::MARGIN)).flex().child(button(
            "kembali-panduan",
            "Kembali ke panduan",
            Look::Secondary,
            true,
            cx.listener(|shell, _, window, cx| shell.turn_to(Page::Office, window, cx)),
        ))
    }
}

fn percent(done: usize, all: usize) -> u8 {
    u8::try_from(done * 100 / all.max(1)).unwrap_or(100)
}

fn numbered(index: usize, text: &'static str) -> Stateful<Div> {
    let palette = theme::now();
    div()
        .id(("cara", index))
        .role(Role::ListItem)
        .aria_label(format!("{}. {text}", index + 1))
        .flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .size(px(22.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(palette.muted)
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .child((index + 1).to_string()),
        )
        .child(line("cara-isi", text).flex_1().min_w_0().max_w(px(720.)))
}
