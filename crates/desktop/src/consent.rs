//! Sheet persetujuan perangkat. Yang tampil di sini persis yang diikat persetujuannya, dan hanya tombol **Setujui** di
//! sini yang memberikannya. Aturannya di `docs/05-design-system.md` bagian "Sheet persetujuan".

use std::{borrow::Cow, sync::Arc, time::Duration};

use cosmus_app_core::{
    Action, AppService, Ask, Confirmation, Control, Definition, Expect, Flow, Step, Stroke,
    automation::{FlowStatus, Risk},
    rules::Ability,
    spelled,
};
use cosmus_presence::{Act, Purpose};
use gpui::{AnyElement, ClickEvent, Context, Div, Role, Task, Window, div, prelude::*, px};

use crate::{
    feed::Feed,
    flows::{Shown, after, waits},
    review::{Review, detail, literal},
    safekeeping::{Said, confirm, said},
    sending::hidden,
    shell::{Goal, Page, Screen, Shell},
    stages::origin,
    text::{self, Notice, Tone},
    theme,
    widgets::{Look, button, line, muted, notice, title},
};

/// Satu pertanyaan yang menunggu jawaban. Langkah berikutnya selalu menjadi pertanyaan baru.
pub(crate) struct Consent {
    ask: Arc<Ask>,
    asked_by: String,
    made: String,
    /// Workflow-nya disusun tahap demi tahap.
    is_staged: bool,
    /// Dibuka dari daftar yang menunggu, jadi sesudah dijawab kembali ke sana.
    is_listed: bool,
    pub review: Review,
    /// Sisa waktunya berjalan di layar.
    _tick: Task<()>,
}

impl Consent {
    fn new(
        ask: Ask,
        (asked_by, made): (String, String),
        (is_staged, is_listed): (bool, bool),
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Self {
        let chars: usize = shown_steps(&ask).map(|(_, step)| value_of(&step.action).chars().count()).sum();
        let size = (chars > 0).then(|| format!("nilainya {} karakter", text::count(chars)));
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        Self {
            ask: Arc::new(ask),
            asked_by,
            made,
            is_staged,
            is_listed,
            review: Review::new(size, window, cx),
            _tick: tick,
        }
    }
}

/// Langkah yang ditanyakan, atau semuanya untuk persetujuan rencana, dengan nomornya di workflow.
fn shown_steps(ask: &Ask) -> impl Iterator<Item = (usize, &Step)> {
    let steps = ask.plan.steps.iter().enumerate().map(|(index, step)| (index + 1, step));
    let asked = steps.filter(|(at, _)| ask.ordinal.is_none_or(|ordinal| ordinal == *at));
    asked.map(|(at, step)| (ask.plan.number(at), step))
}

fn value_of(action: &Action) -> &str {
    action.value().map_or("", String::as_str)
}

pub(crate) fn is_waiting(flow: &Flow) -> bool {
    flow.status == FlowStatus::PendingApproval
}

impl Shell {
    /// Run yang menunggu jawaban pengguna ini.
    pub(crate) fn waiting_flows(&self) -> impl Iterator<Item = &Flow> {
        let may_answer = self.may(Ability::Approve);
        let flows = self.board().map(|board| board.flows.as_slice()).unwrap_or_default();
        flows.iter().filter(move |flow| may_answer && is_waiting(flow))
    }

    /// Membuka permintaan persetujuan. Sheet hanya muncul karena tombol ini, tidak pernah dengan sendirinya.
    pub(crate) fn open_consent(&mut self, run_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let is_listed = self.screen() == Screen::Queue;
        self.turn_to(Page::Workflows, window, cx);
        if self.screen() != Screen::Workflows {
            return;
        }
        // Susunan yang belum disimpan tetap di tempatnya, dan persetujuannya tampil di atasnya.
        if self.builder().is_none() {
            self.show_in_workflows(Shown::Flow(run_id.clone()), cx);
        }
        let then = move |shell: &mut Self, ask: Ask, window: &mut Window, cx: &mut Context<Self>| {
            // Selama disiapkan, pengguna bisa sudah pindah halaman.
            if shell.screen() != Screen::Workflows {
                return;
            }
            let flows = shell.board().map(|board| board.flows.as_slice()).unwrap_or_default();
            let flow = flows.iter().find(|flow| flow.id == ask.run_id);
            let unknown = || "tidak diketahui".into();
            let asked_by = flow.map_or_else(unknown, text::requester);
            let made = flow.map_or_else(unknown, |flow| text::made(&flow.made));
            let workflow = flow.and_then(|flow| shell.find_workflow(&flow.workflow_id));
            let is_staged = workflow
                .and_then(|workflow| Definition::read(&workflow.active.as_ref()?.definition).ok())
                .is_some_and(|definition| definition.has_stages());
            if let Some(desk) = &mut shell.desk {
                let kind = (is_staged, is_listed);
                desk.flows.consent = Some(Consent::new(ask, (asked_by, made), kind, window, cx));
            }
        };
        let work = move |app: &AppService| app.ask_approval(&run_id);
        self.act("Menyiapkan persetujuan…", work, then, window, cx);
    }

    /// Menutup tanpa menjawab. Run-nya tetap menunggu.
    pub(crate) fn close_consent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(consent) = self.desk.as_mut().and_then(|desk| desk.flows.consent.take()) else { return };
        if consent.is_listed && self.screen() == Screen::Workflows {
            self.turn_to(Page::Queue, window, cx);
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Menutup tanpa menjawab, dan tetap di run-nya.
    fn show_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(consent) = self.desk.as_mut().and_then(|desk| desk.flows.consent.as_mut()) {
            consent.is_listed &= consent.ask.ordinal.is_none();
        }
        self.close_consent(window, cx);
    }

    /// Sheet hilang begitu pertanyaannya tidak berlaku lagi, misalnya karena otomasi dihentikan.
    pub(crate) fn drop_stale_consent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(consent) = self.desk.as_ref().and_then(|desk| desk.flows.consent.as_ref()) else { return };
        if self.is_automation_stopped() || !self.waiting_flows().any(|flow| flow.id == consent.ask.run_id) {
            self.close_consent(window, cx);
        }
    }

    fn answer_time(&self, ask: &Ask) -> Duration {
        Duration::from_millis(u64::try_from(ask.expires_at_ms - self.feed.app.now_ms()).unwrap_or(0))
    }

    fn accept(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(consent) = self.desk.as_ref().and_then(|desk| desk.flows.consent.as_ref()) else { return };
        if !consent.review.accepts(event, now) || self.answer_time(&consent.ask).is_zero() {
            return;
        }
        let ask = consent.ask.clone();
        if ask.proof.is_some() && self.needs_pin() {
            self.open_browser(Goal::Approve(ask), window, cx);
            return;
        }
        let work = move |feed: &Feed| {
            let proof = ask.proof.clone().map(|act| confirm(feed, act, &reason(&ask))).transpose()?;
            approve(feed, &ask, proof)
        };
        let then = |shell: &mut Self, result: Said, window: &mut Window, cx: &mut Context<Self>| {
            // Langkah berikutnya bisa sudah menunggu. Jawaban ini tidak berlaku untuknya.
            if result.is_ok() {
                shell.close_consent(window, cx);
            }
            shell.notice = said(result);
        };
        self.run("Menunggu verifikasi…", work, then, window, cx);
    }

    fn refuse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(consent) = self.desk.as_ref().and_then(|desk| desk.flows.consent.as_ref()) else { return };
        let ask = consent.ask.clone();
        let then = |shell: &mut Self, (), window: &mut Window, cx: &mut Context<Self>| {
            shell.close_consent(window, cx);
        };
        self.act("Menolak…", move |app| app.decide(&ask, false, None), then, window, cx);
    }

    // Gambar

    pub(crate) fn consent_page(&self, consent: &Consent, cx: &mut Context<Self>) -> AnyElement {
        let ask = &*consent.ask;
        let step = ask.ordinal.and_then(|ordinal| Some((ask.plan.number(ordinal), ask.plan.step(ordinal)?)));
        let name = spelled(&ask.title);
        let question = match &ask.plan.part {
            Some(part) if part.from == 1 => format!("Jalankan tahap pertama {name}?"),
            Some(_) if consent.is_staged => format!("Jalankan tahap berikutnya dari {name}?"),
            Some(_) => format!("Jalankan sisa {name}?"),
            None => format!("Jalankan {name}?"),
        };
        let (headline, about, label) = match step {
            Some((number, step)) => (
                text::deed(&step.target.name, &step.action),
                format!("Langkah {number} dari {} · {name}", ask.plan.total()),
                "Setujui langkah ini",
            ),
            None if ask.risk == Risk::ReadOnly => (
                question,
                "Semua langkahnya hanya membaca, dan dijalankan berurutan begitu Anda menyetujui.".into(),
                "Setujui rencana",
            ),
            None => (
                question,
                "Menyetujui rencana ini belum menyetujui perubahannya. Setiap langkah yang mengubah aplikasi akan \
                 ditanyakan lagi satu per satu."
                    .into(),
                "Setujui rencana",
            ),
        };
        let left = self.answer_time(ask);
        let is_sending = step.is_some() && ask.risk == Risk::ExternalSend;
        let risk = text::risk(ask.risk);
        let facts = div()
            .flex_none()
            .flex()
            .flex_wrap()
            .gap_x_6()
            .gap_y_1()
            .child(line("peminta", format!("Diminta oleh: {}", consent.asked_by)))
            .child(line("asal-rencana", format!("Asal langkah: {}", consent.made)))
            .child(line("risiko", format!("Risiko: {}", risk.text)))
            .child(line(
                "sisa-waktu",
                if left.is_zero() {
                    "Persetujuan ini sudah lewat. Tutup, lalu tinjau lagi.".into()
                } else {
                    format!("Sisa waktu: {}", text::clock(left))
                },
            ));
        let is_ready = self.busy.is_none();
        let refuse = button(
            "tolak",
            "Tolak",
            Look::Secondary,
            is_ready,
            cx.listener(|shell, _, window, cx| shell.refuse(window, cx)),
        );
        let plan = button(
            "lihat-rencana",
            if ask.ordinal.is_some() { "Lihat rencana" } else { "Tutup" },
            Look::Plain,
            is_ready,
            cx.listener(|shell, _, window, cx| shell.show_plan(window, cx)),
        );
        let on_accept = cx.listener(|shell, event, window, cx| shell.accept(event, window, cx));
        let label = self.busy.unwrap_or(label);
        let accept = |is_read| button("setujui", label, Look::Primary, is_read && !left.is_zero(), on_accept);
        self.review_page("sheet-persetujuan", format!("Persetujuan: {headline}"), cx)
            .child(title("judul", headline).flex_none().text_size(px(26.)).line_height(px(34.)))
            .child(muted("tentang", about).flex_none().max_w(px(760.)))
            .children(
                done_before(ask, consent.is_staged)
                    .map(|done| muted("sudah-selesai", done).flex_none().max_w(px(760.))),
            )
            .children(left_for_later(ask).map(|later| muted("menyusul", later).flex_none().max_w(px(760.))))
            .child(consent.review.pane("isi-setuju", "Yang akan disetujui", content(ask)))
            .children(self.feed.app.scene(ask).map(|scene| notice("terlihat-sekarang", &text::scene(&scene))))
            .when(is_sending, |page| {
                page.child(muted(
                    "akun-tujuan",
                    "COSMUS tidak tahu akun mana yang sedang masuk di aplikasi itu. Pastikan sendiri sebelum menyetujui.",
                ))
            })
            .child(facts)
            .child(self.review_actions(&consent.review, "menyetujui", refuse, Some(plan), accept, cx))
            .into_any_element()
    }
}

/// Yang sudah selesai sebelum rencana ini, supaya orang tahu mengapa nomornya tidak mulai dari 1.
fn done_before(ask: &Ask, is_staged: bool) -> Option<String> {
    let part = ask.plan.part.as_ref().filter(|_| ask.ordinal.is_none())?;
    Some(match part.from - 1 {
        0 => return None,
        // Di workflow bertahap, sebagian bisa dilewati karena syaratnya tidak terpenuhi.
        last if is_staged && last > 1 => {
            format!("Langkah 1 sampai {last} sudah selesai atau dilewati, dan tidak diulang.")
        }
        1 => "Langkah 1 sudah selesai di run sebelumnya dan tidak diulang.".into(),
        last => format!("Langkah 1 sampai {last} sudah selesai di run sebelumnya dan tidak diulang."),
    })
}

/// Langkah yang belum termasuk, karena nilainya baru diketahui sesudah rencana ini membaca.
fn left_for_later(ask: &Ask) -> Option<String> {
    let plan = &ask.plan;
    if ask.ordinal.is_some() || !plan.has_later() {
        return None;
    }
    let (next, total) = (plan.number(plan.steps.len()) + 1, plan.total());
    let rest =
        if next == total { format!("Langkah {next}") } else { format!("Langkah {next} sampai {total}") };
    Some(format!("{rest} belum termasuk. Nilainya baru diketahui sesudah dibaca, dan Anda ditanya lagi."))
}

/// Semua yang diikat persetujuannya. Harus pernah terlihat sebelum bisa disetujui.
fn content(ask: &Ask) -> Div {
    let is_plan = ask.ordinal.is_none();
    let steps = shown_steps(ask).map(|(number, step)| {
        let Step { target, action, wait_s, .. } = step;
        let app = &target.app;
        let window = window_of(action);
        div()
            .id(("langkah", number))
            .role(Role::Group)
            .aria_label(format!("Langkah {number}"))
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .when(is_plan && number > 1, |step| step.pt_3().border_t_1().border_color(theme::now().border))
            .when(is_plan, |step| {
                step.child(line("kalimat", format!("{number}. {}", text::deed(&target.name, action))))
            })
            .child(detail("aplikasi", "Aplikasi", spelled(&target.name).into_owned()))
            .child(detail("identitas", "Identitas", app.id.clone()))
            .child(detail("penanda", "Penanda tangan", text::signer(&app.signer)))
            .when(!action.opens(), |step| {
                let window = window.map_or_else(
                    || "Jendela mana pun, asal tepat satu yang cocok".into(),
                    |window| spelled(window).into_owned(),
                );
                step.child(detail("jendela", "Jendela", window))
            })
            .children(
                action
                    .control()
                    .and_then(|control| control.origin.as_deref())
                    .map(|origin| detail("situs", "Situs", spelled(origin).into_owned())),
            )
            .children(action.control().map(|control| detail("kontrol", "Kontrol", described(control))))
            .children(
                action.mark().map(|mark| detail("tulisan", "Tulisan", spelled(&mark.text).into_owned())),
            )
            .children(told(action))
            .children(origin(step))
            .children(waits(*wait_s))
    });
    let steps: Vec<_> = steps.collect();
    let report = ask.report.as_ref().map(|report| {
        after(report.agent.as_deref(), &report.instructions)
            .pt_3()
            .border_t_1()
            .border_color(theme::now().border)
            .child(muted(
                "laporan-cara",
                "Model di perangkat ini langsung mengerjakannya. Bila memakai model cloud, Anda ditanya lagi sebelum ada \
                 yang dikirim.",
            ))
    });
    div().children(steps).children(report)
}

/// Jendela yang disebut sebuah langkah.
pub(crate) fn window_of(action: &Action) -> Option<&String> {
    match action {
        Action::Focus { window }
        | Action::ScreenRead { window }
        | Action::ScreenScroll { window, .. }
        | Action::ScreenTour { window, .. }
        | Action::ScreenReply { window, .. }
        | Action::Menu { window, .. }
        | Action::Shortcut { window, .. } => window.as_ref(),
        _ => {
            let of_mark = || action.mark().and_then(|mark| mark.window.as_ref());
            action.control().and_then(|control| control.window.as_ref()).or_else(of_mark)
        }
    }
}

/// Nama, jenis, dan penanda sebuah kontrol.
pub(crate) fn described(control: &Control) -> String {
    let kind = text::control_kind(control.kind);
    match (&control.label, &control.identifier) {
        (Some(label), Some(identifier)) => {
            format!("{} · {kind} · penanda {}", spelled(label), spelled(identifier))
        }
        _ => format!("{} · {kind}", text::control_name(control)),
    }
}

/// Yang membuktikan sebuah tindakan lewat layar berhasil.
fn on_screen(expect: Option<&String>) -> String {
    expect.map_or_else(
        || "Tanpa tanda selesai, langkah ini selalu berakhir Perlu verifikasi.".into(),
        |text| format!("Selesai bila “{}” muncul di jendelanya.", spelled(text)),
    )
}

/// Yang membuktikan sebuah tekanan berhasil.
fn proven(expect: Option<&Expect>) -> Div {
    let proof = expect.map_or_else(
        || {
            "Tanpa tanda selesai, COSMUS tidak bisa memastikan hasilnya. Langkah ini selalu berakhir Perlu verifikasi."
                .into()
        },
        |expect| {
            let control = text::control_name(&expect.control);
            format!("Selesai bila {control} berisi “{}”.", spelled(&expect.text))
        },
    );
    muted("tanda", proof)
}

/// Nilai persis dan akibatnya, untuk aksi yang mengubah sesuatu.
pub(crate) fn told(action: &Action) -> Vec<Div> {
    match action {
        Action::SetText { value, .. } | Action::ScreenType { value, .. } => {
            let exact = spelled(value);
            let is_hidden = matches!(exact, Cow::Owned(_));
            let shown = if value.is_empty() { "(kosong)".into() } else { exact.into_owned() };
            let mut parts =
                vec![muted("nilai-label", "Nilai persis yang ditulis"), literal("nilai-persis", shown)];
            if is_hidden {
                parts.push(div().child(notice("karakter", &hidden())));
            }
            let end = if action.is_on_site() {
                "Isi lama di kolom ini diganti seluruhnya. Halamannya bisa mengirim isinya begitu tertulis, tanpa \
                 menunggu tombol apa pun."
            } else if action.is_on_screen() {
                "COSMUS mengklik tempat itu, lalu mengetik teks ini. Isi yang sudah ada tidak dihapus."
            } else {
                "Isi lama di kolom ini diganti seluruhnya."
            };
            parts.push(muted("akibat", end));
            parts
        }
        Action::Invoke { expect, .. } => vec![proven(expect.as_ref())],
        Action::Select { choice, .. } => vec![
            div().child(detail("pilihan", "Dipilih", spelled(choice).into_owned())),
            muted("akibat", "COSMUS membuka daftarnya, lalu memilih butir dengan nama persis itu."),
        ],
        Action::Menu { path, expect, .. } => {
            vec![div().child(detail("menu", "Menu", text::menu(path))), proven(expect.as_ref())]
        }
        Action::Shortcut { shortcut, expect, .. } => {
            let end = "COSMUS menekan butir menu yang memakai pintasan itu. Bila butirnya bisa mengirim sesuatu, atau lebih \
                       dari satu, tidak ada yang ditekan.";
            vec![
                div().child(detail("pintasan", "Pintasan", text::shortcut(*shortcut))),
                muted("akibat", end),
                proven(expect.as_ref()),
            ]
        }
        Action::Key { stroke: stroke @ (Stroke::Tab | Stroke::BackTab), .. } => vec![
            div().child(detail("tombol", "Tombol", text::stroke(*stroke))),
            muted("akibat", "Kursornya pindah ke kolom lain. Isi kolom ini tidak diubah COSMUS."),
        ],
        Action::Key { stroke, expect, .. } => {
            let end = if *stroke == Stroke::Enter {
                "Enter bisa mengirim yang sudah diisi. COSMUS memeriksa tombol utama jendelanya dulu, dan tidak menekan \
                 Enter bila akibatnya terlarang atau tidak jelas."
            } else {
                "Escape biasanya membatalkan yang sedang diisi."
            };
            vec![
                div().child(detail("tombol", "Tombol", text::stroke(*stroke))),
                muted("akibat", end),
                proven(expect.as_ref()),
            ]
        }
        Action::OpenFile { file } => vec![
            div().child(detail("berkas", "Berkas", text::file(file))),
            div().child(detail("sidik", "Sidik isinya", file.sha256.clone())),
            muted(
                "akibat",
                "Aplikasi itu membaca seluruh isinya, dan bisa menyimpan atau mengunggahnya. Bila isinya berubah sebelum \
                 dibuka, langkah ini berhenti.",
            ),
        ],
        Action::OpenUrl { address } => vec![
            div().child(detail("alamat", "Alamat", spelled(address).into_owned())),
            muted(
                "akibat",
                "Browser itu membukanya dengan akun yang sedang masuk di sana. Membuka sebuah alamat bisa langsung \
                 menjalankan sesuatu di situsnya, jadi setujui hanya bila Anda mengenal alamatnya.",
            ),
        ],
        Action::ScreenDrag { to, expect, .. } => {
            let warning = "COSMUS menekan tulisan itu, membawanya ke tujuannya, lalu melepasnya. Artinya ditentukan \
                           aplikasinya, jadi setujui hanya bila Anda tahu akibatnya.";
            vec![
                div().child(detail("tujuan", "Dilepas di", spelled(&to.text).into_owned())),
                muted("tanda", on_screen(expect.as_ref())),
                muted("akibat", warning),
            ]
        }
        Action::ScreenPress { expect, .. } => {
            let proof = on_screen(expect.as_ref());
            let warning = "Tempatnya dicari dari tulisan di layar, jadi COSMUS tidak tahu arti tombol itu. \
                           Setujui hanya bila Anda tahu akibatnya.";
            vec![muted("tanda", proof), muted("akibat", warning)]
        }
        Action::ScreenRead { .. } => vec![muted(
            "akibat",
            "Jendelanya ditangkap sekali dan dibaca di perangkat ini. Gambarnya langsung dilepas, tidak disimpan.",
        )],
        Action::ScreenScroll { pane, way, pages, .. } => vec![
            div().child(detail("bagian", "Bagian yang digulir", text::pane(*pane))),
            div().child(detail("arah", "Arah", text::way(*way))),
            div().child(detail("layar", "Paling banyak", format!("{pages} layar"))),
            muted(
                "akibat",
                "COSMUS menggerakkan penunjuk ke bagian itu, lalu menggulir dan membacanya di perangkat ini. Letak \
                 gulirannya tidak dikembalikan. Aplikasi percakapan bisa menandai pesan yang tampil sebagai sudah \
                 dibaca, dan pengirimnya bisa melihatnya. Gambarnya langsung dilepas, tidak disimpan.",
            ),
        ],
        Action::ScreenTour { names, way, pages, .. } => {
            let names: Vec<_> = names.iter().map(|name| spelled(name)).collect();
            vec![
                muted("nama-label", "Hanya percakapan ini yang dibuka"),
                literal("nama-percakapan", names.join("\n")),
                div().child(detail("arah", "Arah membaca", text::way(*way))),
                div().child(detail("layar", "Paling banyak", format!("{pages} layar tiap percakapan"))),
                muted(
                    "akibat",
                    "COSMUS mengklik tiap nama di daftar sebelah kiri, lalu membaca isinya di perangkat ini. Pesan \
                     yang tampil bisa tercatat sudah dibaca, dan pengirimnya bisa melihatnya. Bila sebuah klik tidak \
                     membuka percakapannya, langkah ini berhenti sebagai Perlu verifikasi. Tidak ada yang diketik \
                     atau dikirim. Bila ada percakapan yang kurang, tampilkan di daftar aplikasinya, lalu beri \
                     tugasnya lagi.",
                ),
            ]
        }
        Action::ScreenReply { name, value, .. } => {
            let exact = spelled(value);
            let is_hidden = matches!(exact, Cow::Owned(_));
            let mut parts = vec![
                div().child(detail("penerima", "Penerima", spelled(name).into_owned())),
                muted("nilai-label", "Pesan persis yang dikirim"),
                literal("nilai-persis", exact.into_owned()),
            ];
            if is_hidden {
                parts.push(div().child(notice("karakter", &hidden())));
            }
            parts.push(muted(
                "akibat",
                "COSMUS membuka percakapan itu, mengetik pesan ini, lalu mengirimnya satu kali atas nama Anda. Bila \
                 nama percakapan atau isi kolomnya tidak persis sama, tidak ada yang dikirim.",
            ));
            parts
        }
        Action::Launch | Action::Focus { .. } | Action::Read { .. } => Vec::new(),
    }
}

/// Kalimat di dialog bukti kehadiran milik OS. Nama yang tidak aman ditampilkan di sana diganti kalimat umum.
fn reason(ask: &Ask) -> String {
    let step = ask.ordinal.and_then(|ordinal| Some((ask.plan.number(ordinal), ask.plan.step(ordinal)?)));
    let (exact, general) = match step {
        Some((number, step)) => {
            let deed = text::deed(&step.target.name, &step.action);
            (format!("menyetujui langkah {number}: {deed}"), "menyetujui satu langkah di aplikasi lain")
        }
        None => (format!("menyetujui rencana {}", ask.title), "menyetujui rencana otomasi"),
    };
    if cosmus_presence::Reason::new(&exact).is_ok() { exact } else { general.into() }
}

/// Yang dibuktikan login ulang di browser. Tanpa isi yang tepat, buktinya ditolak saat disimpan.
pub(crate) fn act(ask: &Ask) -> Act {
    ask.proof.clone().unwrap_or_else(|| Purpose::AutomationRun.into())
}

pub(crate) fn approve(feed: &Feed, ask: &Ask, proof: Option<Confirmation>) -> Said {
    feed.app.decide(ask, true, proof).map_err(|error| text::app_error(&error))?;
    let text = match (ask.ordinal, ask.risk) {
        (Some(ordinal), _) => format!("Langkah {} disetujui.", ask.plan.number(ordinal)),
        (None, Risk::ReadOnly) => "Rencana disetujui.".into(),
        (None, _) => "Rencana disetujui. Langkah yang mengubah aplikasi tetap menunggu jawaban Anda.".into(),
    };
    Ok(Notice::new(Tone::Good, text))
}
