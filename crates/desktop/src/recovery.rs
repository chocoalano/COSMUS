//! Jalan keluar saat data tidak bisa dibuka: penyebabnya, salinan di perangkat ini, dan catatan kerja.

use std::path::PathBuf;

use cosmus_app_core::{AppError, AppService, CopyKind, LocalCopy, OpenedWorkspace, StoreError};
use cosmus_presence::Purpose;
use gpui::{
    AnyElement, App, Context, Div, EventEmitter, FocusHandle, Focusable, Render, Role, Window, div,
    prelude::*, px,
};

use crate::{
    feed::{Feed, Health},
    safekeeping::{Said, confirm, said},
    screens::{NextField, PreviousField},
    shell::{Goal, Shell},
    text::{self, Notice, Tone},
    theme,
    widgets::{self, Look, MARGIN, button, chip, heading, line, muted, notice, panel, section, title},
};

const REASON: &str = "mengganti isi ruang kerja";
/// Entri catatan kerja yang ditampilkan. Selebihnya ada di laporannya.
const EVENTS_SHOWN: usize = 12;

/// Mengapa COSMUS tidak bisa dibuka, dan apa yang bisa dilakukan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub text: String,
    pub can_retry: bool,
    pub can_start_over: bool,
}

impl Failure {
    /// Perangkat atau konfigurasinya yang salah, jadi aplikasinya harus dibuka lagi.
    pub const fn fatal(text: String) -> Self {
        Self { text, can_retry: false, can_start_over: false }
    }

    pub fn of(error: &AppError) -> Self {
        Self { text: text::app_error(error).text, can_retry: true, can_start_over: error.needs_a_new_list() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Again,
    StartOver,
}

/// Layar pengganti selama penyimpanan belum terbuka.
pub struct Rescue {
    failure: Failure,
    is_asking: bool,
    focus: FocusHandle,
}

impl EventEmitter<Choice> for Rescue {}

impl Focusable for Rescue {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Rescue {
    pub fn new(failure: Failure, cx: &mut Context<Self>) -> Self {
        Self { failure, is_asking: false, focus: cx.focus_handle() }
    }

    fn start_over(&self, cx: &mut Context<Self>) -> Div {
        let offer = div().flex().flex_col().gap_3();
        if !self.is_asking {
            return offer.child(
                button(
                    "daftar-baru",
                    "Mulai dengan daftar baru",
                    Look::Secondary,
                    true,
                    cx.listener(|rescue, _, _, cx| {
                        rescue.is_asking = true;
                        cx.notify();
                    }),
                )
                .w_full(),
            );
        }
        let help = "Daftar lama disisihkan di folder data dan tidak dihapus. Anda perlu masuk lagi. Sesudah itu, \
                    ruang kerja di perangkat ini bisa dicari kembali dari halaman Ruang kerja.";
        offer
            .child(notice("daftar-baru-bantuan", &Notice::new(Tone::Attention, help)))
            .child(
                button(
                    "ya-daftar-baru",
                    "Ya, buat daftar baru",
                    Look::Primary,
                    true,
                    cx.listener(|_, _, _, cx| cx.emit(Choice::StartOver)),
                )
                .w_full(),
            )
            .child(
                button(
                    "batal-daftar-baru",
                    "Batal",
                    Look::Plain,
                    true,
                    cx.listener(|rescue, _, _, cx| {
                        rescue.is_asking = false;
                        cx.notify();
                    }),
                )
                .w_full(),
            )
    }
}

impl Render for Rescue {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("pemulihan")
            .track_focus(&self.focus)
            .on_action(|_: &NextField, window, cx| window.focus_next(cx))
            .on_action(|_: &PreviousField, window, cx| window.focus_prev(cx))
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::now().background)
            .text_color(theme::now().foreground)
            .child(
                div()
                    .w(px(440.))
                    .flex()
                    .flex_col()
                    .gap_6()
                    .child(title("judul", "COSMUS tidak bisa dibuka"))
                    .child(notice("pesan", &Notice::new(Tone::Danger, self.failure.text.clone())))
                    .child(muted("aman", "COSMUS tidak mengubah atau menghapus data Anda."))
                    .when(self.failure.can_retry, |page| {
                        page.child(
                            button(
                                "coba-lagi",
                                "Coba lagi",
                                Look::Primary,
                                true,
                                cx.listener(|_, _, _, cx| cx.emit(Choice::Again)),
                            )
                            .w_full(),
                        )
                    })
                    .when(self.failure.can_start_over, |page| page.child(self.start_over(cx))),
            )
    }
}

/// Ruang kerja di daftar yang tidak bisa dibuka.
pub(crate) struct Trouble {
    id: String,
    title: String,
    reason: Notice,
    is_older: bool,
    copies: Vec<LocalCopy>,
}

/// Penggantian yang menunggu tekanan kedua.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Replacing {
    WithCopy(LocalCopy),
    WithOlder,
}

/// Kegagalan yang berasal dari datanya sendiri, sehingga salinan bisa menolong. Data dari versi yang lebih baru
/// termasuk, karena salinan dari sebelum pembaruannya masih bisa dibuka versi ini.
const fn is_about_the_data(error: &AppError) -> bool {
    matches!(
        error,
        AppError::Store(
            StoreError::RolledBack
                | StoreError::DamagedRow
                | StoreError::SchemaTooNew
                | StoreError::KeyLost
                | StoreError::WrongKey
                | StoreError::NotEncrypted
                | StoreError::Missing
                | StoreError::Database(_)
        )
    )
}

impl Shell {
    pub(crate) fn open(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_trouble();
        let work = move |feed: &Feed| match feed.app.open_workspace(&id) {
            Ok(_) => Ok(()),
            Err(error) if is_about_the_data(&error) => {
                let known = feed.app.workspaces().ok().and_then(|all| all.into_iter().find(|w| w.id == id));
                let copies = feed.app.copies(&id).unwrap_or_default();
                let title = known.map(|entry| entry.title).unwrap_or_default();
                let is_older = matches!(error, AppError::Store(StoreError::RolledBack));
                let reason = text::app_error(&error);
                Err(Box::new((error, Some(Trouble { id, title, reason, is_older, copies }))))
            }
            Err(error) => Err(Box::new((error, None))),
        };
        type Failed = Box<(AppError, Option<Trouble>)>;
        let then = |shell: &mut Self, result: Result<(), Failed>, _: &mut Window, _: &mut Context<Self>| {
            match result.map_err(|failed| *failed) {
                Ok(()) => {}
                Err((_, Some(trouble))) => shell.trouble = Some(trouble),
                Err((error, None)) => shell.note(&error),
            }
        };
        self.run("Membuka ruang kerja…", work, then, window, cx);
    }

    pub(crate) fn forget_trouble(&mut self) {
        self.trouble = None;
        self.replacing = None;
    }

    fn ask_to_replace(&mut self, with: Option<Replacing>, cx: &mut Context<Self>) {
        self.replacing = with;
        cx.notify();
    }

    fn replace(&mut self, id: String, with: Replacing, window: &mut Window, cx: &mut Context<Self>) {
        self.replacing = None;
        if self.needs_pin() {
            self.open_browser(Goal::Replace(id, with), window, cx);
            return;
        }
        let work = move |feed: &Feed| {
            let proof = confirm(feed, Purpose::RestoreBackup, REASON)?;
            replace(feed, &id, &with, proof)
        };
        let then = |shell: &mut Self, result: Said, _: &mut Window, _: &mut Context<Self>| {
            if result.is_ok() {
                shell.forget_trouble();
            }
            shell.notice = said(result);
        };
        self.run("Memulihkan…", work, then, window, cx);
    }

    pub(crate) fn find_workspaces(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let then = |shell: &mut Self, found: Vec<String>, _: &mut Window, _: &mut Context<Self>| {
            shell.notice = Some(if found.is_empty() {
                let text = "Tidak ada ruang kerja lain milik akun Anda di perangkat ini. Yang kuncinya hilang hanya \
                            bisa dibuka dari cadangannya.";
                Notice::new(Tone::Info, text)
            } else {
                Notice::new(Tone::Good, format!("Ditemukan kembali: {}.", found.join(", ")))
            });
        };
        self.act("Mencari ruang kerja…", AppService::find_workspaces, then, window, cx);
    }

    pub(crate) fn save_answers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let then = |shell: &mut Self, has_saved: bool, _: &mut Window, _: &mut Context<Self>| {
            shell.notice = Some(if has_saved {
                Notice::new(Tone::Good, "Jawabannya sudah tersimpan.")
            } else {
                let text = "Jawabannya masih belum bisa disimpan. Periksa sisa ruang disk, lalu coba lagi.";
                Notice::new(Tone::Attention, text)
            });
        };
        self.run("Menyimpan jawaban…", |feed| feed.app.save_leftovers(), then, window, cx);
    }

    fn save_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let today = chrono::Local::now().format("%Y-%m-%d");
        let folder = std::env::home_dir().unwrap_or_default();
        let answer = cx.prompt_for_new_path(&folder, Some(&format!("catatan-kerja-cosmus-{today}.jsonl")));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |shell, window, cx| match answer {
                Ok(Ok(Some(path))) => shell.write_report(path, window, cx),
                Ok(Ok(None)) | Err(_) => {}
                Ok(Err(_)) => shell.no_dialog(cx),
            });
        })
        .detach();
    }

    fn write_report(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let work = move |feed: &Feed| std::fs::write(path, feed.app.diagnosis());
        let then = |shell: &mut Self, result: std::io::Result<()>, _: &mut Window, _: &mut Context<Self>| {
            shell.notice = Some(match result {
                Ok(()) => Notice::new(Tone::Good, "Laporan tersimpan."),
                Err(error) => text::app_error(&StoreError::from(error).into()),
            });
        };
        self.run("Menyimpan laporan…", work, then, window, cx);
    }

    // Gambar

    /// Yang berlaku di semua halaman ruang kerjanya.
    pub(crate) fn standing_notices(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Option<Div> {
        let frozen = opened.is_frozen.then(|| notice("beku", &Notice::new(Tone::Danger, text::FROZEN)));
        let unsaved = (!opened.unsaved.is_empty()).then(|| {
            let text = "Jawaban model sudah diterima tetapi belum tersimpan. COSMUS terus mencoba, tanpa memanggil \
                        modelnya lagi. Jangan tutup aplikasinya.";
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(notice("belum-tersimpan", &Notice::new(Tone::Attention, text)).flex_1())
                .child(button(
                    "simpan-jawaban",
                    "Simpan lagi",
                    Look::Secondary,
                    self.busy.is_none(),
                    cx.listener(|shell, _, window, cx| shell.save_answers(window, cx)),
                ))
        });
        (frozen.is_some() || unsaved.is_some()).then(|| {
            div()
                .flex_none()
                .px(px(MARGIN))
                .pt(px(MARGIN))
                .flex()
                .flex_col()
                .gap_3()
                .children(frozen)
                .children(unsaved)
        })
    }

    /// Pengganti pesan singkat bila ada yang bisa dilakukan untuk ruang kerja itu.
    pub(crate) fn trouble_panel(&self, cx: &mut Context<Self>) -> Option<Div> {
        let trouble = self.trouble.as_ref()?;
        let is_ready = self.busy.is_none();
        let id = trouble.id.clone();
        Some(
            panel()
                .flex()
                .flex_col()
                .gap_4()
                .child(heading("masalah-judul", format!("{} tidak bisa dibuka", trouble.title)))
                .child(notice("masalah-sebab", &trouble.reason))
                .child(self.copy_list(&trouble.id, &trouble.copies, cx))
                .when(trouble.is_older, |panel| panel.child(self.older_offer(&trouble.id, cx)))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_3()
                        .child(button(
                            "coba-buka",
                            self.busy.unwrap_or("Coba buka lagi"),
                            Look::Secondary,
                            is_ready,
                            cx.listener(move |shell, _, window, cx| shell.open(id.clone(), window, cx)),
                        ))
                        .child(button(
                            "dari-berkas",
                            "Pulihkan dari file cadangan",
                            Look::Secondary,
                            is_ready,
                            cx.listener(|shell, _, _, cx| {
                                (shell.is_restoring, shell.is_replacing) = (true, true);
                                shell.scroll.follow_focus();
                                cx.notify();
                            }),
                        ))
                        .child(button(
                            "tutup-masalah",
                            "Tutup",
                            Look::Plain,
                            is_ready,
                            cx.listener(|shell, _, _, cx| {
                                shell.forget_trouble();
                                cx.notify();
                            }),
                        )),
                ),
        )
    }

    fn older_offer(&self, id: &str, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let offer = div().flex().flex_col().items_start().gap_3();
        if self.replacing != Some(Replacing::WithOlder) {
            return offer.child(button(
                "buka-lama",
                "Buka data yang lebih lama",
                Look::Secondary,
                is_ready,
                cx.listener(|shell, _, _, cx| shell.ask_to_replace(Some(Replacing::WithOlder), cx)),
            ));
        }
        let id = id.to_owned();
        let help = "Perubahan sesudah tanggal data ini tidak ada di dalamnya. Izin aplikasi, model cloud, aturan \
                    kotak masuk, dan chat Telegram di dalamnya dimatikan dulu, karena mungkin sudah pernah dicabut.";
        offer.child(notice("buka-lama-bantuan", &Notice::new(Tone::Attention, help))).child(self.yes_or_no(
            "ya-buka-lama",
            "Ya, buka data ini",
            id,
            Replacing::WithOlder,
            cx,
        ))
    }

    fn yes_or_no(
        &self,
        yes: impl Into<gpui::SharedString>,
        label: &'static str,
        id: String,
        with: Replacing,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_ready = self.busy.is_none();
        div()
            .flex()
            .gap_3()
            .child(button(
                yes,
                self.busy.unwrap_or(label),
                Look::Primary,
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.replace(id.clone(), with.clone(), window, cx)),
            ))
            .child(button(
                "batal-ganti",
                "Batal",
                Look::Plain,
                is_ready,
                cx.listener(|shell, _, _, cx| shell.ask_to_replace(None, cx)),
            ))
    }

    /// Salinan di perangkat ini, dengan tombol yang harus ditekan dua kali.
    pub(crate) fn copy_list(&self, id: &str, copies: &[LocalCopy], cx: &mut Context<Self>) -> Div {
        let rows = copies.iter().enumerate().map(|(index, copy)| {
            let copy = *copy;
            let kind = match copy.kind {
                CopyKind::Automatic => "Salinan otomatis",
                CopyKind::Replaced => "Isi yang pernah diganti",
            };
            let name = format!("{kind} · {}", text::when(copy.at_ms));
            let row = div().id(("salinan", index)).role(Role::Group).aria_label(name.clone());
            let row = row.flex().flex_col().gap_3();
            if self.replacing == Some(Replacing::WithCopy(copy)) {
                let help = "Isi yang sekarang dipindahkan, bukan dihapus. Selama 30 hari ia ada di daftar ini dan \
                            bisa dikembalikan.";
                return row
                    .child(line("nama", name))
                    .child(notice("salinan-bantuan", &Notice::new(Tone::Attention, help)))
                    .child(self.yes_or_no(
                        format!("ya-salinan-{index}"),
                        "Ya, ganti isinya",
                        id.to_owned(),
                        Replacing::WithCopy(copy),
                        cx,
                    ));
            }
            let label = format!("Pulihkan {name}");
            row.child(
                div().flex().items_center().gap_3().child(line("nama", name).flex_1()).child(
                    button(
                        format!("salinan-{index}"),
                        "Pulihkan",
                        Look::Secondary,
                        self.busy.is_none(),
                        cx.listener(move |shell, _, _, cx| {
                            shell.ask_to_replace(Some(Replacing::WithCopy(copy)), cx);
                        }),
                    )
                    .aria_label(label),
                ),
            )
        });
        let rows: Vec<_> = rows.collect();
        let list = div().flex().flex_col().gap_3();
        if rows.is_empty() {
            return list.child(muted("tanpa-salinan", "Belum ada salinan di perangkat ini."));
        }
        list.children(rows)
    }

    pub(crate) fn copies_section(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Div {
        let failed = opened.copy_failure.map(|code| {
            let text = if code == "AUDIT_BROKEN" {
                "Salinan harian dihentikan karena riwayat keamanannya tidak utuh."
            } else {
                "Salinan harian terakhir gagal dibuat. Periksa sisa ruang disk."
            };
            notice("salinan-gagal", &Notice::new(Tone::Attention, text))
        });
        section("salinan-judul", "Salinan di perangkat ini")
            .child(muted(
                "salinan-tentang",
                "COSMUS membuat satu salinan terenkripsi setiap hari dan menyimpan tujuh yang terbaru, paling lama 30 \
                 hari. Salinan ini menolong bila datanya rusak, tetapi tidak bila perangkatnya hilang. Untuk itu, \
                 buat cadangan ke disk lain.",
            ))
            .children(failed)
            .child(self.copy_list(&opened.id, &opened.copies, cx))
    }

    pub(crate) fn health_section(&self, health: &Health, cx: &mut Context<Self>) -> Div {
        let state = if health.troubles.is_empty() {
            Notice::new(Tone::Good, "Semua bagian berjalan")
        } else {
            Notice::new(Tone::Attention, "Ada bagian yang pernah gagal dan dimulai lagi")
        };
        let troubles = health.troubles.iter().enumerate().map(|(index, (part, trouble))| {
            let times = text::number(trouble.times.into());
            let words = format!("{} · {times} kali · {}", text::duty(part), text::when(trouble.at_ms));
            line(("bagian", index), words)
        });
        let events = health.events.iter().take(EVENTS_SHOWN).enumerate().map(|(index, event)| {
            div()
                .id(("catatan", index))
                .role(Role::ListItem)
                .flex()
                .gap_3()
                .child(muted("waktu", text::when(event.at_ms)).flex_none().w(px(160.)))
                .child(line("kejadian", text::event(event)))
        });
        let (troubles, events): (Vec<_>, Vec<_>) = (troubles.collect(), events.collect());
        section("catatan-judul", "Catatan kerja")
            .child(chip("catatan-keadaan", &state))
            .child(muted(
                "catatan-bantuan",
                "Catatan ini hanya berisi waktu, nama bagian, kode, dan ID pengerjaan, tanpa isi pekerjaan, nama, \
                 atau kunci. Disimpan 14 hari di perangkat ini dan tidak pernah dikirim.",
            ))
            .children(troubles)
            .child(
                div()
                    .id("catatan-kerja")
                    .role(Role::List)
                    .aria_label("Catatan kerja terakhir")
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(events),
            )
            .child(div().flex().child(button(
                "simpan-laporan",
                "Simpan laporan",
                Look::Secondary,
                self.busy.is_none(),
                cx.listener(|shell, _, window, cx| shell.save_report(window, cx)),
            )))
    }

    /// Tombol di bawah daftar ruang kerja.
    pub(crate) fn find_offer(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .child(button(
                "cari-ruang",
                "Cari ruang kerja di perangkat ini",
                Look::Plain,
                self.busy.is_none(),
                cx.listener(|shell, _, window, cx| shell.find_workspaces(window, cx)),
            ))
            .into_any_element()
    }

    /// Pilihan supaya cadangan boleh mengambil tempat ruang kerja yang masih bisa dibuka.
    pub(crate) fn replacing_switch(&self, cx: &mut Context<Self>) -> Div {
        crate::preferences::switch(
            "ganti-yang-ada",
            "Ganti yang masih ada",
            "Bila ruang kerjanya masih ada di perangkat ini, isinya dipindahkan dan bisa dikembalikan selama 30 hari.",
            self.is_replacing,
            self.busy.is_none(),
            cx.listener(|shell, _, _, cx| {
                shell.is_replacing = !shell.is_replacing;
                cx.notify();
            }),
        )
    }
}

/// Mengganti isi ruang kerja, lalu membukanya.
pub(crate) fn replace(feed: &Feed, id: &str, with: &Replacing, proof: cosmus_app_core::Confirmation) -> Said {
    let refused = |error| text::app_error(&error);
    match with {
        Replacing::WithOlder => {
            feed.app.open_older(id, proof).map_err(refused)?;
            let text = "Data yang lebih lama sudah dibuka. Izin di dalamnya dimatikan, jadi berikan lagi yang masih \
                        diperlukan.";
            Ok(Notice::new(Tone::Good, text))
        }
        Replacing::WithCopy(copy) => {
            feed.app.restore_copy(id, *copy, proof).map_err(refused)?;
            feed.app.open_workspace(id).map_err(refused)?;
            let text = format!("Isinya sudah diganti dengan salinan dari {}.", text::when(copy.at_ms));
            Ok(Notice::new(Tone::Good, text))
        }
    }
}

/// Isi jendela sebelum penyimpanannya terbuka.
pub(crate) fn opening() -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::now().background)
        .text_color(theme::now().foreground)
        .child(widgets::muted("membuka", "Membuka penyimpanan terenkripsi…").w(px(440.)))
}
