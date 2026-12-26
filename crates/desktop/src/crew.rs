//! Halaman Agen: siapa yang bekerja di kantor, perannya, dan karakternya.

use cosmus_app_core::{
    Agent, AgentDraft, AgentLoad, AgentRole, AppService, HandOver, OpenedWorkspace, Part, RoleDraft, new_id,
    rules::{Ability, TaskStatus, level},
};
use cosmus_office_sim::Facing;
use gpui::{AnyElement, Context, Div, Entity, Role, Stateful, Window, div, prelude::*, px};

use crate::{
    history::Span,
    picker::{Item, Picker, Picking},
    shell::{Page, Shell},
    sprites::{self, CHARACTERS, Look as Character, sprite},
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    theme,
    widgets::{
        self, Look, button, chip, choice_row, columns, fact, group, heading, muted, notice, panel, passage,
        title,
    },
};

const NAME_CHARS: usize = 60;
const ABOUT_CHARS: usize = 200;
const RULES_CHARS: usize = 2_000;

/// Bagian Agen dari meja kerja.
pub(crate) struct CrewDesk {
    chosen: Option<String>,
    showing: Showing,
    name: Entity<TextField>,
    pub role: Picker,
    pub heir: Picker,
    role_name: Entity<TextField>,
    role_about: Entity<TextField>,
    role_rules: Entity<TextField>,
}

/// Yang tampil di kanan.
#[derive(Clone)]
enum Showing {
    Agent,
    Writing(AgentForm),
    Role(RoleForm),
    /// Menjelaskan dampaknya sebelum agen dinonaktifkan.
    Pausing(AgentLoad),
    /// Seperti [`Self::Pausing`], beserta penerima tugasnya. `None` berarti tugasnya dibiarkan tanpa agen.
    Leaving(AgentLoad, Option<String>),
}

#[derive(Clone)]
struct AgentForm {
    /// ID dan versi agen yang diubah. `None` untuk agen baru.
    agent: Option<(String, i64)>,
    role_key: Option<String>,
    sprite: String,
    /// Mengulang penyimpanan yang sama tidak membuat dua agen.
    key: String,
}

#[derive(Clone)]
struct RoleForm {
    role: Option<(String, i64)>,
    /// Isian agen yang dilanjutkan sesudah perannya dibuat.
    back: Option<AgentForm>,
    key: String,
}

impl CrewDesk {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let mut field = |id, kind, label, placeholder, chars, rows| {
            cx.new(|cx| TextField::new(id, kind, label, placeholder, chars, cx).rows(rows))
        };
        Self {
            chosen: None,
            showing: Showing::Agent,
            name: field("nama-agen", Kind::Text, "Nama agen", "Nama agen, bebas", NAME_CHARS, 1),
            role_name: field(
                "nama-peran",
                Kind::Text,
                "Nama peran",
                "Misalnya Penulis konten",
                NAME_CHARS,
                1,
            ),
            role_about: field(
                "tentang-peran",
                Kind::Text,
                "Deskripsi peran",
                "Satu kalimat tentang pekerjaannya",
                ABOUT_CHARS,
                1,
            ),
            role_rules: field(
                "instruksi-peran",
                Kind::Lines,
                "Instruksi kerja",
                "Cara kerja yang diteruskan ke model bersama tiap tugasnya",
                RULES_CHARS,
                6,
            ),
            role: Picker::new("cari-peran", "Cari peran", cx),
            heir: Picker::new("cari-penerima", "Cari agen", cx),
        }
    }

    /// Permintaan yang belum dijawab tidak ikut saat halamannya ditinggalkan. Isian yang sedang ditulis tetap ada.
    pub fn leave(&mut self) {
        if matches!(self.showing, Showing::Pausing(_) | Showing::Leaving(..)) {
            self.showing = Showing::Agent;
        }
        (self.role.is_open, self.heir.is_open) = (false, false);
    }
}

fn role_picker(shell: &mut Shell) -> Option<&mut Picker> {
    shell.desk.as_mut().map(|desk| &mut desk.crew.role)
}

fn heir_picker(shell: &mut Shell) -> Option<&mut Picker> {
    shell.desk.as_mut().map(|desk| &mut desk.crew.heir)
}

// Command

impl Shell {
    fn change_crew(&mut self, change: impl FnOnce(&mut CrewDesk), cx: &mut Context<Self>) {
        self.notice = None;
        if let Some(desk) = &mut self.desk {
            change(&mut desk.crew);
            cx.notify();
        }
    }

    fn show_crew(&mut self, showing: Showing, cx: &mut Context<Self>) {
        self.change_crew(|crew| crew.showing = showing, cx);
    }

    fn chosen_agent(&self) -> Option<&Agent> {
        let chosen = self.desk.as_ref()?.crew.chosen.as_ref();
        let agents = &self.opened()?.office.agents;
        agents.iter().find(|agent| Some(&agent.id) == chosen).or_else(|| agents.first())
    }

    fn choose_agent(&mut self, id: String, cx: &mut Context<Self>) {
        self.change_crew(
            |crew| {
                crew.chosen = Some(id);
                crew.showing = Showing::Agent;
            },
            cx,
        );
    }

    /// Dari kantor ke seorang agen. Isian yang sedang ditulis tidak dibuang.
    pub(crate) fn open_agent(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.turn_to(Page::Crew, window, cx);
        let is_writing = self
            .desk
            .as_ref()
            .is_some_and(|desk| matches!(desk.crew.showing, Showing::Writing(_) | Showing::Role(_)));
        if !is_writing {
            self.choose_agent(id, cx);
        }
    }

    fn write_agent(&mut self, agent: Option<Agent>, window: &mut Window, cx: &mut Context<Self>) {
        let used: Vec<_> = self.opened().iter().flat_map(|opened| &opened.office.agents).cloned().collect();
        let Some(desk) = &self.desk else { return };
        let name = agent.as_ref().map(|agent| agent.name.clone()).unwrap_or_default();
        desk.crew.name.update(cx, |field, cx| field.set_text(&name, window, cx));
        // Karakter yang belum dipakai lebih mudah dibedakan di denah.
        let free = CHARACTERS.iter().find(|(id, _)| used.iter().all(|agent| agent.sprite != *id));
        let form = AgentForm {
            role_key: agent.as_ref().map(|agent| agent.role_key.clone()),
            sprite: match &agent {
                Some(agent) => agent.sprite.clone(),
                None => free.unwrap_or(&CHARACTERS[0]).0.to_owned(),
            },
            agent: agent.map(|agent| (agent.id, agent.version)),
            key: new_id(),
        };
        self.show_crew(Showing::Writing(form), cx);
    }

    fn change_agent_form(&mut self, change: impl FnOnce(&mut AgentForm), cx: &mut Context<Self>) {
        self.change_crew(
            |crew| {
                if let Showing::Writing(form) = &mut crew.showing {
                    change(form);
                }
            },
            cx,
        );
    }

    fn save_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = &self.desk else { return };
        let Showing::Writing(form) = desk.crew.showing.clone() else { return };
        let name = desk.crew.name.read(cx).text().trim().to_owned();
        let missing = match &form.role_key {
            _ if name.is_empty() => Some("Isi nama agennya dulu."),
            None => Some("Pilih perannya dulu, atau buat peran baru."),
            Some(_) => None,
        };
        if let Some(missing) = missing {
            self.notice = Some(Notice::new(Tone::Attention, missing));
            cx.notify();
            return;
        }
        let work = move |app: &AppService| {
            let role_key = form.role_key.as_deref().unwrap_or_default();
            let draft = AgentDraft { name: &name, role_key, sprite: &form.sprite };
            match &form.agent {
                Some((id, version)) => app.update_agent(id, *version, &draft).map(|()| id.clone()),
                None => app.create_agent(&draft, &form.key),
            }
        };
        let then = |shell: &mut Self, id: String, _: &mut Window, cx: &mut Context<Self>| {
            shell.choose_agent(id, cx);
            shell.notice =
                Some(Notice::new(Tone::Good, "Agen tersimpan. Run berikutnya memakai pengaturan ini."));
        };
        self.act("Menyimpan agen…", work, then, window, cx);
    }

    fn write_role(&mut self, role: Option<AgentRole>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = &mut self.desk else { return };
        let crew = &mut desk.crew;
        crew.role.is_open = false;
        let texts = role.as_ref().map_or(["", "", ""], |role| {
            [role.name.as_str(), role.description.as_str(), role.instructions.as_str()]
        });
        for (field, text) in [&crew.role_name, &crew.role_about, &crew.role_rules].into_iter().zip(texts) {
            field.update(cx, |field, cx| field.set_text(text, window, cx));
        }
        let back = match &crew.showing {
            Showing::Writing(form) => Some(form.clone()),
            _ => None,
        };
        let form = RoleForm { role: role.map(|role| (role.key, role.version)), back, key: new_id() };
        self.show_crew(Showing::Role(form), cx);
    }

    fn save_role(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = &self.desk else { return };
        let Showing::Role(form) = desk.crew.showing.clone() else { return };
        let read = |field: &Entity<TextField>| field.read(cx).text().trim().to_owned();
        let [name, about, rules] =
            [&desk.crew.role_name, &desk.crew.role_about, &desk.crew.role_rules].map(read);
        if name.is_empty() || rules.is_empty() {
            let text = "Isi nama peran dan instruksi kerjanya dulu.";
            self.notice = Some(Notice::new(Tone::Attention, text));
            cx.notify();
            return;
        }
        let back = form.back.clone();
        let work = move |app: &AppService| {
            let draft = RoleDraft { name: &name, description: &about, instructions: &rules };
            match &form.role {
                Some((key, version)) => app.update_role(key, *version, &draft).map(|()| key.clone()),
                None => app.create_role(&draft, &form.key),
            }
        };
        let then = move |shell: &mut Self, key: String, _: &mut Window, cx: &mut Context<Self>| {
            let showing = back
                .map_or(Showing::Agent, |form| Showing::Writing(AgentForm { role_key: Some(key), ..form }));
            shell.show_crew(showing, cx);
            shell.notice = Some(Notice::new(Tone::Good, "Peran tersimpan."));
        };
        self.act("Menyimpan peran…", work, then, window, cx);
    }

    fn leave_role(&mut self, cx: &mut Context<Self>) {
        self.change_crew(
            |crew| {
                let back = match &mut crew.showing {
                    Showing::Role(form) => form.back.take(),
                    _ => None,
                };
                crew.showing = back.map_or(Showing::Agent, Showing::Writing);
            },
            cx,
        );
    }

    fn archive_role(&mut self, role: &AgentRole, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_sure(&role.key, cx) {
            return;
        }
        let (key, version) = (role.key.clone(), role.version);
        let work = move |app: &AppService| app.archive_role(&key, version);
        self.act("Mengarsipkan peran…", work, |_, (), _, _| {}, window, cx);
    }

    /// Dampaknya dibaca saat diminta, supaya jumlahnya bukan dari potret lama.
    fn weigh(
        &mut self,
        id: &str,
        showing: impl FnOnce(AgentLoad) -> Showing + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = id.to_owned();
        let work = move |app: &AppService| app.agent_load(&id);
        let then = |shell: &mut Self, load, _: &mut Window, cx: &mut Context<Self>| {
            shell.show_crew(showing(load), cx);
        };
        self.act("Memeriksa tugasnya…", work, then, window, cx);
    }

    fn set_agent_active(
        &mut self,
        agent: &Agent,
        is_active: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (id, version) = (agent.id.clone(), agent.version);
        let work = move |app: &AppService| app.set_agent_active(&id, version, is_active);
        let then = |shell: &mut Self, (), _: &mut Window, cx: &mut Context<Self>| {
            shell.show_crew(Showing::Agent, cx);
        };
        self.act("Menyimpan agen…", work, then, window, cx);
    }

    fn dismiss_agent(&mut self, agent: &Agent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Showing::Leaving(_, heir)) = self.desk.as_ref().map(|desk| desk.crew.showing.clone()) else {
            return;
        };
        let (id, version, name) = (agent.id.clone(), agent.version, agent.name.clone());
        let work = move |app: &AppService| {
            let tasks = heir.as_deref().map_or(HandOver::Unassigned, HandOver::To);
            app.dismiss_agent(&id, version, tasks)
        };
        let then = move |shell: &mut Self, (), _: &mut Window, cx: &mut Context<Self>| {
            shell.change_crew(
                |crew| {
                    crew.chosen = None;
                    crew.showing = Showing::Agent;
                },
                cx,
            );
            let text = format!("{name} sudah keluar dari kantor. Riwayat pekerjaannya tetap tersimpan.");
            shell.notice = Some(Notice::new(Tone::Good, text));
        };
        self.act("Mengeluarkan agen…", work, then, window, cx);
    }

    fn show_history_of(&mut self, agent_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.change_history(
            Span::Always,
            |filter| {
                *filter = cosmus_app_core::ActivityFilter {
                    agent_id: Some(agent_id),
                    ..cosmus_app_core::ActivityFilter::default()
                };
            },
            window,
            cx,
        );
        self.turn_to(Page::History, window, cx);
    }
}

// Gambar

impl Shell {
    pub(crate) fn crew_page(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> AnyElement {
        let Some(crew) = self.desk.as_ref().map(|desk| &desk.crew) else {
            return self.scroll.body().into_any_element();
        };
        let agent = self.chosen_agent();
        let main = match (&crew.showing, agent) {
            (Showing::Writing(form), _) => self.agent_form(crew, form, opened, cx),
            (Showing::Role(form), _) => self.role_form(crew, form, cx),
            (Showing::Pausing(load), Some(agent)) => self.pausing(agent, *load, cx),
            (Showing::Leaving(load, heir), Some(agent)) => {
                self.leaving(crew, agent, *load, heir.as_deref(), opened, cx)
            }
            (_, Some(agent)) => self.agent_detail(agent, opened, cx),
            (_, None) => panel().child(muted("tanpa-agen", "Belum ada agen. Tambah agen pertama Anda.")),
        };
        let is_listed = matches!(crew.showing, Showing::Agent);
        let main = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(main)
            .when(is_listed, |main| main.child(self.role_list(opened, cx)));
        self.scroll
            .body()
            .flex()
            .flex_col()
            .gap_4()
            .child(title("judul", "Agen"))
            .child(muted(
                "tentang",
                "Peran mengarahkan cara kerja model. Hak atas data, aplikasi, dan pengiriman tetap ditentukan \
                 pengaturan dan persetujuan Anda, apa pun isi instruksinya.",
            ))
            .child(columns(self.width, self.agent_list(opened, agent, cx), main))
            .into_any_element()
    }

    fn agent_list(&self, opened: &OpenedWorkspace, current: Option<&Agent>, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let is_new = matches!(
            self.desk.as_ref().map(|desk| &desk.crew.showing),
            Some(Showing::Writing(AgentForm { agent: None, .. }))
        );
        let rows = opened.office.agents.iter().enumerate().map(|(index, agent)| {
            let id = agent.id.clone();
            let state = state_of(agent, opened);
            let is_chosen = !is_new && current.is_some_and(|current| current.id == agent.id);
            choice_row(
                format!("anggota-{index}"),
                format!("{}, {}, {}", agent.name, agent.role_name, state.text),
                is_chosen,
                is_ready,
                cx.listener(move |shell, _, _, cx| shell.choose_agent(id.clone(), cx)),
            )
            .py_2()
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(portrait(&agent.sprite, agent.is_active, 1.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(agent.name.clone()))
                            .child(muted("peran", agent.role_name.clone()).text_size(px(12.)).truncate())
                            .child(chip("keadaan", &state).text_size(px(12.))),
                    ),
            )
        });
        let rows: Vec<_> = rows.collect();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .when(self.may(Ability::ManageCrew), |list| {
                list.child(
                    button(
                        "tambah-agen",
                        "Tambah agen",
                        Look::Primary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.write_agent(None, window, cx)),
                    )
                    .w_full(),
                )
            })
            .children(rows)
    }

    fn agent_detail(&self, agent: &Agent, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let role = opened.office.roles.iter().find(|role| role.key == agent.role_key);
        let work = opened.board.assignments.get(&agent.id);
        let xp = opened.board.xp.get(&agent.id).copied().unwrap_or_default();
        let task = work.map(|work| {
            let (project, task) = (work.project_id.clone(), work.task_id.clone());
            let label = if work.status == TaskStatus::Review { "Tinjau hasil" } else { "Buka tugas" };
            let open = cx.listener(move |shell, _, window, cx| {
                shell.open_task(project.clone(), task.clone(), window, cx);
            });
            (work.title.clone(), button("tugas-agen", label, Look::Secondary, is_ready, open).h(px(36.)))
        });
        let (task, open) = task.map_or(("Belum ada".to_owned(), None), |(title, open)| (title, Some(open)));
        let (edited, id) = (agent.clone(), agent.id.clone());
        let history = cx.listener(move |shell, _, window, cx| shell.show_history_of(id.clone(), window, cx));
        let rules = role.map(|role| role.instructions.clone()).filter(|rules| !rules.is_empty());
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(portrait(&agent.sprite, agent.is_active, 2.5))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(heading("agen-nama", agent.name.clone()).truncate())
                            .child(muted("agen-peran", format!("{} · Agen AI", agent.role_name)).truncate())
                            .child(chip("agen-keadaan", &state_of(agent, opened))),
                    ),
            )
            .children(
                role.filter(|role| !role.description.is_empty())
                    .map(|role| muted("peran-tentang", role.description.clone())),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(fact("agen-tugas", "Tugas", widgets::text("agen-tugas-nilai", task)))
                    .when(opened.office.preferences.show_xp, |facts| {
                        let words = format!("Tingkat {} · {} XP", level(xp), text::number(xp));
                        facts.child(fact(
                            "agen-tingkat",
                            "Tingkat",
                            widgets::text("agen-tingkat-nilai", words),
                        ))
                    })
                    .child(fact(
                        "agen-versi",
                        "Versi pengaturan",
                        widgets::text("agen-versi-nilai", text::number(agent.version)),
                    )),
            )
            .children(rules.map(|rules| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(muted("peran-instruksi-label", "Instruksi kerja"))
                    .child(passage("peran-instruksi", rules.into()))
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(open)
                    .when(self.may(Ability::ManageCrew), |actions| {
                        actions
                            .child(
                                button(
                                    "ubah-agen",
                                    "Ubah",
                                    Look::Secondary,
                                    is_ready,
                                    cx.listener(move |shell, _, window, cx| {
                                        shell.write_agent(Some(edited.clone()), window, cx);
                                    }),
                                )
                                .h(px(36.)),
                            )
                            .children(self.agent_switches(agent, cx))
                    })
                    .child(button("riwayat-agen", "Lihat riwayat", Look::Plain, true, history).h(px(36.))),
            )
    }

    fn agent_switches(&self, agent: &Agent, cx: &mut Context<Self>) -> [widgets::Control; 2] {
        let is_ready = self.busy.is_none();
        let (paused, left) = (agent.clone(), agent.id.clone());
        let label = if agent.is_active { "Nonaktifkan" } else { "Aktifkan" };
        let switch = button(
            "saklar-agen",
            label,
            Look::Secondary,
            is_ready,
            cx.listener(move |shell, _, window, cx| {
                if paused.is_active {
                    shell.weigh(&paused.id, Showing::Pausing, window, cx);
                } else {
                    shell.set_agent_active(&paused, true, window, cx);
                }
            }),
        );
        let leave = button(
            "keluarkan-agen",
            "Keluarkan dari Kantor",
            Look::Plain,
            is_ready,
            cx.listener(move |shell, _, window, cx| {
                shell.weigh(&left, |load| Showing::Leaving(load, None), window, cx);
            }),
        );
        [switch.h(px(36.)), leave.h(px(36.))]
    }

    fn pausing(&self, agent: &Agent, load: AgentLoad, cx: &mut Context<Self>) -> Div {
        let agent = agent.clone();
        let mut impact = vec![format!("{} tidak lagi menerima tugas dan run baru.", agent.name)];
        if load.live_runs > 0 {
            impact.push(format!("{} run yang antre atau berjalan tetap diselesaikan.", load.live_runs));
        }
        if load.open_tasks > 0 {
            impact.push(format!(
                "{} tugas yang belum selesai tetap miliknya, dan baru bisa dijalankan sesudah agennya diaktifkan \
                 lagi atau tugasnya dialihkan.",
                load.open_tasks
            ));
        }
        self.question(
            format!("Nonaktifkan {}?", agent.name),
            impact,
            None,
            ("ya-nonaktifkan", "Ya, nonaktifkan", true),
            cx.listener(move |shell, _, window, cx| shell.set_agent_active(&agent, false, window, cx)),
            cx,
        )
    }

    fn leaving(
        &self,
        crew: &CrewDesk,
        agent: &Agent,
        load: AgentLoad,
        heir: Option<&str>,
        opened: &OpenedWorkspace,
        cx: &mut Context<Self>,
    ) -> Div {
        let agent = agent.clone();
        let can_leave = load.live_runs == 0;
        let mut impact = Vec::new();
        if !can_leave {
            impact.push(format!(
                "{} masih punya {} run yang antre atau berjalan. Tunggu sampai selesai atau batalkan run-nya, lalu \
                 ulangi. Sementara itu agennya bisa dinonaktifkan.",
                agent.name, load.live_runs
            ));
        }
        impact.push(format!(
            "{} run dalam riwayatnya tetap tersimpan, lengkap dengan nama dan perannya saat itu.",
            load.all_runs
        ));
        let others = opened.office.agents.iter().filter(|other| other.is_active && other.id != agent.id);
        let items: Vec<_> = others
            .map(|other| Item {
                id: other.id.clone(),
                label: other.name.clone(),
                detail: other.role_name.clone(),
            })
            .collect();
        let hand_over = (can_leave && load.open_tasks > 0).then(|| {
            let picking = Picking {
                id: "penerima",
                label: "Penerima tugas",
                empty: "Tanpa agen, tugasnya kembali menjadi draf",
                chosen: heir,
                items,
                last: heir.is_some().then(|| {
                    button(
                        "tanpa-penerima",
                        "Biarkan tanpa agen",
                        Look::Plain,
                        true,
                        cx.listener(|shell, _, window, cx| {
                            if let Some(picker) = heir_picker(shell) {
                                picker.close(window, cx);
                            }
                            shell.give_heir(None, cx);
                        }),
                    )
                    .w_full()
                }),
                of: heir_picker,
            };
            let choose =
                |shell: &mut Self, id, _: &mut Window, cx: &mut Context<Self>| shell.give_heir(Some(id), cx);
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(muted(
                    "penerima-label",
                    format!("{} tugas yang belum selesai dialihkan ke", load.open_tasks),
                ))
                .child(self.pick(&crew.heir, picking, choose, cx))
        });
        self.question(
            format!("Keluarkan {} dari Kantor?", agent.name),
            impact,
            hand_over,
            ("ya-keluarkan", "Ya, keluarkan", can_leave),
            cx.listener(move |shell, _, window, cx| shell.dismiss_agent(&agent, window, cx)),
            cx,
        )
    }

    fn give_heir(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.change_crew(
            |crew| {
                if let Showing::Leaving(_, heir) = &mut crew.showing {
                    *heir = id;
                }
            },
            cx,
        );
    }

    fn question(
        &self,
        name: String,
        impact: Vec<String>,
        choice: Option<Div>,
        (id, label, is_allowed): (&'static str, &'static str, bool),
        on_yes: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let impact =
            impact.into_iter().enumerate().map(|(index, text)| widgets::line(("dampak", index), text));
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(heading("tanya-judul", name))
            .child(div().flex().flex_col().gap_2().children(impact))
            .children(choice)
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(button(id, label, Look::Primary, is_allowed && self.busy.is_none(), on_yes))
                    .child(button(
                        "batal-agen",
                        "Batal",
                        Look::Secondary,
                        self.busy.is_none(),
                        cx.listener(|shell, _, _, cx| shell.show_crew(Showing::Agent, cx)),
                    )),
            )
    }

    fn agent_form(
        &self,
        crew: &CrewDesk,
        form: &AgentForm,
        opened: &OpenedWorkspace,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_ready = self.busy.is_none();
        let roles = &opened.office.roles;
        let items = roles.iter().map(|role| Item {
            id: role.key.clone(),
            label: role.name.clone(),
            detail: role.description.clone(),
        });
        let picking = Picking {
            id: "peran",
            label: "Peran",
            empty: "Pilih peran",
            chosen: form.role_key.as_deref(),
            items: items.collect(),
            last: Some(
                button(
                    "peran-baru",
                    "Buat peran baru",
                    Look::Secondary,
                    is_ready,
                    cx.listener(|shell, _, window, cx| shell.write_role(None, window, cx)),
                )
                .w_full(),
            ),
            of: role_picker,
        };
        let choose = |shell: &mut Self, key, _: &mut Window, cx: &mut Context<Self>| {
            shell.change_agent_form(|form| form.role_key = Some(key), cx);
        };
        let role = roles.iter().find(|role| Some(&role.key) == form.role_key.as_ref());
        let characters = CHARACTERS.map(|(id, about)| {
            let is_chosen = form.sprite == id;
            button(
                format!("karakter-{id}"),
                "",
                if is_chosen { Look::Chosen } else { Look::Secondary },
                true,
                cx.listener(move |shell, _, _, cx| {
                    shell.change_agent_form(|form| form.sprite = id.to_owned(), cx);
                }),
            )
            .role(Role::RadioButton)
            .aria_label(about)
            .aria_toggled(is_chosen.into())
            .w(px(64.))
            .h(px(72.))
            .px_0()
            .child(sprite(Character::of(id), Facing::Down, None, 1.75))
        });
        let name = crew.name.read(cx).text().trim().to_owned();
        let about =
            CHARACTERS.iter().find(|(id, _)| form.sprite == *id).map_or("Robot kelabu", |(_, about)| *about);
        let label = |id: &'static str, text: &'static str| {
            div().text_size(px(14.)).font_weight(gpui::FontWeight::MEDIUM).child(widgets::text(id, text))
        };
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(heading("isian-agen", if form.agent.is_some() { "Ubah agen" } else { "Agen baru" }))
            .child(
                div()
                    .id("pratinjau-agen")
                    .role(Role::Group)
                    .aria_label("Pratinjau agen")
                    .p_4()
                    .flex()
                    .items_center()
                    .gap_4()
                    .rounded(px(theme::RADIUS_INSET))
                    .bg(theme::now().muted)
                    .child(sprite(Character::of(&form.sprite), Facing::Down, None, 3.))
                    .child(
                        div()
                            .min_w_0()
                            .child(
                                heading(
                                    "pratinjau-nama",
                                    if name.is_empty() { "Tanpa nama".into() } else { name },
                                )
                                .truncate(),
                            )
                            .child(muted(
                                "pratinjau-peran",
                                role.map_or("Peran belum dipilih".to_owned(), |role| role.name.clone()),
                            ))
                            .child(muted("pratinjau-karakter", about).text_size(px(12.))),
                    ),
            )
            .child(
                div().flex().flex_col().gap_2().child(label("nama-label", "Nama")).child(crew.name.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(label("peran-label", "Peran"))
                    .child(self.pick(&crew.role, picking, choose, cx))
                    .children(role.map(|role| muted("peran-tentang", role.description.clone()))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(label("karakter-label", "Karakter"))
                    .child(group("karakter", "Karakter").children(characters)),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(button(
                        "simpan-agen",
                        "Simpan agen",
                        Look::Primary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.save_agent(window, cx)),
                    ))
                    .child(button(
                        "batal-isian-agen",
                        "Batal",
                        Look::Secondary,
                        is_ready,
                        cx.listener(|shell, _, _, cx| shell.show_crew(Showing::Agent, cx)),
                    )),
            )
    }

    fn role_form(&self, crew: &CrewDesk, form: &RoleForm, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let note = if self.offers(Part::Cloud) {
            "Instruksi ini diteruskan ke model bersama tugas agennya, termasuk ke model cloud bila Anda menyetujui \
             pengirimannya. Instruksi tidak memberi agen izin baru."
        } else {
            "Instruksi ini diteruskan ke model bersama tugas agennya. Instruksi tidak memberi agen izin baru."
        };
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(heading("isian-peran", if form.role.is_some() { "Ubah peran" } else { "Peran baru" }))
            .child(crew.role_name.clone())
            .child(crew.role_about.clone())
            .child(crew.role_rules.clone())
            .child(notice("peran-catatan", &Notice::new(Tone::Info, note)))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(button(
                        "simpan-peran",
                        "Simpan peran",
                        Look::Primary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.save_role(window, cx)),
                    ))
                    .child(button(
                        "batal-peran",
                        "Batal",
                        Look::Secondary,
                        is_ready,
                        cx.listener(|shell, _, _, cx| shell.leave_role(cx)),
                    )),
            )
    }

    fn role_list(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let may_change = self.may(Ability::ManageCrew);
        let asking = self.desk.as_ref().and_then(|desk| desk.asking.clone());
        let rows = opened.office.roles.iter().enumerate().map(|(index, role)| {
            let users = opened.office.agents.iter().filter(|agent| agent.role_key == role.key).count();
            let used = if users == 0 { "Belum dipakai".to_owned() } else { format!("Dipakai {users} agen") };
            let (edited, archived) = (role.clone(), role.clone());
            let is_asking = asking.as_ref() == Some(&role.key);
            div()
                .id(("peran", index))
                .role(Role::ListItem)
                .aria_label(format!("{}, {used}", role.name))
                .py_2()
                .flex()
                .items_center()
                .gap_3()
                .border_t_1()
                .border_color(theme::now().border)
                .child(div().flex_1().min_w_0().child(div().truncate().child(role.name.clone())).child(
                    muted("rincian", format!("{used} · {}", role.description)).text_size(px(12.)).truncate(),
                ))
                .when(may_change, |row| {
                    row.child(
                        button(
                            format!("ubah-peran-{index}"),
                            "Ubah",
                            Look::Plain,
                            is_ready,
                            cx.listener(move |shell, _, window, cx| {
                                shell.write_role(Some(edited.clone()), window, cx);
                            }),
                        )
                        .aria_label(format!("Ubah peran {}", role.name))
                        .h(px(32.)),
                    )
                    .child(
                        button(
                            format!("arsip-peran-{index}"),
                            if is_asking { "Ya, arsipkan" } else { "Arsipkan" },
                            Look::Plain,
                            is_ready && users == 0,
                            cx.listener(move |shell, _, window, cx| {
                                shell.archive_role(&archived, window, cx);
                            }),
                        )
                        .aria_label(format!("Arsipkan peran {}", role.name))
                        .h(px(32.)),
                    )
                })
        });
        let rows: Vec<_> = rows.collect();
        panel()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(heading("peran-judul", "Peran"))
                    .when(may_change, |head| {
                        head.child(
                            button(
                                "tulis-peran",
                                "Buat peran baru",
                                Look::Secondary,
                                is_ready,
                                cx.listener(|shell, _, window, cx| shell.write_role(None, window, cx)),
                            )
                            .h(px(36.)),
                        )
                    }),
            )
            .child(role_rows(rows))
    }
}

fn role_rows(rows: Vec<Stateful<Div>>) -> Stateful<Div> {
    div().id("peran-daftar").role(Role::List).aria_label("Peran").flex().flex_col().children(rows)
}

/// Karakter di atas bidang yang sama lebarnya, supaya nama di sebelahnya sejajar.
fn portrait(id: &str, is_active: bool, unit: f32) -> Div {
    div()
        .flex_none()
        .p_1()
        .w(px(sprites::WIDTH * unit + 8.))
        .rounded(px(theme::RADIUS_BUTTON))
        .bg(theme::now().muted)
        .when(!is_active, |portrait| portrait.opacity(0.45))
        .child(sprite(Character::of(id), Facing::Down, None, unit))
}

/// Dari tugas dan run-nya yang sebenarnya, bukan dari geraknya di denah.
fn state_of(agent: &Agent, opened: &OpenedWorkspace) -> Notice {
    if !agent.is_active {
        return Notice::new(Tone::Info, "Nonaktif");
    }
    let work = opened.board.assignments.get(&agent.id);
    work.map_or(Notice::new(Tone::Info, "Belum ada tugas"), |work| text::task_status(work.status))
}
