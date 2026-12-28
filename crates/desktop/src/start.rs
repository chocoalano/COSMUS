//! Dari tugas yang siap sampai pengerjaannya dimulai, di halaman Tugas dan di Kantor. Tombolnya tidak pernah mati tanpa
//! jalan keluar: bila belum bisa berjalan, ia membuka yang masih kurang.
//!
//! Tidak ada model cloud yang dipilihkan. Yang belum dipilih disebut namanya di tombolnya, dan yang terbuka hanya
//! pratinjaunya. Isinya baru keluar dari perangkat lewat [`Shell::send`].
//!
//! [`Shell::send`]: crate::sending

use std::collections::HashMap;

use cosmus_app_core::{
    AppService, Board, ModelProfile, OpenedWorkspace, Part, ReadyWork, SIMULATION, Task, new_id,
    rules::{Ability, ExecutionKind},
};
use cosmus_office_sim::Facing;
use gpui::{Context, Div, FontWeight, Role, Stateful, Window, div, prelude::*, px};

use crate::{
    connections::CLOUD,
    desk::Choice,
    models::Way,
    shell::{Page, Screen, Shell},
    sprites::{Look as Character, sprite},
    text::{self, Notice, Tone},
    theme,
    watch::{card, headline},
    widgets::{Control, Look, button, heading, line, muted, pill},
};

/// Yang tampil di Kantor sebelum diringkas menjadi jumlah.
const READY_SHOWN: usize = 3;

/// Yang terjadi bila orang ingin sebuah tugas dikerjakan sekarang.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next<'a> {
    /// Langsung dikerjakan di perangkat ini.
    Run,
    /// Pratinjau untuk model cloud ini. `is_chosen` bila orangnya sudah memilihnya.
    Review { model: &'a ModelProfile, is_chosen: bool },
    /// Beberapa model cloud terhubung, dan belum ada yang dipilih.
    Choose,
    /// Modelnya terhubung, tetapi ruang kerjanya belum mengizinkan cloud.
    Allow,
    /// Modelnya siap, tetapi harganya belum diisi. Tanpa itu biayanya tidak bisa diperkirakan.
    Price(&'a ModelProfile),
    /// Belum ada model sama sekali.
    Connect,
}

/// Model yang dipilih orangnya didahulukan, lalu yang ada di perangkat ini.
pub(crate) fn next<'a>(kind: ExecutionKind, chosen: Option<&'a ModelProfile>, board: &'a Board) -> Next<'a> {
    let mut clouds = board.models.iter().filter(|model| model.cloud.is_some());
    match chosen {
        _ if kind == ExecutionKind::Rules => Next::Run,
        Some(_) if !board.is_cloud_allowed => Next::Allow,
        Some(model) => review(model, true),
        None if !board.local.is_empty() => Next::Run,
        None => match (clouds.next(), clouds.next()) {
            (None, _) => Next::Connect,
            _ if !board.is_cloud_allowed => Next::Allow,
            (Some(model), None) => review(model, false),
            _ => Next::Choose,
        },
    }
}

const fn review(model: &ModelProfile, is_chosen: bool) -> Next<'_> {
    if model.price.is_some() { Next::Review { model, is_chosen } } else { Next::Price(model) }
}

impl Shell {
    fn next_of<'a>(&'a self, kind: ExecutionKind, board: &'a Board) -> Next<'a> {
        next(kind, self.chosen_cloud(), board)
    }

    // Halaman Tugas

    /// Tombol utama tugas yang siap. `again` bila tugasnya pernah dikerjakan.
    pub(crate) fn start_buttons(
        &self,
        task: &Task,
        board: &Board,
        again: bool,
        look: Look,
        cx: &mut Context<Self>,
    ) -> Vec<Control> {
        let is_ready = self.busy.is_none();
        if let Some(needed) = task.waits_for.iter().find(|needed| !needed.is_approved) {
            let id = needed.task_id.clone();
            let open = cx.listener(move |shell, _, window, cx| shell.choose_task(id.clone(), window, cx));
            let open = button("buka-prasyarat", "Buka tugas yang ditunggu", look, is_ready, open);
            return vec![open.aria_label(format!("Buka tugas yang ditunggu: {}", needed.title))];
        }
        let only = match self.next_of(task.template.kind(), board) {
            Next::Run => button(
                "jalankan",
                if again { "Jalankan lagi" } else { "Jalankan" },
                look,
                is_ready,
                cx.listener(|shell, _, window, cx| shell.start_task(window, cx)),
            ),
            Next::Review { is_chosen: true, .. } => button(
                "tinjau-kirim",
                "Tinjau pengiriman",
                look,
                is_ready,
                cx.listener(|shell, _, window, cx| shell.preview_sending(window, cx)),
            ),
            Next::Review { model, is_chosen: false } => {
                let choice = Choice::Cloud(model.id.clone());
                button(
                    "pakai-model",
                    format!("Tinjau pengiriman ke {}", text::connection(model)),
                    look,
                    is_ready,
                    cx.listener(move |shell, _, window, cx| {
                        shell.choose_model(choice.clone(), cx);
                        shell.preview_sending(window, cx);
                    }),
                )
            }
            Next::Choose => button(
                "pilih-model",
                "Pilih model",
                look,
                is_ready,
                cx.listener(|shell, _, window, cx| {
                    if let Some(desk) = &shell.desk {
                        desk.first_model.focus(window, cx);
                        shell.scroll.follow_focus();
                    }
                }),
            ),
            Next::Allow | Next::Price(_) | Next::Connect => {
                return self.ways_out(task.template.kind(), board, look, cx);
            }
        };
        vec![only]
    }

    /// Yang membereskan model yang belum ada atau belum diizinkan. Kosong bila perannya tidak boleh mengubahnya, dan
    /// kalimat di atasnya menyebut siapa yang boleh.
    fn ways_out(
        &self,
        kind: ExecutionKind,
        board: &Board,
        look: Look,
        cx: &mut Context<Self>,
    ) -> Vec<Control> {
        if !self.may(Ability::Connect) {
            return Vec::new();
        }
        let cloud =
            cx.listener(|shell: &mut Self, _: &gpui::ClickEvent, window, cx| shell.open_cloud(window, cx));
        match self.next_of(kind, board) {
            Next::Allow => vec![button("izinkan-model", "Izinkan model cloud", look, true, cloud)],
            Next::Price(model) => {
                let id = model.id.clone();
                let fill = cx.listener(move |shell, _, window, cx| {
                    shell.open_cloud(window, cx);
                    shell.fill_price(id.clone(), window, cx);
                });
                vec![button("isi-harga-model", "Isi harga model", look, self.busy.is_none(), fill)]
            }
            Next::Connect => {
                let install = cx.listener(|shell, _, window, cx| {
                    shell.turn_to(Page::Models, window, cx);
                    shell.choose_way(Way::Here, cx);
                });
                let mut ways = vec![button("pasang-model", "Pasang model", look, true, install)];
                if self.offers(Part::Cloud) {
                    ways.push(button(
                        "hubungkan-cloud",
                        "Hubungkan model cloud",
                        Look::Secondary,
                        true,
                        cloud,
                    ));
                }
                ways
            }
            Next::Run | Next::Review { .. } | Next::Choose => Vec::new(),
        }
    }

    /// Bagian Model cloud di halaman Model AI.
    pub(crate) fn open_cloud(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.turn_to(Page::Models, window, cx);
        self.choose_way(Way::Cloud, cx);
        self.scroll.go_to(CLOUD);
    }

    // Kantor

    /// Tombol untuk agen yang tugasnya bisa dimulai sekarang: ID tugasnya dan labelnya.
    pub(crate) fn agents_ready(&self, opened: &OpenedWorkspace) -> HashMap<String, (String, &'static str)> {
        let board = &*opened.board;
        let of = |work: &ReadyWork| {
            let is_shown = board.assignments.get(&work.agent_id)?.task_id == work.task_id;
            let label = self.start_label(work, board).filter(|_| is_shown)?;
            Some((work.agent_id.clone(), (work.task_id.clone(), label)))
        };
        board.ready.iter().filter_map(of).collect()
    }

    /// `None` bila tugasnya belum bisa dimulai dari Kantor, atau perannya tidak boleh memulainya.
    fn start_label(&self, work: &ReadyWork, board: &Board) -> Option<&'static str> {
        if work.waits_for.is_some() || !self.may(Ability::ChangeWork) {
            return None;
        }
        match self.next_of(work.template.kind(), board) {
            Next::Run => Some("Jalankan"),
            Next::Review { .. } => Some("Tinjau pengiriman"),
            Next::Choose | Next::Allow | Next::Price(_) | Next::Connect => None,
        }
    }

    /// Memulai sebuah tugas tanpa meninggalkan Kantor. Yang memakai model cloud membuka pratinjaunya di Tugas.
    pub(crate) fn start_from_office(&mut self, task_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(board) = self.board() else { return };
        let Some(work) = board.ready.iter().find(|work| work.task_id == task_id).cloned() else { return };
        match self.next_of(work.template.kind(), board) {
            Next::Run => self.start_ready(work, window, cx),
            Next::Review { model, .. } => {
                let choice = Choice::Cloud(model.id.clone());
                self.open_task(work.project_id, work.task_id.clone(), window, cx);
                if let Some(desk) = self.desk.as_mut().filter(|desk| desk.form.is_none()) {
                    desk.model = Some(choice);
                    desk.previews = Some(work.task_id);
                }
            }
            Next::Choose | Next::Allow | Next::Price(_) | Next::Connect => {
                self.open_task(work.project_id, work.task_id, window, cx);
            }
        }
    }

    fn start_ready(&mut self, work: ReadyWork, window: &mut Window, cx: &mut Context<Self>) {
        let agents = self.opened().map(|opened| opened.office.agents.as_slice()).unwrap_or_default();
        let agent = agents.iter().find(|agent| agent.id == work.agent_id);
        let begun =
            format!("{} mulai mengerjakan {}.", agent.map_or("Agen", |agent| &agent.name), work.title);
        let picked = self.picked_for(&work.task_id);
        let model_ref = self.chosen_local().map(|model| model.model_ref.clone());
        let (id, version, key) = (work.task_id.clone(), work.version, new_id());
        let start = move |app: &AppService| {
            app.start_ready(&id, version, model_ref.as_deref(), picked.as_deref(), &key)
        };
        let then =
            move |shell: &mut Self, run: Option<String>, window: &mut Window, cx: &mut Context<Self>| {
                if run.is_some() {
                    shell.drop_picked(&work.task_id);
                    shell.notice = Some(Notice::new(Tone::Good, begun));
                } else {
                    // Bahannya belum ada. Halaman tugasnya menjelaskan apa yang kurang.
                    shell.open_task(work.project_id, work.task_id, window, cx);
                }
            };
        self.act("Memulai…", start, then, window, cx);
    }

    /// Sesudah tugasnya terbuka. Yang bahannya belum ada tidak langsung ditawarkan untuk dikirim.
    pub(crate) fn resume_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(wanted) = self.desk.as_mut().and_then(|desk| desk.previews.take()) else { return };
        let is_open = self.chosen_task().is_some_and(|task| task.id == wanted);
        let is_lacking = self.board().is_none_or(|board| self.lack(board).is_some());
        if is_open && !is_lacking && self.screen() == Screen::Tasks {
            self.preview_sending(window, cx);
        }
    }

    /// Tugas yang bisa dimulai sekarang, dari semua proyek. Tidak tampil bila tidak ada.
    pub(crate) fn ready_card(
        &self,
        opened: &OpenedWorkspace,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let (palette, board) = (theme::now(), &*opened.board);
        let (free, held): (Vec<_>, Vec<_>) = board.ready.iter().partition(|work| work.waits_for.is_none());
        if free.is_empty() {
            return None;
        }
        let rows = free.iter().take(READY_SHOWN).enumerate().map(|(index, work)| {
            let row = self.ready_row(index, work, opened, width, cx);
            row.when(index > 0, |row| row.border_t_1().border_color(palette.border))
        });
        let rows: Vec<_> = rows.collect();
        let left = free.len() - rows.len();
        let count =
            pill("siap-jumlah", &Notice::new(Tone::Good, format!("{} siap", text::count(free.len()))));
        let count = count.flex_none().px(px(10.)).gap(px(6.)).text_size(px(12.));
        let needs_model = free.iter().any(|work| work.template.kind() == ExecutionKind::Model);
        let ways = self.ways_out(ExecutionKind::Model, board, Look::Secondary, cx);
        let list = div()
            .id("siap-daftar")
            .role(Role::List)
            .aria_label("Tugas yang siap dijalankan")
            .w_full()
            .flex()
            .flex_col()
            .children(rows);
        let card = card("siap", "Siap dijalankan")
            .gap_2()
            .child(headline(heading("siap-judul", "Siap dijalankan")).child(count))
            .child(list)
            .when(needs_model, |card| {
                let ways = ways.into_iter().map(|way| way.h(px(36.)).px(px(13.)));
                let ways: Vec<_> = ways.collect();
                card.child(small("siap-model-tugas", self.who_works(board))).when(!ways.is_empty(), |card| {
                    card.child(div().flex().flex_wrap().gap_2().children(ways))
                })
            })
            .when(!held.is_empty(), |card| {
                let count = text::count(held.len());
                card.child(small(
                    "siap-tertahan",
                    format!("{count} tugas lain menunggu tugas sebelumnya disetujui."),
                ))
            })
            .when(left > 0, |card| {
                let more = button(
                    "siap-sisa",
                    format!("Lihat {} lagi di Tugas", text::count(left)),
                    Look::Plain,
                    true,
                    cx.listener(|shell, _, window, cx| shell.turn_to(Page::Tasks, window, cx)),
                );
                card.child(more.w_full().text_color(palette.focus))
            });
        Some(card)
    }

    /// Siapa yang mengerjakan tugas model di kartu itu, atau apa yang masih kurang.
    fn who_works(&self, board: &Board) -> String {
        match self.next_of(ExecutionKind::Model, board) {
            Next::Run => match self.chosen_local() {
                Some(model) if model.scope == SIMULATION => {
                    format!("Dikerjakan {} di perangkat ini, bukan model sungguhan.", model.title)
                }
                Some(model) => format!("Dikerjakan {} di perangkat ini.", model.title),
                None => String::new(),
            },
            Next::Review { model, .. } => {
                format!("Dikirim ke {} sesudah Anda meninjau isinya.", text::connection(model))
            }
            Next::Choose => "Ada beberapa model cloud. Pilih salah satunya di halaman tugasnya.".into(),
            Next::Allow => self.whose_turn("Ruang kerja ini belum mengizinkan model cloud."),
            Next::Price(model) => self.whose_turn(&no_price(model)),
            Next::Connect => self.whose_turn("Belum ada model yang bisa mengerjakan tugas ini."),
        }
    }

    fn whose_turn(&self, lacking: &str) -> String {
        let ask = if self.may(Ability::Connect) { "" } else { " Minta pemilik atau admin mengaturnya." };
        format!("{lacking}{ask}")
    }

    fn ready_row(
        &self,
        index: usize,
        work: &ReadyWork,
        opened: &OpenedWorkspace,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        /// Mulai lebar kartu ini, tombol yang labelnya panjang berada di samping judulnya.
        const BESIDE: f32 = 400.;
        let is_ready = self.busy.is_none();
        let agent = opened.office.agents.iter().find(|agent| agent.id == work.agent_id);
        let project = opened.board.projects.iter().find(|project| project.id == work.project_id);
        let names = [agent.map(|agent| agent.name.as_str()), project.map(|project| project.name.as_str())];
        let detail = names.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let label = self.start_label(work, &opened.board);
        let (project, id) = (work.project_id.clone(), work.task_id.clone());
        let action = match label {
            Some(label) => button(
                format!("mulai-{index}"),
                label,
                Look::Primary,
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.start_from_office(&id, window, cx)),
            ),
            None => button(
                format!("buka-siap-{index}"),
                "Buka tugas",
                Look::Secondary,
                is_ready,
                cx.listener(move |shell, _, window, cx| {
                    shell.open_task(project.clone(), id.clone(), window, cx);
                }),
            ),
        };
        let action = action.aria_label(format!("{}: {}", label.unwrap_or("Buka tugas"), work.title));
        let action = action.h(px(36.)).px(px(14.));
        let words = div()
            .flex_1()
            .min_w_0()
            .child(
                line("judul", work.title.clone())
                    .line_height(px(19.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_clamp(2)
                    .text_ellipsis(),
            )
            .child(muted("rincian", detail).text_size(px(13.)).line_height(px(18.)).truncate());
        let face = agent.map(|agent| sprite(Character::of(&agent.sprite), Facing::Down, None, 1.));
        let face = div().w(px(34.)).flex_none().flex().justify_center().children(face);
        let summary = div().w_full().flex().items_center().gap_3().child(face).child(words);
        let row = div().id(("siap", index)).role(Role::ListItem).w_full().py(px(10.));
        if width >= BESIDE || label != Some("Tinjau pengiriman") {
            row.child(summary.child(action))
        } else {
            row.flex().flex_col().gap(px(10.)).child(summary).child(action.w_full())
        }
    }
}

/// Koneksi dari versi sebelum ada batas biaya belum punya harga.
pub(crate) fn no_price(model: &ModelProfile) -> String {
    let name = text::connection(model);
    format!(
        "Harga {name} belum diisi, jadi biayanya tidak bisa diperkirakan dan belum ada yang bisa dikirim."
    )
}

fn small(id: &'static str, content: String) -> Div {
    muted(id, content).text_size(px(13.)).line_height(px(18.))
}
