//! Halaman Model AI: perangkat, model terpasang, unduhan, dan katalog. Yang dikerjakan di sini hanya yang diklik.

use std::path::PathBuf;

use cosmus_app_core::{
    AppService, Device, DeviceSettings, Fit, Installed, InstalledModel, Level, Moving, Offer, RUNTIME_BUILD,
    Reason, SessionState, Shelf, TransferSource, TransferState, rules::Ability,
};
use gpui::{AnyElement, Context, Div, Role, Stateful, Window, div, prelude::*, px};

use crate::{
    feed::Snapshot,
    preferences::MINUTES,
    shell::Shell,
    text::{self, Notice, Tone},
    theme,
    widgets::{
        Control, Look, button, chip, fact, group, line, mono, muted, notice, progress, section, title,
    },
};

/// Sebanyak ini karakter hash dan revision yang tampil. Cukup untuk dicocokkan dengan mata.
const SHORT: usize = 12;

impl Shell {
    fn import_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let import = |shell: &mut Self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>| {
            let work = move |app: &AppService| app.import_model(&path);
            shell.act("Membuka file model…", work, |_, _, _, _| {}, window, cx);
        };
        self.pick_file("Pilih model GGUF", import, window, cx);
    }

    /// Klik pertama bertanya, klik kedua membatalkan dan membuang yang sudah diterima.
    fn cancel_transfer(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_sure(&id, cx) {
            self.act("Membatalkan…", move |app| app.cancel_transfer(&id), |_, (), _, _| {}, window, cx);
        }
    }

    /// Klik pertama bertanya, klik kedua menghapus filenya dari perangkat.
    fn remove_model(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_sure(&id, cx) {
            self.act("Menghapus…", move |app| app.remove_model(&id), |_, (), _, _| {}, window, cx);
        }
    }

    // Gambar

    pub(crate) fn models_page(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> AnyElement {
        let page =
            div().w_full().max_w(px(860.)).flex().flex_col().gap_4().child(title("judul", "Model AI")).child(
                muted(
                    "tentang",
                    "Model di halaman ini bekerja di perangkat ini. Sesudah terpasang, model tidak memerlukan internet dan \
                     isi tugas tidak keluar dari perangkat.",
                ),
            );
        let Some(shelf) = &snapshot.shelf else {
            let page = page.child(muted("membaca", "Membaca perangkat dan model…"));
            return self.scroll.body().child(page).into_any_element();
        };
        let may_change = self.may(Ability::Connect);
        let can_download = snapshot.status.state == SessionState::Online;
        let page = page
            .when(!shelf.is_supported, |page| {
                let text = "Runtime model belum tersedia untuk platform ini, jadi model lokal belum bisa dijalankan. \
                            Tugas tetap bisa dikerjakan model cloud.";
                page.child(notice("tanpa-runtime", &Notice::new(Tone::Attention, text)))
            })
            .when(!may_change, |page| {
                page.child(line(
                    "model-pemilik",
                    "Hanya pemilik dan admin ruang kerja yang bisa memasang atau menghapus model.",
                ))
            })
            .child(device(&shelf.device))
            .children(self.transfers(shelf, may_change, can_download, cx))
            .child(self.installed(shelf, may_change, cx))
            .child(self.in_memory(shelf, &snapshot.settings, cx))
            .child(self.catalog(shelf, may_change, can_download, cx));
        self.scroll.body().child(page).into_any_element()
    }

    fn transfers(
        &self,
        shelf: &Shelf,
        may_change: bool,
        can_download: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let rows = shelf.transfers.iter().enumerate().map(|(index, moving)| {
            let row = transfer(index, moving, can_download);
            if may_change { row.child(self.transfer_actions(index, moving, cx)) } else { row }
        });
        let rows: Vec<_> = rows.collect();
        (!rows.is_empty()).then(|| section("pemindahan-judul", "Pemasangan").children(rows))
    }

    fn transfer_actions(&self, index: usize, moving: &Moving, cx: &mut Context<Self>) -> Div {
        let (is_ready, state) = (self.busy.is_none(), moving.transfer.state);
        let is_download = matches!(moving.transfer.source, TransferSource::Catalog(_));
        let is_asking = self.is_asking(&moving.transfer.id);
        let action = |id: &str, label: &'static str, look, on_click| {
            button(format!("{id}-{index}"), label, look, is_ready, on_click)
                .aria_label(format!("{label} {}", moving.title))
        };
        let id = moving.transfer.id.clone();
        let pause = cx.listener(move |shell: &mut Self, _: &gpui::ClickEvent, window, cx| {
            let id = id.clone();
            shell.act("Menjeda…", move |app| app.pause_transfer(&id), |_, (), _, _| {}, window, cx);
        });
        let id = moving.transfer.id.clone();
        let resume = cx.listener(move |shell: &mut Self, _: &gpui::ClickEvent, window, cx| {
            let id = id.clone();
            shell.act("Melanjutkan…", move |app| app.resume_transfer(&id), |_, (), _, _| {}, window, cx);
        });
        let id = moving.transfer.id.clone();
        let cancel = cx.listener(move |shell: &mut Self, _: &gpui::ClickEvent, window, cx| {
            shell.cancel_transfer(id.clone(), window, cx);
        });
        let middle: Option<Control> = match state {
            TransferState::Queued | TransferState::Running if is_download => {
                Some(action("jeda", "Jeda", Look::Secondary, Box::new(pause) as Click))
            }
            TransferState::Paused if is_download => {
                Some(action("lanjut", "Lanjutkan", Look::Primary, Box::new(resume)))
            }
            TransferState::Failed if is_download => {
                Some(action("lanjut", "Coba lagi", Look::Primary, Box::new(resume)))
            }
            _ => None,
        };
        let label = match (state, is_asking) {
            (TransferState::Failed, false) => "Buang",
            (TransferState::Failed, true) => "Ya, buang",
            (_, false) => "Batalkan",
            (_, true) => "Ya, batalkan",
        };
        // Tombol tanpa latar terlihat menjorok bila sendirian.
        let look = if middle.is_some() { Look::Plain } else { Look::Secondary };
        div().flex().flex_wrap().gap_3().children(middle).child(action(
            "batal-pasang",
            label,
            look,
            Box::new(cancel),
        ))
    }

    fn installed(&self, shelf: &Shelf, may_change: bool, cx: &mut Context<Self>) -> Div {
        let rows = shelf.installed.iter().enumerate().map(|(index, installed)| {
            let row = installed_row(index, installed, shelf);
            if may_change {
                row.child(self.installed_actions(index, installed, shelf.is_supported, cx))
            } else {
                row
            }
        });
        let rows: Vec<_> = rows.collect();
        let section = section("terpasang-judul", "Terpasang")
            .when(rows.is_empty(), |section| section.child(line("tanpa-model", "Belum ada model terpasang.")))
            .children(rows);
        if !may_change {
            return section;
        }
        section
            .child(muted(
                "impor-bantuan",
                "Punya file GGUF sendiri? COSMUS menyalinnya, dan file aslinya tidak berubah. Model yang tidak ada di \
                 katalog ditandai Belum diverifikasi, karena asalnya tidak diketahui.",
            ))
            .child(div().flex().child(button(
                "impor-model",
                "Impor file GGUF",
                Look::Secondary,
                self.busy.is_none(),
                cx.listener(|shell, _, window, cx| shell.import_model(window, cx)),
            )))
    }

    fn installed_actions(
        &self,
        index: usize,
        installed: &Installed,
        is_supported: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let (is_ready, model) = (self.busy.is_none(), &installed.model);
        let (checked, removed) = (model.id.clone(), model.id.clone());
        let check = if model.check.is_some() { "Uji lagi" } else { "Uji load" };
        let remove = if self.is_asking(&model.id) { "Ya, hapus dari perangkat" } else { "Hapus" };
        div()
            .flex()
            .flex_wrap()
            .gap_3()
            .when(is_supported, |actions| {
                actions.child(
                    button(
                        format!("uji-{index}"),
                        check,
                        if installed.is_usable { Look::Secondary } else { Look::Primary },
                        is_ready && installed.is_present && !installed.is_checking,
                        cx.listener(move |shell, _, window, cx| {
                            let id = checked.clone();
                            let work = move |app: &AppService| app.check_model(&id);
                            shell.act("Memulai uji load…", work, |_, (), _, _| {}, window, cx);
                        }),
                    )
                    .aria_label(format!("{check} {}", model.title)),
                )
            })
            .child(
                button(
                    format!("hapus-model-{index}"),
                    remove,
                    Look::Plain,
                    is_ready,
                    cx.listener(move |shell, _, window, cx| shell.remove_model(removed.clone(), window, cx)),
                )
                .aria_label(format!("{remove} {}", model.title)),
            )
    }

    fn in_memory(&self, shelf: &Shelf, settings: &DeviceSettings, cx: &mut Context<Self>) -> Div {
        let resident = shelf.resident.as_ref();
        let known = resident.map(|resident| {
            let model = shelf.installed.iter().find(|installed| installed.model.id == resident.model_id);
            let name = model.map_or("Model yang baru dihapus", |installed| installed.model.title.as_str());
            let context = text::number(i64::from(resident.context));
            if resident.is_ready {
                format!("{name}, dengan konteks {context} token.")
            } else {
                format!("{name} sedang dimuat.")
            }
        });
        let options = MINUTES.map(|minutes| {
            let wanted = DeviceSettings { unload_model_after_minutes: minutes, ..*settings };
            let is_chosen = settings.unload_model_after_minutes == minutes;
            self.radio(format!("menganggur-{minutes}"), format!("{minutes} menit"), is_chosen, wanted, cx)
        });
        section("memori-judul", "Di memori")
            .child(line("memori-isi", known.unwrap_or_else(|| "Tidak ada model di memori.".into())))
            .when(resident.is_some() && self.may(Ability::ChangeWork), |section| {
                section.child(div().flex().child(button(
                    "lepas-memori",
                    "Lepas dari memori",
                    Look::Secondary,
                    self.busy.is_none(),
                    cx.listener(|shell, _, window, cx| {
                        shell.act("Melepas…", |app| app.unload_model(), |_, (), _, _| {}, window, cx);
                    }),
                )))
            })
            .child(muted(
                "memori-bantuan",
                "Model dimuat saat tugas memerlukannya, satu per satu. Model juga dilepas saat ruang kerjanya ditutup. \
                 Lepas sendiri setelah menganggur:",
            ))
            .child(group("menganggur", "Lepas model setelah menganggur").children(options))
    }

    fn catalog(&self, shelf: &Shelf, may_change: bool, can_download: bool, cx: &mut Context<Self>) -> Div {
        let rows = shelf.offers.iter().enumerate().map(|(index, offer)| {
            let row = offer_row(index, offer);
            // Yang sedang dipasang atau gagal diatur di daftarnya sendiri.
            let is_moving = shelf.transfers.iter().any(|moving| {
                matches!(&moving.transfer.source, TransferSource::Catalog(id) if id == offer.entry.id)
            });
            if !may_change || !shelf.is_supported || is_moving {
                return row;
            }
            let (id, size) = (offer.entry.id, text::storage(offer.entry.needs.weights));
            row.child(
                div().flex().child(
                    button(
                        format!("unduh-{id}"),
                        format!("Unduh {size}"),
                        Look::Secondary,
                        self.busy.is_none() && can_download && fits(&offer.fit),
                        cx.listener(move |shell, _, window, cx| {
                            let work = move |app: &AppService| app.download_model(id);
                            shell.act("Memulai unduhan…", work, |_, _, _, _| {}, window, cx);
                        }),
                    )
                    .aria_label(format!("Unduh {} dari Hugging Face, {size}", offer.entry.title)),
                ),
            )
        });
        let rows: Vec<_> = rows.collect();
        section("katalog-judul", "Katalog")
            .child(muted(
                "katalog-bantuan",
                format!(
                    "Diunduh hanya saat Anda menekan tombolnya. Hugging Face bisa melihat alamat IP \
                     Anda dan model yang diunduh. Daftar ini diperiksa {} dan diperbarui bersama aplikasi.",
                    shelf.catalog_checked_on
                ),
            ))
            .when(!can_download && may_change, |section| {
                let text = "Mengunduh memerlukan koneksi ke SSO-AUTH. Model yang sudah terpasang tetap bisa dipakai.";
                section.child(notice("katalog-offline", &Notice::new(Tone::Attention, text)))
            })
            .when(rows.is_empty(), |section| {
                section.child(line("katalog-habis", "Semua model di katalog sudah terpasang."))
            })
            .children(rows)
    }

    fn is_asking(&self, id: &str) -> bool {
        self.desk.as_ref().is_some_and(|desk| desk.asking.as_deref() == Some(id))
    }
}

type Click = Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>;

/// Unduhan yang pasti gagal tidak ditawarkan.
fn fits(fit: &Fit) -> bool {
    fit.level != Level::NotCompatible
        && !fit.reasons.iter().any(|reason| matches!(reason, Reason::Disk { .. }))
}

fn device(device: &Device) -> Div {
    let known =
        |bytes: Option<u64>, shown: fn(u64) -> String| bytes.map_or_else(|| "Tidak terbaca".into(), shown);
    let total = known(device.ram_total, text::memory);
    let total = if device.is_memory_shared { format!("{total}, dipakai bersama GPU") } else { total };
    let value = |text: String| crate::widgets::text("nilai", text);
    section("perangkat-judul", "Perangkat ini")
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(row("chip", "Chip", value(device.chip.clone().unwrap_or("Tidak terbaca".into()))))
                .child(row("memori", "Memori", value(total)))
                .child(row(
                    "memori-sisa",
                    "Memori yang tersedia sekarang",
                    value(known(device.ram_available, text::memory)),
                ))
                .child(row("disk", "Disk kosong", value(known(device.disk_free, text::storage))))
                .child(row("runtime", "Runtime", value(format!("llama.cpp {RUNTIME_BUILD}, dengan CPU")))),
        )
        .child(muted(
            "gpu-bantuan",
            "GPU sengaja tidak dipakai, supaya file model dari luar tidak pernah diolah driver GPU. Kecocokan di bawah \
             adalah perkiraan. Uji load yang memastikannya.",
        ))
}

fn row(id: &'static str, label: &'static str, value: impl IntoElement) -> Stateful<Div> {
    div().id(id).role(Role::Group).aria_label(label).child(fact("label", label, value))
}

/// Bingkai satu model, dengan nama dan statusnya di baris pertama.
fn card(id: (&'static str, usize), name: &str, status: &Notice) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(name.to_owned())
        .w_full()
        .pt_4()
        .border_t_1()
        .border_color(theme::now().border)
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(line("nama", name.to_owned()).text_size(px(15.)).min_w_0())
                .child(chip("status", status)),
        )
}

fn transfer(index: usize, moving: &Moving, can_download: bool) -> Stateful<Div> {
    let card = card(("pemindahan", index), &moving.title, &text::transfer(moving, can_download));
    let expected = moving.transfer.expected.unwrap_or_default().max(1);
    let percent =
        u8::try_from(u128::from(moving.received) * 100 / u128::from(expected)).unwrap_or(100).min(100);
    let amount = format!("{} dari {} · {percent}%", text::storage(moving.received), text::storage(expected));
    card.children(moving.transfer.error.as_deref().map(|code| line("galat", text::transfer_error(code))))
        .when(moving.transfer.state != TransferState::Failed || moving.received > 0, |card| {
            card.child(progress("Kemajuan", percent)).child(muted("jumlah", amount))
        })
}

fn installed_row(index: usize, installed: &Installed, shelf: &Shelf) -> Stateful<Div> {
    let model = &installed.model;
    let origin = if installed.is_verified {
        Notice::new(Tone::Good, "Sesuai katalog")
    } else {
        Notice::new(Tone::Attention, "Belum diverifikasi")
    };
    let check = text::load_check(installed);
    let is_failed = check.tone == Tone::Danger;
    let reasons = installed.fit.reasons.iter().filter(|_| shelf.is_supported);
    let reasons: Vec<_> = reasons.map(text::fit_reason).collect();
    card(("terpasang", index), &model.title, &origin)
        .child(muted("rincian", described(model)))
        .child(mono("asal", &source(model)))
        .when(shelf.is_supported, |card| {
            if is_failed { card.child(notice("uji", &check)) } else { card.child(chip("uji", &check)) }
        })
        .when(!reasons.is_empty() && !is_failed, |card| card.child(muted("kecocokan", reasons.join(" "))))
        .when(!installed.is_estimated, |card| {
            card.child(muted(
                "tanpa-metadata",
                "Filenya tidak menyebut kebutuhan memorinya, jadi dihitung dua kali ukurannya.",
            ))
        })
}

fn described(model: &InstalledModel) -> String {
    let license = model.license.as_ref().map(|license| format!("lisensi {license}"));
    let parts = [model.quantization.clone(), Some(text::storage(model.size)), license];
    let known: Vec<_> = parts.into_iter().flatten().filter(|part| !part.is_empty()).collect();
    known.join(" · ")
}

fn source(model: &InstalledModel) -> String {
    match &model.origin {
        Some(origin) => format!("{} @ {}", origin.repo, short(&origin.revision)),
        None => format!("SHA-256 {}", short(&model.sha256)),
    }
}

fn short(text: &str) -> &str {
    text.get(..SHORT).unwrap_or(text)
}

fn offer_row(index: usize, offer: &Offer) -> Stateful<Div> {
    let entry = offer.entry;
    let reasons: Vec<_> = offer.fit.reasons.iter().map(text::fit_reason).collect();
    let about = format!(
        "{} · {} · lisensi {} · konteks sampai {} token",
        entry.quantization,
        text::storage(entry.needs.weights),
        entry.license,
        text::number(i64::from(entry.needs.max_context))
    );
    card(("katalog", index), entry.title, &text::fit(&offer.fit))
        .child(muted("rincian", about))
        .child(muted("kemampuan", text::skills(entry.skills)))
        .child(mono("asal", &format!("{} @ {}", entry.repo, short(entry.revision))))
        .child(muted("kecocokan", reasons.join(" ")))
}
