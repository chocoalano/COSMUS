//! Halaman Menunggu Anda: semua yang butuh keputusan pengguna ini, satu baris per permintaan. Barisnya hanya membuka
//! rinciannya. Tidak ada tombol yang menjawab lebih dari satu permintaan.

use cosmus_app_core::{
    Flow, OpenedWorkspace,
    automation::{Risk, StepStatus},
    spelled,
};
use gpui::{AnyElement, Context, Div, FontWeight, Role, SharedString, Stateful, div, prelude::*, px};

use crate::{
    control, guests, missions,
    shell::{Page, Shell},
    text::{self, Notice, Tone},
    watch::{Wanted, finished_at},
    widgets::{Look, button, chip, heading, line, muted, panel, title},
};

/// Langkah yang disebut di satu baris. Sisanya hanya dihitung, karena semuanya dibaca di sheet persetujuan.
const STEPS_SHOWN: usize = 4;

/// Isi satu baris.
struct Request {
    title: String,
    /// Yang ditanyakan sekarang, misalnya "Langkah 2 dari 3".
    question: String,
    lines: Vec<String>,
    mark: Notice,
    from: String,
}

impl Request {
    fn of(wanted: &Wanted<'_>, opened: &OpenedWorkspace, now_ms: i64) -> Self {
        match wanted {
            Wanted::Act(flow) => {
                let (question, lines, risk) = asked(flow);
                Self { question, lines, mark: text::risk(risk), ..Self::about(flow, now_ms) }
            }
            Wanted::Allow(run, step) => {
                let (title, deed, mark) = control::asked(run, step);
                Self {
                    title,
                    question: format!(
                        "Langkah {} yang dipilih AI, dijawab paling lama lima menit",
                        step.number
                    ),
                    lines: vec![deed],
                    mark,
                    from: format!("Ditanyakan {}", text::ago(step.created_at_ms, now_ms)),
                }
            }
            Wanted::Call(run, call) => Self {
                title: missions::name_of(run),
                question: format!(
                    "Panggilan {} yang dipilih AI, dijawab paling lama lima menit",
                    call.number
                ),
                lines: vec![missions::called(run, call)],
                mark: text::call_status(call.status),
                from: format!("Ditanyakan {}", text::ago(call.created_at_ms, now_ms)),
            },
            Wanted::Host(request) => {
                let (title, goal) = guests::asked(request);
                Self {
                    title,
                    question: "Satu sesi yang diminta agen coding, dijawab paling lama lima menit".into(),
                    lines: vec![goal],
                    mark: Notice::new(Tone::Attention, "Menunggu persetujuan"),
                    from: format!("Diminta {}", text::ago(request.asked_at_ms, now_ms)),
                }
            }
            Wanted::Check(flow) => {
                let steps = flow.plan.steps.iter().zip(&flow.steps).enumerate();
                let unsure = steps.filter(|(_, (_, run))| run.status == StepStatus::NeedsConfirmation);
                let lines = unsure.map(|(index, (step, _))| {
                    format!(
                        "{}. {}",
                        flow.plan.number(index + 1),
                        text::deed(&step.target.name, &step.action)
                    )
                });
                Self {
                    question: "COSMUS tidak bisa memastikan langkah ini. Periksa aplikasinya.".into(),
                    lines: lines.collect(),
                    mark: text::flow_status(flow.status),
                    ..Self::about(flow, now_ms)
                }
            }
            Wanted::Read(agent, work) => Self {
                title: work.title.clone(),
                question: if work.is_stuck {
                    "Agennya berhenti dan butuh bantuan Anda.".into()
                } else {
                    "Hasilnya siap Anda baca.".into()
                },
                lines: Vec::new(),
                mark: if work.is_stuck {
                    Notice::new(Tone::Attention, "Butuh bantuan Anda")
                } else {
                    text::task_status(work.status)
                },
                from: match finished_at(&opened.board, &work.task_id) {
                    Some(at_ms) => format!("Dari {} · {}", agent.name, text::ago(at_ms, now_ms)),
                    None => format!("Dari {}", agent.name),
                },
            },
        }
    }

    fn about(flow: &Flow, now_ms: i64) -> Self {
        Self {
            title: spelled(&flow.title).into_owned(),
            question: String::new(),
            lines: Vec::new(),
            mark: text::flow_status(flow.status),
            from: format!(
                "Diminta oleh {} · {}",
                text::requester(flow),
                text::ago(flow.created_at_ms, now_ms)
            ),
        }
    }
}

/// Yang ditanyakan run ini sekarang: satu langkah yang mengubah sesuatu, atau seluruh rencananya.
fn asked(flow: &Flow) -> (String, Vec<String>, Risk) {
    let plan = &flow.plan;
    let waiting = flow.steps.iter().position(|step| step.status == StepStatus::AwaitingApproval);
    if let Some((index, step)) = waiting.and_then(|index| Some((index, plan.steps.get(index)?))) {
        let question = format!("Langkah {} dari {}", plan.number(index + 1), plan.total());
        return (question, vec![text::deed(&step.target.name, &step.action)], step.action.risk());
    }
    let count = plan.steps.len();
    let deeds = plan.steps.iter().take(STEPS_SHOWN).enumerate();
    let mut lines: Vec<_> = deeds
        .map(|(index, step)| {
            format!("{}. {}", plan.number(index + 1), text::deed(&step.target.name, &step.action))
        })
        .collect();
    if count > STEPS_SHOWN {
        lines.push(format!("dan {} langkah lagi", count - STEPS_SHOWN));
    }
    let total = plan.total();
    let question = if count < total {
        format!("Rencana {count} dari {total} langkah")
    } else {
        format!("Rencana {count} langkah")
    };
    (question, lines, flow.risk)
}

impl Shell {
    pub(crate) fn queue_page(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> AnyElement {
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_4()
            .child(div().flex_1().min_w(px(280.)).child(title("judul", "Menunggu Anda")))
            .child(button(
                "ke-kantor",
                "Kembali ke Kantor",
                Look::Secondary,
                true,
                cx.listener(|shell, _, window, cx| shell.turn_to(Page::Office, window, cx)),
            ));
        let wanted = self.wanted(opened);
        let page = self.scroll.body().flex().flex_col().gap_4().child(head);
        if wanted.is_empty() {
            return page
                .child(line("tidak-ada", "Tidak ada yang menunggu Anda."))
                .child(muted(
                    "tidak-ada-tentang",
                    "Permintaan persetujuan dan hasil kerja agen akan muncul di sini.",
                ))
                .into_any_element();
        }
        let about = "Yang paling lama menunggu ada di atas. Tiap permintaan Anda tinjau dan jawab sendiri-sendiri, dan \
                     membuka daftar ini tidak menyetujui apa pun.";
        let page = page.child(muted("tentang", about).max_w(px(760.)));
        let of_part = |part: &Wanted<'_>| match part {
            Wanted::Act(_) | Wanted::Allow(..) | Wanted::Call(..) | Wanted::Host(_) => 0,
            Wanted::Check(_) => 1,
            Wanted::Read(..) => 2,
        };
        let names = [
            ("bagian-setuju", "Persetujuan tindakan"),
            ("bagian-pasti", "Perlu kepastian Anda"),
            ("bagian-hasil", "Hasil untuk ditinjau"),
        ];
        let mut parts: [Vec<Stateful<Div>>; 3] = Default::default();
        for (index, wanted) in wanted.iter().enumerate() {
            parts[of_part(wanted)].push(self.request_row(index, wanted, opened, cx));
        }
        let parts = names.into_iter().zip(parts).filter(|(_, rows)| !rows.is_empty());
        page.children(parts.map(|((id, name), rows)| {
            let count = rows.len();
            div().flex().flex_col().gap_3().child(heading(id, format!("{name} ({count})"))).child(
                div()
                    .id((id, count))
                    .role(Role::List)
                    .aria_label(name)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(rows),
            )
        }))
        .into_any_element()
    }

    fn request_row(
        &self,
        index: usize,
        wanted: &Wanted<'_>,
        opened: &OpenedWorkspace,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let request = Request::of(wanted, opened, self.feed.app.now_ms());
        let label = [&request.title, &request.question, &request.mark.text, &request.from]
            .map(String::as_str)
            .into_iter()
            .chain(request.lines.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(", ");
        let review = self.review_button(format!("menunggu-{index}"), wanted, cx);
        let words = div()
            .flex_1()
            .min_w(px(260.))
            .flex()
            .flex_col()
            .gap_1()
            .child(line("judul", request.title).font_weight(FontWeight::SEMIBOLD).text_size(px(16.)))
            .child(line("pertanyaan", request.question))
            .children(request.lines.into_iter().enumerate().map(|(at, deed)| line(("langkah", at), deed)))
            .child(chip("risiko", &request.mark).pt_1())
            .child(muted("asal", request.from).text_size(px(13.)));
        panel()
            .id(("permintaan", index))
            .role(Role::ListItem)
            .aria_label(SharedString::from(label))
            .w_full()
            .p_4()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_4()
            .child(words)
            .child(review)
    }
}
