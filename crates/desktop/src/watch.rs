//! Kolom kanan Kantor: antrean persetujuan, monitoring, dan aktivitas terbaru.

use std::{collections::HashMap, iter};

use cosmus_app_core::{
    Activity, Agent, Assignment, Board, ControlRun, ControlStep, Flow, GuestRequest, Load, MissionCall,
    MissionRun, OpenedWorkspace, Outcome, Sample, Subject, WorkerState,
    automation::FlowStatus,
    rules::{Ability, TaskStatus},
    spelled,
};
use cosmus_office_sim::Facing;
use gpui::{
    AnyElement, Context, Div, FontWeight, HighlightStyle, Role, Stateful, StyledText, Window, div,
    prelude::*, px,
};

use crate::{
    control,
    flows::Shown,
    guests, missions,
    shell::{Page, Shell},
    sprites::{Look as Character, sprite},
    text::{self, Notice, Tone},
    theme,
    widgets::{
        self, Control, Icon, Look, button, chip, digits, disc, heading, icon, line, muted, panel, pill,
        pressable,
    },
};

/// Yang tampil di antrean sebelum diringkas menjadi jumlah.
const WAITING_SHOWN: usize = 3;
const RECENT_SHOWN: usize = 5;
/// Mulai lebar kartu ini, tombol tinjau berada di samping ringkasannya.
const BESIDE: f32 = 400.;
/// Mulai lebar kartu ini, angka Monitoring memakai huruf yang lebih besar.
const WIDE_FIGURES: f32 = 380.;
/// Aplikasi yang disebut namanya di antrean.
const APPS_NAMED: usize = 2;
const UNREAD: &str = "Data belum tersedia";
const MEASURING: &str = "Mengukur…";

/// Yang menunggu keputusan pengguna ini.
pub(crate) enum Wanted<'a> {
    /// Otorisasi: langkah yang akan dijalankan di aplikasi lain, atau dikirim.
    Act(&'a Flow),
    /// Satu langkah yang dipilih AI. Jawabannya hanya ditunggu lima menit.
    Allow(&'a ControlRun, &'a ControlStep),
    /// Sesi yang diminta agen coding. Berakhir sendiri sesudah lima menit.
    Host(&'a GuestRequest),
    /// Satu panggilan connector yang dipilih AI. Juga hanya ditunggu lima menit.
    Call(&'a MissionRun, &'a MissionCall),
    /// Run dengan langkah yang akibatnya hanya bisa dipastikan orang.
    Check(&'a Flow),
    /// Hasil atau draf seorang agen.
    Read(&'a Agent, &'a Assignment),
}

impl Shell {
    /// Langkah AI lebih dulu karena waktunya paling pendek, lalu otorisasi lain dan yang perlu dipastikan, masing-masing
    /// dari yang paling lama menunggu. Terakhir hasil
    /// menurut judulnya.
    pub(crate) fn wanted<'a>(&'a self, opened: &'a OpenedWorkspace) -> Vec<Wanted<'a>> {
        let may_review = self.may(Ability::Review);
        let work = |agent: &'a Agent| Some((agent, opened.board.assignments.get(&agent.id)?));
        let mut results: Vec<_> = opened.office.agents.iter().filter_map(work).collect();
        results.retain(|(_, work)| may_review && work.status == TaskStatus::Review);
        results.sort_by(|(_, a), (_, b)| a.title.cmp(&b.title));
        let results = results.into_iter().map(|(agent, work)| Wanted::Read(agent, work));
        // Papannya mulai dari yang terbaru.
        let mut asks: Vec<_> = self.waiting_flows().collect();
        asks.reverse();
        asks.sort_by_key(|flow| flow.created_at_ms);
        let may_resolve = self.may(Ability::RequestRun);
        let is_unsure = |flow: &&Flow| may_resolve && flow.status == FlowStatus::NeedsConfirmation;
        let mut unsure: Vec<_> = opened.board.flows.iter().rev().filter(is_unsure).collect();
        unsure.sort_by_key(|flow| flow.created_at_ms);
        let unsure = unsure.into_iter().map(Wanted::Check);
        let steps = self.waiting_controls().map(|(run, step)| Wanted::Allow(run, step));
        let calls = self.waiting_calls().map(|(run, call)| Wanted::Call(run, call));
        let hosts = self.guest_requests().iter().map(Wanted::Host);
        steps
            .chain(calls)
            .chain(hosts)
            .chain(asks.into_iter().map(Wanted::Act))
            .chain(unsure)
            .chain(results)
            .collect()
    }

    /// Berapa yang menunggu keputusan pengguna ini, sama seperti di kartu antreannya.
    pub(crate) fn waits_for_me(&self, opened: &OpenedWorkspace) -> usize {
        self.wanted(opened).len()
    }

    /// Agen yang permintaannya ada di antrean, beserta keadaannya. Yang tidak punya permintaan tidak disebut.
    pub(crate) fn agents_waiting(&self, opened: &OpenedWorkspace) -> HashMap<String, Notice> {
        let of = |wanted: &Wanted<'_>| match wanted {
            Wanted::Act(flow) | Wanted::Check(flow) => {
                let agent = reporter(flow, opened)?;
                Some((agent.id.clone(), text::flow_status(flow.status)))
            }
            Wanted::Allow(..) | Wanted::Call(..) | Wanted::Host(_) => None,
            Wanted::Read(agent, work) if work.is_stuck => {
                Some((agent.id.clone(), Notice::new(Tone::Attention, "Butuh bantuan Anda")))
            }
            Wanted::Read(agent, work) => Some((agent.id.clone(), text::task_status(work.status))),
        };
        self.wanted(opened).iter().filter_map(of).collect()
    }

    /// Antrean, Monitoring, dan aktivitas, masing-masing selebar `width`.
    pub(crate) fn watch_cards(
        &self,
        opened: &OpenedWorkspace,
        width: f32,
        cx: &mut Context<Self>,
    ) -> (Stateful<Div>, Stateful<Div>, Stateful<Div>) {
        (
            self.waiting_card(opened, width, cx),
            self.monitor_card(&opened.board, width, cx),
            self.recent_card(&opened.board, cx),
        )
    }

    fn waiting_card(&self, opened: &OpenedWorkspace, width: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let palette = theme::now();
        let wanted = self.wanted(opened);
        let total = wanted.len();
        let rows: Vec<_> = wanted
            .into_iter()
            .take(WAITING_SHOWN)
            .enumerate()
            .map(|(index, wanted)| {
                let row = self.waiting_row(index, &wanted, opened, width >= BESIDE, cx);
                row.when(index > 0, |row| row.border_t_1().border_color(palette.border))
            })
            .collect();
        let left = total - rows.len();
        card("antrean", "Antrean persetujuan")
            .child(headline(heading("antrean-judul", "Antrean persetujuan")).when(total > 0, |head| {
                let count = format!("{} menunggu", text::count(total));
                let count = pill("antrean-jumlah", &Notice::new(Tone::Attention, count));
                head.child(count.flex_none().px(px(10.)).gap(px(6.)).text_size(px(12.)))
            }))
            .when(total == 0, |card| card.child(muted("antrean-kosong", "Tidak ada yang menunggu Anda.")))
            .when(total > 0, |card| {
                card.child(
                    div()
                        .id("antrean-daftar")
                        .role(Role::List)
                        .aria_label("Yang menunggu keputusan Anda")
                        .w_full()
                        .px_3()
                        .rounded(px(theme::RADIUS_INSET))
                        .bg(palette.caution)
                        .flex()
                        .flex_col()
                        .children(rows),
                )
            })
            .when(left > 0, |card| {
                let more = button(
                    "antrean-sisa",
                    format!("Lihat semua ({})", text::count(total)),
                    Look::Plain,
                    true,
                    cx.listener(|shell, _, window, cx| shell.turn_to(Page::Queue, window, cx)),
                );
                card.child(more.w_full().text_color(palette.focus))
            })
    }

    /// Satu permintaan: siapa, apa, ke mana, dan kapan. Tombolnya hanya membuka rinciannya.
    fn waiting_row(
        &self,
        index: usize,
        wanted: &Wanted<'_>,
        opened: &OpenedWorkspace,
        is_beside: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let now = self.feed.app.now_ms();
        let id = match wanted {
            Wanted::Act(_) => format!("antrean-otomasi-{index}"),
            Wanted::Allow(..) => format!("antrean-langkah-{index}"),
            Wanted::Call(..) => format!("antrean-panggilan-{index}"),
            Wanted::Host(_) => format!("antrean-agen-{index}"),
            Wanted::Check(_) => format!("antrean-pasti-{index}"),
            Wanted::Read(..) => format!("antrean-hasil-{index}"),
        };
        let review = self.review_button(id, wanted, cx);
        let (mark, title, detail) = match wanted {
            Wanted::Act(flow) | Wanted::Check(flow) => {
                let is_unsure = matches!(wanted, Wanted::Check(_));
                let tone = if is_unsure { Tone::Danger } else { Tone::Attention };
                let title = spelled(&flow.title).into_owned();
                let detail = [who_asks(flow, opened), apps(flow), text::ago(flow.created_at_ms, now)];
                (disc(Icon::App, tone).into_any_element(), title, detail.join(" · "))
            }
            Wanted::Allow(run, step) => {
                let (title, deed, _) = control::asked(run, step);
                let detail = format!("{deed} · {}", text::ago(step.created_at_ms, now));
                (disc(Icon::App, Tone::Attention).into_any_element(), title, detail)
            }
            Wanted::Call(run, call) => {
                let detail =
                    format!("{} · {}", missions::called(run, call), text::ago(call.created_at_ms, now));
                (disc(Icon::App, Tone::Attention).into_any_element(), missions::name_of(run), detail)
            }
            Wanted::Host(request) => {
                let (title, goal) = guests::asked(request);
                let detail = format!("{goal} · {}", text::ago(request.asked_at_ms, now));
                (disc(Icon::App, Tone::Attention).into_any_element(), title, detail)
            }
            Wanted::Read(agent, work) => {
                let from = if work.is_stuck {
                    format!("{} butuh bantuan Anda", agent.name)
                } else {
                    format!("Hasil dari {}", agent.name)
                };
                let ready = finished_at(&opened.board, &work.task_id).map(|at_ms| text::ago(at_ms, now));
                let detail = iter::once(from).chain(ready).collect::<Vec<_>>().join(" · ");
                let face = sprite(Character::of(&agent.sprite), Facing::Down, None, 1.);
                let face = div().w(px(34.)).flex_none().flex().justify_center().child(face);
                (face.into_any_element(), work.title.clone(), detail)
            }
        };
        let words = div()
            .flex_1()
            .min_w_0()
            .child(
                line("judul", title)
                    .line_height(px(19.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_clamp(2)
                    .text_ellipsis(),
            )
            .child(muted("rincian", detail).text_size(px(13.)).line_height(px(18.)).line_clamp(2));
        let review = review.h(px(36.)).px(px(14.));
        let summary = div().w_full().flex().items_center().gap_3().child(mark).child(words);
        let row = div().id(("menunggu", index)).role(Role::ListItem).w_full().py_3();
        if is_beside {
            row.child(summary.child(review))
        } else {
            row.flex().flex_col().gap(px(10.)).child(summary).child(review.w_full())
        }
    }

    /// Membuka rincian satu permintaan. Tidak pernah menjawabnya.
    pub(crate) fn review_button(&self, id: String, wanted: &Wanted<'_>, cx: &mut Context<Self>) -> Control {
        let is_ready = self.busy.is_none();
        match wanted {
            Wanted::Act(flow) => {
                let run_id = flow.id.clone();
                let open =
                    cx.listener(move |shell, _, window, cx| shell.open_consent(run_id.clone(), window, cx));
                button(id, "Tinjau tindakan", Look::Primary, is_ready, open)
                    .aria_label(format!("Tinjau tindakan: {}", spelled(&flow.title)))
            }
            Wanted::Allow(run, step) => {
                let (step_id, (title, ..)) = (step.id.clone(), control::asked(run, step));
                let open =
                    cx.listener(move |shell, _, window, cx| shell.open_control_step(&step_id, window, cx));
                button(id, "Tinjau langkah", Look::Primary, is_ready, open)
                    .aria_label(format!("Tinjau langkah {}: {title}", step.number))
            }
            Wanted::Call(run, call) => {
                let (call_id, title) = (call.id.clone(), missions::name_of(run));
                let open = cx.listener(move |shell, _, window, cx| shell.open_call(&call_id, window, cx));
                button(id, "Tinjau panggilan", Look::Primary, is_ready, open)
                    .aria_label(format!("Tinjau panggilan {}: {title}", call.number))
            }
            Wanted::Host(request) => {
                let (request_id, (title, _)) = (request.id.clone(), guests::asked(request));
                let open = cx.listener(move |shell, _, window, cx| {
                    shell.open_guest_request(&request_id, window, cx);
                });
                button(id, "Tinjau permintaan", Look::Primary, is_ready, open)
                    .aria_label(format!("Tinjau permintaan: {title}"))
            }
            Wanted::Check(flow) => {
                let subject = Subject::Flow(flow.id.clone());
                let open = cx.listener(move |shell, _, window, cx| shell.open_subject(&subject, window, cx));
                button(id, "Pastikan hasilnya", Look::Primary, is_ready, open)
                    .aria_label(format!("Pastikan hasilnya: {}", spelled(&flow.title)))
            }
            Wanted::Read(_, work) => {
                let (project, task) = (work.project_id.clone(), work.task_id.clone());
                let open = cx.listener(move |shell, _, window, cx| {
                    shell.open_task(project.clone(), task.clone(), window, cx);
                });
                button(id, "Tinjau hasil", Look::Primary, is_ready, open)
                    .aria_label(format!("Tinjau hasil: {}", work.title))
            }
        }
    }

    /// Beberapa yang terbaru, apa pun saringan di halaman Riwayat.
    fn recent_card(&self, board: &Board, cx: &mut Context<Self>) -> Stateful<Div> {
        let entries = &board.recent.entries;
        let rows = entries.iter().take(RECENT_SHOWN).map(|entry| self.recent_row(entry, cx));
        let rows: Vec<_> = rows.collect();
        let all = button(
            "semua-aktivitas",
            "Lihat semua",
            Look::Plain,
            true,
            cx.listener(|shell, _, window, cx| shell.turn_to(Page::History, window, cx)),
        );
        let all = all
            .aria_label("Lihat semua aktivitas di Riwayat")
            .h(px(28.))
            .px_2()
            .mr(px(-8.))
            .text_color(theme::now().focus);
        card("aktivitas", "Aktivitas terbaru")
            .gap_2()
            .child(headline(heading("aktivitas-judul", "Aktivitas terbaru")).child(all))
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

    /// Siapa melakukan apa, hasilnya, dan kapan. Yang terkait tugas atau run otomasi dibuka dengan menekan barisnya.
    fn recent_row(&self, entry: &Activity, cx: &mut Context<Self>) -> Stateful<Div> {
        let palette = theme::now();
        let (who, deed) = story(entry);
        let end = text::activity_end(entry);
        let ago = text::ago(entry.at_ms, self.feed.app.now_ms());
        let subject = self.subject_name(entry);
        let label =
            [Some(format!("{who} {deed}")), Some(end.text.clone()), subject.clone(), Some(ago.clone())];
        let label = label.into_iter().flatten().collect::<Vec<_>>().join(", ");

        let bold = [(0..who.len(), FontWeight::SEMIBOLD.into())];
        let sentence = StyledText::new(format!("{who} {deed}")).with_highlights(bold);
        let result = iter::once(end.text.clone()).chain(subject.clone()).collect::<Vec<_>>().join(" · ");
        let is_bad = matches!(end.tone, Tone::Attention | Tone::Danger);
        let shade = if is_bad { end.tone.color() } else { palette.muted_foreground };
        let stress = [(0..end.text.len(), HighlightStyle::from(shade))];
        let result = StyledText::new(result).with_highlights(stress);
        let small = |content: Div| {
            content.text_size(px(12.)).line_height(px(17.)).text_color(palette.muted_foreground)
        };
        let content = [
            disc(sign(entry, &end), end.tone).into_any_element(),
            div()
                .flex_1()
                .min_w_0()
                .child(div().text_size(px(14.)).line_height(px(19.)).line_clamp(2).child(sentence))
                .child(small(div().truncate().child(result)))
                .into_any_element(),
            small(div().flex_none().child(ago)).into_any_element(),
        ];
        let row = div()
            .id(("aktivitas-baris", entry.sequence as usize))
            .role(Role::ListItem)
            .aria_label(label.clone())
            .w_full()
            .border_t_1()
            .border_color(palette.border);
        let can_open = match &entry.subject {
            Subject::Task { .. } => true,
            Subject::Flow(_) => subject.is_some(),
            Subject::Other(..) => false,
        };
        if !can_open {
            return row.py(px(7.)).flex().items_center().gap_3().children(content);
        }
        let subject = entry.subject.clone();
        let open = pressable(
            format!("aktivitas-buka-{}", entry.sequence),
            format!("Buka: {label}"),
            self.busy.is_none(),
            cx.listener(move |shell, _, window, cx| shell.open_subject(&subject, window, cx)),
        );
        row.child(open.w_full().py(px(7.)).gap_3().children(content))
    }

    /// Judul tugas atau run otomasinya, bila masih dikenal.
    fn subject_name(&self, entry: &Activity) -> Option<String> {
        match &entry.subject {
            Subject::Task { title, .. } => Some(title.clone()),
            Subject::Flow(id) => {
                let flow = self.board()?.flows.iter().find(|flow| flow.id == *id)?;
                Some(spelled(&flow.title).into_owned())
            }
            Subject::Other(..) => None,
        }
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

/// Agen yang tugasnya melaporkan run ini.
fn reporter<'a>(flow: &Flow, opened: &'a OpenedWorkspace) -> Option<&'a Agent> {
    let task = flow.report.as_ref()?;
    let is_on_it =
        |agent: &&Agent| opened.board.assignments.get(&agent.id).is_some_and(|work| work.task_id == *task);
    opened.office.agents.iter().find(is_on_it)
}

/// Agen yang bekerja lewat run ini, atau orang yang memintanya.
fn who_asks(flow: &Flow, opened: &OpenedWorkspace) -> String {
    reporter(flow, opened).map_or_else(|| text::requester(flow), |agent| agent.name.clone())
}

/// Aplikasi yang disentuh langkahnya, masing-masing disebut sekali.
fn apps(flow: &Flow) -> String {
    let mut names: Vec<String> = Vec::new();
    for step in &flow.plan.steps {
        let name = spelled(&step.target.name).into_owned();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let left = names.len().saturating_sub(APPS_NAMED);
    names.truncate(APPS_NAMED);
    let names = names.join(", ");
    if left > 0 { format!("{names}, +{left}") } else { names }
}

/// Kapan hasilnya jadi. Yang sudah tidak ada di aktivitas terbaru tidak ditebak.
pub(crate) fn finished_at(board: &Board, task: &str) -> Option<i64> {
    let is_end = |entry: &&Activity| {
        let of_task = matches!(&entry.subject, Subject::Task { task_id, .. } if task_id == task);
        of_task && entry.action == "run.succeeded"
    };
    board.recent.entries.iter().find(is_end).map(|entry| entry.at_ms)
}

/// Pelaku dan perbuatannya. Pekerjaan agen disebut atas nama agennya, dan yang dilakukan orang tetap atas nama orangnya.
fn story(entry: &Activity) -> (String, String) {
    if let Some(agent) = &entry.agent {
        let deed = match entry.action.as_str() {
            "run.succeeded" => Some("menyelesaikan tugas"),
            "run.failed" => Some("gagal menyelesaikan tugas"),
            "run.interrupted" => Some("terputus saat mengerjakan tugas"),
            "run.cancelled" => Some("berhenti mengerjakan tugas"),
            _ => None,
        };
        if let Some(deed) = deed {
            return (agent.clone(), deed.into());
        }
    }
    let who = entry.actor.clone().unwrap_or_else(|| "COSMUS".into());
    let deed = text::audit_action(&entry.action);
    if !deed.starts_with("Me") {
        return (format!("{who}:"), deed.into());
    }
    let mut letters = deed.chars();
    let first = letters.next().into_iter().flat_map(char::to_lowercase);
    (who, first.chain(letters).collect())
}

/// Ikon menurut hasilnya, lalu menurut jenis tindakannya.
fn sign(entry: &Activity, end: &Notice) -> Icon {
    match (end.tone, entry.outcome) {
        (Tone::Danger, _) => return Icon::Failed,
        (Tone::Attention, _) | (_, Outcome::Denied) => return Icon::Alert,
        _ => {}
    }
    match entry.action.as_str() {
        "flow.request" | "approval.ask" | "telegram.run" => Icon::Asked,
        "run.start" | "run.follow" | "telegram.work" | "step.dispatch" | "schedule.fire" => Icon::Started,
        "run.succeeded" | "step.verified" | "approval.approve" | "task.review" | "telegram.review"
        | "telegram.decide" => Icon::Done,
        "flow.end" if entry.ending == Some(FlowStatus::Succeeded) => Icon::Done,
        _ => Icon::Noted,
    }
}

pub(crate) fn card(id: &'static str, label: &'static str) -> Stateful<Div> {
    panel()
        .id(id)
        .debug_selector(|| id.into())
        .role(Role::Group)
        .aria_label(label)
        .w_full()
        .p_4()
        .flex()
        .flex_col()
        .gap_3()
}

/// Judul kartu di kiri dan yang menyertainya di kanan.
pub(crate) fn headline(title: Stateful<Div>) -> Div {
    div()
        .w_full()
        .min_h(px(28.))
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(div().min_w_0().child(title.text_size(px(17.))))
}

/// Hasil satu pengukuran. Yang belum terbaca tidak pernah tampil sebagai nol.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Figure {
    Known(String),
    Measuring,
    Unread,
}

impl Figure {
    fn of(value: Option<String>, is_first: bool) -> Self {
        match value {
            Some(value) => Self::Known(value),
            None if is_first => Self::Measuring,
            None => Self::Unread,
        }
    }

    fn words(&self) -> String {
        match self {
            Self::Known(value) => value.clone(),
            Self::Measuring => MEASURING.into(),
            Self::Unread => UNREAD.into(),
        }
    }
}

/// Kelima angka dari cuplikan terakhir.
struct Figures {
    device_cpu: Figure,
    device_ram: Figure,
    disk: Figure,
    own_cpu: Figure,
    own_ram: Figure,
}

impl Figures {
    fn of(load: Option<&Load>) -> Self {
        let last = load.and_then(|load| load.samples.last());
        // Pemakaian CPU adalah selisih dua pengukuran, jadi pengukuran pertama belum punya nilainya.
        let is_first = load.is_none_or(|load| load.samples.len() < 2);
        let share = |read: fn(&Sample) -> Option<u16>| {
            let value = last.and_then(read).map(|value| format!("{},{}%", value / 10, value % 10));
            Figure::of(value, is_first)
        };
        let size = |value: Option<String>| Figure::of(value, last.is_none());
        let ram = |last: &Sample| {
            let (used, total) = (last.ram_used?, last.ram_total.filter(|total| *total > 0)?);
            let (used, total) = (text::memory(used), text::memory(total));
            // Satuannya cukup sekali bila sama: `5,7 / 8 GB`.
            let used = used.strip_suffix(" GB").filter(|_| total.ends_with(" GB")).unwrap_or(&used);
            Some(format!("{used} / {total}"))
        };
        Self {
            device_cpu: share(|last| last.device_cpu),
            device_ram: size(last.and_then(ram)),
            disk: size(last.and_then(|last| last.disk_free).map(text::storage)),
            own_cpu: share(|last| last.own_cpu),
            own_ram: size(last.and_then(|last| last.own_ram).map(text::memory)),
        }
    }
}

/// Satu angka perangkat di bawah namanya. `about` dibacakan sebagai ganti `name` yang pendek.
fn meter(
    id: &'static str,
    name: &'static str,
    about: &'static str,
    figure: &Figure,
    is_wide: bool,
) -> Stateful<Div> {
    let palette = theme::now();
    let value = div().w_full().child(figure.words());
    let value = match figure {
        Figure::Known(_) => digits(value)
            .text_size(px(if is_wide { 21. } else { 17. }))
            .line_height(px(28.))
            .font_weight(FontWeight::BOLD)
            .whitespace_nowrap(),
        _ => value.text_size(px(12.)).line_height(px(16.)).text_color(palette.muted_foreground),
    };
    div()
        .id(id)
        .debug_selector(|| id.into())
        .role(Role::Group)
        .aria_label(format!("{about}: {}", figure.words()))
        .flex_1()
        .min_w_0()
        .child(caption(name))
        .child(value)
}

fn caption(words: &'static str) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(18.))
        .text_color(theme::now().muted_foreground)
        .whitespace_nowrap()
        .child(words)
}

/// Garis tegak di antara dua angka.
fn divider() -> Div {
    div().w(px(1.)).flex_none().bg(theme::now().border)
}

/// Beberapa hal bersebelahan, dipisahkan garis.
fn beside(parts: impl IntoIterator<Item = AnyElement>, gap: f32) -> Div {
    let mut row = div().w_full().flex().gap(px(gap));
    for (index, part) in parts.into_iter().enumerate() {
        row = row.when(index > 0, |row| row.child(divider())).child(part);
    }
    row
}

/// Yang sedang dikerjakan. `place` menyebut cakupannya dengan singkat, dan `scope` membacakannya dengan lengkap.
fn work(
    id: &'static str,
    name: &'static str,
    place: &'static str,
    scope: &'static str,
    value: &Notice,
) -> Stateful<Div> {
    let palette = theme::now();
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(format!("{name}, {scope}: {}", value.text))
        .flex_1()
        .min_w_0()
        .child(caption(name))
        .child(
            digits(div())
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(13.))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .child(div().size(px(7.)).flex_none().rounded_full().bg(value.tone.color()))
                .child(div().min_w_0().child(value.text.replace(", ", " · "))),
        )
        .child(
            div().text_size(px(12.)).line_height(px(16.)).text_color(palette.muted_foreground).child(place),
        )
}

/// Kapan diukur, dan apakah masih baru.
fn freshness(load: Option<&Load>) -> Notice {
    match load.and_then(|load| Some((load.age_s, load.samples.last()?))) {
        None => Notice::new(Tone::Info, MEASURING),
        Some((0, last)) => Notice::new(Tone::Good, format!("Diperbarui pukul {}", text::time(last.at_ms))),
        Some((age_s, last)) => {
            let text =
                format!("Data lama: diukur {} yang lalu, pukul {}", age(age_s), text::time(last.at_ms));
            Notice::new(Tone::Attention, text)
        }
    }
}

impl Shell {
    /// Beban perangkat, bagian COSMUS di dalamnya, dan yang sedang bekerja. Semuanya dari cuplikan terakhir.
    fn monitor_card(&self, board: &Board, width: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let palette = theme::now();
        let is_folded = self.folds_monitor;
        let label = if is_folded { "Tampilkan Monitoring" } else { "Lipat Monitoring" };
        let fold = cx.listener(|shell, _, _, cx| shell.fold_monitor(cx));
        let fold = pressable("monitoring-tampil", label, true, fold)
            .aria_expanded(!is_folded)
            .size(px(28.))
            .flex_none()
            .justify_center()
            .mr(px(-4.))
            .child(icon(if is_folded { Icon::Down } else { Icon::Up }, 18., palette.muted_foreground));
        let card = card("monitoring", "Monitoring")
            .child(headline(heading("monitoring-judul", "Monitoring")).child(fold));
        if is_folded {
            return card;
        }
        let load = self.snapshot().and_then(|snapshot| snapshot.load.as_ref());
        let (figures, fresh, ailing) = (Figures::of(load), freshness(load), ailing(load));
        let is_wide = width >= WIDE_FIGURES;
        let is_old = fresh.tone == Tone::Attention;
        let when = if is_old {
            pill("diperbarui", &fresh).whitespace_normal().rounded(px(theme::RADIUS_BUTTON))
        } else {
            muted("diperbarui", format!("Perangkat ini · {}", fresh.text)).line_height(px(17.))
        };
        let meters = [
            meter("cpu-perangkat", "CPU", "CPU perangkat", &figures.device_cpu, is_wide),
            // Angkanya dua, jadi tempatnya sedikit lebih lebar.
            meter("ram-perangkat", "RAM", "RAM perangkat", &figures.device_ram, is_wide).flex_grow(1.2),
            meter("disk", "Disk tersedia", "Disk tersedia untuk ruang kerja", &figures.disk, is_wide)
                .flex_grow(1.15),
        ];
        let own = |id: &'static str, name: &'static str, figure: &Figure| {
            let words = match figure {
                Figure::Known(value) => format!("{value} {name}"),
                Figure::Measuring => format!("mengukur {name}…"),
                Figure::Unread => format!("{name} belum tersedia"),
            };
            div()
                .id(id)
                .role(Role::Group)
                .aria_label(format!("{name} COSMUS: {}", figure.words()))
                .child(format!("· {words}"))
        };
        let tone = if is_old { Tone::Attention } else { fresh.tone };
        let strip = digits(div())
            .w_full()
            .px_3()
            .py(px(6.))
            .rounded(px(theme::RADIUS_BUTTON))
            .bg(palette.muted)
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(5.))
            .text_size(px(13.))
            .line_height(px(20.))
            .child(div().size(px(8.)).mr(px(3.)).flex_none().rounded_full().bg(tone.color()))
            .child(div().font_weight(FontWeight::MEDIUM).child(widgets::text("cosmus", "COSMUS")))
            .child(own("cpu-cosmus", "CPU", &figures.own_cpu))
            .child(own("ram-cosmus", "RAM", &figures.own_ram));
        let pulse = board.pulse;
        let running = Notice::new(
            if pulse.running > 0 { Tone::Good } else { Tone::Info },
            format!("{} berjalan, {} antre", pulse.running, pulse.queued),
        );
        let works = [
            work("eksekusi", "Eksekusi", "Di ruang kerja ini", "tugas dan otomasi ruang kerja ini", &running),
            work(
                "pekerja",
                "Pekerja latar",
                "Layanan COSMUS",
                "layanan COSMUS di perangkat ini",
                &workers(load),
            ),
        ];
        let tokens = text::number(board.work_tokens);
        card.child(when.text_size(px(12.)).mt(px(-10.)))
            .child(beside(meters.map(IntoElement::into_any_element), if is_wide { 14. } else { 9. }))
            .child(strip)
            .child(beside(works.map(IntoElement::into_any_element), if is_wide { 14. } else { 9. }))
            .children(ailing.map(|text| line("pekerja-rincian", text).text_size(px(12.))))
            .child(
                div()
                    .id("token")
                    .role(Role::Group)
                    .aria_label(format!("Token kerja, sejak ruang kerja dibuat: {tokens}"))
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(palette.border)
                    .flex()
                    .justify_between()
                    .gap_3()
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .child(
                        div()
                            .text_color(palette.muted_foreground)
                            .child("Token kerja sejak ruang kerja dibuat"),
                    )
                    .child(digits(div()).font_weight(FontWeight::MEDIUM).child(tokens)),
            )
    }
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
            Notice::new(Tone::Good, format!("{} siap, {busy} bekerja", total - busy))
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

    const EMPTY: Sample = Sample {
        at_ms: 0,
        own_cpu: None,
        own_ram: None,
        device_cpu: None,
        ram_used: None,
        ram_total: None,
        disk_free: None,
    };

    #[test]
    fn a_missing_reading_is_never_shown_as_zero() {
        assert_eq!(workers(None).text, UNREAD);
        assert_eq!(freshness(None).text, MEASURING);
        let nothing = Load { samples: vec![EMPTY; 2], ..Load::default() };
        let unread = Figures::of(Some(&nothing));
        for figure in [unread.device_cpu, unread.device_ram, unread.disk, unread.own_cpu, unread.own_ram] {
            assert_eq!(figure, Figure::Unread);
        }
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
    #[test]
    fn a_reading_keeps_its_unit_and_its_age() {
        let gigabyte = 1_u64 << 30;
        let sample = Sample {
            device_cpu: Some(288),
            own_cpu: Some(0),
            ram_used: Some(gigabyte * 57 / 10),
            ram_total: Some(8 * gigabyte),
            ..EMPTY
        };
        let mut load = Load { samples: vec![sample], ..Load::default() };
        let known = |words: &str| Figure::Known(words.into());
        let figures = Figures::of(Some(&load));
        assert_eq!(figures.device_ram, known("5,7 / 8 GB"));
        // Nol yang terukur tetap nol.
        assert_eq!([figures.device_cpu, figures.own_cpu], [known("28,8%"), known("0,0%")]);
        assert_eq!(freshness(Some(&load)).tone, Tone::Good);
        load.age_s = 130;
        let old = freshness(Some(&load));
        assert!(old.tone == Tone::Attention && old.text.starts_with("Data lama: diukur 2 menit yang lalu"));
    }

    fn done(action: &str, actor: Option<&str>, agent: Option<&str>, outcome: Outcome) -> Activity {
        Activity {
            sequence: 1,
            at_ms: 0,
            action: action.into(),
            outcome,
            actor_id: None,
            actor: actor.map(Into::into),
            agent: agent.map(Into::into),
            subject: Subject::Other("workspace".into(), None),
            code: None,
            ending: None,
        }
    }

    #[test]
    fn work_is_told_in_the_name_of_whoever_did_it() {
        let told = |entry: &Activity| {
            let (who, deed) = story(entry);
            format!("{who} {deed}")
        };
        let finished = done("run.succeeded", None, Some("Nara"), Outcome::Allowed);
        assert_eq!(told(&finished), "Nara menyelesaikan tugas");
        // Orang yang meninjau hasil Nara bukan Nara.
        let reviewed = done("task.review", Some("Ayu"), Some("Nara"), Outcome::Allowed);
        assert_eq!(told(&reviewed), "Ayu meninjau hasil");
        assert_eq!(told(&done("step.verified", None, None, Outcome::Allowed)), "COSMUS: Langkah selesai");
    }

    #[test]
    fn a_failure_never_wears_the_sign_of_success() {
        for (outcome, expected) in
            [(Outcome::Allowed, Icon::Done), (Outcome::Failed, Icon::Failed), (Outcome::Denied, Icon::Alert)]
        {
            let entry = done("run.succeeded", None, Some("Nara"), outcome);
            assert_eq!(sign(&entry, &text::activity_end(&entry)), expected);
        }
    }
}
