//! Di samping dan di bawah kantor: monitoring, antrean persetujuan, dan aktivitas terbaru.

use cosmus_app_core::{
    Activity, Board, Load, OpenedWorkspace, Subject, WorkerState,
    rules::{Ability, TaskStatus},
    spelled,
};
use gpui::{AnyElement, App, ClickEvent, Context, Div, Role, Stateful, Window, div, prelude::*, px};

use crate::{
    flows::Shown,
    shell::{Page, Shell},
    text::{self, Notice, Tone},
    theme,
    widgets::{self, Control, Look, button, chip, choice_row, fact, heading, line, muted, panel, progress},
};

/// Yang tampil di antrean sebelum diringkas menjadi jumlah.
const WAITING_SHOWN: usize = 4;
const UNREAD: &str = "Tidak tersedia";
const MEASURING: &str = "Mengukur…";

impl Shell {
    /// Monitoring dan antrean, yang paling mendesak lebih dulu.
    pub(crate) fn watch_cards(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let load = self.snapshot().and_then(|snapshot| snapshot.load.as_ref());
        let (waiting, total) = self.waiting_card(opened, cx);
        [waiting.into_any_element(), monitor_card(load, &opened.board, total).into_any_element()]
    }

    /// Kartu antrean beserta jumlahnya, yang juga dipakai Monitoring supaya keduanya selalu sama.
    fn waiting_card(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> (Stateful<Div>, usize) {
        let is_ready = self.busy.is_none();
        let flows: Vec<_> = self.waiting_flows().collect();
        let mut results: Vec<_> = opened
            .office
            .agents
            .iter()
            .filter_map(|agent| Some((agent, opened.board.assignments.get(&agent.id)?)))
            .filter(|(_, work)| work.status == TaskStatus::Review && self.may(Ability::Review))
            .collect();
        results.sort_by(|(_, a), (_, b)| a.title.cmp(&b.title));
        let total = flows.len() + results.len();
        let flows = flows.into_iter().enumerate().map(|(index, flow)| {
            let run_id = flow.id.clone();
            let title = spelled(&flow.title).into_owned();
            let open =
                cx.listener(move |shell, _, window, cx| shell.open_consent(run_id.clone(), window, cx));
            let detail = format!("Otomasi · {}", text::when(flow.created_at_ms));
            waiting_row(format!("antrean-otomasi-{index}"), title, detail, is_ready, open)
        });
        let flows: Vec<_> = flows.collect();
        let results = results.into_iter().enumerate().map(|(index, (agent, work))| {
            let (project, task) = (work.project_id.clone(), work.task_id.clone());
            let open = cx.listener(move |shell, _, window, cx| {
                shell.open_task(project.clone(), task.clone(), window, cx);
            });
            let detail = if work.is_stuck {
                format!("{} butuh bantuan Anda", agent.name)
            } else {
                format!("Hasil dari {}", agent.name)
            };
            waiting_row(format!("antrean-hasil-{index}"), work.title.clone(), detail, is_ready, open)
        });
        let rows: Vec<_> = flows.into_iter().chain(results).take(WAITING_SHOWN).collect();
        let left = total - rows.len();
        let card = card("antrean", "Antrean persetujuan")
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(heading("antrean-judul", "Antrean persetujuan"))
                    .when(total > 0, |head| {
                        let count = format!("{} menunggu", text::count(total));
                        head.child(chip("antrean-jumlah", &Notice::new(Tone::Attention, count)))
                    }),
            )
            .when(total == 0, |card| {
                card.child(muted("antrean-kosong", "Tidak ada yang menunggu keputusan Anda."))
            })
            .children(rows)
            .when(left > 0, |card| {
                let text = format!("Dan {} lagi di Tugas.", text::count(left));
                card.child(muted("antrean-sisa", text))
            });
        (card, total)
    }

    /// Delapan yang terbaru, apa pun saringan di halaman Riwayat.
    pub(crate) fn recent_card(&self, board: &Board, cx: &mut Context<Self>) -> Stateful<Div> {
        let entries = &board.recent.entries;
        let rows = entries.iter().map(|entry| self.activity_row("aktivitas", entry, cx)).collect::<Vec<_>>();
        card("aktivitas", "Aktivitas terbaru")
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(heading("aktivitas-judul", "Aktivitas terbaru"))
                    .child(
                        button(
                            "semua-aktivitas",
                            "Lihat semua",
                            Look::Plain,
                            true,
                            cx.listener(|shell, _, window, cx| shell.turn_to(Page::History, window, cx)),
                        )
                        .aria_label("Lihat semua aktivitas di Riwayat")
                        .h(px(36.)),
                    ),
            )
            .when(entries.is_empty(), |card| {
                card.child(muted("aktivitas-kosong", "Belum ada aktivitas di ruang kerja ini."))
            })
            .child(
                div()
                    .id("aktivitas-daftar")
                    .role(Role::List)
                    .aria_label("Aktivitas terbaru")
                    .flex()
                    .flex_col()
                    .children(rows),
            )
    }

    /// Satu baris aktivitas. Yang terkait tugas atau run otomasi bisa dibuka.
    pub(crate) fn activity_row(
        &self,
        list: &'static str,
        entry: &Activity,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = theme::now();
        let is_narrow = self.width < 900.;
        let action = text::audit_action(&entry.action).to_owned();
        let actor = entry.actor.clone().unwrap_or_else(|| "COSMUS".into());
        let who = entry.agent.as_ref().map_or(actor.clone(), |agent| format!("{actor} · agen {agent}"));
        let end = text::activity_end(entry);
        let reason = text::activity_reason(entry);
        let (subject, open) = match &entry.subject {
            Subject::Task { title, .. } => (Some(title.clone()), Some("Buka tugas")),
            Subject::Flow(id) => {
                let known = self.board().and_then(|board| board.flows.iter().find(|flow| flow.id == *id));
                (known.map(|flow| spelled(&flow.title).into_owned()), known.map(|_| "Buka run"))
            }
            Subject::Other(..) => (None, None),
        };
        let label = [Some(text::when(entry.at_ms)), Some(action.clone()), subject.clone(), Some(who.clone())]
            .into_iter()
            .flatten()
            .chain([end.text.clone()])
            .chain(reason.clone())
            .collect::<Vec<_>>()
            .join(", ");
        let open = open.map(|label| {
            let subject = entry.subject.clone();
            button(
                format!("{list}-buka-{}", entry.sequence),
                label,
                Look::Plain,
                self.busy.is_none(),
                cx.listener(move |shell, _, window, cx| shell.open_subject(&subject, window, cx)),
            )
            .h(px(32.))
            .px_3()
            .text_size(px(13.))
        });
        let when = muted("waktu", text::when(entry.at_ms)).text_size(px(13.));
        div()
            .id((list, entry.sequence as usize))
            .role(Role::ListItem)
            .aria_label(label)
            .w_full()
            .py_2()
            .flex()
            .items_center()
            .gap_3()
            .border_t_1()
            .border_color(palette.border)
            .when(!is_narrow, |row| row.child(when.flex_none().w(px(150.))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(px(14.)).line_height(px(20.)).truncate().child(match &subject {
                        Some(subject) => format!("{action}: {subject}"),
                        None => action,
                    }))
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(palette.muted_foreground)
                            .child(match (is_narrow, reason) {
                                (true, Some(reason)) => {
                                    format!("{} · {who} · {reason}", text::when(entry.at_ms))
                                }
                                (true, None) => format!("{} · {who}", text::when(entry.at_ms)),
                                (false, Some(reason)) => format!("{who} · {reason}"),
                                (false, None) => who,
                            }),
                    ),
            )
            .child(div().flex_none().child(chip("hasil", &end)))
            .children(open)
    }

    pub(crate) fn open_subject(&mut self, subject: &Subject, window: &mut Window, cx: &mut Context<Self>) {
        match subject {
            Subject::Task { project_id, task_id, run_id, .. } => {
                self.open_task(project_id.clone(), task_id.clone(), window, cx);
                if let Some(desk) = &mut self.desk {
                    desk.shown_run.clone_from(run_id);
                }
            }
            Subject::Flow(id) => {
                self.turn_to(Page::Workflows, window, cx);
                self.show_in_workflows(Shown::Flow(id.clone()), cx);
            }
            Subject::Other(..) => {}
        }
    }
}

fn waiting_row(
    id: String,
    title: String,
    detail: String,
    is_enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Control {
    choice_row(id, format!("Tinjau {title}, {detail}"), false, is_enabled, on_click)
        .child(div().w_full().truncate().text_size(px(14.)).child(title))
        .child(muted("rincian", detail).text_size(px(12.)).line_height(px(16.)).truncate())
}

fn card(id: &'static str, label: &'static str) -> Stateful<Div> {
    panel()
        .id(id)
        .debug_selector(|| id.into())
        .role(Role::Group)
        .aria_label(label)
        .p_4()
        .flex()
        .flex_col()
        .gap_3()
}

/// Angka dari cuplikan terakhir. Yang tidak terbaca disebut tidak tersedia, bukan nol.
fn monitor_card(load: Option<&Load>, board: &Board, waiting: usize) -> Stateful<Div> {
    let last = load.and_then(|load| load.samples.last());
    // Pemakaian CPU adalah selisih dua pengukuran, jadi pengukuran pertama belum punya nilainya.
    let is_first = load.is_some_and(|load| load.samples.len() == 1);
    let share = |value: Option<u16>| {
        value.map(|value| (format!("{},{} %", value / 10, value % 10), Some((value / 10) as u8)))
    };
    let ram = last.and_then(|last| {
        let (used, total) = (last.ram_used?, last.ram_total.filter(|total| *total > 0)?);
        let words = format!("{} dari {}", text::memory(used), text::memory(total));
        Some((words, Some((used * 100 / total).min(100) as u8)))
    });
    let pulse = board.pulse;
    let running = format!("{} berjalan · {} antre", pulse.running, pulse.queued);
    let meters = [
        ("cpu-cosmus", "CPU COSMUS", last.and_then(|last| share(last.own_cpu))),
        ("cpu-perangkat", "CPU perangkat", last.and_then(|last| share(last.device_cpu))),
        (
            "ram-cosmus",
            "RAM COSMUS",
            last.and_then(|last| last.own_ram).map(|bytes| (text::memory(bytes), None)),
        ),
        ("ram-perangkat", "RAM perangkat", ram),
        (
            "disk",
            "Disk tersedia untuk ruang kerja",
            last.and_then(|last| last.disk_free).map(|bytes| (text::storage(bytes), None)),
        ),
    ];
    let meters = meters.map(|(id, label, value)| {
        let unread = if is_first && id.starts_with("cpu") { MEASURING } else { UNREAD };
        let (words, percent) = value.unwrap_or_else(|| (unread.to_owned(), None));
        div()
            .id(id)
            .role(Role::Group)
            .aria_label(format!("{label}: {words}"))
            .flex()
            .flex_col()
            .gap_1()
            .text_size(px(13.))
            .child(fact("label", label, widgets::text("nilai", words)))
            .children(percent.map(|percent| progress(label, percent)))
    });
    let updated = match (load, last) {
        (Some(load), Some(last)) if load.age_s > 0 => {
            let text =
                format!("Data lama: diukur {} yang lalu, pukul {}", age(load.age_s), text::time(last.at_ms));
            chip("diperbarui", &Notice::new(Tone::Attention, text))
        }
        (_, Some(last)) => muted("diperbarui", format!("Diperbarui pukul {}", text::time(last.at_ms))),
        (_, None) => muted("diperbarui", MEASURING),
    };
    card("monitoring", "Monitoring")
        .child(heading("monitoring-judul", "Monitoring"))
        .children(meters)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .text_size(px(13.))
                .child(fact("run", "Run", widgets::text("run-nilai", running)))
                .child(fact(
                    "menunggu",
                    "Menunggu persetujuan",
                    widgets::text("menunggu-nilai", text::count(waiting)),
                ))
                .child(fact("worker", "Pekerja latar", chip("worker-nilai", &workers(load)))),
        )
        .children(ailing(load).map(|text| line("worker-rincian", text).text_size(px(12.))))
        .child(updated.text_size(px(12.)))
}

fn age(seconds: i64) -> String {
    match seconds {
        ..60 => format!("{seconds} detik"),
        60..3_600 => format!("{} menit", seconds / 60),
        _ => format!("{} jam", seconds / 3_600),
    }
}

fn is_well(state: WorkerState) -> bool {
    matches!(state, WorkerState::Ready | WorkerState::Busy)
}

fn workers(load: Option<&Load>) -> Notice {
    let all = load.map(|load| load.workers.as_slice()).unwrap_or_default();
    let well = all.iter().filter(|worker| is_well(worker.state)).count();
    let busy = all.iter().filter(|worker| worker.state == WorkerState::Busy).count();
    match (all.len(), busy) {
        (0, _) => Notice::new(Tone::Info, UNREAD),
        (total, 0) if well == total => Notice::new(Tone::Good, format!("{total} siap")),
        (total, busy) if well == total => {
            Notice::new(Tone::Good, format!("{} siap · {busy} bekerja", total - busy))
        }
        (total, _) => Notice::new(Tone::Attention, format!("{} dari {total} terganggu", total - well)),
    }
}

/// Pekerja yang terganggu, beserta keadaannya.
fn ailing(load: Option<&Load>) -> Option<String> {
    let ill = load?.workers.iter().filter(|worker| !is_well(worker.state));
    let words: Vec<_> = ill
        .map(|worker| {
            let state = match worker.state {
                WorkerState::Paused => "menunggu ruang disk",
                WorkerState::Restarting => "dimulai lagi",
                _ => "tidak menjawab",
            };
            format!("{} {state}", text::duty(worker.name))
        })
        .collect();
    (!words.is_empty()).then(|| format!("{}.", words.join(", ")))
}

#[cfg(test)]
mod tests {
    use cosmus_app_core::Worker;

    use super::*;

    #[test]
    fn a_missing_reading_is_never_shown_as_zero() {
        assert_eq!(workers(None).text, UNREAD);
        assert_eq!(ailing(None), None);
        let worker = |name, state| Worker { name, state };
        let load = Load {
            workers: vec![worker("cloud", WorkerState::Ready), worker("local", WorkerState::Silent)],
            ..Load::default()
        };
        assert_eq!(workers(Some(&load)).text, "1 dari 2 terganggu");
        assert_eq!(ailing(Some(&load)).unwrap(), "Pekerjaan lokal tidak menjawab.");
        assert_eq!([age(50), age(130), age(7_300)], ["50 detik", "2 menit", "2 jam"]);
    }
}
