//! Jadwal di halaman Workflow: isiannya, daftarnya, dan yang terjadi setiap kali waktunya tiba. Yang dijadwalkan
//! hanya usulan run dan tugas di perangkat ini. Persetujuannya tetap lewat `consent.rs`.

use cosmus_app_core::{
    AppError, AppService, Board, Fire, FireOutcome, Part, Planned, PlannedTask, Repeat, Schedule,
    ScheduleState, Timing, is_date, local_zone, new_id,
    rules::{Ability, ExecutionKind, INSTRUCTION_CHARS, TITLE_CHARS},
    shown, spelled, today,
};
use gpui::{Context, Div, Entity, Focusable, Role, Stateful, Subscription, Window, div, prelude::*, px};

use crate::{
    flows::{Shown, answers_for},
    shell::{Page, Shell},
    tasks::{check_box, labelled, radio, sight_of},
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    theme,
    widgets::{Look, button, chip, choice_row, group, heading, line, muted, notice, panel, passage},
};

const ZONE_CHARS: usize = 60;
const RULES: &str = "Jadwal hanya menyiapkan pekerjaan. Run workflow selalu menunggu persetujuan Anda, dan tugas hanya \
                     dikerjakan di perangkat ini, tanpa mengirim apa pun ke cloud. Jadwal berjalan selama COSMUS \
                     terbuka dan sesi Anda berlaku, juga saat layarnya terkunci.";
/// Untuk profil yang menahan otomasi aplikasi: yang terjadwal hanya tugas.
const TASK_RULES: &str = "Jadwal hanya menyiapkan pekerjaan. Tugasnya dikerjakan di perangkat ini, dan hasilnya \
                          menunggu tinjauan Anda. Jadwal berjalan selama COSMUS terbuka dan masa uji coba masih \
                          berlaku, juga saat layarnya terkunci.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Every {
    Once,
    Day,
    Week,
    Month,
}

impl Every {
    const ALL: [(Self, &'static str, &'static str); 4] = [
        (Self::Once, "ulang-once", "Sekali"),
        (Self::Day, "ulang-daily", "Setiap hari"),
        (Self::Week, "ulang-weekly", "Setiap minggu"),
        (Self::Month, "ulang-monthly", "Setiap bulan"),
    ];
}

/// Yang akan dibuat jadwalnya, selama masih ditulis.
enum What {
    Workflow { id: String, name: String, answers: Vec<(String, Entity<TextField>)> },
    Task { title: Entity<TextField>, instructions: Entity<TextField>, rest: PlannedTask },
}

/// Jadwal yang sedang ditulis.
pub(crate) struct Planning {
    /// ID dan versi jadwal yang diubah. `None` untuk jadwal baru.
    known: Option<(String, i64)>,
    project_id: String,
    what: What,
    every: Every,
    days: Vec<i8>,
    date: Entity<TextField>,
    month_day: Entity<TextField>,
    clock: Entity<TextField>,
    zone: Entity<TextField>,
    catches_up: bool,
    /// Klik kedua sesudah jawaban yang tidak sampai tidak membuat jadwal kedua.
    key: String,
    _typed: Vec<Subscription>,
}

/// Yang harus diperbaiki, dan kolomnya.
type Wrong<'a> = (&'static str, Option<&'a Entity<TextField>>);

impl Planning {
    fn new(
        project_id: String,
        what: What,
        now_ms: i64,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Self {
        let mut field = |id, label, example, chars, text: &str| {
            let field = cx.new(|cx| TextField::new(id, Kind::Text, label, example, chars, cx));
            field.update(cx, |field, cx| field.set_text(text, window, cx));
            field
        };
        let zone = local_zone();
        let date =
            field("jadwal-tanggal", "Tanggal", "2026-12-31", 10, &today(now_ms, &zone).unwrap_or_default());
        let month_day = field("jadwal-hari-bulan", "Tanggal setiap bulan", "1 sampai 31", 2, "1");
        let clock = field("jadwal-jam", "Jam", "09.00", 5, "09.00");
        let zone = field("jadwal-zona", "Zona waktu", "Asia/Jakarta", ZONE_CHARS, &zone);
        // Kalimat "Berikutnya" mengikuti yang sedang diketik.
        let typed = [&date, &month_day, &clock, &zone].map(|field| cx.observe(field, |_, _, cx| cx.notify()));
        Self {
            known: None,
            project_id,
            what,
            every: Every::Day,
            days: Vec::new(),
            date,
            month_day,
            clock,
            zone,
            catches_up: true,
            key: new_id(),
            _typed: typed.into(),
        }
    }

    /// Mengisi waktunya dari jadwal yang sudah ada.
    fn follow(&mut self, schedule: &Schedule, window: &mut Window, cx: &mut Context<Shell>) {
        self.known = Some((schedule.id.clone(), schedule.version));
        self.catches_up = schedule.catches_up;
        let Some(timing) = schedule.timing() else { return };
        let mut set = |field: &Entity<TextField>, text: &str| {
            field.update(cx, |field, cx| field.set_text(text, window, cx));
        };
        set(&self.clock, &timing.clock().replace(':', "."));
        set(&self.zone, timing.zone());
        self.every = match timing.repeat() {
            Repeat::Once(date) => {
                set(&self.date, &date.to_string());
                Every::Once
            }
            Repeat::Daily => Every::Day,
            Repeat::Weekly(days) => {
                self.days.clone_from(days);
                Every::Week
            }
            Repeat::Monthly(day) => {
                set(&self.month_day, &day.to_string());
                Every::Month
            }
        };
    }

    fn timing(&self, cx: &gpui::App) -> Result<Timing, Wrong<'_>> {
        let read = |field: &Entity<TextField>| field.read(cx).text().trim().to_owned();
        let wrong_clock = ("Tulis jamnya seperti 09.00, dari 00.00 sampai 23.59.", Some(&self.clock));
        let (hour, minute) = clock(&read(&self.clock)).ok_or(wrong_clock)?;
        // Zona diperiksa sendiri, supaya yang salah tidak disangka jamnya atau harinya.
        let wrong_zone =
            ("Zona waktu ini tidak dikenal. Tulis seperti Asia/Jakarta atau UTC.", Some(&self.zone));
        let daily = Timing::new(Repeat::Daily, hour, minute, &read(&self.zone)).ok_or(wrong_zone)?;
        let repeat = match self.every {
            Every::Day => return Ok(daily),
            Every::Once => {
                let date = read(&self.date);
                let wrong = ("Tulis tanggalnya seperti 2026-12-31.", Some(&self.date));
                let rule = format!("once {date} {} {}", daily.clock(), daily.zone());
                return is_date(&date).then(|| Timing::parse(&rule)).flatten().ok_or(wrong);
            }
            Every::Week if self.days.is_empty() => return Err(("Pilih setidaknya satu hari.", None)),
            Every::Week => Repeat::Weekly(self.days.clone()),
            Every::Month => {
                let day = read(&self.month_day).parse().ok().filter(|day| (1..=31).contains(day));
                Repeat::Monthly(day.ok_or(("Tulis tanggalnya dari 1 sampai 31.", Some(&self.month_day)))?)
            }
        };
        Timing::new(repeat, hour, minute, daily.zone()).ok_or(wrong_zone)
    }

    fn work(&self, cx: &gpui::App) -> Result<Planned, Wrong<'_>> {
        let read = |field: &Entity<TextField>| field.read(cx).text().to_owned();
        match &self.what {
            What::Workflow { id, answers, .. } => {
                let empty = answers.iter().map(|(_, field)| field).find(|field| read(field).is_empty());
                if empty.is_some() {
                    return Err(("Jawab semua pertanyaannya dulu.", empty));
                }
                let values = answers.iter().map(|(_, field)| read(field)).collect();
                Ok(Planned::Workflow { id: id.clone(), values })
            }
            What::Task { title, instructions, rest } => {
                let rest = rest.clone();
                Ok(Planned::Task(PlannedTask {
                    title: read(title),
                    instructions: read(instructions),
                    ..rest
                }))
            }
        }
    }
}

/// `9.05` atau `09:05`.
fn clock(text: &str) -> Option<(i8, i8)> {
    let (hour, minute) = text.split_once(['.', ':'])?;
    let is_digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    if !(1..=2).contains(&hour.len()) || minute.len() != 2 || !is_digits(hour) || !is_digits(minute) {
        return None;
    }
    let (hour, minute) = (hour.parse().ok()?, minute.parse().ok()?);
    (hour < 24 && minute < 60).then_some((hour, minute))
}

impl Shell {
    fn change_planning(&mut self, change: impl FnOnce(&mut Planning), cx: &mut Context<Self>) {
        self.change_flows(|flows| _ = flows.planning.as_mut().map(change), cx);
    }

    /// Yang sedang ditulis di halaman Workflow tidak dibuang untuk membuka jadwal lain.
    fn is_writing_steps(&mut self) -> bool {
        let is_writing = self
            .desk
            .as_ref()
            .is_some_and(|desk| desk.flows.planning.is_some() || desk.flows.builder.is_some());
        if is_writing {
            let text = "Simpan atau tutup dulu yang sedang ditulis di sini.";
            self.notice = Some(Notice::new(Tone::Attention, text));
        }
        is_writing
    }

    fn plan(&mut self, what: What, project_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let planning = Planning::new(project_id, what, self.feed.app.now_ms(), window, cx);
        self.notice = None;
        self.change_flows(|flows| flows.planning = Some(planning), cx);
        self.scroll.to_top();
    }

    /// Menjadwalkan salinan tugas yang dipilih, dengan cuplikan yang sekarang dipakainya.
    pub(crate) fn schedule_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.chosen_task().cloned() else { return };
        let Some(project_id) = self.board().and_then(|board| board.view.project_id.clone()) else { return };
        let sources = self.excerpts().into_iter().map(|excerpt| excerpt.source).collect();
        self.turn_to(Page::Workflows, window, cx);
        if self.is_writing_steps() {
            return;
        }
        let work = PlannedTask {
            title: task.title,
            instructions: task.instructions,
            agent_id: task.agent_id,
            template: task.template,
            sources,
        };
        let what = task_fields(work, window, cx);
        self.plan(what, project_id, window, cx);
    }

    /// Jawaban yang sudah ditulis di panel workflow-nya ikut terbawa.
    pub(crate) fn schedule_workflow(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(workflow) = self.find_workflow(&id).cloned() else { return };
        let written = self.desk.as_ref().map(|desk| desk.flows.answered(cx)).unwrap_or_default();
        let answers = answers_for(&workflow, &written, window, cx);
        let what = What::Workflow { id, name: workflow.title, answers };
        self.plan(what, workflow.project_id, window, cx);
    }

    fn change_schedule(&mut self, schedule: &Schedule, window: &mut Window, cx: &mut Context<Self>) {
        let what = match &schedule.work {
            Planned::Task(work) => task_fields(work.clone(), window, cx),
            Planned::Workflow { id, values } => {
                let workflow = self.find_workflow(id).cloned();
                let answers =
                    workflow.map(|workflow| answers_for(&workflow, values, window, cx)).unwrap_or_default();
                What::Workflow { id: id.clone(), name: schedule.title.clone(), answers }
            }
        };
        self.plan(what, schedule.project_id.clone(), window, cx);
        if let Some(planning) = self.desk.as_mut().and_then(|desk| desk.flows.planning.as_mut()) {
            planning.follow(schedule, window, cx);
        }
    }

    fn save_schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(planning) = self.desk.as_ref().and_then(|desk| desk.flows.planning.as_ref()) else {
            return;
        };
        let (work, timing) = match planning.work(cx).and_then(|work| Ok((work, planning.timing(cx)?))) {
            Ok(ready) => ready,
            Err((text, field)) => {
                if let Some(field) = field {
                    field.focus_handle(cx).focus(window, cx);
                }
                self.notice = Some(Notice::new(Tone::Attention, text));
                self.scroll.follow_focus();
                cx.notify();
                return;
            }
        };
        let (known, project, key) =
            (planning.known.clone(), planning.project_id.clone(), planning.key.clone());
        let catches_up = planning.catches_up;
        let work = move |app: &AppService| match known {
            Some((id, version)) => app.change_schedule(&id, version, &work, &timing, catches_up).map(|()| id),
            None => app.create_schedule(&project, &work, &timing, catches_up, &key),
        };
        let then = |shell: &mut Self, id: String, _: &mut Window, cx: &mut Context<Self>| {
            shell.change_flows(|flows| flows.planning = None, cx);
            shell.show_in_workflows(Shown::Schedule(id), cx);
        };
        self.act("Menyimpan jadwal…", work, then, window, cx);
    }

    fn turn_schedule(
        &mut self,
        change: impl FnOnce(&AppService) -> Result<(), AppError> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.act("Menyimpan jadwal…", change, |_, (), _, _| {}, window, cx);
    }

    fn remove_schedule(&mut self, id: String, version: i64, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_sure(&id, cx) {
            let work = move |app: &AppService| app.remove_schedule(&id, version);
            let then = |shell: &mut Self, (), _: &mut Window, cx: &mut Context<Self>| {
                shell.show_in_workflows(Shown::Guide, cx);
            };
            self.act("Menghapus jadwal…", work, then, window, cx);
        }
    }

    // Gambar

    pub(crate) fn schedule_list(
        &self,
        board: &Board,
        shown: &Shown,
        is_ready: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let rows = board.schedules.iter().enumerate().map(|(index, schedule)| {
            let (id, state) = (schedule.id.clone(), text::schedule_state(schedule));
            let name = spelled(&schedule.title).into_owned();
            let last = schedule.fires.first().map(|fire| text::fire(fire, schedule, &board.flows));
            let label = [Some(name.clone()), Some(state.text.clone()), last.clone()];
            choice_row(
                format!("jadwal-{index}"),
                label.into_iter().flatten().collect::<Vec<_>>().join(", "),
                *shown == Shown::Schedule(schedule.id.clone()),
                is_ready,
                cx.listener(move |shell, _, _, cx| {
                    shell.show_in_workflows(Shown::Schedule(id.clone()), cx);
                }),
            )
            .child(div().truncate().child(name))
            .child(chip("keadaan", &state))
            .children(last.map(|last| muted("terakhir", last).text_size(px(13.))))
        });
        let rows: Vec<_> = rows.collect();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(muted("jadwal-label", "Jadwal"))
            .when(rows.is_empty(), |list| {
                let text = if self.offers(Part::Apps) {
                    "Belum ada jadwal. Buat dari workflow yang aktif, atau dari sebuah tugas."
                } else {
                    "Belum ada jadwal. Buat dari sebuah tugas."
                };
                list.child(line("tanpa-jadwal", text))
            })
            .children(rows)
    }

    pub(crate) fn planning_panel(&self, planning: &Planning, board: &Board, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let every = Every::ALL.map(|(every, id, name)| {
            radio(
                id.into(),
                name,
                planning.every == every,
                cx.listener(move |shell, _, _, cx| shell.change_planning(|form| form.every = every, cx)),
            )
        });
        let days = text::DAYS.iter().zip(1..=7).map(|(name, day)| {
            check_box(
                format!("hari-{day}"),
                *name,
                planning.days.contains(&day),
                cx.listener(move |shell, _, _, cx| {
                    shell.change_planning(
                        |form| match form.days.binary_search(&day) {
                            Ok(at) => _ = form.days.remove(at),
                            Err(at) => form.days.insert(at, day),
                        },
                        cx,
                    );
                }),
            )
        });
        let days: Vec<_> = days.collect();
        let next = planning.timing(cx).ok().map(|timing| match timing.next_after(self.feed.app.now_ms()) {
            Some(at_ms) => {
                Notice::new(Tone::Info, format!("Berikutnya: {}, waktu perangkat ini.", text::when(at_ms)))
            }
            None => {
                let text = "Waktunya sudah lewat. Pilih waktu yang akan datang.";
                Notice::new(Tone::Attention, text)
            }
        });
        let heading_text = if planning.known.is_some() { "Ubah jadwal" } else { "Jadwal baru" };
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(heading("isian-jadwal", heading_text))
            .child(muted("jadwal-aturan", if self.offers(Part::Apps) { RULES } else { TASK_RULES }))
            .children(what_fields(&planning.what, board))
            .child(labelled("ulang-label", "Kapan", group("ulang", "Kapan").children(every)))
            .when(planning.every == Every::Week, |form| {
                let days = group("hari", "Hari").role(Role::Group).children(days);
                form.child(labelled("hari-label", "Hari", days))
            })
            .when(planning.every == Every::Once, |form| {
                form.child(labelled("tanggal-label", "Tanggal", planning.date.clone()))
            })
            .when(planning.every == Every::Month, |form| {
                let day = labelled("tanggal-bulan-label", "Tanggal setiap bulan", planning.month_day.clone());
                form.child(day).child(muted("tanggal-bantuan", text::SHORT_MONTHS))
            })
            .child(labelled("jam-label", "Jam", planning.clock.clone()))
            .child(labelled("zona-label", "Zona waktu", planning.zone.clone()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().flex().child(check_box(
                        "jadwal-susul".into(),
                        "Susul bila terlewat",
                        planning.catches_up,
                        cx.listener(|shell, _, _, cx| {
                            shell.change_planning(|form| form.catches_up = !form.catches_up, cx);
                        }),
                    )))
                    .child(muted("susul-bantuan", catching_up(planning.catches_up))),
            )
            .children(next.as_ref().map(|next| notice("jadwal-berikutnya", next)))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(button(
                        "simpan-jadwal",
                        self.busy.unwrap_or("Simpan jadwal"),
                        Look::Primary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.save_schedule(window, cx)),
                    ))
                    .child(button(
                        "batal-jadwal",
                        "Batal",
                        Look::Secondary,
                        is_ready,
                        cx.listener(|shell, _, _, cx| {
                            shell.notice = None;
                            shell.change_flows(|flows| flows.planning = None, cx);
                        }),
                    )),
            )
    }

    pub(crate) fn schedule_panel(&self, schedule: &Schedule, board: &Board, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let account = self.snapshot().and_then(|snapshot| snapshot.status.account.as_ref());
        let is_own = account.is_some_and(|account| account.id == schedule.created_by);
        let is_asking = self.desk.as_ref().is_some_and(|desk| desk.asking.as_ref() == Some(&schedule.id));
        let (id, version, edited) = (schedule.id.clone(), schedule.version, schedule.clone());
        let turn = match schedule.state {
            ScheduleState::Active => Some(button(
                "jeda-jadwal",
                "Jeda",
                Look::Secondary,
                is_ready,
                cx.listener(move |shell, _, window, cx| {
                    let id = id.clone();
                    shell.turn_schedule(move |app| app.pause_schedule(&id, version), window, cx);
                }),
            )),
            ScheduleState::Paused => Some(button(
                "lanjut-jadwal",
                "Lanjutkan",
                Look::Primary,
                is_ready,
                cx.listener(move |shell, _, window, cx| {
                    let id = id.clone();
                    shell.turn_schedule(move |app| app.resume_schedule(&id, version), window, cx);
                }),
            )),
            ScheduleState::Ended | ScheduleState::Removed => None,
        };
        let removed = schedule.id.clone();
        let actions = div()
            .flex()
            .flex_wrap()
            .gap_3()
            .children(turn)
            .child(button(
                "ubah-jadwal",
                "Ubah",
                Look::Secondary,
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.change_schedule(&edited, window, cx)),
            ))
            .child(button(
                "hapus-jadwal",
                if is_asking { "Ya, hapus jadwal" } else { "Hapus" },
                Look::Plain,
                is_ready,
                cx.listener(move |shell, _, window, cx| {
                    shell.remove_schedule(removed.clone(), version, window, cx);
                }),
            ));
        let timing = schedule.timing();
        let is_monthly = timing.as_ref().is_some_and(|timing| matches!(timing.repeat(), Repeat::Monthly(_)));
        let rule = timing.as_ref().map_or_else(
            || "Zona waktunya tidak dikenal lagi. Ubah jadwalnya untuk memilih yang lain.".to_owned(),
            text::timing,
        );
        let fires = schedule
            .fires
            .iter()
            .enumerate()
            .map(|(index, fire)| self.fire_row(index, fire, schedule, board, cx));
        let fires: Vec<_> = fires.collect();
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(heading("jadwal-nama", spelled(&schedule.title).into_owned()))
            .child(chip("jadwal-keadaan", &text::schedule_state(schedule)))
            .child(line("jadwal-waktu", rule))
            .when(is_monthly, |panel| panel.child(muted("jadwal-bulan", text::SHORT_MONTHS)))
            .children(self.scheduled_work(schedule, board))
            .child(muted("jadwal-susulan", catching_up(schedule.catches_up)))
            .when(!is_own, |panel| {
                let text =
                    "Jadwal ini dibuat akun lain, dan hanya berjalan saat akun itu masuk di perangkat ini.";
                panel.child(notice("jadwal-orang-lain", &Notice::new(Tone::Info, text)))
            })
            .when(self.may(Ability::ChangeWork), |panel| panel.child(actions))
            .child(
                div()
                    .pt_4()
                    .border_t_1()
                    .border_color(theme::now().border)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(muted("riwayat-jadwal", "Terakhir berjalan"))
                    .when(fires.is_empty(), |list| {
                        list.child(line("belum-berjalan", "Belum pernah berjalan."))
                    })
                    .children(fires),
            )
    }

    /// Yang dibuat jadwalnya, dalam kalimat dan isinya.
    fn scheduled_work(&self, schedule: &Schedule, board: &Board) -> Vec<Div> {
        match &schedule.work {
            Planned::Workflow { values, .. } => {
                let text = "Mengajukan run workflow ini untuk Anda setujui.";
                let mut said = vec![line("jadwal-membuat", text)];
                said.extend(values.iter().enumerate().map(|(index, value)| {
                    line(("jadwal-jawaban", index), format!("Jawaban {}: “{}”", index + 1, spelled(value)))
                }));
                said
            }
            Planned::Task(task) => {
                let agents = self.opened().map(|opened| opened.office.agents.as_slice()).unwrap_or_default();
                let agent = agents.iter().find(|agent| Some(&agent.id) == task.agent_id.as_ref());
                let by = agent.map(|agent| format!(" untuk {}", agent.name)).unwrap_or_default();
                let kind = text::template(task.template);
                let mut said =
                    vec![line("jadwal-membuat", format!("Membuat dan mengerjakan tugas {kind}{by}."))];
                said.push(passage("jadwal-isi", shown(&task.instructions)));
                said.extend(excerpts(task));
                said.extend(without_model(task, board));
                said
            }
        }
    }

    fn fire_row(
        &self,
        index: usize,
        fire: &Fire,
        schedule: &Schedule,
        board: &Board,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let flow = fire.flow_id.clone().filter(|id| board.flows.iter().any(|flow| flow.id == *id));
        let (task, project) = (fire.task_id.clone(), schedule.project_id.clone());
        let has_result = flow.is_some() || task.is_some();
        let label = if fire.outcome == FireOutcome::Proposed { "Lihat run" } else { "Buka tugas" };
        let at = text::when(fire.due_at_ms);
        let open = button(
            format!("hasil-jadwal-{index}"),
            label,
            Look::Plain,
            self.busy.is_none(),
            cx.listener(move |shell, _, window, cx| match (&flow, &task) {
                (Some(flow), _) => _ = shell.show_in_workflows(Shown::Flow(flow.clone()), cx),
                (None, Some(task)) => shell.open_task(project.clone(), task.clone(), window, cx),
                (None, None) => {}
            }),
        )
        .aria_label(format!("{label}, {at}"));
        div()
            .id(("saat", index))
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(line("yang-terjadi", text::fire(fire, schedule, &board.flows)))
                    .child(muted("waktu", at).text_size(px(13.))),
            )
            .when(has_result, |row| row.child(open))
    }
}

fn task_fields(rest: PlannedTask, window: &mut Window, cx: &mut Context<Shell>) -> What {
    let mut field = |id, kind, label, chars, rows, text: &str| {
        let field = cx.new(|cx| TextField::new(id, kind, label, label, chars, cx).rows(rows));
        field.update(cx, |field, cx| field.set_text(text, window, cx));
        field
    };
    What::Task {
        title: field("jadwal-judul", Kind::Text, "Judul tugas", TITLE_CHARS, 1, &rest.title),
        instructions: field(
            "jadwal-instruksi",
            Kind::Lines,
            "Instruksi",
            INSTRUCTION_CHARS,
            6,
            &rest.instructions,
        ),
        rest,
    }
}

fn what_fields(what: &What, board: &Board) -> Vec<Div> {
    match what {
        What::Workflow { name, answers, .. } => {
            let mut fields = vec![line("jadwal-untuk", format!("Workflow: {}", spelled(name)))];
            fields.extend(answers.iter().enumerate().map(|(index, (question, field))| {
                let question = line(("jadwal-pertanyaan", index), spelled(question).into_owned());
                div().flex().flex_col().gap_1().child(question).child(field.clone())
            }));
            fields
        }
        What::Task { title, instructions, rest } => {
            let mut fields = vec![
                muted("jadwal-salinan", "Setiap kali waktunya tiba, dibuat tugas baru dengan isi ini."),
                labelled("jadwal-judul-label", "Judul tugas", title.clone()),
                labelled("jadwal-instruksi-label", "Instruksi", instructions.clone()),
            ];
            fields.extend(excerpts(rest));
            fields.extend(without_model(rest, board));
            fields
        }
    }
}

fn excerpts(task: &PlannedTask) -> Option<Div> {
    let count = task.sources.len();
    (count > 0).then(|| muted("jadwal-cuplikan", format!("{count} cuplikan dokumen ikut dipakai.")))
}

/// Jadwal tidak pernah memakai model cloud, jadi tanpa model di perangkat ini tugasnya hanya disiapkan.
fn without_model(task: &PlannedTask, board: &Board) -> Option<Div> {
    let is_missing = task.template.kind() == ExecutionKind::Model && board.local.is_empty();
    is_missing.then(|| {
        let text = "Belum ada model di perangkat ini, jadi COSMUS hanya menyiapkan tugasnya. Anda yang memulainya \
                    nanti.";
        div().child(notice("jadwal-tanpa-model", &Notice::new(Tone::Attention, text)))
    })
}

const fn catching_up(catches_up: bool) -> &'static str {
    if catches_up {
        "Yang terlewat paling lama 24 jam dikerjakan sekali begitu COSMUS bisa bekerja lagi."
    } else {
        "Yang terlewat lebih dari lima menit tidak dikerjakan."
    }
}

/// Usulan langkah untuk sebuah aplikasi bergantung pada yang terlihat saat itu, jadi tidak bisa dijadwalkan.
pub(crate) fn is_schedulable(board: &Board) -> bool {
    let task = board.tasks.iter().find(|task| Some(&task.id) == board.view.task_id.as_ref());
    task.is_some_and(|task| task.agent_id.is_some() && !task.instructions.trim().is_empty())
        && sight_of(board).is_none()
}
