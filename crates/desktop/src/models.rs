//! Halaman Model AI: keadaannya, dua cara memberi agen sebuah model, dan isi cara yang dipilih. Rincian teknis dan model
//! lain baru tampil bila diminta. Yang dikerjakan di sini hanya yang diklik.

use std::path::PathBuf;

use cosmus_app_core::{
    AppService, Board, Device, DeviceSettings, Fit, Installed, InstalledModel, Level, ModelProfile, Moving,
    Offer, Part, RUNTIME_BUILD, Reason, SessionState, Shelf, TransferSource, TransferState, rules::Ability,
};
use gpui::{AnyElement, Context, Div, Role, Stateful, Window, div, prelude::*, px};

use crate::{
    feed::Snapshot,
    preferences::MINUTES,
    shell::Shell,
    text::{self, Notice, Tone},
    theme,
    widgets::{
        self, Control, Icon, Look, button, chip, choice_row, fact, group, heading, line, mono, muted, notice,
        panel, progress, section, title,
    },
};

/// Sebanyak ini karakter hash dan revision yang tampil. Cukup untuk dicocokkan dengan mata.
const SHORT: usize = 12;
const ABOUT: &str =
    "Model AI adalah otak agen Anda: dipakai untuk membaca, menyusun rencana, dan menulis hasil.";
const HERE: &str = if cfg!(target_os = "macos") { "Di Mac ini" } else { "Di komputer ini" };

/// Dua cara memberi agen sebuah model. Keduanya boleh dipakai bersama.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    Cloud,
    Here,
}

/// Yang sedang dibuka di halaman Model AI.
#[derive(Debug, Default)]
pub(crate) struct ModelsDesk {
    way: Option<Way>,
    shows_others: bool,
    shows_details: bool,
}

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
        let page = div()
            .w_full()
            .max_w(px(960.))
            .flex()
            .flex_col()
            .gap_4()
            .child(title("judul", "Model AI"))
            .child(muted("tentang", ABOUT))
            .children(self.model_ways(snapshot, false, cx));
        self.scroll.body().child(page).into_any_element()
    }

    /// Keadaan modelnya, dua cara memberi agen sebuah model, dan isi cara yang dipilih. Dipakai halaman Model AI dan
    /// langkah pertama panduan. Panduannya sudah mengatakan bahwa modelnya belum ada, jadi kalimat itu tidak diulang.
    pub(crate) fn model_ways(
        &self,
        snapshot: &Snapshot,
        is_guided: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let opened = snapshot.opened.as_ref()?;
        let body = div().w_full().flex().flex_col().gap_4();
        let Some(shelf) = &snapshot.shelf else {
            return Some(body.child(muted("membaca", "Membaca perangkat dan model…")));
        };
        let has_cloud = self.offers(Part::Cloud);
        let way = self.way(&opened.board, shelf);
        let cards = (has_cloud && shelf.is_supported).then(|| self.way_cards(&opened.board, shelf, way, cx));
        let here = (way == Some(Way::Here)).then(|| self.here_sections(snapshot, shelf, cx));
        let cloud = (way == Some(Way::Cloud)).then(|| self.cloud_section(opened, cx)).flatten();
        let standing = Standing::of(&opened.board, shelf);
        let is_said = is_guided && matches!(standing, Standing::Nothing);
        let standing = (!is_said).then(|| self.standing_card(standing, cx));
        Some(
            body.children(standing)
                .when(!self.may(Ability::Connect), |body| {
                    body.child(line(
                        "model-pemilik",
                        "Hanya pemilik dan admin ruang kerja yang bisa memasang, menghubungkan, atau menghapus model.",
                    ))
                })
                .children((!shelf.is_supported).then(|| {
                    let text = if has_cloud {
                        "Runtime model belum tersedia untuk platform ini, jadi model di komputer ini belum bisa dipakai. \
                         Agen tetap bisa bekerja dengan model cloud."
                    } else {
                        "Runtime model belum tersedia untuk platform ini, jadi agen belum bisa bekerja di komputer ini."
                    };
                    notice("tanpa-runtime", &Notice::new(Tone::Attention, text))
                }))
                .children(cards)
                .children(cloud)
                .children(here.into_iter().flatten()),
        )
    }

    /// Cara yang dibuka orangnya, atau yang sudah dipakai. Bila hanya ada satu cara, tidak ada yang perlu dipilih.
    fn way(&self, board: &Board, shelf: &Shelf) -> Option<Way> {
        if !self.offers(Part::Cloud) {
            return Some(Way::Here);
        }
        if !shelf.is_supported {
            return Some(Way::Cloud);
        }
        let chosen = self.desk.as_ref().and_then(|desk| desk.models.way);
        chosen.or_else(|| {
            let is_here = !shelf.installed.is_empty() || !shelf.transfers.is_empty();
            let is_cloud = board.models.iter().any(|model| model.cloud.is_some());
            match (is_here, is_cloud) {
                (true, true) if board.local.is_empty() => Some(Way::Cloud),
                (true, _) => Some(Way::Here),
                (false, true) => Some(Way::Cloud),
                (false, false) => None,
            }
        })
    }

    fn change_models(&mut self, change: impl FnOnce(&mut ModelsDesk), cx: &mut Context<Self>) {
        if let Some(desk) = &mut self.desk {
            change(&mut desk.models);
            cx.notify();
        }
    }

    pub(crate) fn choose_way(&mut self, way: Way, cx: &mut Context<Self>) {
        self.change_models(|models| models.way = Some(way), cx);
    }

    /// Satu kalimat tentang keadaannya, dan satu tombol untuk langkah berikutnya.
    fn standing_card(&self, standing: Standing<'_>, cx: &mut Context<Self>) -> Stateful<Div> {
        let (mark, tone) = match &standing {
            Standing::Ready { .. } => (Icon::Done, Tone::Good),
            Standing::Checking(_) | Standing::Moving(_) => (Icon::Started, Tone::Info),
            _ => (Icon::Alert, Tone::Attention),
        };
        let (headline, about) = standing.words();
        let moving = match standing {
            Standing::Moving(moving) => Some(advance(moving)),
            _ => None,
        };
        panel()
            .id("model-keadaan")
            .role(Role::Status)
            .aria_label(headline.clone())
            .p_5()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_4()
            .child(widgets::disc(mark, tone))
            .child(
                div()
                    .flex_1()
                    .min_w(px(280.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(heading("model-keadaan-judul", headline))
                    .child(muted("model-keadaan-isi", about))
                    .children(moving),
            )
            .children(self.standing_action(&standing, cx))
    }

    fn standing_action(&self, standing: &Standing<'_>, cx: &mut Context<Self>) -> Option<Control> {
        if !self.may(Ability::Connect) {
            return None;
        }
        let is_ready = self.busy.is_none();
        let act = |label: &'static str, on_click: Click| {
            let label = self.busy.unwrap_or(label);
            Some(button("model-berikutnya", label, Look::Primary, is_ready, on_click))
        };
        match standing {
            Standing::Unpriced(model) => {
                let id = model.id.clone();
                act(
                    "Isi harganya",
                    Box::new(cx.listener(move |shell, _, window, cx| {
                        shell.choose_way(Way::Cloud, cx);
                        shell.fill_price(id.clone(), window, cx);
                    })),
                )
            }
            Standing::CloudOff(_) => act(
                "Izinkan model cloud",
                Box::new(cx.listener(|shell, _, window, cx| shell.turn_cloud(true, window, cx))),
            ),
            Standing::Untested(installed) if installed.is_present => {
                let id = installed.model.id.clone();
                act(
                    "Uji sekarang",
                    Box::new(cx.listener(move |shell, _, window, cx| shell.check_local(&id, window, cx))),
                )
            }
            _ => None,
        }
    }

    /// Dua kartu yang membandingkan caranya dengan kalimat yang sama urutannya.
    fn way_cards(
        &self,
        board: &Board,
        shelf: &Shelf,
        way: Option<Way>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let size = best(shelf).map(|offer| text::storage(offer.entry.needs.weights));
        let needs = size.map_or_else(
            || "Sekali unduh, atau file GGUF milik Anda".to_owned(),
            |size| format!("Sekali unduh, {size}"),
        );
        let cloud_ready = is_cloud_ready(board);
        let has_cloud = board.models.iter().any(|model| model.cloud.is_some());
        let states = [
            match (cloud_ready, has_cloud) {
                (true, _) => Some(Notice::new(Tone::Good, "Siap dipakai")),
                (false, true) => Some(Notice::new(Tone::Attention, "Belum selesai")),
                (false, false) => None,
            },
            match (board.local.is_empty(), shelf.installed.is_empty() && shelf.transfers.is_empty()) {
                (false, _) => Some(Notice::new(Tone::Good, "Siap dipakai")),
                (true, false) => Some(Notice::new(Tone::Attention, "Belum selesai")),
                (true, true) => None,
            },
        ];
        let [cloud_state, here_state] = states;
        let cloud = WayCard {
            way: Way::Cloud,
            id: "cara-cloud",
            mark: Icon::Asked,
            name: "Cloud",
            promise: "Jawaban paling cermat, cocok untuk laporan panjang dan Kendali AI.",
            facts: [
                ("Butuh", "Internet, dan kunci API dari layanan AI".into()),
                ("Biaya", "Menurut pemakaian, dibayar ke layanannya".into()),
                ("Data", "Isi tugas dikirim ke layanan itu, dengan persetujuan Anda".into()),
            ],
            state: cloud_state,
        };
        let here = WayCard {
            way: Way::Here,
            id: "cara-perangkat",
            mark: Icon::Models,
            name: HERE,
            promise: "Gratis dan bisa tanpa internet. Lebih lambat, dan cocok untuk tugas pendek.",
            facts: [
                ("Butuh", needs),
                ("Biaya", "Tidak ada".into()),
                ("Data", "Tidak keluar dari komputer ini".into()),
            ],
            state: here_state,
        };
        let cards = [cloud, here].map(|card| self.way_card(card, way, cx));
        div()
            .id("cara")
            .role(Role::RadioGroup)
            .aria_label("Cara memberi agen model AI")
            .w_full()
            .flex()
            .flex_wrap()
            .items_stretch()
            .gap_4()
            .children(cards)
    }

    fn way_card(&self, card: WayCard, chosen: Option<Way>, cx: &mut Context<Self>) -> Control {
        let palette = theme::now();
        let WayCard { way, id, mark, name, promise, facts, state } = card;
        let is_chosen = chosen == Some(way);
        let is_ready = state.as_ref().is_some_and(|state| state.tone == Tone::Good);
        let next = match (is_chosen, is_ready) {
            (true, true) => "Rinciannya di bawah",
            (true, false) => "Dipilih, lanjutkan di bawah",
            (false, true) => "Lihat rinciannya",
            (false, false) => "Pilih cara ini",
        };
        let label = format!("{name}. {promise}");
        let on_click = cx.listener(move |shell, _: &gpui::ClickEvent, _, cx| shell.choose_way(way, cx));
        let facts = facts.map(|(label, value)| {
            div()
                .flex()
                .items_start()
                .gap_3()
                .child(
                    div()
                        .w(px(52.))
                        .flex_none()
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .text_color(palette.muted_foreground)
                        .child(label),
                )
                .child(div().flex_1().min_w_0().text_size(px(13.)).line_height(px(20.)).child(value))
        });
        choice_row(id, label, is_chosen, true, on_click)
            .role(Role::RadioButton)
            .w_auto()
            .flex_1()
            .min_w(px(280.))
            .p_5()
            .gap_3()
            .rounded(px(theme::RADIUS_PANEL))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(widgets::icon(
                        mark,
                        20.,
                        if is_chosen { palette.focus } else { palette.foreground },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(17.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(widgets::text("cara-nama", name)),
                    )
                    .children(state.map(|state| widgets::pill("cara-keadaan", &state))),
            )
            .child(div().text_size(px(14.)).line_height(px(21.)).child(promise))
            .child(div().flex().flex_col().gap_1().children(facts))
            .child(
                div()
                    .mt_auto()
                    .text_size(px(13.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(palette.focus)
                    .child(next),
            )
    }

    /// Yang terpasang dan sedang dipasang, satu model yang disarankan, lalu sisanya bila diminta.
    fn here_sections(&self, snapshot: &Snapshot, shelf: &Shelf, cx: &mut Context<Self>) -> Vec<Div> {
        let may_change = self.may(Ability::Connect);
        let can_download = snapshot.status.state == SessionState::Online;
        let (shows_others, shows_details) = self
            .desk
            .as_ref()
            .map_or((false, false), |desk| (desk.models.shows_others, desk.models.shows_details));
        let has_own = !shelf.installed.is_empty() || !shelf.transfers.is_empty();
        let toggles = div()
            .flex()
            .flex_wrap()
            .gap_3()
            .child(
                button(
                    "model-lain",
                    if shows_others { "Sembunyikan model lain" } else { "Lihat model lain" },
                    Look::Secondary,
                    true,
                    cx.listener(|shell, _, _, cx| {
                        shell.change_models(|models| models.shows_others = !models.shows_others, cx);
                    }),
                )
                .aria_expanded(shows_others),
            )
            .child(
                button(
                    "rincian-model",
                    if shows_details { "Sembunyikan rincian teknis" } else { "Rincian teknis" },
                    Look::Plain,
                    true,
                    cx.listener(|shell, _, _, cx| {
                        shell.change_models(|models| models.shows_details = !models.shows_details, cx);
                    }),
                )
                .aria_expanded(shows_details),
            );
        let mut parts = Vec::new();
        parts.extend(self.transfers(shelf, may_change, can_download, cx));
        parts.extend(
            (!shelf.installed.is_empty()).then(|| self.installed(shelf, may_change, shows_details, cx)),
        );
        parts.extend(
            (!has_own).then(|| self.advice(shelf, may_change, can_download, shows_details, cx)).flatten(),
        );
        parts.push(toggles);
        if shows_others {
            parts.push(self.catalog(shelf, may_change, can_download, shows_details, cx));
        }
        if shows_details {
            parts.push(device(&shelf.device));
            parts.push(self.in_memory(shelf, &snapshot.settings, cx));
        }
        parts
    }

    /// Satu model untuk yang belum punya apa-apa, supaya tidak perlu membandingkan daftar.
    fn advice(
        &self,
        shelf: &Shelf,
        may_change: bool,
        can_download: bool,
        shows_details: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let section = section("saran-judul", "Model yang disarankan untuk komputer ini");
        let Some(offer) = best(shelf) else {
            return shelf.is_supported.then(|| {
                let text = if self.offers(Part::Cloud) {
                    "Tidak ada model di katalog yang muat di komputer ini sekarang. Pakai Cloud, atau kosongkan disk \
                     dan memori lalu buka lagi halaman ini."
                } else {
                    "Tidak ada model di katalog yang muat di komputer ini sekarang. Kosongkan disk dan memori, lalu \
                     buka lagi halaman ini."
                };
                section.child(line("saran-kosong", text))
            });
        };
        let entry = offer.entry;
        let size = text::storage(entry.needs.weights);
        let ready =
            "Sesudah diunduh, COSMUS mengujinya sendiri. Begitu lulus, agen langsung bisa memakainya.";
        Some(
            section
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .child(line("nama", entry.title).text_size(px(16.)))
                        .child(widgets::pill("status", &text::fit(&offer.fit))),
                )
                .child(muted("kecocokan", reasons_of(offer)))
                .child(line("saran-langkah", ready))
                .when(shows_details, |section| section.child(origin(offer)))
                .when(may_change && shelf.is_supported, |section| {
                    section.child(div().flex().child(self.download(offer, can_download, Look::Primary, cx)))
                })
                .child(muted(
                    "saran-asal",
                    format!(
                        "{size} dari Hugging Face, lisensi {}. Hugging Face bisa melihat alamat IP Anda dan model yang \
                         diunduh.",
                        entry.license
                    ),
                ))
                .children((!can_download && may_change).then(offline)),
        )
    }

    fn download(&self, offer: &Offer, can_download: bool, look: Look, cx: &mut Context<Self>) -> Control {
        let (id, size) = (offer.entry.id, text::storage(offer.entry.needs.weights));
        button(
            format!("unduh-{id}"),
            if look == Look::Primary { format!("Unduh dan pasang, {size}") } else { format!("Unduh {size}") },
            look,
            self.busy.is_none() && can_download && fits(&offer.fit),
            cx.listener(move |shell, _, window, cx| {
                let work = move |app: &AppService| app.download_model(id);
                shell.act("Memulai unduhan…", work, |_, _, _, _| {}, window, cx);
            }),
        )
        .aria_label(format!("Unduh {} dari Hugging Face, {size}", offer.entry.title))
    }

    fn check_local(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = id.to_owned();
        let work = move |app: &AppService| app.check_model(&id);
        self.act("Memulai uji…", work, |_, (), _, _| {}, window, cx);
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

    fn installed(&self, shelf: &Shelf, may_change: bool, shows_details: bool, cx: &mut Context<Self>) -> Div {
        let rows = shelf.installed.iter().enumerate().map(|(index, installed)| {
            let row = installed_row(index, installed, shelf, shows_details);
            if may_change {
                row.child(self.installed_actions(index, installed, shelf.is_supported, cx))
            } else {
                row
            }
        });
        section("terpasang-judul", "Terpasang").children(rows.collect::<Vec<_>>())
    }

    fn import_offer(&self, cx: &mut Context<Self>) -> Div {
        div()
            .pt_4()
            .border_t_1()
            .border_color(theme::now().border)
            .flex()
            .flex_col()
            .gap_3()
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
        let check = if model.check.is_some() { "Uji lagi" } else { "Uji" };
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
                        cx.listener(move |shell, _, window, cx| shell.check_local(&checked, window, cx)),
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

    fn catalog(
        &self,
        shelf: &Shelf,
        may_change: bool,
        can_download: bool,
        shows_details: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let has_own = !shelf.installed.is_empty() || !shelf.transfers.is_empty();
        // Yang disarankan sudah punya tempatnya sendiri di atas.
        let shown_above = best(shelf).filter(|_| !has_own).map(|offer| offer.entry.id);
        let offers = shelf.offers.iter().filter(|offer| Some(offer.entry.id) != shown_above);
        let rows = offers.enumerate().map(|(index, offer)| {
            let row = offer_row(index, offer, shows_details);
            // Yang sedang dipasang atau gagal diatur di daftarnya sendiri.
            let is_moving = shelf.transfers.iter().any(|moving| {
                matches!(&moving.transfer.source, TransferSource::Catalog(id) if id == offer.entry.id)
            });
            if !may_change || !shelf.is_supported || is_moving {
                return row;
            }
            row.child(div().flex().child(self.download(offer, can_download, Look::Secondary, cx)))
        });
        let rows: Vec<_> = rows.collect();
        section("katalog-judul", "Model lain")
            .child(muted(
                "katalog-bantuan",
                format!(
                    "Diurutkan dari yang paling ringan. Yang lebih besar lebih cermat, dan lebih lambat. Diunduh dari \
                     Hugging Face hanya saat Anda menekan tombolnya. Daftar ini diperiksa {} dan diperbarui bersama \
                     aplikasi.",
                    shelf.catalog_checked_on
                ),
            ))
            .children((!can_download && may_change).then(offline))
            .when(rows.is_empty(), |section| {
                section.child(line("katalog-habis", "Semua model di katalog sudah terpasang."))
            })
            .children(rows)
            .when(may_change, |section| section.child(self.import_offer(cx)))
    }

    fn is_asking(&self, id: &str) -> bool {
        self.desk.as_ref().is_some_and(|desk| desk.asking.as_deref() == Some(id))
    }
}

type Click = Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>;

/// Yang ditampilkan satu kartu cara.
struct WayCard {
    way: Way,
    id: &'static str,
    mark: Icon,
    name: &'static str,
    promise: &'static str,
    facts: [(&'static str, String); 3],
    state: Option<Notice>,
}

/// Yang terbesar di antara yang muat dengan leluasa, karena lebih cermat. Bila tidak ada, yang paling ringan.
fn best(shelf: &Shelf) -> Option<&Offer> {
    let weight = |offer: &&Offer| offer.entry.needs.weights;
    // Dari belakang, supaya yang sama besarnya menurut urutan katalognya.
    let able = || shelf.offers.iter().rev().filter(|offer| fits(&offer.fit));
    able()
        .filter(|offer| offer.fit.level == Level::Recommended)
        .max_by_key(weight)
        .or_else(|| able().min_by_key(weight))
}

/// Ada model yang bisa dipasang di komputer ini, atau sudah mulai dipasang.
pub(crate) fn can_have_local(shelf: &Shelf) -> bool {
    shelf.is_supported
        && (best(shelf).is_some() || !shelf.installed.is_empty() || !shelf.transfers.is_empty())
}

/// Model cloud yang bisa langsung dipakai: ruang kerjanya mengizinkan, dan harganya diketahui.
fn is_cloud_ready(board: &Board) -> bool {
    board.is_cloud_allowed && board.models.iter().any(|model| model.cloud.is_some() && model.price.is_some())
}

/// Agen punya paling sedikit satu model yang bisa langsung dipakai.
pub(crate) fn has_model(board: &Board) -> bool {
    !board.local.is_empty() || is_cloud_ready(board)
}

/// Yang sudah ada, atau satu hal yang masih kurang supaya agen punya model.
enum Standing<'a> {
    Ready {
        local: Option<&'a str>,
        clouds: Vec<&'a ModelProfile>,
    },
    Checking(&'a Installed),
    Moving(&'a Moving),
    /// Terhubung, tetapi harganya belum diisi.
    Unpriced(&'a ModelProfile),
    /// Terhubung dan berharga, tetapi ruang kerjanya belum mengizinkan cloud.
    CloudOff(&'a ModelProfile),
    /// Terpasang, tetapi belum lulus ujinya.
    Untested(&'a Installed),
    /// Unduhan yang dijeda atau gagal.
    Stuck(&'a Moving),
    Nothing,
}

impl<'a> Standing<'a> {
    fn of(board: &'a Board, shelf: &'a Shelf) -> Self {
        let clouds = || board.models.iter().filter(|model| model.cloud.is_some());
        if has_model(board) {
            let usable = clouds().filter(|model| board.is_cloud_allowed && model.price.is_some());
            return Self::Ready {
                local: board.local.first().map(|model| model.title.as_str()),
                clouds: usable.collect(),
            };
        }
        let is_going = |moving: &&Moving| {
            matches!(
                moving.transfer.state,
                TransferState::Queued | TransferState::Running | TransferState::Verifying
            )
        };
        if let Some(installed) = shelf.installed.iter().find(|installed| installed.is_checking) {
            Self::Checking(installed)
        } else if let Some(moving) = shelf.transfers.iter().find(is_going) {
            Self::Moving(moving)
        } else if let Some(model) = clouds().find(|model| model.price.is_some()) {
            Self::CloudOff(model)
        } else if let Some(model) = clouds().next() {
            Self::Unpriced(model)
        } else if let Some(installed) = shelf.installed.first() {
            Self::Untested(installed)
        } else if let Some(moving) = shelf.transfers.first() {
            Self::Stuck(moving)
        } else {
            Self::Nothing
        }
    }

    /// Judul dan penjelasannya.
    fn words(&self) -> (String, String) {
        match self {
            Self::Ready { local: Some(local), clouds } => (
                format!("Siap. Agen memakai {local}"),
                match clouds.first() {
                    Some(cloud) => format!(
                        "Bekerja di komputer ini, tanpa internet dan tanpa biaya. {} juga siap, dan bisa dipilih di \
                         tiap tugas.",
                        text::connection(cloud)
                    ),
                    None => "Bekerja di komputer ini, tanpa internet dan tanpa biaya.".into(),
                },
            ),
            Self::Ready { local: None, clouds } => {
                let name = clouds.first().map(|model| text::connection(model)).unwrap_or_default();
                let more = if clouds.len() > 1 { " Modelnya bisa dipilih di tiap tugas." } else { "" };
                (
                    format!("Siap. Agen memakai {name}"),
                    format!("Isi tugas dikirim ke sana dengan persetujuan Anda, dan biayanya tercatat di Pemakaian.{more}"),
                )
            }
            Self::Checking(installed) => (
                format!("{} sedang diuji", installed.model.title),
                "COSMUS memeriksa isi filenya, lalu memuatnya sekali ke memori. Tidak ada yang perlu Anda tekan.".into(),
            ),
            Self::Moving(moving) => (
                format!("{} sedang dipasang", moving.title),
                "Anda boleh memakai aplikasi lain. Biarkan COSMUS tetap terbuka sampai selesai.".into(),
            ),
            Self::Unpriced(model) => (
                format!("{} tinggal diisi harganya", text::connection(model)),
                "COSMUS belum mengirim apa pun ke model ini. Dengan harganya, biaya tiap tugas bisa dihitung dan \
                 dibatasi sebelum dikirim."
                    .into(),
            ),
            Self::CloudOff(model) => (
                format!("{} tinggal diizinkan", text::connection(model)),
                "Kuncinya sudah tersimpan. Satu izin lagi supaya ruang kerja ini boleh memakai model cloud.".into(),
            ),
            Self::Untested(installed) => {
                (format!("{} belum bisa dipakai", installed.model.title), text::load_check(installed).text)
            }
            Self::Stuck(moving) => (
                format!("{} belum selesai dipasang", moving.title),
                match moving.transfer.error.as_deref() {
                    Some(code) => text::transfer_error(code).into(),
                    None => "Unduhannya dijeda. Tekan Lanjutkan di bagian Pemasangan.".into(),
                },
            ),
            Self::Nothing => (
                "Agen belum punya model AI".into(),
                "Tanpa model, agen tidak bisa menulis atau menjawab apa pun. Pilih satu cara di bawah. Keduanya bisa \
                 dipakai bersama, dan bisa diganti kapan saja."
                    .into(),
            ),
        }
    }
}

fn offline() -> Stateful<Div> {
    let text = text::either(
        "Mengunduh memerlukan koneksi ke SSO-AUTH. Model yang sudah terpasang tetap bisa dipakai.",
        "Mengunduh memerlukan koneksi internet. Model yang sudah terpasang tetap bisa dipakai.",
    );
    notice("katalog-offline", &Notice::new(Tone::Attention, text))
}

fn reasons_of(offer: &Offer) -> String {
    offer.fit.reasons.iter().map(text::fit_reason).collect::<Vec<_>>().join(" ")
}

/// Repo dan commit yang diunduh.
fn origin(offer: &Offer) -> Div {
    mono("asal", &format!("{} @ {}", offer.entry.repo, short(offer.entry.revision)))
}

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
            "GPU sengaja tidak dipakai, supaya file model dari luar tidak pernah diolah driver GPU. Kecocokan tiap \
             model adalah perkiraan. Ujinya yang memastikan.",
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
    card.children(moving.transfer.error.as_deref().map(|code| line("galat", text::transfer_error(code))))
        .when(moving.transfer.state != TransferState::Failed || moving.received > 0, |card| {
            card.child(advance(moving))
        })
}

/// Batang kemajuan dengan angkanya.
fn advance(moving: &Moving) -> Div {
    let expected = moving.transfer.expected.unwrap_or_default().max(1);
    let percent =
        u8::try_from(u128::from(moving.received) * 100 / u128::from(expected)).unwrap_or(100).min(100);
    let amount = format!("{} dari {} · {percent}%", text::storage(moving.received), text::storage(expected));
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(progress("Kemajuan", percent))
        .child(muted("jumlah", amount))
}

fn installed_row(index: usize, installed: &Installed, shelf: &Shelf, shows_details: bool) -> Stateful<Div> {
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
        .when(shows_details, |card| card.child(mono("asal", &source(model))))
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

fn offer_row(index: usize, offer: &Offer, shows_details: bool) -> Stateful<Div> {
    let entry = offer.entry;
    let about = format!("{} · lisensi {}", text::storage(entry.needs.weights), entry.license);
    let details = format!(
        "{} · konteks sampai {} token · {}",
        entry.quantization,
        text::number(i64::from(entry.needs.max_context)),
        text::skills(entry.skills)
    );
    card(("katalog", index), entry.title, &text::fit(&offer.fit))
        .child(muted("rincian", about))
        .child(muted("kecocokan", reasons_of(offer)))
        .when(shows_details, |card| card.child(muted("kemampuan", details)).child(origin(offer)))
}
