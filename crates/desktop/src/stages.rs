//! Rencana bertahap di layar: nilai yang diambil dari bacaan, syarat sebuah langkah, dan bagian yang diulang. Isiannya
//! dipakai penyusun langkah, dan kalimatnya sama di workflow, run, dan sheet persetujuan.

use cosmus_app_core::{
    Again, Board, Check, Definition, Flow, NAME_CHARS, NOTHING_LEFT, Step, StepDraft, Take, ValueKind, When,
    automation::{ActionKey, FlowStatus, LABEL_CHARS, LONGEST_APPEAR_SECONDS},
    spelled,
};
use gpui::{Context, Div, Entity, Role, div, prelude::*, px};

use crate::{
    builder::{Builder, radio},
    shell::Shell,
    tasks::labelled,
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    theme,
    widgets::{Look, button, group, line, muted},
};

/// Dari mana nilai yang ditulis sebuah langkah berasal.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Source {
    #[default]
    Written,
    Asked,
    /// Nama nilai yang diambil langkah sebelumnya.
    Taken(String),
}

struct Rule {
    name: String,
    is: Check,
    or_stop: bool,
}

/// Isian yang membuat sebuah rencana bertahap.
pub(crate) struct Stages {
    pub source: Source,
    take: Option<ValueKind>,
    take_name: Entity<TextField>,
    take_after: Entity<TextField>,
    rule: Option<Rule>,
    rule_text: Entity<TextField>,
    wait: Entity<TextField>,
    repeats: bool,
    first: Entity<TextField>,
    last: Entity<TextField>,
    times: Entity<TextField>,
}

fn attention(text: impl Into<String>) -> Notice {
    Notice::new(Tone::Attention, text)
}

impl Stages {
    pub fn new(again: Option<Again>, cx: &mut Context<Shell>) -> Self {
        let mut field = |id, label, chars, held: String| {
            cx.new(|cx| TextField::new(id, Kind::Text, label, label, chars, cx).holding(&held).titled())
        };
        let number =
            |pick: fn(Again) -> usize| again.map(|again| pick(again).to_string()).unwrap_or_default();
        Self {
            source: Source::Written,
            take: None,
            take_name: field("nama-nilai", "Nama nilainya, misalnya Nomor faktur", NAME_CHARS, String::new()),
            take_after: field(
                "sesudah-tulisan",
                "Tulisan tepat sebelum nilainya, boleh kosong",
                LABEL_CHARS,
                String::new(),
            ),
            rule: None,
            rule_text: field("teks-syarat", "Pembandingnya", LABEL_CHARS, String::new()),
            wait: field("tunggu-detik", "Ditunggu berapa detik, boleh kosong", 3, String::new()),
            repeats: again.is_some(),
            first: field("ulang-dari", "Dari langkah", 2, number(|again| again.first)),
            last: field("ulang-sampai", "Sampai langkah", 2, number(|again| again.last)),
            times: field("ulang-kali", "Berapa kali", 2, number(|again| again.times)),
        }
    }

    /// Kolom yang dikosongkan sesudah sebuah langkah masuk ke daftar.
    pub const fn fields(&self) -> [&Entity<TextField>; 4] {
        [&self.take_name, &self.take_after, &self.rule_text, &self.wait]
    }

    pub fn forget(&mut self) {
        (self.source, self.take, self.rule) = (Source::Written, None, None);
    }

    /// Mengisi pilihannya dari langkah yang akan diubah. Teksnya menyusul lewat [`Self::texts_of`].
    pub fn load(&mut self, step: &StepDraft) {
        self.source = match (&step.ask, &step.fill) {
            (Some(_), _) => Source::Asked,
            (None, Some(name)) => Source::Taken(name.clone()),
            (None, None) => Source::Written,
        };
        self.take = step.take.as_ref().map(|take| take.kind);
        self.rule = step.when.as_ref().map(|when| Rule {
            name: when.name.clone(),
            is: when.is,
            or_stop: when.or_stop,
        });
    }

    pub fn texts_of(&self, step: &StepDraft) -> Vec<(Entity<TextField>, String)> {
        let (take, when) = (step.take.as_ref(), step.when.as_ref());
        vec![
            (self.take_name.clone(), take.map(|take| take.name.clone()).unwrap_or_default()),
            (self.take_after.clone(), take.and_then(|take| take.after.clone()).unwrap_or_default()),
            (self.rule_text.clone(), when.map(|when| when.text.clone()).unwrap_or_default()),
            (self.wait.clone(), step.wait_s.map(|seconds| seconds.to_string()).unwrap_or_default()),
        ]
    }

    /// Melengkapi `step` dengan pilihan di sini.
    pub fn complete(&self, step: StepDraft, cx: &gpui::App) -> Result<StepDraft, Notice> {
        let read = |field: &Entity<TextField>| field.read(cx).text().trim().to_owned();
        let take = match self.take.filter(|_| step.action.is_reading()) {
            Some(_) if read(&self.take_name).is_empty() => {
                return Err(attention("Beri nama nilai yang diambil."));
            }
            Some(kind) => {
                let after = Some(read(&self.take_after)).filter(|text| !text.is_empty());
                Some(Take { name: read(&self.take_name), kind, after })
            }
            None => None,
        };
        let when = match &self.rule {
            Some(_) if read(&self.rule_text).is_empty() => {
                return Err(attention("Isi pembanding untuk syaratnya."));
            }
            Some(Rule { name, is, or_stop }) => {
                Some(When { name: name.clone(), is: *is, text: read(&self.rule_text), or_stop: *or_stop })
            }
            None => None,
        };
        let wait = read(&self.wait);
        let wait_s = match wait.parse::<u16>() {
            _ if wait.is_empty() => None,
            Ok(seconds) if (1..=LONGEST_APPEAR_SECONDS).contains(&seconds) => Some(seconds),
            _ => {
                return Err(attention(format!(
                    "Waktu tunggunya ditulis dengan angka, dari 1 sampai {LONGEST_APPEAR_SECONDS} detik."
                )));
            }
        };
        Ok(StepDraft { take, when, wait_s, ..step })
    }

    pub fn again(&self, cx: &gpui::App) -> Result<Option<Again>, Notice> {
        if !self.repeats {
            return Ok(None);
        }
        let number = |field: &Entity<TextField>| field.read(cx).text().trim().parse().ok();
        match (number(&self.first), number(&self.last), number(&self.times)) {
            (Some(first), Some(last), Some(times)) => Ok(Some(Again { first, last, times })),
            _ => Err(attention(
                "Isi langkah pertama, langkah terakhir, dan jumlah pengulangannya dengan angka.",
            )),
        }
    }
}

/// Nilai yang sudah diambil langkah-langkah ini.
fn known(steps: &[StepDraft]) -> impl Iterator<Item = &Take> {
    steps.iter().filter_map(|step| step.take.as_ref())
}

impl Shell {
    fn change_stages(&mut self, change: impl FnOnce(&mut Stages), cx: &mut Context<Self>) {
        self.change_builder(|builder| change(&mut builder.stages), cx);
    }

    /// Dari mana nilainya berasal, untuk langkah yang menulis.
    pub(crate) fn source_form(&self, builder: &Builder, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chosen = &builder.stages.source;
        let choice = |id: String, label: String, source: Source, cx: &mut Context<Self>| {
            let is_chosen = *chosen == source;
            radio(
                id,
                label,
                is_chosen,
                cx.listener(move |shell, _, _, cx| {
                    let source = source.clone();
                    shell.change_stages(|stages| stages.source = source, cx);
                }),
            )
        };
        let mut rows = vec![
            choice("tulis-sekarang".into(), "Ditulis di sini".into(), Source::Written, cx),
            choice("tanyakan".into(), "Ditanyakan setiap kali".into(), Source::Asked, cx),
        ];
        rows.extend(known(builder.steps_before()).enumerate().map(|(index, take)| {
            let label = format!("Nilai “{}” yang dibaca", spelled(&take.name));
            choice(format!("nilai-{index}"), label, Source::Taken(take.name.clone()), cx)
        }));
        let title = "Dari mana nilainya";
        labelled("asal-nilai-label", title, group("asal-nilai", title).children(rows))
    }

    /// Mengambil nilai, syarat, dan waktu tunggu. Berlaku untuk semua aksi yang bisa memakainya.
    pub(crate) fn stage_form(&self, builder: &Builder, cx: &mut Context<Self>) -> Option<Div> {
        let stages = &builder.stages;
        let key = builder.chosen_action()?;
        let form = div().flex().flex_col().gap_3().max_w(px(560.));
        let is_reading = matches!(
            key,
            ActionKey::Read | ActionKey::ScreenRead | ActionKey::ScreenScroll | ActionKey::ScreenTour
        );
        let form = if is_reading { form.child(take_form(stages, cx)) } else { form };
        let values: Vec<_> = known(builder.steps_before()).cloned().collect();
        let form = if values.is_empty() { form } else { form.child(rule_form(stages, &values, cx)) };
        Some(form.child(stages.wait.clone()))
    }

    /// Bagian yang diulang dengan jumlah tetap.
    pub(crate) fn repeat_form(&self, builder: &Builder, cx: &mut Context<Self>) -> Div {
        let stages = &builder.stages;
        let toggle = toggle(
            "ulangi",
            "Ulangi sebagian langkah",
            stages.repeats,
            cx.listener(|shell, _, _, cx| {
                shell.change_stages(|stages| stages.repeats = !stages.repeats, cx);
            }),
        );
        let part = || div().w(px(170.)).flex_none();
        div()
            .pt_4()
            .border_t_1()
            .border_color(theme::now().border)
            .flex()
            .flex_col()
            .gap_3()
            .child(div().flex().child(toggle))
            .when(stages.repeats, |form| {
                form.child(muted(
                    "ulangi-bantuan",
                    "Jumlahnya tetap dan tidak bergantung pada yang tampil di layar. Setiap pengulangan dihitung, dan \
                     seluruhnya paling banyak 20 langkah.",
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_3()
                        .child(part().child(stages.first.clone()))
                        .child(part().child(stages.last.clone()))
                        .child(part().child(stages.times.clone())),
                )
            })
    }
}

fn toggle(
    id: &'static str,
    label: &'static str,
    is_on: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    button(id, label, if is_on { Look::Chosen } else { Look::Secondary }, true, on_click)
        .role(Role::CheckBox)
        .aria_toggled(is_on.into())
}

fn take_form(stages: &Stages, cx: &mut Context<Shell>) -> Div {
    let is_on = stages.take.is_some();
    let toggle = toggle(
        "ambil-nilai",
        "Ambil satu nilai dari yang dibaca",
        is_on,
        cx.listener(|shell, _, _, cx| {
            shell.change_stages(
                |stages| stages.take = if stages.take.is_some() { None } else { Some(ValueKind::Code) },
                cx,
            );
        }),
    );
    let form = div().flex().flex_col().gap_3().child(div().flex().child(toggle));
    if !is_on {
        return form;
    }
    let kinds = ValueKind::ALL.map(|kind| {
        radio(
            format!("jenis-{}", kind_id(kind)),
            text::value_kind(kind),
            stages.take == Some(kind),
            cx.listener(move |shell, _, _, cx| {
                shell.change_stages(|stages| stages.take = Some(kind), cx);
            }),
        )
    });
    form.child(muted(
        "ambil-bantuan",
        "Nilainya bisa dipakai langkah sesudahnya. Bila tidak ditemukan, atau yang cocok lebih dari satu, COSMUS \
         berhenti dan tidak menebak.",
    ))
    .child(stages.take_name.clone())
    .child(labelled("jenis-nilai-label", "Jenis nilainya", group("jenis-nilai", "Jenis nilainya").children(kinds)))
    .child(stages.take_after.clone())
}

fn adjust(
    change: fn(&mut Rule, usize),
    at: usize,
    cx: &mut Context<Shell>,
) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    cx.listener(move |shell, _, _, cx| {
        shell.change_stages(|stages| _ = stages.rule.as_mut().map(|rule| change(rule, at)), cx);
    })
}

fn rule_form(stages: &Stages, values: &[Take], cx: &mut Context<Shell>) -> Div {
    let first = values.first().map(|take| take.name.clone()).unwrap_or_default();
    let toggle = toggle(
        "pakai-syarat",
        "Kerjakan hanya bila syaratnya terpenuhi",
        stages.rule.is_some(),
        cx.listener(move |shell, _, _, cx| {
            let name = first.clone();
            shell.change_stages(
                |stages| {
                    stages.rule = match stages.rule {
                        Some(_) => None,
                        None => Some(Rule { name, is: Check::Is, or_stop: true }),
                    };
                },
                cx,
            );
        }),
    );
    let form = div().flex().flex_col().gap_3().child(div().flex().child(toggle));
    let Some(rule) = &stages.rule else { return form };
    let names: Vec<_> = values
        .iter()
        .enumerate()
        .map(|(index, take)| {
            let name = take.name.clone();
            radio(
                format!("syarat-nilai-{index}"),
                format!("Nilai “{}”", spelled(&take.name)),
                rule.name == take.name,
                cx.listener(move |shell, _, _, cx| {
                    let name = name.clone();
                    shell.change_stages(
                        |stages| {
                            if let Some(rule) = &mut stages.rule {
                                (rule.name, rule.is) = (name, Check::Is);
                            }
                        },
                        cx,
                    );
                }),
            )
        })
        .collect();
    let is_number = values.iter().any(|take| take.name == rule.name && take.kind == ValueKind::Number);
    let checks = Check::ALL.iter().enumerate().filter(|(_, check)| is_number || !check.is_numeric());
    let checks: Vec<_> = checks
        .map(|(index, check)| {
            radio(
                format!("banding-{index}"),
                text::check(*check),
                rule.is == *check,
                adjust(|rule, at| rule.is = Check::ALL[at], index, cx),
            )
        })
        .collect();
    let ends = [
        ("bila-tidak-henti", "Hentikan run-nya", true),
        ("bila-tidak-lewati", "Lewati langkah ini saja", false),
    ];
    let ends = ends.map(|(id, label, or_stop)| {
        let change = adjust(|rule, at| rule.or_stop = at == 1, usize::from(or_stop), cx);
        radio(id.into(), label, rule.or_stop == or_stop, change)
    });
    form.child(labelled(
        "syarat-nilai-label",
        "Nilai yang diperiksa",
        group("syarat-nilai", "Nilai yang diperiksa").children(names),
    ))
    .child(labelled("banding-label", "Perbandingan", group("banding", "Perbandingan").children(checks)))
    .child(stages.rule_text.clone())
    .child(labelled(
        "bila-tidak-label",
        "Bila tidak terpenuhi",
        group("bila-tidak", "Bila tidak terpenuhi").children(ends),
    ))
}

const fn kind_id(kind: ValueKind) -> &'static str {
    match kind {
        ValueKind::Code => "kode",
        ValueKind::Number => "angka",
        ValueKind::Date => "tanggal",
        ValueKind::Text => "teks",
    }
}

// Kalimat

/// Yang diambil sebuah langkah, dan syaratnya.
pub(crate) fn notes(step: &StepDraft) -> Vec<Div> {
    let take = step.take.as_ref().map(|Take { name, kind, after }| {
        let (name, kind) = (spelled(name), text::value_kind(*kind).to_lowercase());
        let place = match after {
            Some(after) => format!("{kind} sesudah tulisan “{}”", spelled(after)),
            None => format!("satu-satunya {kind} di teksnya"),
        };
        muted("diambil", format!("Mengambil nilai “{name}”: {place}."))
    });
    let when = step.when.as_ref().map(|When { name, is, text, or_stop }| {
        let end = if *or_stop { "run-nya berhenti" } else { "langkah ini dilewati" };
        let (name, check, text) = (spelled(name), text::check(*is).to_lowercase(), spelled(text));
        muted("syarat", format!("Hanya bila “{name}” {check} “{text}”. Bila tidak, {end}."))
    });
    take.into_iter().chain(when).collect()
}

/// Bagian workflow yang diulang, dan apa yang baru disusun sesudah membaca.
pub(crate) fn outline(definition: &Definition) -> Vec<Div> {
    let again = definition.again.map(|Again { first, last, times }| {
        let part =
            if first == last { format!("Langkah {first}") } else { format!("Langkah {first} sampai {last}") };
        let all = definition.order().len();
        line("pengulangan", format!("{part} dikerjakan {times} kali, jadi seluruhnya {all} langkah."))
    });
    let staged = definition.has_stages().then(|| {
        muted(
            "bertahap",
            "Langkah yang memakai nilai atau syarat baru disusun sesudah teksnya terbaca. Anda ditanya lagi dengan \
             nilai yang sebenarnya.",
        )
    });
    again.into_iter().chain(staged).collect()
}

/// Nilai yang berasal dari bacaan, supaya orang tahu apa yang harus diperiksa.
pub(crate) fn origin(step: &Step) -> Option<Div> {
    let taken = step.taken.as_ref()?;
    let text = format!(
        "Nilai “{}” yang terbaca di langkah {}. Periksa dulu, karena isinya berasal dari aplikasi lain.",
        spelled(&taken.name),
        taken.number
    );
    Some(muted("asal-nilai", text))
}

/// `3`, `3 dan 5`, atau `3, 4, dan 6`.
fn listed(numbers: &[usize]) -> String {
    match numbers {
        [] => String::new(),
        [one] => one.to_string(),
        [one, two] => format!("{one} dan {two}"),
        [first @ .., last] => {
            let first: Vec<_> = first.iter().map(usize::to_string).collect();
            format!("{}, dan {last}", first.join(", "))
        }
    }
}

/// Bagian mana dari workflow-nya yang dikerjakan run ini, dan apa yang terjadi dengan sisanya.
pub(crate) fn progress(board: &Board, flow: &Flow) -> Vec<Div> {
    let Some(part) = &flow.plan.part else { return Vec::new() };
    let mut told = Vec::new();
    let before = flow.resumed_from.as_ref();
    if before.is_some() {
        let text = format!("Melanjutkan run sebelumnya dari langkah {} dari {}.", part.from, part.total);
        told.push(line("run-bagian", text));
    }
    let before = before.and_then(|id| board.flows.iter().find(|known| known.id == *id));
    let done = before.map_or(part.from - 1, |before| match before.done() {
        0 => part.from - 1,
        done => before.plan.number(done),
    });
    let skipped: Vec<_> = (done + 1..part.from).chain(part.skipped.iter().copied()).collect();
    if !skipped.is_empty() {
        let text = format!("Langkah {} dilewati karena syaratnya tidak terpenuhi.", listed(&skipped));
        told.push(line("run-dilewati", text));
    }
    if !flow.plan.has_later() {
        return told;
    }
    if let Some(next) = &flow.next {
        let next = board.flows.iter().find(|known| known.id == *next);
        if let Some(next) = next.filter(|next| next.status == FlowStatus::PendingApproval) {
            let text = format!("Langkah {} sudah disusun dan menunggu persetujuan.", next.plan.number(1));
            told.push(line("run-tahap", text));
        }
        return told;
    }
    let next = flow.plan.number(flow.plan.steps.len()) + 1;
    let (rest, is_one) = match part.total {
        total if total == next => (format!("Langkah {next}"), true),
        total => (format!("Langkah {next} sampai {total}"), false),
    };
    let text = match flow.follow_code.as_deref() {
        Some(NOTHING_LEFT) => format!("{rest} dilewati karena syaratnya tidak terpenuhi."),
        Some(code) => format!("{rest} belum bisa disusun. {}", text::stage_end(code)),
        None if matches!(flow.status, FlowStatus::Cancelled | FlowStatus::Failed | FlowStatus::Blocked) => {
            return told;
        }
        None if is_one => format!("{rest} disusun sesudah nilainya terbaca, lalu ditanyakan lagi."),
        None => format!("{rest} disusun sesudah nilainya terbaca, lalu ditanyakan satu per satu."),
    };
    told.push(line("run-tahap", text));
    told
}
