//! Penyusun langkah workflow. Kontrolnya dipilih dari hasil pemeriksaan aplikasi, bukan diketik, sehingga penunjuknya
//! tepat sama dengan yang nanti dicari. Yang disusun belum tersimpan dan tidak punya efek.

use std::sync::Arc;

use cosmus_app_core::{
    Action, AppError, AppService, Board, Control, Definition, Expect, FlowReport, Look as Seen, Mark, Pane,
    Side, StepDraft, Way,
    automation::{
        ActionKey, LABEL_CHARS, SCROLL_PAGES, STEPS_PER_RUN, TOUR_NAMES, TOUR_PAGES, TYPED_CHARS, VALUE_CHARS,
    },
    rules::NOTE_CHARS,
    spelled,
};
use gpui::{Context, Div, Entity, Role, Window, div, prelude::*, px};

use crate::{
    feed::Feed,
    flows::{step_list, step_row},
    shell::Shell,
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    theme,
    widgets::{self, Control as Pressable, Look, button, chip, group, line, muted, notice, panel},
};

/// Isi percakapan biasanya di sebelah kanan, dan yang lebih lama ada di atasnya.
const GLIDE: (Pane, Way, u8) = (Pane::Right, Way::Up, 5);

pub(crate) struct Builder {
    workflow_id: String,
    version: i64,
    steps: Vec<StepDraft>,
    /// Yang terlihat saat aplikasinya terakhir diperiksa, dengan ID aplikasinya.
    seen: Option<(String, Seen)>,
    target: Option<String>,
    action: Option<ActionKey>,
    control: Option<Control>,
    mark: Option<Mark>,
    side: Side,
    /// Bagian jendela yang digulir, arahnya, dan berapa layar yang dibaca.
    glide: (Pane, Way, u8),
    /// Percakapan yang dipilih dari yang terlihat. Yang diketik di `names` ditambahkan.
    talks: Vec<String>,
    /// Kontrol yang menjadi tanda bahwa tombolnya berhasil.
    sign: Option<Control>,
    is_asked: bool,
    value: Entity<TextField>,
    question: Entity<TextField>,
    window: Entity<TextField>,
    sign_text: Entity<TextField>,
    typed: Entity<TextField>,
    sign_on_screen: Entity<TextField>,
    names: Entity<TextField>,
    /// Yang diminta dari agen sesudah semua langkahnya selesai membaca. Kosong berarti tanpa laporan.
    report: Entity<TextField>,
    reporter: Option<String>,
    /// Tugas yang dilanjutkan laporannya.
    continued: Option<String>,
}

impl Builder {
    /// `reporter` dipakai bila definisinya belum memilih agen untuk laporannya.
    pub fn new(
        workflow_id: String,
        version: i64,
        definition: Option<Definition>,
        reporter: Option<String>,
        cx: &mut Context<Shell>,
    ) -> Self {
        let (steps, report) =
            definition.map(|definition| (definition.steps, definition.report)).unwrap_or_default();
        let (asked, reporter, continued) = match report {
            Some(FlowReport { instructions, agent_id, task_id }) => (instructions, Some(agent_id), task_id),
            None => (String::new(), reporter, None),
        };
        let mut field = |id, kind, label, rows, chars| {
            cx.new(|cx| TextField::new(id, kind, label, label, chars, cx).rows(rows))
        };
        Self {
            workflow_id,
            version,
            steps,
            seen: None,
            target: None,
            action: None,
            control: None,
            mark: None,
            side: Side::On,
            glide: GLIDE,
            talks: Vec::new(),
            sign: None,
            is_asked: false,
            value: field("isi-langkah", Kind::Lines, "Nilai yang ditulis", 4, VALUE_CHARS),
            question: field("pertanyaan", Kind::Text, "Pertanyaan untuk pengguna", 1, LABEL_CHARS),
            window: field("judul-jendela", Kind::Text, "Judul jendela, boleh kosong", 1, LABEL_CHARS),
            sign_text: field("teks-tanda", Kind::Text, "Teks yang harus muncul", 1, LABEL_CHARS),
            typed: field("isi-ketikan", Kind::Text, "Teks yang diketik", 1, TYPED_CHARS),
            sign_on_screen: field(
                "tanda-layar",
                Kind::Text,
                "Tulisan yang baru muncul bila berhasil",
                1,
                LABEL_CHARS,
            ),
            names: field(
                "nama-percakapan",
                Kind::Lines,
                "Nama percakapan lain, satu di tiap baris",
                3,
                TOUR_NAMES * LABEL_CHARS,
            ),
            report: cx.new(|cx| {
                let label = "Laporan yang diminta dari agen, boleh kosong";
                TextField::new("laporan-diminta", Kind::Lines, label, label, NOTE_CHARS, cx)
                    .rows(3)
                    .holding(&asked)
            }),
            reporter,
            continued,
        }
    }

    fn reads(&self) -> bool {
        self.steps.iter().any(|step| step.action.is_reading())
    }

    fn definition(&self, cx: &gpui::App) -> Result<Definition, Notice> {
        let instructions = self.report.read(cx).text().trim().to_owned();
        let report = match &self.reporter {
            _ if instructions.is_empty() || !self.reads() => None,
            Some(agent_id) => {
                let task_id = self.continued.clone();
                Some(FlowReport { instructions, agent_id: agent_id.clone(), task_id })
            }
            None => return Err(Notice::new(Tone::Attention, "Pilih agen yang menulis laporannya.")),
        };
        Ok(Definition::new(self.steps.clone()).reporting(report))
    }

    /// Kontrol yang bisa dipakai aksi yang dipilih. Yang tidak cocok tidak ditawarkan.
    fn fitting(&self) -> impl Iterator<Item = &Control> {
        let action = self.action;
        self.controls().filter(move |control| match action {
            Some(ActionKey::Read) => !control.kind.is_pressable(),
            Some(ActionKey::SetText) => control.kind.is_field(),
            Some(ActionKey::Invoke) => control.kind.is_pressable(),
            _ => false,
        })
    }

    fn seen(&self) -> Option<&Seen> {
        let seen = self.seen.as_ref().filter(|(target, _)| Some(target) == self.target.as_ref());
        seen.map(|(_, seen)| seen)
    }

    fn controls(&self) -> impl Iterator<Item = &Control> {
        self.seen().into_iter().flat_map(|seen| &seen.controls)
    }

    fn forget_choices(&mut self) {
        (self.control, self.mark, self.sign) = (None, None, None);
        (self.side, self.is_asked, self.glide) = (Side::On, false, GLIDE);
        self.talks.clear();
    }

    /// Langkah dari isian sekarang.
    fn draft(&self, cx: &gpui::App) -> Result<StepDraft, Notice> {
        let missing = |text: &str| Notice::new(Tone::Attention, text);
        let (Some(target_id), Some(key)) = (self.target.clone(), self.action) else {
            return Err(missing("Pilih aplikasi dan aksinya dulu."));
        };
        let control = || self.control.clone().ok_or_else(|| missing("Pilih kontrolnya dulu."));
        let mark = || self.mark.clone().ok_or_else(|| missing("Pilih tulisannya dulu."));
        let read = |field: &Entity<TextField>| field.read(cx).text().to_owned();
        let filled = |field: &Entity<TextField>| Some(read(field)).filter(|text| !text.is_empty());
        let mut ask = None;
        let action = match key {
            ActionKey::Launch => Action::Launch,
            ActionKey::Focus => Action::Focus { window: filled(&self.window) },
            ActionKey::ScreenRead => Action::ScreenRead { window: filled(&self.window) },
            ActionKey::ScreenScroll => {
                let (pane, way, pages) = self.glide;
                Action::ScreenScroll { window: filled(&self.window), pane, way, pages }
            }
            ActionKey::ScreenTour => {
                let typed = read(&self.names);
                let typed = typed.lines().map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned);
                let names = self.talks.iter().cloned().chain(typed).collect();
                let (_, way, pages) = self.glide;
                Action::ScreenTour { window: filled(&self.window), names, way, pages }
            }
            ActionKey::ScreenType => {
                ask = self.is_asked.then(|| read(&self.question));
                let value = if self.is_asked { String::new() } else { read(&self.typed) };
                Action::ScreenType { mark: mark()?, place: self.side, value }
            }
            ActionKey::ScreenPress => {
                Action::ScreenPress { mark: mark()?, expect: filled(&self.sign_on_screen) }
            }
            ActionKey::Read => Action::Read { control: control()? },
            ActionKey::SetText => {
                ask = self.is_asked.then(|| read(&self.question));
                let value = if self.is_asked { String::new() } else { read(&self.value) };
                Action::SetText { control: control()?, value }
            }
            ActionKey::Invoke => {
                let sign = self.sign.clone().map(|control| Expect { control, text: read(&self.sign_text) });
                Action::Invoke { control: control()?, expect: sign }
            }
            ActionKey::ScreenReply | ActionKey::RunModel => {
                return Err(missing("Pilih aplikasi dan aksinya dulu."));
            }
        };
        let step = StepDraft { ask, ..StepDraft::new(target_id, action) };
        let check = Definition::new(vec![step.clone()]).check();
        check.map(|()| step).map_err(|error| text::app_error(&AppError::Flow(error)))
    }
}

impl Shell {
    fn change_builder(&mut self, change: impl FnOnce(&mut Builder), cx: &mut Context<Self>) {
        self.notice = None;
        self.change_flows(
            |flows| {
                if let Some(builder) = &mut flows.builder {
                    change(builder);
                }
            },
            cx,
        );
    }

    fn builder(&self) -> Option<&Builder> {
        self.desk.as_ref()?.flows.builder.as_ref()
    }

    fn choose_action(&mut self, key: ActionKey, cx: &mut Context<Self>) {
        self.change_builder(
            |builder| {
                builder.action = Some(key);
                builder.forget_choices();
                if key == ActionKey::ScreenTour {
                    builder.glide.2 = *TOUR_PAGES.end();
                }
            },
            cx,
        );
    }

    /// Membaca yang terlihat di aplikasinya, hanya karena tombol ini ditekan.
    fn inspect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.builder().and_then(|builder| builder.target.clone()) else { return };
        let id = target.clone();
        let work = async move |feed: Arc<Feed>| feed.app.inspect_app(&id).await;
        let then =
            move |shell: &mut Self, seen: Result<Seen, _>, _: &mut Window, cx: &mut Context<Self>| match seen
            {
                Ok(seen) => {
                    let is_empty = seen.controls.is_empty() && seen.marks.is_empty();
                    shell.change_builder(|builder| builder.seen = Some((target, seen)), cx);
                    if is_empty {
                        shell.note(&AppError::NothingToPoint);
                    }
                }
                Err(error) => shell.note(&error),
            };
        self.run_async("Memeriksa aplikasi…", work, then, window, cx);
    }

    fn add_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(builder) = self.builder() else { return };
        let step = match builder.draft(cx) {
            Ok(_) if builder.steps.len() >= STEPS_PER_RUN => {
                Err(Notice::new(Tone::Attention, "Workflow berisi 1 sampai 20 langkah."))
            }
            step => step,
        };
        match step {
            Ok(step) => {
                for field in [
                    &builder.value,
                    &builder.question,
                    &builder.window,
                    &builder.sign_text,
                    &builder.typed,
                    &builder.sign_on_screen,
                    &builder.names,
                ] {
                    field.update(cx, |field, cx| field.clear(window, cx));
                }
                self.change_builder(
                    |builder| {
                        builder.steps.push(step);
                        builder.action = None;
                        builder.forget_choices();
                    },
                    cx,
                );
            }
            Err(notice) => {
                self.notice = Some(notice);
                cx.notify();
            }
        }
    }

    fn save_steps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(builder) = self.builder() else { return };
        let (id, version) = (builder.workflow_id.clone(), builder.version);
        let (definition, shown) = match builder.definition(cx) {
            Ok(definition) => (definition, id.clone()),
            Err(notice) => {
                self.notice = Some(notice);
                cx.notify();
                return;
            }
        };
        let work = move |app: &AppService| app.save_workflow(&id, version, &definition);
        let then = |shell: &mut Self, _: String, window: &mut Window, cx: &mut Context<Self>| {
            shell.change_flows(|flows| flows.builder = None, cx);
            shell.show_workflow(shown, window, cx);
        };
        self.act("Menyimpan versi…", work, then, window, cx);
    }

    // Gambar

    pub(crate) fn builder_panel(&self, builder: &Builder, board: &Board, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let last = builder.steps.len().saturating_sub(1);
        let rows = builder.steps.iter().enumerate().map(|(index, step)| {
            let press = |id: String, label: &'static str, is_enabled, cx: &mut Context<Self>, change| {
                let change: fn(&mut Vec<StepDraft>, usize) = change;
                button(
                    id,
                    label,
                    Look::Plain,
                    is_ready && is_enabled,
                    cx.listener(move |shell, _, _, cx| {
                        shell.change_builder(|builder| change(&mut builder.steps, index), cx);
                    }),
                )
                .aria_label(format!("{label} langkah {}", index + 1))
            };
            let up =
                press(format!("naik-{index}"), "Naikkan", index > 0, cx, |steps, at| steps.swap(at, at - 1));
            let down = press(format!("turun-{index}"), "Turunkan", index < last, cx, |steps, at| {
                steps.swap(at, at + 1);
            });
            let remove = press(format!("hapus-langkah-{index}"), "Hapus", true, cx, |steps, at| {
                steps.remove(at);
            });
            step_row(board, index, step)
                .child(div().flex().flex_wrap().gap_1().child(up).child(down).child(remove))
        });
        let rows: Vec<_> = rows.collect();
        let risk = Definition::new(builder.steps.clone()).risk();
        let unproven = builder.steps.iter().filter(|step| step.action.lacks_proof()).count();
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(widgets::heading("susun-judul", "Susun langkah"))
            .child(muted(
                "susun-bantuan",
                "Menyusun dan menyimpan tidak menjalankan apa pun. Langkahnya berurutan, paling banyak 20.",
            ))
            .when(rows.is_empty(), |panel| panel.child(line("tanpa-langkah", "Belum ada langkah.")))
            .when(!rows.is_empty(), |panel| {
                panel.child(chip("susun-risiko", &text::risk(risk))).child(step_list(rows))
            })
            .when(unproven > 0, |panel| {
                let text = format!(
                    "{unproven} langkah belum punya tanda selesai. Di sana run-nya berhenti sebagai Perlu verifikasi \
                     sampai Anda memeriksa hasilnya sendiri."
                );
                panel.child(notice("susun-bukti", &Notice::new(Tone::Attention, text)))
            })
            .child(self.step_form(builder, board, cx))
            .when(builder.reads(), |panel| panel.child(self.report_form(builder, cx)))
            .child(
                div()
                    .pt_4()
                    .border_t_1()
                    .border_color(theme::now().border)
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(button(
                        "simpan-versi",
                        self.busy.unwrap_or("Simpan sebagai versi baru"),
                        Look::Primary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.save_steps(window, cx)),
                    ))
                    .child(button(
                        "batal-susun",
                        "Batal",
                        Look::Secondary,
                        is_ready,
                        cx.listener(|shell, _, _, cx| {
                            shell.notice = None;
                            shell.change_flows(|flows| flows.builder = None, cx);
                        }),
                    )),
            )
    }

    /// Muncul begitu ada langkah yang membaca, karena hanya itu bahannya.
    fn report_form(&self, builder: &Builder, cx: &mut Context<Self>) -> Div {
        let agents = self.opened().into_iter().flat_map(|opened| &opened.office.agents);
        let agents = agents.filter(|agent| agent.is_active).enumerate().map(|(index, agent)| {
            let id = agent.id.clone();
            radio(
                format!("pilih-pelapor-{index}"),
                spelled(&agent.name).into_owned(),
                builder.reporter.as_ref() == Some(&agent.id),
                cx.listener(move |shell, _, _, cx| {
                    let id = id.clone();
                    shell.change_builder(|builder| builder.reporter = Some(id), cx);
                }),
            )
        });
        let agents: Vec<_> = agents.collect();
        div()
            .pt_4()
            .border_t_1()
            .border_color(theme::now().border)
            .flex()
            .flex_col()
            .gap_3()
            .max_w(px(560.))
            .child(muted(
                "laporan-bantuan",
                "Sesudah semua langkahnya selesai, teks yang dibaca diberikan ke agen ini, dan laporannya masuk ke Tugas \
                 untuk Anda tinjau. Model di perangkat ini langsung mengerjakannya. Model cloud menunggu persetujuan \
                 Anda, karena isinya keluar dari perangkat.",
            ))
            .child(builder.report.clone())
            .child(group("pilih-pelapor", "Agen").children(agents))
    }

    fn step_form(&self, builder: &Builder, board: &Board, cx: &mut Context<Self>) -> Div {
        let enabled = board.targets.iter().filter(|target| target.is_enabled);
        let targets = enabled.clone().enumerate().map(|(index, target)| {
            let id = target.id.clone();
            radio(
                format!("pilih-aplikasi-{index}"),
                spelled(&target.name).into_owned(),
                builder.target.as_ref() == Some(&target.id),
                cx.listener(move |shell, _, _, cx| {
                    let id = id.clone();
                    shell.change_builder(
                        |builder| {
                            (builder.target, builder.action) = (Some(id), None);
                            builder.forget_choices();
                        },
                        cx,
                    );
                }),
            )
        });
        let targets: Vec<_> = targets.collect();
        let chosen = enabled.clone().find(|target| builder.target.as_ref() == Some(&target.id));
        // Balasan hanya ditawarkan COSMUS sendiri sebagai jawaban atas perintah membalas.
        let planned = |key: &&ActionKey| **key != ActionKey::ScreenReply;
        let actions = chosen.iter().flat_map(|target| &target.allowed).filter(planned).map(|key| {
            let key = *key;
            radio(
                format!("pilih-aksi-{}", key.as_str()),
                text::action_key(key),
                builder.action == Some(key),
                cx.listener(move |shell, _, _, cx| shell.choose_action(key, cx)),
            )
        });
        let actions: Vec<_> = actions.collect();
        let form = div()
            .pt_4()
            .border_t_1()
            .border_color(theme::now().border)
            .flex()
            .flex_col()
            .gap_3()
            .child(muted("langkah-baru", "Langkah baru"));
        let form = if targets.is_empty() {
            form.child(line("tanpa-target", "Izinkan sebuah aplikasi dulu, supaya bisa dipakai di sini."))
        } else {
            form.child(group("pilih-aplikasi", "Aplikasi").children(targets))
        };
        form.when(!actions.is_empty(), |form| form.child(group("pilih-aksi", "Aksi").children(actions)))
            .children(self.action_form(builder, cx))
            .child(div().flex().child(button(
                "tambah-langkah",
                "Tambah langkah",
                Look::Secondary,
                self.busy.is_none(),
                cx.listener(|shell, _, window, cx| shell.add_step(window, cx)),
            )))
    }

    /// Isian yang hanya berarti untuk aksi yang dipilih.
    fn action_form(&self, builder: &Builder, cx: &mut Context<Self>) -> Option<Div> {
        let form = div().flex().flex_col().gap_3().max_w(px(560.));
        let key = match builder.action? {
            ActionKey::Launch | ActionKey::ScreenReply | ActionKey::RunModel => return None,
            ActionKey::Focus => return Some(form.child(builder.window.clone())),
            ActionKey::ScreenRead => {
                let help = "Semua tulisan di jendela itu dibaca, lalu gambarnya langsung dilepas. Tanpa judul, \
                            aplikasinya harus punya tepat satu jendela.";
                return Some(form.child(muted("baca-bantuan", help)).child(builder.window.clone()));
            }
            ActionKey::ScreenScroll => return Some(glides(form, builder, cx)),
            key => key,
        };
        let is_on_screen =
            matches!(key, ActionKey::ScreenType | ActionKey::ScreenPress | ActionKey::ScreenTour);
        let inspect = button(
            "periksa-aplikasi",
            if builder.seen().is_some() { "Periksa lagi" } else { "Periksa aplikasi" },
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.inspect(window, cx)),
        );
        let help = if is_on_screen {
            "COSMUS menangkap jendelanya sekali, membaca tulisannya di perangkat ini, lalu melepas gambarnya. Yang \
             pertama kali bisa memakan waktu sekitar satu menit."
        } else {
            "COSMUS membaca nama kolom dan tombol di aplikasi itu, tanpa isinya. Kolom rahasia dan tombol di luar \
             cakupan tidak ditampilkan."
        };
        let form = form.child(muted("periksa-bantuan", help)).child(div().flex().child(inspect));
        let form = if is_on_screen {
            form.child(marks(builder, key == ActionKey::ScreenTour, cx))
        } else {
            let controls: Vec<_> = builder.fitting().cloned().collect();
            let chosen = builder.control.as_ref();
            form.child(choices("kontrol", "Kontrol", &controls, chosen, cx, |builder, control| {
                builder.control = Some(control);
            }))
        };
        Some(match key {
            ActionKey::ScreenTour => tours(form, builder, cx),
            ActionKey::SetText => asked_or(form, builder, &builder.value, cx),
            ActionKey::ScreenType => asked_or(form.child(sides(builder, cx)), builder, &builder.typed, cx),
            ActionKey::ScreenPress => {
                let help = "Tulis tulisan yang baru muncul bila berhasil, misalnya “Terkirim”. Tanpa itu, langkah ini \
                            selalu berakhir Perlu verifikasi.";
                form.child(muted("tanda-bantuan", help)).child(builder.sign_on_screen.clone())
            }
            ActionKey::Invoke => {
                let signs: Vec<_> =
                    builder.controls().filter(|control| !control.kind.is_pressable()).cloned().collect();
                let help = "Pilih kolom atau teks yang membuktikan tombolnya berhasil. Tanpa itu, langkah ini \
                            selalu berakhir Perlu verifikasi.";
                form.child(muted("tanda-bantuan", help))
                    .child(choices(
                        "tanda",
                        "Tanda selesai",
                        &signs,
                        builder.sign.as_ref(),
                        cx,
                        |builder, sign| {
                            builder.sign = (builder.sign.as_ref() != Some(&sign)).then_some(sign);
                        },
                    ))
                    .when(builder.sign.is_some(), |form| form.child(builder.sign_text.clone()))
            }
            _ => form,
        })
    }
}

/// Nilainya ditulis sekarang, atau ditanyakan setiap kali.
fn asked_or(form: Div, builder: &Builder, value: &Entity<TextField>, cx: &mut Context<Shell>) -> Div {
    let is_asked = builder.is_asked;
    let ask = button(
        "tanyakan",
        "Tanyakan nilainya setiap kali",
        if is_asked { Look::Chosen } else { Look::Secondary },
        true,
        cx.listener(|shell, _, _, cx| {
            shell.change_builder(|builder| builder.is_asked = !builder.is_asked, cx);
        }),
    );
    form.child(div().flex().child(ask.role(Role::CheckBox).aria_toggled(is_asked.into())))
        .child(if is_asked { builder.question.clone() } else { value.clone() })
}

/// Tulisan dari aplikasi lain, dengan karakter tak terlihat yang dieja.
///
/// Untuk membuka percakapan, yang dipilih bisa lebih dari satu.
fn marks(builder: &Builder, is_tour: bool, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let seen = builder.seen().map(|seen| seen.marks.as_slice()).unwrap_or_default();
    let rows = seen.iter().enumerate().map(|(index, mark)| {
        let picked = mark.clone();
        let window = mark.window.as_deref().map(|window| format!(" · {}", spelled(window)));
        radio(
            format!("tulisan-{index}"),
            format!("{}{}", spelled(&mark.text), window.unwrap_or_default()),
            if is_tour { builder.talks.contains(&mark.text) } else { builder.mark.as_ref() == Some(mark) },
            cx.listener(move |shell, _, _, cx| {
                let picked = picked.clone();
                shell.change_builder(
                    |builder| {
                        if !is_tour {
                            builder.mark = Some(picked);
                        } else if builder.talks.contains(&picked.text) {
                            builder.talks.retain(|name| *name != picked.text);
                        } else {
                            builder.talks.push(picked.text);
                        }
                    },
                    cx,
                );
            }),
        )
        .when(is_tour, |row| row.role(Role::CheckBox))
    });
    let rows: Vec<_> = rows.collect();
    group("tulisan", if is_tour { "Percakapan yang dibuka" } else { "Tulisan di layar" }).children(rows)
}

fn sides(builder: &Builder, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let sides = [
        ("letak-di", Side::On, "Tepat di tulisannya"),
        ("letak-kanan", Side::Right, "Di kanannya"),
        ("letak-bawah", Side::Below, "Di bawahnya"),
    ];
    let rows = sides.map(|(id, side, label)| {
        radio(
            id.into(),
            label,
            builder.side == side,
            cx.listener(move |shell, _, _, cx| shell.change_builder(|builder| builder.side = side, cx)),
        )
    });
    group("letak", "Letak kolomnya").children(rows)
}

fn tours(form: Div, builder: &Builder, cx: &mut Context<Shell>) -> Div {
    let help = "Pilih percakapan dari daftar di atas, atau tulis namanya persis seperti di aplikasinya. Hanya nama itu \
                yang diklik. Pesan yang tampil bisa tercatat sudah dibaca. Percakapan yang sedang terbuka tidak ada di \
                daftar pilihan, jadi tulis namanya.";
    form.child(muted("percakapan-bantuan", help))
        .child(builder.names.clone())
        .child(ways(builder, cx))
        .child(counts(builder, TOUR_PAGES, "Paling banyak, tiap percakapan", cx))
}

fn glides(form: Div, builder: &Builder, cx: &mut Context<Shell>) -> Div {
    let pane = builder.glide.0;
    let panes = [("bagian-kiri", Pane::Left), ("bagian-tengah", Pane::Middle), ("bagian-kanan", Pane::Right)];
    let panes = panes.map(|(id, choice)| {
        radio(
            id.into(),
            text::pane(choice),
            pane == choice,
            cx.listener(move |shell, _, _, cx| {
                shell.change_builder(|builder| builder.glide.0 = choice, cx);
            }),
        )
    });
    let help = "COSMUS menggulir jendela itu dan membaca tiap layarnya, lalu berhenti bila isinya habis. Tulisan yang \
                tampil di dua layar hanya dicatat sekali. Aplikasi percakapan bisa menandai pesan yang tampil sebagai \
                sudah dibaca. Tanpa judul, aplikasinya harus punya tepat satu jendela.";
    form.child(muted("gulir-bantuan", help))
        .child(builder.window.clone())
        .child(group("bagian", "Bagian yang digulir").children(panes))
        .child(ways(builder, cx))
        .child(counts(builder, SCROLL_PAGES, "Paling banyak", cx))
}

fn ways(builder: &Builder, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let ways = [("arah-atas", Way::Up), ("arah-bawah", Way::Down)].map(|(id, choice)| {
        radio(
            id.into(),
            text::way(choice),
            builder.glide.1 == choice,
            cx.listener(move |shell, _, _, cx| {
                shell.change_builder(|builder| builder.glide.1 = choice, cx);
            }),
        )
    });
    group("arah", "Arah").children(ways)
}

fn counts(
    builder: &Builder,
    choices: std::ops::RangeInclusive<u8>,
    label: &'static str,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let counts = choices.map(|choice| {
        radio(
            format!("layar-{choice}"),
            format!("{choice} layar"),
            builder.glide.2 == choice,
            cx.listener(move |shell, _, _, cx| {
                shell.change_builder(|builder| builder.glide.2 = choice, cx);
            }),
        )
    });
    let counts: Vec<_> = counts.collect();
    group("layar", label).children(counts)
}

fn choices(
    id: &'static str,
    label: &'static str,
    controls: &[Control],
    chosen: Option<&Control>,
    cx: &mut Context<Shell>,
    choose: fn(&mut Builder, Control),
) -> impl IntoElement + use<> {
    let rows = controls.iter().enumerate().map(|(index, control)| {
        let picked = control.clone();
        let window = control.window.as_deref().map(|window| format!(" · {}", spelled(window)));
        let name = format!(
            "{} · {}{}",
            text::control_name(control),
            text::control_kind(control.kind),
            window.unwrap_or_default()
        );
        radio(
            format!("{id}-{index}"),
            name,
            chosen == Some(control),
            cx.listener(move |shell, _, _, cx| {
                let picked = picked.clone();
                shell.change_builder(|builder| choose(builder, picked), cx);
            }),
        )
    });
    let rows: Vec<_> = rows.collect();
    group(id, label).children(rows)
}

fn radio(
    id: String,
    label: impl Into<gpui::SharedString>,
    is_chosen: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Pressable {
    button(id, label, if is_chosen { Look::Chosen } else { Look::Secondary }, true, on_click)
        .role(Role::RadioButton)
        .aria_toggled(is_chosen.into())
}
