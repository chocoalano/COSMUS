//! Halaman Inbox: notifikasi dan tindak lanjutnya, sumbernya, dan aturan triase. Yang terjauh dari sini adalah draf dan
//! run yang masih menunggu persetujuan. Aturannya di `docs/06-security.md` bagian "Notifikasi dan Telegram".

use cosmus_app_core::{
    AgendaAccess, AppService, Board, Definition, Notification, NotificationSource, OpenedWorkspace,
    Part as Held, Place, Rule, RuleAction, RuleDraft, RuleFilter, RuleMatch, SourceKey, SourcePolicy,
    SourceState, Workflow, new_id,
    notices::{Category, EFFECTS_PER_DAY, Hours, MatchEnd, NoticeState, Priority},
    rules::{Ability, TITLE_CHARS},
    spelled,
};
use gpui::{
    AnyElement, ClickEvent, Context, Div, Entity, Focusable, FontWeight, Role, Window, div, prelude::*, px,
};

use crate::{
    feed::Snapshot,
    flows::{Shown, outside},
    shell::{Page, Shell},
    telegram::may_report,
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    theme,
    widgets::{
        Control, Look, button, chip, choice_row, columns, group, heading, line, muted, notice, panel,
        section, title,
    },
};

const MINUTE_MS: i64 = 60_000;
const NO_REPORTS: &str = "Nyalakan dulu laporan otomatis di Pengaturan, bagian Telegram.";
const RETENTION: [u16; 3] = [7, 30, 90];
/// Jeda dalam menit, dan namanya.
const COOLDOWNS: [(i64, &str); 5] =
    [(0, "Tanpa jeda"), (15, "15 menit"), (60, "1 jam"), (240, "4 jam"), (1440, "24 jam")];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Notices,
    Sources,
    Rules,
}

/// Bagian Inbox dari meja kerja.
pub(crate) struct InboxDesk {
    part: Part,
    /// ID notifikasi yang rinciannya tampil.
    chosen: Option<String>,
    source: SourceKey,
    /// Pilihan untuk `source` yang belum disimpan.
    policy: Option<SourcePolicy>,
    /// ID aturan yang tampil.
    rule: Option<String>,
    rule_name: Entity<TextField>,
    form: Option<RuleForm>,
}

/// Aturan yang sedang ditulis.
#[derive(Clone)]
struct RuleForm {
    /// ID dan versi aturan yang diubah. `None` untuk aturan baru.
    known: Option<(String, i64)>,
    source: SourceKey,
    filter: RuleFilter,
    aim: Aim,
    cooldown_ms: i64,
}

/// Akibat yang dipilih. Tujuannya kosong selama belum ada yang bisa dituju.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Aim {
    Mark(Priority),
    Draft(Option<String>),
    Propose(Option<String>),
    Report,
}

impl InboxDesk {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let name = "Nama aturan";
        Self {
            part: Part::Notices,
            chosen: None,
            source: SourceKey::Cosmus,
            policy: None,
            rule: None,
            rule_name: cx.new(|cx| TextField::new("judul-aturan", Kind::Text, name, name, TITLE_CHARS, cx)),
            form: None,
        }
    }

    /// Yang tidak ikut saat layarnya ditinggalkan. Aturan yang sedang ditulis tetap ada.
    pub fn leave(&mut self) {
        self.policy = None;
    }
}

impl Aim {
    /// `None` selama tujuannya belum dipilih.
    fn action(self) -> Option<RuleAction> {
        match self {
            Self::Mark(priority) => Some(RuleAction::Mark(priority)),
            Self::Draft(project) => project.map(|project_id| RuleAction::DraftTask { project_id }),
            Self::Propose(version) => version.map(|version_id| RuleAction::Propose { version_id }),
            Self::Report => Some(RuleAction::Report),
        }
    }

    const fn makes_something(&self) -> bool {
        !matches!(self, Self::Mark(_))
    }
}

/// Workflow yang aktif dan tidak bertanya, dengan ID versinya. Usulan tidak punya jawaban untuk pertanyaan.
fn proposable(board: &Board) -> impl Iterator<Item = (&Workflow, &str)> {
    board.workflows.iter().filter_map(|workflow| {
        let active = workflow.active.as_ref()?;
        let definition = Definition::read(&active.definition).ok()?;
        definition.asks().next().is_none().then_some((workflow, active.id.as_str()))
    })
}

// Notifikasi

impl Shell {
    fn change_inbox(&mut self, change: impl FnOnce(&mut InboxDesk), cx: &mut Context<Self>) {
        if let Some(desk) = &mut self.desk {
            desk.asking = None;
            change(&mut desk.inbox);
            self.notice = None;
            cx.notify();
        }
    }

    fn show_part(&mut self, part: Part, cx: &mut Context<Self>) {
        self.scroll.to_top();
        self.change_inbox(
            |inbox| {
                inbox.part = part;
                inbox.policy = None;
            },
            cx,
        );
    }

    /// Membuka rinciannya. Yang belum dibaca sekaligus ditandai dibaca.
    fn choose_notice(&mut self, id: String, is_new: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.change_inbox(|inbox| inbox.chosen = Some(id.clone()), cx);
        if is_new && self.may(Ability::ChangeWork) {
            self.mark_notice(id, NoticeState::Read, window, cx);
        }
    }

    fn mark_notice(&mut self, id: String, state: NoticeState, window: &mut Window, cx: &mut Context<Self>) {
        let work = move |app: &AppService| app.mark_notification(&id, state);
        self.act("Menandai…", work, |_, (), _, _| {}, window, cx);
    }

    fn open_place(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        match place {
            Place::Task { project_id, id } => self.open_task(project_id, id, window, cx),
            Place::Flow { id } => {
                self.turn_to(Page::Workflows, window, cx);
                self.show_in_workflows(Shown::Flow(id), cx);
            }
            Place::Vigil { id } => {
                self.turn_to(Page::Workflows, window, cx);
                self.show_in_workflows(Shown::Vigil(id), cx);
            }
        }
    }

    /// Membuka isian tugas baru dengan judul dari notifikasinya. Orangnya yang membaca dan menyimpan.
    fn write_task_from(&mut self, notification: &Notification, window: &mut Window, cx: &mut Context<Self>) {
        self.turn_to(Page::Tasks, window, cx);
        if self.warn_open_form(cx) {
            return;
        }
        if self.board().is_none_or(|board| board.projects.is_empty()) {
            let text = "Buat proyeknya dulu, lalu simpan lagi notifikasinya dari Kotak masuk.";
            self.notice = Some(Notice::new(Tone::Attention, text));
            return;
        }
        let title = notification.summary.as_deref().unwrap_or(text::category(notification.category));
        let title: String = title.chars().take(TITLE_CHARS).collect();
        self.write_task(None, window, cx);
        if let Some(desk) = &self.desk {
            desk.title.update(cx, |field, cx| field.set_text(title.trim(), window, cx));
        }
    }

    fn accept_proposal(
        &mut self,
        notification: String,
        rule: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = new_id();
        let work = move |app: &AppService| app.accept_proposal(&notification, &rule, &key);
        let then = |shell: &mut Self, id: String, window: &mut Window, cx: &mut Context<Self>| {
            shell.open_place(Place::Flow { id }, window, cx);
        };
        self.act("Mengajukan…", work, then, window, cx);
    }
}

// Sumber

impl Shell {
    fn ask_source_permission(&mut self, key: SourceKey, window: &mut Window, cx: &mut Context<Self>) {
        let work = move |app: &AppService| app.request_source_permission(key);
        self.act("Meminta izin…", work, |_, (), _, _| {}, window, cx);
    }

    /// Pilihan yang tampil: yang belum disimpan, atau yang tersimpan.
    fn policy_of(&self, source: &NotificationSource) -> SourcePolicy {
        let changed = self.desk.as_ref().and_then(|desk| desk.inbox.policy.clone());
        changed.unwrap_or_else(|| source.policy.clone())
    }

    fn change_policy(&mut self, change: impl FnOnce(&mut SourcePolicy), cx: &mut Context<Self>) {
        let Some(shown) = self.desk.as_ref().map(|desk| desk.inbox.source) else { return };
        let known = self.board().and_then(|board| board.inbox.sources.iter().find(|s| s.key == shown));
        let Some(mut policy) = known.map(|source| self.policy_of(source)) else { return };
        change(&mut policy);
        self.change_inbox(|inbox| inbox.policy = Some(policy), cx);
    }

    fn turn_source(
        &mut self,
        source: &NotificationSource,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (key, policy) = (source.key, self.policy_of(source));
        let work = move |app: &AppService| app.configure_source(key, on, &policy);
        let then = |shell: &mut Self, (), _: &mut Window, cx: &mut Context<Self>| {
            shell.change_inbox(|inbox| inbox.policy = None, cx);
        };
        self.act("Menyimpan pilihan…", work, then, window, cx);
    }

    fn clear_source(&mut self, key: SourceKey, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_sure(key.as_str(), cx) {
            let work = move |app: &AppService| app.clear_source(key);
            self.act("Menghapus…", work, |_, _, _, _| {}, window, cx);
        }
    }
}

// Aturan

impl Shell {
    fn write_rule(&mut self, rule: Option<&Rule>, window: &mut Window, cx: &mut Context<Self>) {
        let source = SourceKey::Cosmus;
        let form = rule.map_or_else(
            || RuleForm {
                known: None,
                source,
                filter: RuleFilter { categories: source.categories().to_vec(), hours: Hours::Any },
                aim: Aim::Mark(Priority::Important),
                cooldown_ms: 15 * MINUTE_MS,
            },
            |rule| RuleForm {
                known: Some((rule.id.clone(), rule.version)),
                source: rule.source,
                filter: rule.filter.clone(),
                aim: match &rule.action {
                    RuleAction::Mark(priority) => Aim::Mark(*priority),
                    RuleAction::DraftTask { project_id } => Aim::Draft(Some(project_id.clone())),
                    RuleAction::Propose { version_id } => Aim::Propose(Some(version_id.clone())),
                    RuleAction::Report => Aim::Report,
                },
                cooldown_ms: rule.cooldown_ms,
            },
        );
        let name = rule.map(|rule| rule.title.clone()).unwrap_or_default();
        self.scroll.to_top();
        self.change_inbox(|inbox| inbox.form = Some(form), cx);
        if let Some(desk) = &self.desk {
            let field = desk.inbox.rule_name.clone();
            field.update(cx, |field, cx| field.set_text(&name, window, cx));
            field.focus_handle(cx).focus(window, cx);
            self.scroll.follow_focus();
        }
    }

    fn change_rule(&mut self, change: impl FnOnce(&mut RuleForm), cx: &mut Context<Self>) {
        self.change_inbox(
            |inbox| {
                if let Some(form) = &mut inbox.form {
                    change(form);
                }
            },
            cx,
        );
    }

    fn leave_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change_inbox(|inbox| inbox.form = None, cx);
        if let Some(desk) = &self.desk {
            desk.inbox.rule_name.update(cx, |field, cx| field.clear(window, cx));
        }
        self.focus.focus(window, cx);
    }

    fn save_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(inbox) = self.desk.as_ref().map(|desk| &desk.inbox) else { return };
        let Some(form) = inbox.form.clone() else { return };
        let title = inbox.rule_name.read(cx).text().to_owned();
        let cooldown_ms = if form.aim.makes_something() { form.cooldown_ms } else { 0 };
        if form.aim == Aim::Report && !self.board().is_some_and(|board| may_report(board)) {
            self.notice = Some(Notice::new(Tone::Attention, NO_REPORTS));
            cx.notify();
            return;
        }
        let missing = if matches!(form.aim, Aim::Draft(_)) { "proyek" } else { "workflow" };
        let Some(action) = form.aim.action() else {
            let text = format!("Pilih {missing} tujuannya dulu.");
            self.notice = Some(Notice::new(Tone::Attention, text));
            cx.notify();
            return;
        };
        let (known, source, filter, key) = (form.known, form.source, form.filter, new_id());
        let work = move |app: &AppService| {
            let draft = RuleDraft { source, title: &title, filter: &filter, action: &action, cooldown_ms };
            let known = known.as_ref().map(|(id, version)| (id.as_str(), *version));
            app.save_rule(known, &draft, &key)
        };
        let then = |shell: &mut Self, id: String, window: &mut Window, cx: &mut Context<Self>| {
            shell.leave_rule(window, cx);
            shell.scroll.to_top();
            shell.change_inbox(|inbox| inbox.rule = Some(id), cx);
        };
        self.act("Menyimpan aturan…", work, then, window, cx);
    }

    fn turn_rule(&mut self, rule: &Rule, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (id, version) = (rule.id.clone(), rule.version);
        let work = move |app: &AppService| app.enable_rule(&id, version, on);
        self.act("Menyimpan aturan…", work, |_, (), _, _| {}, window, cx);
    }

    fn remove_rule(&mut self, rule: &Rule, window: &mut Window, cx: &mut Context<Self>) {
        let (id, version) = (rule.id.clone(), rule.version);
        if self.is_sure(&id, cx) {
            let work = move |app: &AppService| app.remove_rule(&id, version);
            self.act("Menghapus…", work, |_, (), _, _| {}, window, cx);
        }
    }
}

// Gambar

/// Satu pilihan di antara beberapa, atau sebuah centang bila `role` adalah [`Role::CheckBox`].
fn choice(
    role: Role,
    id: String,
    label: impl Into<gpui::SharedString>,
    is_chosen: bool,
    is_enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Control {
    let look = if is_chosen { Look::Chosen } else { Look::Secondary };
    button(id, label, look, is_enabled, on_click).role(role).aria_toggled(is_chosen.into())
}

/// Sebuah pertanyaan dengan pilihannya di bawahnya.
fn asked(id: &'static str, question: &'static str, answer: impl IntoElement) -> Div {
    div().flex().flex_col().gap_2().child(muted(id, question)).child(answer)
}

fn checks(id: &'static str, label: &'static str) -> gpui::Stateful<Div> {
    div().id(id).role(Role::Group).aria_label(label).flex().flex_wrap().gap_2()
}

fn row() -> Div {
    div().flex().flex_wrap().gap_3()
}

fn stack() -> Div {
    panel().flex().flex_col().gap_4()
}

impl Shell {
    pub(crate) fn inbox_page(
        &self,
        snapshot: &Snapshot,
        opened: &OpenedWorkspace,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (Some(desk), board) = (&self.desk, &*opened.board) else {
            return self.scroll.body().into_any_element();
        };
        let inbox = &desk.inbox;
        // Selama aturan ditulis, pindah bagian akan menyembunyikan yang sudah diisi.
        let is_ready = self.busy.is_none() && inbox.form.is_none();
        let part = |id: &str, label: &'static str, part: Part, cx: &mut Context<Self>| {
            choice(
                Role::RadioButton,
                format!("bagian-{id}"),
                label,
                inbox.part == part,
                is_ready,
                cx.listener(move |shell, _, _, cx| shell.show_part(part, cx)),
            )
        };
        let parts = group("bagian", "Bagian Kotak masuk")
            .child(part("notifikasi", "Notifikasi", Part::Notices, cx))
            .child(part("sumber", "Sumber", Part::Sources, cx))
            .child(part("aturan", "Aturan", Part::Rules, cx));
        let head = row()
            .items_center()
            .child(div().flex_1().min_w(px(160.)).child(title("judul", "Kotak masuk")))
            .child(parts);
        let page = self.scroll.body().flex().flex_col().gap_4().child(head);
        match inbox.part {
            Part::Notices => page.child(self.notices_part(inbox, snapshot, board, cx)),
            Part::Sources => page.child(self.sources_part(inbox, snapshot, board, cx)),
            Part::Rules => page.child(self.rules_part(inbox, snapshot, board, cx)),
        }
        .into_any_element()
    }

    fn notices_part(
        &self,
        inbox: &InboxDesk,
        snapshot: &Snapshot,
        board: &Board,
        cx: &mut Context<Self>,
    ) -> Div {
        let found = &board.inbox.notifications;
        let is_on = |source: &NotificationSource| source.state == SourceState::Active;
        let stopped = board.inbox.sources.iter().find(|s| s.state == SourceState::PermissionRequired);
        let stopped = stopped.map(|source| {
            let text = format!(
                "{} berhenti karena izinnya dicabut di perangkat ini. Nyalakan lagi di bagian Sumber bila masih \
                 diperlukan.",
                text::source(source.key)
            );
            notice("sumber-berhenti", &Notice::new(Tone::Attention, text))
        });
        let discarded = text::discarded(board.inbox.discarded).map(|text| muted("dibuang", text));
        let part = div().flex().flex_col().gap_4().children(stopped);
        if !found.is_empty() {
            let is_ready = self.busy.is_none();
            let rows = found.iter().enumerate();
            let rows: Vec<_> = rows
                .map(|(index, found)| notice_row(index, found, inbox.chosen.as_ref(), is_ready, cx))
                .collect();
            let main = match found.iter().find(|found| Some(&found.id) == inbox.chosen.as_ref()) {
                Some(chosen) => self.notice_panel(chosen, snapshot, cx),
                None => panel().child(muted("tanpa-pilihan", "Pilih notifikasi untuk melihat rinciannya.")),
            };
            let side = div().flex().flex_col().gap_2().children(rows).children(discarded);
            return part.child(columns(self.width, side, main));
        }
        if board.inbox.sources.iter().any(is_on) {
            let text = "Belum ada notifikasi. Yang terjadi sebelum sumbernya dinyalakan tidak ikut masuk.";
            return part.child(panel().child(line("kosong", text))).children(discarded);
        }
        let guide = section("inbox-mulai", "Belum ada sumber yang menyala")
            .max_w(px(760.))
            .child(line(
                "inbox-guna",
                "Kotak masuk mengumpulkan yang membutuhkan Anda dari sumber yang Anda pilih sendiri. Semuanya diproses di \
                 perangkat ini tanpa model AI, jadi tidak memakai token.",
            ))
            .child(muted(
                "inbox-batas",
                "Notifikasi paling jauh menjadi draf tugas atau usulan. Isinya tidak pernah dijalankan sebagai perintah.",
            ));
        part.child(if self.may(Ability::Automate) {
            guide.child(row().child(button(
                "pilih-sumber",
                "Pilih sumber",
                Look::Primary,
                self.busy.is_none(),
                cx.listener(|shell, _, _, cx| shell.show_part(Part::Sources, cx)),
            )))
        } else {
            guide.child(line("inbox-hak", "Hanya pemilik atau admin yang bisa menyalakan sumber."))
        })
    }

    fn notice_panel(&self, found: &Notification, snapshot: &Snapshot, cx: &mut Context<Self>) -> Div {
        let source = text::source(found.source);
        let content = match &found.summary {
            Some(summary) => outside(source, summary, false),
            None => muted(
                "tanpa-isi",
                "Judulnya tidak disimpan. Pemilik atau admin bisa mengubahnya di bagian Sumber.",
            ),
        };
        let matches = found.matches.iter().enumerate();
        let matches: Vec<_> =
            matches.map(|(index, matched)| self.match_card(index, found, matched, snapshot, cx)).collect();
        let is_important = found.priority == Priority::Important;
        let tone = if is_important { Tone::Attention } else { Tone::Info };
        let priority = Notice::new(tone, text::priority(found.priority));
        stack()
            .child(heading("notif-nama", text::category(found.category)))
            .child(
                row()
                    .child(chip("notif-keadaan", &text::notice_state(found.state)))
                    .when(found.priority != Priority::Normal, |row| {
                        row.child(chip("notif-prioritas", &priority))
                    }),
            )
            .child(muted(
                "notif-waktu",
                format!(
                    "{source} · diterima {} · dihapus otomatis {}",
                    text::when(found.received_at_ms),
                    text::when(found.expires_at_ms)
                ),
            ))
            .child(content)
            .child(self.notice_actions(found, cx))
            .when(!matches.is_empty(), |panel| {
                panel.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(muted("aturan-label", "Aturan yang cocok"))
                        .children(matches),
                )
            })
    }

    fn notice_actions(&self, found: &Notification, cx: &mut Context<Self>) -> Div {
        let (is_ready, may_change) = (self.busy.is_none(), self.may(Ability::ChangeWork));
        let mark = |id: &'static str, label: &'static str, look, state, cx: &mut Context<Self>| {
            let notification = found.id.clone();
            button(
                id,
                label,
                look,
                is_ready,
                cx.listener(move |shell, _, window, cx| {
                    shell.mark_notice(notification.clone(), state, window, cx);
                }),
            )
        };
        let opening = found.subject.clone().map(|place| {
            let label = match place {
                Place::Task { .. } => "Buka tugas",
                Place::Flow { .. } => "Buka run",
                Place::Vigil { .. } => "Buka pantauan",
            };
            button(
                "buka-tempat",
                label,
                Look::Primary,
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.open_place(place.clone(), window, cx)),
            )
        });
        let copied = found.clone();
        let is_away = found.state == NoticeState::Dismissed;
        row().children(opening).when(may_change, |row| {
            let row = row.child(button(
                "jadikan-tugas",
                "Simpan sebagai tugas",
                Look::Secondary,
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.write_task_from(&copied, window, cx)),
            ));
            if is_away {
                return row.child(mark("kembalikan", "Kembalikan", Look::Secondary, NoticeState::Read, cx));
            }
            row.child(mark("abaikan", "Abaikan", Look::Secondary, NoticeState::Dismissed, cx)).when(
                found.state == NoticeState::Read,
                |row| {
                    row.child(mark(
                        "belum-dibaca",
                        "Tandai belum dibaca",
                        Look::Plain,
                        NoticeState::Unread,
                        cx,
                    ))
                },
            )
        })
    }

    /// Satu aturan yang bekerja: apa hasilnya, mengapa, dan yang bisa dilakukan orang sesudahnya.
    fn match_card(
        &self,
        index: usize,
        found: &Notification,
        matched: &RuleMatch,
        snapshot: &Snapshot,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let is_ready = self.busy.is_none();
        let is_stopped = snapshot.automation.is_stopped;
        let is_open = matched.end == MatchEnd::Proposed
            && matched.made.is_none()
            && found.state != NoticeState::Dismissed;
        let opening = matched.made.clone().map(|place| {
            let label = if matches!(place, Place::Task { .. }) { "Buka draf" } else { "Buka run" };
            button(
                format!("hasil-aturan-{index}"),
                label,
                Look::Secondary,
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.open_place(place.clone(), window, cx)),
            )
        });
        let accept = (is_open && self.may(Ability::RequestRun)).then(|| {
            let (notification, rule) = (found.id.clone(), matched.rule_id.clone());
            let help = if is_stopped {
                "Otomasi sedang berhenti. Tekan Aktifkan otomasi dulu di bagian atas layar."
            } else {
                "Sesudah diajukan, Anda meninjau rencananya. Belum ada yang dijalankan sebelum itu."
            };
            let button = button(
                format!("ajukan-usulan-{index}"),
                self.busy.unwrap_or("Ajukan usulan"),
                Look::Primary,
                is_ready && !is_stopped,
                cx.listener(move |shell, _, window, cx| {
                    shell.accept_proposal(notification.clone(), rule.clone(), window, cx);
                }),
            );
            div().flex().flex_col().gap_2().child(row().child(button)).child(muted("usulan-bantuan", help))
        });
        div()
            .id(("aturan-cocok", index))
            .role(Role::Group)
            .aria_label("Aturan yang cocok")
            .p_3()
            .rounded(px(theme::RADIUS_INSET))
            .border_1()
            .border_color(theme::now().border)
            .flex()
            .flex_col()
            .gap_2()
            .child(line("aturan-nama", spelled(&matched.title).into_owned()).font_weight(FontWeight::MEDIUM))
            .child(chip("aturan-hasil", &text::match_end(matched)))
            .child(muted(
                "aturan-alasan",
                format!("Alasannya: {}", text::cause(found.source, &matched.filter)),
            ))
            .children(
                matched
                    .proposal
                    .as_ref()
                    .map(|workflow| line("aturan-workflow", format!("Workflow: {}", spelled(workflow)))),
            )
            .children(opening.map(|opening| row().child(opening)))
            .children(accept)
    }

    // Sumber

    /// Kalender dan Pengingat ikut ditahan bersama bagiannya.
    fn offers_source(&self, key: SourceKey) -> bool {
        match key {
            SourceKey::Cosmus => true,
            SourceKey::Calendar | SourceKey::Reminders | SourceKey::OtherApps => self.offers(Held::Agenda),
        }
    }

    fn sources_part(
        &self,
        inbox: &InboxDesk,
        snapshot: &Snapshot,
        board: &Board,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_ready = self.busy.is_none();
        let known = board.inbox.sources.iter().filter(|source| self.offers_source(source.key));
        let rows = known.map(|source| {
            let (key, name) = (source.key, text::source(source.key));
            let state = text::source_state(source.state, snapshot.access_of(key));
            choice_row(
                format!("sumber-{}", key.as_str()),
                format!("{name}, {}", state.text),
                inbox.source == key,
                is_ready,
                cx.listener(move |shell, _, _, cx| {
                    shell.change_inbox(
                        |inbox| {
                            inbox.source = key;
                            inbox.policy = None;
                        },
                        cx,
                    );
                }),
            )
            .child(div().truncate().child(name))
            .child(chip("keadaan", &state))
        });
        let side = div().flex().flex_col().gap_2().children(rows.collect::<Vec<_>>());
        let main = board.inbox.sources.iter().find(|source| source.key == inbox.source);
        let main = main.map_or_else(panel, |source| self.source_panel(source, snapshot, cx));
        columns(self.width, side, main)
    }

    fn source_panel(&self, source: &NotificationSource, snapshot: &Snapshot, cx: &mut Context<Self>) -> Div {
        let (key, access) = (source.key, snapshot.access_of(source.key));
        let is_ready = self.busy.is_none();
        let may_change = self.may(Ability::Automate);
        let is_supported = source.state != SourceState::Unsupported && access != AgendaAccess::Unsupported;
        let is_on = source.state == SourceState::Active;
        let card = stack()
            .child(heading("sumber-nama", text::source(key)))
            .child(chip("sumber-keadaan", &text::source_state(source.state, access)))
            .child(line("sumber-tentang", text::source_about(key)))
            .children(text::source_help(key, access).map(|help| muted("sumber-bantuan", help)))
            .when(is_supported || source.kept > 0, |card| {
                card.child(line("tersimpan", format!("{} notifikasi tersimpan", text::count(source.kept))))
            });
        if !may_change {
            return card.when(is_supported, |card| {
                card.child(muted("sumber-hak", "Hanya pemilik atau admin yang bisa mengubahnya."))
            });
        }
        let asking = access == AgendaAccess::NotAsked && is_supported;
        let is_allowed = access == AgendaAccess::Granted && is_supported;
        let turned = |id: &'static str, label: &'static str, look, on: bool, cx: &mut Context<Self>| {
            let source = source.clone();
            button(
                id,
                self.busy.unwrap_or(label),
                look,
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.turn_source(&source, on, window, cx)),
            )
        };
        let is_emptying = self.desk.as_ref().is_some_and(|desk| desk.asking.as_deref() == Some(key.as_str()));
        let empty = button(
            "kosongkan-sumber",
            if is_emptying { "Ya, hapus semua" } else { "Hapus yang tersimpan" },
            Look::Plain,
            is_ready,
            cx.listener(move |shell, _, window, cx| shell.clear_source(key, window, cx)),
        );
        let is_changed = self.policy_of(source) != source.policy;
        card.when(is_allowed, |card| card.child(self.policy_form(source, cx))).child(
            row()
                .when(asking, |row| {
                    row.child(button(
                        "minta-izin-sumber",
                        self.busy.unwrap_or("Minta izin"),
                        Look::Primary,
                        is_ready,
                        cx.listener(move |shell, _, window, cx| {
                            shell.ask_source_permission(key, window, cx);
                        }),
                    ))
                })
                .when(is_allowed && !is_on, |row| {
                    row.child(turned("nyalakan-sumber", "Nyalakan", Look::Primary, true, cx))
                })
                .when(is_allowed && is_on && is_changed, |row| {
                    row.child(turned("simpan-sumber", "Simpan pilihan", Look::Primary, true, cx))
                })
                .when(is_supported && is_on, |row| {
                    row.child(turned("matikan-sumber", "Matikan", Look::Secondary, false, cx))
                })
                .when(source.kept > 0, |row| row.child(empty)),
        )
    }

    fn policy_form(&self, source: &NotificationSource, cx: &mut Context<Self>) -> Div {
        let (policy, is_ready) = (self.policy_of(source), self.busy.is_none());
        let known = source.key.categories();
        let categories = known.iter().map(|category| {
            let category = *category;
            choice(
                Role::CheckBox,
                format!("kategori-{}", category.as_str()),
                text::category(category),
                policy.categories.contains(&category),
                is_ready,
                cx.listener(move |shell, _, _, cx| {
                    shell.change_policy(|policy| toggle(&mut policy.categories, known, category), cx);
                }),
            )
        });
        let categories: Vec<_> = categories.collect();
        let days = RETENTION.map(|days| {
            choice(
                Role::RadioButton,
                format!("simpan-{days}"),
                format!("{days} hari"),
                policy.retention_days == days,
                is_ready,
                cx.listener(move |shell, _, _, cx| {
                    shell.change_policy(|policy| policy.retention_days = days, cx);
                }),
            )
        });
        let keeps = choice(
            Role::CheckBox,
            "simpan-judul".into(),
            "Simpan juga judulnya",
            policy.keeps_summary,
            is_ready,
            cx.listener(|shell, _, _, cx| {
                shell.change_policy(|policy| policy.keeps_summary = !policy.keeps_summary, cx);
            }),
        );
        div()
            .flex()
            .flex_col()
            .gap_4()
            .when(known.len() > 1, |form| {
                form.child(asked("kategori-label", "Yang ditampilkan", checks("kategori", "Yang ditampilkan").children(categories)))
            })
            .child(asked("masa-label", "Hapus otomatis sesudah", group("masa", "Hapus otomatis sesudah").children(days)))
            .child(div().flex().flex_col().gap_2().child(div().flex().child(keeps)).child(muted(
                "judul-label",
                "Tanpa pilihan ini hanya kategori dan waktunya yang disimpan. Email, nomor, dan kode di dalam judul selalu \
                 disamarkan atau dibuang.",
            )))
    }

    // Aturan

    fn rules_part(
        &self,
        inbox: &InboxDesk,
        snapshot: &Snapshot,
        board: &Board,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_ready = self.busy.is_none() && inbox.form.is_none();
        let rows = board.inbox.rules.iter().enumerate().map(|(index, rule)| {
            let (id, state) = (rule.id.clone(), rule_state(rule));
            let name = spelled(&rule.title).into_owned();
            choice_row(
                format!("aturan-{index}"),
                format!("{name}, {}", state.text),
                inbox.form.is_none() && inbox.rule.as_ref() == Some(&rule.id),
                is_ready,
                cx.listener(move |shell, _, _, cx| {
                    shell.change_inbox(|inbox| inbox.rule = Some(id.clone()), cx);
                }),
            )
            .child(div().truncate().child(name))
            .child(chip("keadaan", &state))
        });
        let rows: Vec<_> = rows.collect();
        let side = div()
            .flex()
            .flex_col()
            .gap_2()
            .when(rows.is_empty(), |side| side.child(line("tanpa-aturan", "Belum ada aturan.")))
            .children(rows)
            .when(self.may(Ability::Automate), |side| {
                side.child(button(
                    "aturan-baru",
                    "Aturan baru",
                    Look::Secondary,
                    is_ready,
                    cx.listener(|shell, _, window, cx| shell.write_rule(None, window, cx)),
                ))
            });
        let shown = board.inbox.rules.iter().find(|rule| Some(&rule.id) == inbox.rule.as_ref());
        let main = match (&inbox.form, shown) {
            (Some(form), _) => self.rule_form(inbox, form, board, cx),
            (None, Some(rule)) => self.rule_panel(rule, snapshot, board, cx),
            (None, None) => section("aturan-panduan", "Apa yang bisa dilakukan aturan")
                .child(line(
                    "aturan-panduan-1",
                    if self.offers(Held::Apps) {
                        "Aturan menandai notifikasi, membuat draf tugas, atau mengusulkan workflow. Draf dan usulan \
                         menunggu Anda. Aturan tidak bisa menjalankan, mengirim, atau menyetujui apa pun."
                    } else {
                        "Aturan menandai notifikasi atau membuat draf tugas. Drafnya menunggu Anda. Aturan tidak \
                         bisa menjalankan, mengirim, atau menyetujui apa pun."
                    },
                ))
                .child(muted(
                    "aturan-panduan-2",
                    "Yang dilihat aturan hanya sumber, kategori, dan waktu. Isi notifikasi tidak pernah \
                     memengaruhinya.",
                )),
        };
        columns(self.width, side, main)
    }

    fn rule_panel(&self, rule: &Rule, snapshot: &Snapshot, board: &Board, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let source = board.inbox.sources.iter().find(|source| source.key == rule.source);
        let is_fed = source.is_some_and(|source| source.state == SourceState::Active)
            && snapshot.access_of(rule.source) == AgendaAccess::Granted;
        let (deed, is_lost) = deed(rule, board);
        let is_removing = self.desk.as_ref().is_some_and(|desk| desk.asking.as_ref() == Some(&rule.id));
        let with = |id: &'static str,
                    label: &'static str,
                    look,
                    cx: &mut Context<Self>,
                    work: fn(&mut Self, &Rule, &mut Window, &mut Context<Self>)| {
            let rule = rule.clone();
            let run = move |shell: &mut Self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>| {
                work(shell, &rule, window, cx);
            };
            button(id, label, look, is_ready, cx.listener(run))
        };
        let turn = if rule.works {
            with("matikan-aturan", "Matikan", Look::Secondary, cx, |shell, rule, window, cx| {
                shell.turn_rule(rule, false, window, cx);
            })
        } else {
            with("nyalakan-aturan", "Nyalakan", Look::Primary, cx, |shell, rule, window, cx| {
                shell.turn_rule(rule, true, window, cx);
            })
        };
        let actions = row()
            .child(turn)
            .child(with("ubah-aturan", "Ubah", Look::Secondary, cx, |shell, rule, window, cx| {
                shell.write_rule(Some(rule), window, cx);
            }))
            .child(with(
                "hapus-aturan",
                if is_removing { "Ya, hapus" } else { "Hapus" },
                Look::Plain,
                cx,
                Self::remove_rule,
            ));
        let pace = COOLDOWNS.iter().find(|(minutes, _)| minutes * MINUTE_MS == rule.cooldown_ms);
        let pace = match pace {
            Some((0, _)) | None => format!("Paling banyak {EFFECTS_PER_DAY} draf dan usulan per hari."),
            Some((_, name)) => {
                format!("Jeda {name} sesudah bekerja, dan paling banyak {EFFECTS_PER_DAY} kali per hari.")
            }
        };
        stack()
            .child(heading("aturan-judul", spelled(&rule.title).into_owned()))
            .child(chip("aturan-keadaan", &rule_state(rule)))
            .child(line("aturan-syarat", format!("Bila: {}", text::cause(rule.source, &rule.filter))))
            .child(line("aturan-akibat", format!("Maka: {deed}")))
            .when(!matches!(rule.action, RuleAction::Mark(_)), |card| card.child(muted("aturan-jeda", pace)))
            .children(
                rule.approved_by
                    .as_ref()
                    .filter(|_| rule.works)
                    .map(|by| muted("aturan-oleh", format!("Dinyalakan oleh {}", spelled(by)))),
            )
            .when(is_lost, |card| {
                let text = if rule.action == RuleAction::Report {
                    NO_REPORTS
                } else {
                    "Tujuannya sudah diarsipkan atau berubah. Ubah aturan ini dan pilih tujuan yang baru."
                };
                card.child(notice("aturan-tujuan", &Notice::new(Tone::Attention, text)))
            })
            .when(!is_fed, |card| {
                let text = format!(
                    "Sumbernya, {}, belum menyala, jadi aturan ini belum menerima apa pun.",
                    text::source(rule.source)
                );
                card.child(notice("aturan-sumber", &Notice::new(Tone::Attention, text)))
            })
            .when(self.may(Ability::Automate), |card| card.child(actions))
    }

    fn rule_form(&self, inbox: &InboxDesk, form: &RuleForm, board: &Board, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let pick = |id: String,
                    label: String,
                    is_chosen: bool,
                    cx: &mut Context<Self>,
                    change: Box<dyn Fn(&mut RuleForm)>| {
            choice(
                Role::RadioButton,
                id,
                label,
                is_chosen,
                is_ready,
                cx.listener(move |shell, _, _, cx| shell.change_rule(|form| change(form), cx)),
            )
        };
        let can_match = |key: &SourceKey| !key.categories().is_empty() && self.offers_source(*key);
        let sources = SourceKey::ALL.iter().copied().filter(can_match).map(|key| {
            let change = Box::new(move |form: &mut RuleForm| {
                form.source = key;
                form.filter.categories = key.categories().to_vec();
            });
            let label = text::source(key).to_owned();
            pick(format!("asal-{}", key.as_str()), label, form.source == key, cx, change)
        });
        let sources: Vec<_> = sources.collect();
        let known = form.source.categories();
        let categories = known.iter().map(|category| {
            let category = *category;
            choice(
                Role::CheckBox,
                format!("cocok-{}", category.as_str()),
                text::category(category),
                form.filter.categories.contains(&category),
                is_ready,
                cx.listener(move |shell, _, _, cx| {
                    shell.change_rule(|form| toggle(&mut form.filter.categories, known, category), cx);
                }),
            )
        });
        let categories: Vec<_> = categories.collect();
        let hours = Hours::ALL.iter().map(|hours| {
            let (hours, label) = (*hours, text::hours(*hours).to_owned());
            let change = Box::new(move |form: &mut RuleForm| form.filter.hours = hours);
            pick(format!("jam-{}", hours.as_str()), label, form.filter.hours == hours, cx, change)
        });
        let hours: Vec<_> = hours.collect();
        let project = board.view.project_id.clone();
        let workflow = proposable(board).next().map(|(_, version)| version.to_owned());
        let kind = std::mem::discriminant::<Aim>;
        let aims = [
            ("penting", "Tandai penting", Aim::Mark(Priority::Important)),
            ("tenang", "Tandai tenang", Aim::Mark(Priority::Quiet)),
            ("draf", "Buat draf tugas", Aim::Draft(project)),
            ("usulan", "Usulkan workflow", Aim::Propose(workflow)),
            ("kabar", "Kabari lewat Telegram", Aim::Report),
        ];
        let aims = aims.into_iter().filter(|(_, _, aim)| match aim {
            Aim::Propose(_) => self.offers(Held::Apps),
            Aim::Report => self.offers(Held::Telegram),
            Aim::Mark(_) | Aim::Draft(_) => true,
        });
        let aims = aims.map(|(id, label, aim)| {
            let is_chosen =
                if aim.makes_something() { kind(&form.aim) == kind(&aim) } else { form.aim == aim };
            let change = Box::new(move |form: &mut RuleForm| {
                if !is_chosen {
                    form.aim = aim.clone();
                }
            });
            pick(format!("akibat-{id}"), label.into(), is_chosen, cx, change)
        });
        let aims: Vec<_> = aims.collect();
        let targets: Option<AnyElement> = match &form.aim {
            Aim::Mark(_) => None,
            Aim::Report if may_report(board) => {
                let about = "Chat Telegram yang terpasang hanya menerima sumber dan kategorinya, tanpa judul dan isinya.";
                Some(muted("kabar-bantuan", about).into_any_element())
            }
            Aim::Report => Some(line("kabar-mati", NO_REPORTS).into_any_element()),
            Aim::Draft(chosen) => {
                let options = board.projects.iter().enumerate().map(|(index, project)| {
                    let id = project.id.clone();
                    let is_chosen = chosen.as_ref() == Some(&id);
                    let change = Box::new(move |form: &mut RuleForm| form.aim = Aim::Draft(Some(id.clone())));
                    pick(format!("proyek-tujuan-{index}"), project.name.clone(), is_chosen, cx, change)
                });
                let options: Vec<_> = options.collect();
                Some(if options.is_empty() {
                    line("tanpa-proyek", "Belum ada proyek. Buat dulu di Tugas.").into_any_element()
                } else {
                    asked("tujuan-label", "Di proyek", group("tujuan", "Di proyek").children(options))
                        .into_any_element()
                })
            }
            Aim::Propose(chosen) => {
                let options = proposable(board).enumerate().map(|(index, (workflow, version))| {
                    let (version, name) = (version.to_owned(), spelled(&workflow.title).into_owned());
                    let is_chosen = chosen.as_ref() == Some(&version);
                    let change =
                        Box::new(move |form: &mut RuleForm| form.aim = Aim::Propose(Some(version.clone())));
                    pick(format!("workflow-tujuan-{index}"), name, is_chosen, cx, change)
                });
                let options: Vec<_> = options.collect();
                let none = "Belum ada workflow aktif tanpa pertanyaan. Susun dan aktifkan dulu di Tugas, bagian \
                            Workflow dan jadwal.";
                Some(if options.is_empty() {
                    line("tanpa-workflow", none).into_any_element()
                } else {
                    asked(
                        "tujuan-label",
                        "Workflow yang diusulkan",
                        group("tujuan", "Workflow yang diusulkan").children(options),
                    )
                    .into_any_element()
                })
            }
        };
        let paces = COOLDOWNS.map(|(minutes, name)| {
            let cooldown_ms = minutes * MINUTE_MS;
            let change = Box::new(move |form: &mut RuleForm| form.cooldown_ms = cooldown_ms);
            pick(format!("jeda-{minutes}"), name.into(), form.cooldown_ms == cooldown_ms, cx, change)
        });
        let (fits, all) = board.inbox.matching(form.source, &form.filter);
        let source = text::source(form.source);
        let tried = if all == 0 {
            format!("Belum ada notifikasi {source} untuk dicoba.")
        } else {
            let (fits, all) = (text::count(fits), text::count(all));
            format!("Cocok dengan {fits} dari {all} notifikasi {source} yang ada di Kotak masuk sekarang.")
        };
        let preview = format!("{tried} Aturan hanya bekerja untuk yang datang sesudah dinyalakan.");
        let name = if form.known.is_some() { "Ubah aturan" } else { "Aturan baru" };
        section("isian-aturan", name)
            .child(asked(
                "nama-label",
                "Nama ini juga menjadi judul draf tugasnya.",
                div().max_w(px(480.)).child(inbox.rule_name.clone()),
            ))
            .child(asked(
                "asal-label",
                "Bila datang dari",
                group("asal", "Bila datang dari").children(sources),
            ))
            .child(asked(
                "cocok-label",
                "Dengan kategori",
                checks("cocok", "Dengan kategori").children(categories),
            ))
            .child(asked("jam-label", "Pada waktu", group("jam", "Pada waktu").children(hours)))
            .child(asked("akibat-label", "Maka", group("akibat", "Maka").children(aims)))
            .children(targets)
            .when(form.aim.makes_something(), |card| {
                card.child(asked(
                    "jeda-label",
                    "Jeda sesudah bekerja",
                    group("jeda", "Jeda sesudah bekerja").children(paces),
                ))
            })
            .child(muted("aturan-pratinjau", preview))
            .child(
                row()
                    .child(button(
                        "simpan-aturan",
                        self.busy.unwrap_or("Simpan aturan"),
                        Look::Primary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.save_rule(window, cx)),
                    ))
                    .child(button(
                        "batal-aturan",
                        "Batal",
                        Look::Secondary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.leave_rule(window, cx)),
                    )),
            )
            .child(muted(
                "aturan-mati",
                "Aturan yang disimpan masih mati. Anda membacanya sekali lagi, lalu menyalakannya.",
            ))
    }
}

/// Memilih atau melepas satu kategori, dengan urutan yang tetap.
fn toggle(chosen: &mut Vec<Category>, known: &[Category], category: Category) {
    let is_kept = |known: &Category| (*known == category) != chosen.contains(known);
    *chosen = known.iter().copied().filter(is_kept).collect();
}

fn notice_row(
    index: usize,
    found: &Notification,
    chosen: Option<&String>,
    is_ready: bool,
    cx: &mut Context<Shell>,
) -> Control {
    let (id, is_new) = (found.id.clone(), found.state == NoticeState::Unread);
    let (name, source) = (text::category(found.category), text::source(found.source));
    let (state, at) = (text::notice_state(found.state), text::when(found.received_at_ms));
    let is_important = found.priority == Priority::Important;
    let important = Notice::new(Tone::Attention, text::priority(found.priority));
    let label = if is_important { format!("{}, ", important.text) } else { String::new() };
    choice_row(
        format!("notif-{index}"),
        format!("{label}{name}, {source}, {}, {at}", state.text),
        chosen == Some(&found.id),
        is_ready,
        cx.listener(move |shell, _, window, cx| shell.choose_notice(id.clone(), is_new, window, cx)),
    )
    .child(div().truncate().when(is_new, |name| name.font_weight(FontWeight::SEMIBOLD)).child(name))
    .child(muted("asal", format!("{source} · {at}")).text_size(px(13.)))
    .child(
        row()
            .when(is_important, |row| row.child(chip("prioritas", &important)))
            .when(found.state != NoticeState::Read, |row| row.child(chip("keadaan", &state))),
    )
}

fn rule_state(rule: &Rule) -> Notice {
    match (rule.is_enabled, rule.works) {
        (_, true) => Notice::new(Tone::Good, "Aturan menyala"),
        (true, false) => Notice::new(Tone::Attention, "Berhenti: yang menyalakannya tidak lagi berhak"),
        (false, _) => Notice::new(Tone::Info, "Aturan ini masih mati"),
    }
}

/// Akibat sebuah aturan, dan apakah tujuannya sudah tidak ada.
fn deed(rule: &Rule, board: &Board) -> (String, bool) {
    match &rule.action {
        RuleAction::Mark(priority) => (format!("tandai {}", text::priority(*priority).to_lowercase()), false),
        RuleAction::DraftTask { project_id } => {
            let project = board.projects.iter().find(|project| project.id == *project_id);
            let name = project.map_or("yang sudah tidak ada", |project| project.name.as_str());
            (format!("buat draf tugas di proyek {name}"), project.is_none())
        }
        RuleAction::Propose { version_id } => {
            let workflow = proposable(board).find(|(_, version)| version == version_id);
            let name = workflow.map_or("yang sudah berubah".into(), |(workflow, _)| spelled(&workflow.title));
            (format!("usulkan workflow {name}"), workflow.is_none())
        }
        RuleAction::Report => ("kabari lewat Telegram".into(), !may_report(board)),
    }
}
