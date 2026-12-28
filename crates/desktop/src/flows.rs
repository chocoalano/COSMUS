//! Halaman Workflow: penghentian, aplikasi yang diizinkan, langkah, dan run-nya. Tidak ada yang dijalankan dari sini.
//! Persetujuannya ada di `consent.rs`, dan penyusunannya di `builder.rs`.

use std::{borrow::Cow, sync::Arc};

use cosmus_app_core::{
    Allowance, AppError, AppGrant, AppService, Board, Change, Confirmation, Definition, Flow, FoundApp,
    OpenedWorkspace, Part, PlanRequest, Reader, Standing, StepDraft, Unmet, Workflow, WorkflowVersion,
    automation::{
        ActionKey, Author, FlowStatus, LABEL_CHARS, StepStatus, TYPED_CHARS, VALUE_CHARS, WorkflowState,
    },
    new_id,
    rules::Ability,
    spelled, standing, talk_app,
};
use cosmus_presence::{Act, Purpose};
use gpui::{
    AnyElement, Context, Div, Entity, Focusable, Role, SharedString, Stateful, Window, div, prelude::*, px,
};

use crate::{
    builder::Builder,
    consent::{Consent, is_waiting, told},
    control::ControlDesk,
    feed::{Feed, Snapshot},
    jobs::{AppPart, parts_of},
    missions::MissionDesk,
    safekeeping::{Said, confirm, said},
    schedules::Planning,
    shell::{Goal, Page, Shell},
    stages::{notes, origin, outline, progress},
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    theme,
    vigils::VigilDesk,
    widgets::{
        self, Look, button, chip, choice_row, columns_content_first, fact, line, muted, notice, panel,
        passage, section, title,
    },
};

const DIRECT: &str = "Permintaan Anda dari Telegram langsung dikerjakan, juga saat COSMUS terkunci, selama komputernya \
                      sendiri terbuka. Laporannya dikirim ke chat itu, jadi siapa pun yang memegang Telegram Anda bisa \
                      meminta isi aplikasi ini. Mengetik dan menekan tombol tetap ditanyakan, dan balasan hanya dikirim bila Anda \
                      menekan Kirim.";
const ON_SCREEN: &str =
    "COSMUS menangkap jendelanya, membaca tulisannya di perangkat ini, dan gambarnya langsung dilepas.";
/// Yang harus diketahui sebelum mengizinkan balasan dikirim.
pub(crate) const REPLY_TERMS: &str = "Sesudah Anda menekan Kirim di Telegram, COSMUS membuka percakapannya, mengetik persis balasan yang tampil, lalu \
     menekan Enter. Berlaku juga saat COSMUS terkunci, selama komputernya sendiri terbuka, jadi siapa pun yang memegang \
     Telegram Anda bisa mengirim balasan atas nama Anda.";
const SEEN_TALK: &str = "Percakapan yang dibuka bisa ditandai sudah dibaca.";
const ASKED: &str = "Setiap pembacaan ditanyakan dulu, lewat aplikasi ini atau tombol di Telegram.";
const RELEASE: &str = "mengizinkan otomasi berjalan lagi";
const GOAL_CHARS: usize = 1_000;
const NO_INPUT: &str = "macOS belum mengizinkan COSMUS mengirim klik dan ketikan, jadi langkah lewat layar belum bisa \
                        dipakai. Di Pengaturan Sistem, bagian Privasi & Keamanan, lalu Aksesibilitas, matikan COSMUS \
                        dan nyalakan lagi.";
/// Paling banyak satu pertanyaan untuk tiap langkah.
const ANSWERS: [&str; 20] = [
    "jawaban-1",
    "jawaban-2",
    "jawaban-3",
    "jawaban-4",
    "jawaban-5",
    "jawaban-6",
    "jawaban-7",
    "jawaban-8",
    "jawaban-9",
    "jawaban-10",
    "jawaban-11",
    "jawaban-12",
    "jawaban-13",
    "jawaban-14",
    "jawaban-15",
    "jawaban-16",
    "jawaban-17",
    "jawaban-18",
    "jawaban-19",
    "jawaban-20",
];

/// Yang tampil di kanan.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Shown {
    #[default]
    Guide,
    Found(Vec<FoundApp>),
    App(String),
    Workflow(String),
    Schedule(String),
    Flow(String),
    /// ID run sesi Kendali AI.
    Control(String),
    /// ID pantauan.
    Vigil(String),
    /// Menulis pekerjaan baru dengan connector.
    NewMission,
    /// ID run pekerjaan dengan connector.
    Mission(String),
}

/// Bagian Workflow dari meja kerja.
pub(crate) struct FlowDesk {
    shown: Shown,
    /// Bagian aplikasi yang dipilih orangnya. Yang tampil mengikuti [`Self::part_among`].
    pub part: AppPart,
    /// Aksi yang dipilih untuk aplikasi yang tampil.
    allowed: Vec<ActionKey>,
    /// Langsung baca dipilih untuk aplikasi yang tampil.
    reads_on_request: bool,
    name: Entity<TextField>,
    is_naming: bool,
    pub builder: Option<Builder>,
    pub planning: Option<Planning>,
    /// Jawaban untuk pertanyaan versi yang aktif, dengan pertanyaannya.
    answers: Vec<(String, Entity<TextField>)>,
    pub consent: Option<Consent>,
    /// Tujuan yang rencananya akan disusun model.
    goal: Entity<TextField>,
    pub control: ControlDesk,
    pub vigils: VigilDesk,
    pub mission: MissionDesk,
}

impl FlowDesk {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let name = "Nama workflow";
        let goal = "Tujuan";
        let example = "Misalnya: isi judul dengan Laporan akhir, lalu simpan";
        Self {
            shown: Shown::Guide,
            part: AppPart::default(),
            allowed: Vec::new(),
            reads_on_request: false,
            name: cx.new(|cx| TextField::new("nama-workflow", Kind::Text, name, name, LABEL_CHARS, cx)),
            is_naming: false,
            builder: None,
            planning: None,
            answers: Vec::new(),
            consent: None,
            goal: cx.new(|cx| {
                TextField::new("tujuan", Kind::Lines, goal, example, GOAL_CHARS, cx).rows(3).takes_speech()
            }),
            control: ControlDesk::new(cx),
            vigils: VigilDesk::new(cx),
            mission: MissionDesk::new(cx),
        }
    }

    /// Bagian yang dipilih, atau yang pertama bila bagian itu tidak ada di aplikasi ini.
    pub fn part_among(&self, parts: &[AppPart]) -> AppPart {
        if parts.contains(&self.part) { self.part } else { parts.first().copied().unwrap_or(AppPart::Permit) }
    }

    /// Langsung baca hanya berarti bila ada yang boleh dibaca.
    fn is_direct(&self) -> bool {
        self.reads_on_request && self.allowed.iter().any(|key| ActionKey::ON_REQUEST.contains(key))
    }

    /// Yang sudah ditulis sebagai jawaban, menurut urutan pertanyaannya.
    pub fn answered(&self, cx: &gpui::App) -> Vec<String> {
        self.answers.iter().map(|(_, field)| field.read(cx).text().to_owned()).collect()
    }

    /// Yang tidak ikut saat layarnya ditinggalkan. Langkah dan jadwal yang sedang ditulis tetap ada.
    pub fn leave(&mut self) {
        self.consent = None;
        self.control.leave();
        self.vigils.leave();
        self.mission.leave();
        if matches!(self.shown, Shown::Found(_)) {
            self.shown = Shown::Guide;
        }
    }
}

// Penghentian

impl Shell {
    pub(crate) fn stop_automation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Pintasannya tetap terdaftar di profil yang menahan otomasi, padahal tidak ada yang bisa dihentikan.
        if !self.offers(Part::Apps) {
            return;
        }
        // Langsung di sini, tanpa menunggu pekerjaan lain selesai.
        let stopped = self.feed.app.stop_automation();
        self.feed.refresh();
        let latest = self.feed.latest();
        self.show(latest, window, cx);
        if stopped.is_err() {
            self.notice = Some(Notice::new(
                Tone::Attention,
                "Otomasi sudah berhenti, tetapi catatannya belum bisa disimpan. Periksa sisa ruang disk.",
            ));
        }
    }

    pub(crate) fn release_automation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.needs_pin() {
            self.open_browser(Goal::Release, window, cx);
            return;
        }
        let work = |feed: &Feed| release(feed, confirm(feed, Purpose::ReleaseStop, RELEASE)?);
        self.run("Menunggu verifikasi…", work, |shell, result, _, _| shell.notice = said(result), window, cx);
    }

    pub(crate) fn request_permission(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let work = |app: &AppService| app.request_automation_permission();
        self.act("Meminta izin…", work, |_, (), _, _| {}, window, cx);
    }

    pub(crate) fn request_screen_permission(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let work = |app: &AppService| app.request_screen_permission();
        self.act("Meminta izin…", work, |_, (), _, _| {}, window, cx);
    }
}

pub(crate) fn release(feed: &Feed, proof: Confirmation) -> Said {
    feed.app.release_automation(proof).map_err(|error| text::app_error(&error))?;
    Ok(Notice::new(Tone::Good, "Otomasi boleh berjalan. Run yang dihentikan tidak dilanjutkan."))
}

// Aplikasi

/// Izin yang akan diberikan pada satu aplikasi.
#[derive(Clone)]
pub(crate) struct NewGrant {
    id: String,
    version: u32,
    name: String,
    allowed: Vec<ActionKey>,
    reads_on_request: bool,
    /// Hanya menambahkan Mengirim balasan. Izin lainnya tetap.
    is_for_replies: bool,
}

impl NewGrant {
    /// Cukup untuk membaca, dan langsung dikerjakan bila diminta dari chat. Kosong bila aplikasinya tidak boleh dibaca.
    /// Izin lama yang masih berlaku tetap ikut.
    pub fn to_read(target: &AppGrant) -> Option<Self> {
        let suggested = suggested(target);
        let has = |key: &ActionKey| target.is_enabled && target.allowed.contains(key);
        let is_wanted = |key: &ActionKey| suggested.contains(key) || has(key);
        (!suggested.is_empty()).then(|| Self {
            id: target.id.clone(),
            version: target.version,
            name: target.name.clone(),
            allowed: ActionKey::ALL.iter().copied().filter(is_wanted).collect(),
            reads_on_request: true,
            is_for_replies: false,
        })
    }

    /// Izin pertama dari panduan: cukup untuk membaca. Langsung baca hanya untuk aplikasi percakapan, dan hanya bila
    /// `takes_orders`.
    pub fn to_start(target: &AppGrant, takes_orders: bool) -> Option<Self> {
        let reads_on_request = takes_orders && suggests_direct(target);
        Self::to_read(target).map(|grant| Self { reads_on_request, ..grant })
    }

    pub const fn is_direct(&self) -> bool {
        self.reads_on_request
    }

    /// Menambahkan Mengirim balasan pada izin yang sudah ada. Kosong bila aplikasinya belum diizinkan.
    pub fn to_reply(target: &AppGrant) -> Option<Self> {
        let is_wanted = |key: &ActionKey| *key == ActionKey::ScreenReply || target.allowed.contains(key);
        target.is_enabled.then(|| Self {
            id: target.id.clone(),
            version: target.version,
            name: target.name.clone(),
            allowed: ActionKey::ALL.iter().copied().filter(is_wanted).collect(),
            reads_on_request: target.reads_on_request,
            is_for_replies: true,
        })
    }

    pub const fn label(&self) -> &'static str {
        if self.is_for_replies { "Izinkan mengirim balasan" } else { "Izinkan dan kerjakan" }
    }

    pub fn target(&self) -> &str {
        &self.id
    }

    pub fn act(&self) -> Act {
        Act::on(Purpose::GrantTarget, &self.id)
    }

    /// Kalimat di jendela Touch ID.
    const fn why(&self) -> &'static str {
        if self.is_for_replies {
            "mengizinkan COSMUS mengirim balasan lewat satu aplikasi setiap kali Anda menekan Kirim di Telegram"
        } else if self.reads_on_request {
            "mengizinkan COSMUS membaca satu aplikasi setiap kali Anda memintanya dari Telegram"
        } else {
            "mengizinkan COSMUS mengendalikan satu aplikasi"
        }
    }
}

/// Yang harus diketahui sebelum menyalakan Langsung baca.
pub(crate) fn direct_terms(target: &AppGrant) -> String {
    if talk_app(&target.name).is_some() {
        format!("{ON_SCREEN} {SEEN_TALK} {DIRECT}")
    } else {
        format!("{ON_SCREEN} {DIRECT}")
    }
}

/// Yang harus diketahui sebelum mengizinkan sebuah aplikasi dari panduan.
pub(crate) fn first_terms(target: &AppGrant, is_direct: bool) -> String {
    if is_direct { direct_terms(target) } else { format!("{ON_SCREEN} {ASKED}") }
}

/// Hanya dipanggil dari thread yang boleh memblokir.
pub(crate) fn grant(feed: &Feed, new: &NewGrant, proof: Confirmation) -> Said {
    let allowance = Allowance { actions: &new.allowed, reads_on_request: new.reads_on_request };
    let enabling = feed.app.enable_target(&new.id, new.version, allowance, proof);
    tokio::runtime::Handle::current().block_on(enabling).map_err(|error| text::app_error(&error))?;
    let name = spelled(&new.name);
    let text = if new.is_for_replies {
        format!("{name} boleh dikirimi balasan. Tombol Kirim menyusul di Telegram Anda.")
    } else if new.reads_on_request {
        format!(
            "{name} diizinkan. Permintaan membaca dari Telegram Anda langsung dikerjakan, termasuk yang menunggu."
        )
    } else {
        format!("{name} diizinkan. Setiap run tetap menunggu persetujuan Anda.")
    };
    Ok(Notice::new(Tone::Good, text))
}

/// Dipilihkan untuk aplikasi percakapan yang belum pernah diizinkan, karena laporannya hampir selalu diminta dari chat.
/// Yang sudah pernah diputuskan tidak diubah.
fn suggests_direct(grant: &AppGrant) -> bool {
    if grant.allowed.is_empty() { talk_app(&grant.name).is_some() } else { grant.reads_on_request }
}

/// Yang boleh dipilih untuk sebuah aplikasi.
fn offered(grant: &AppGrant) -> &'static [ActionKey] {
    standing(&grant.app, false).grantable()
}

/// Yang dipilihkan untuk aplikasi yang baru didaftarkan: cukup untuk membaca seluruh isinya, dan tidak ada yang
/// mengubahnya.
fn suggested(grant: &AppGrant) -> Vec<ActionKey> {
    let is_wanted = |key: &ActionKey| match key {
        ActionKey::Read | ActionKey::ScreenRead | ActionKey::ScreenScroll => true,
        ActionKey::ScreenTour => talk_app(&grant.name).is_some(),
        _ => false,
    };
    offered(grant).iter().copied().filter(is_wanted).collect()
}

/// Membaca seluruh isi aplikasi ini masih butuh izin yang belum dipilih.
pub(crate) fn is_short_of_reading(grant: &AppGrant) -> bool {
    !grant.is_enabled || suggested(grant).iter().any(|key| !grant.allowed.contains(key))
}

/// Tidak mengisi, menekan, atau membuka apa pun selain percakapan yang dibacanya.
fn only_reads(key: ActionKey) -> bool {
    ActionKey::ON_REQUEST.contains(&key)
}

impl Shell {
    /// Daftar aplikasi yang sedang berjalan, dari halaman mana pun.
    pub(crate) fn choose_apps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.turn_to(Page::Workflows, window, cx);
        self.find_apps(window, cx);
    }

    /// Izin satu aplikasi, dengan yang kurang untuk membacanya sudah dipilihkan. Belum ada yang diizinkan.
    /// `is_ordered` bila bacaannya diminta dari chat.
    pub(crate) fn complete_app(
        &mut self,
        id: String,
        is_ordered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.turn_to(Page::Workflows, window, cx);
        let Some(target) = self.target(&id).cloned() else { return };
        self.show_in_workflows(Shown::App(id), cx);
        let suggested = suggested(&target);
        let is_wanted = |key: &ActionKey| target.allowed.contains(key) || suggested.contains(key);
        let allowed = ActionKey::ALL.iter().copied().filter(is_wanted).collect();
        let reads_on_request = self.offers(Part::Telegram) && (is_ordered || suggests_direct(&target));
        self.change_flows(
            |flows| {
                flows.part = AppPart::Permit;
                flows.allowed = allowed;
                flows.reads_on_request = reads_on_request;
            },
            cx,
        );
    }

    /// Aplikasi yang ditunggu perintah dari chat. Yang belum terdaftar didaftarkan dulu dalam keadaan mati, lalu
    /// identitas dan izinnya tampil di kartu yang sama.
    pub(crate) fn allow_waiting(&mut self, unmet: Unmet, window: &mut Window, cx: &mut Context<Self>) {
        let app = match unmet {
            Unmet { target_id: Some(id), .. } => return self.complete_app(id, true, window, cx),
            Unmet { app: Some(app), .. } => app,
            Unmet { app: None, .. } => return self.choose_apps(window, cx),
        };
        let name = app.clone();
        let work = async move |feed: Arc<Feed>| feed.app.register_named(&name).await;
        let then = move |shell: &mut Self,
                         id: Result<Option<String>, AppError>,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            match id {
                Ok(Some(id)) if shell.target(&id).and_then(NewGrant::to_read).is_some() => cx.notify(),
                Ok(Some(id)) => shell.complete_app(id, true, window, cx),
                Ok(None) => {
                    let text = format!(
                        "{app} tidak ditemukan. Buka dulu aplikasinya di komputer ini, lalu tekan lagi."
                    );
                    shell.notice = Some(Notice::new(Tone::Attention, text));
                }
                Err(error) => shell.note(&error),
            }
        };
        self.run_async("Mencari aplikasi…", work, then, window, cx);
    }

    pub(crate) fn change_flows(&mut self, change: impl FnOnce(&mut FlowDesk), cx: &mut Context<Self>) {
        if let Some(desk) = &mut self.desk {
            change(&mut desk.flows);
            cx.notify();
        }
    }

    /// Mengembalikan `false` bila susunan yang belum disimpan menahannya. Orangnya memilih dulu nasib susunan itu.
    pub(crate) fn show_in_workflows(&mut self, shown: Shown, cx: &mut Context<Self>) -> bool {
        self.notice = None;
        // Di jendela sempit daftarnya di bawah isinya, jadi yang baru dipilih berada di atas.
        if self.width < widgets::NARROW {
            self.scroll.to_top();
        }
        if let Some(desk) = &mut self.desk {
            desk.asking = None;
        }
        let is_held = self.builder().is_some_and(|builder| builder.is_unsaved(cx));
        self.change_flows(
            |flows| {
                flows.is_naming = false;
                match &mut flows.builder {
                    Some(builder) if is_held => builder.hold(shown),
                    _ => (flows.builder, flows.shown) = (None, shown),
                }
            },
            cx,
        );
        if is_held {
            self.scroll.to_top();
        }
        !is_held
    }

    /// Seperti [`Self::show_in_workflows`], dengan isian yang dibutuhkan tujuannya.
    pub(crate) fn go_in_workflows(&mut self, shown: Shown, window: &mut Window, cx: &mut Context<Self>) {
        match shown {
            Shown::Workflow(id) => self.show_workflow(id, window, cx),
            Shown::App(id) => self.show_app(id, cx),
            shown => _ = self.show_in_workflows(shown, cx),
        }
    }

    pub(crate) fn find_apps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let work = async |feed: Arc<Feed>| feed.app.running_apps().await;
        let then = |shell: &mut Self, found: Result<_, AppError>, _: &mut Window, cx: &mut Context<Self>| {
            match found {
                Ok(found) => _ = shell.show_in_workflows(Shown::Found(found), cx),
                Err(error) => shell.note(&error),
            }
        };
        self.run_async("Mencari aplikasi…", work, then, window, cx);
    }

    fn register_app(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let work = async move |feed: Arc<Feed>| feed.app.register_app(&id).await;
        let then =
            |shell: &mut Self, id: Result<_, AppError>, _: &mut Window, cx: &mut Context<Self>| match id {
                Ok(id) => shell.show_app(id, cx),
                Err(error) => shell.note(&error),
            };
        self.run_async("Mendaftarkan…", work, then, window, cx);
    }

    pub(crate) fn target(&self, id: &str) -> Option<&AppGrant> {
        self.board()?.targets.iter().find(|target| target.id == id)
    }

    fn show_app(&mut self, id: String, cx: &mut Context<Self>) {
        self.show_app_part(id, AppPart::default(), cx);
    }

    pub(crate) fn show_app_part(&mut self, id: String, part: AppPart, cx: &mut Context<Self>) {
        let known = self
            .target(&id)
            .map(|target| if target.allowed.is_empty() { suggested(target) } else { target.allowed.clone() });
        let is_direct = self.offers(Part::Telegram) && self.target(&id).is_some_and(suggests_direct);
        self.show_in_workflows(Shown::App(id), cx);
        self.change_flows(
            |flows| {
                flows.part = part;
                flows.allowed = known.unwrap_or_default();
                flows.reads_on_request = is_direct;
            },
            cx,
        );
    }

    fn toggle_action(&mut self, key: ActionKey, cx: &mut Context<Self>) {
        self.change_flows(
            |flows| {
                let is_chosen = |known: &ActionKey| (*known == key) != flows.allowed.contains(known);
                flows.allowed = ActionKey::ALL.iter().copied().filter(is_chosen).collect();
            },
            cx,
        );
    }

    fn permit_app(&mut self, target: &AppGrant, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flows) = self.desk.as_ref().map(|desk| &desk.flows) else { return };
        let (allowed, reads_on_request) = (flows.allowed.clone(), flows.is_direct());
        if allowed.is_empty() {
            self.notice = Some(Notice::new(Tone::Attention, "Pilih paling sedikit satu aksi."));
            cx.notify();
            return;
        }
        let new = NewGrant {
            id: target.id.clone(),
            version: target.version,
            name: target.name.clone(),
            allowed,
            reads_on_request,
            is_for_replies: false,
        };
        self.permit(new, window, cx);
    }

    pub(crate) fn permit(&mut self, new: NewGrant, window: &mut Window, cx: &mut Context<Self>) {
        if self.needs_pin() {
            self.open_browser(Goal::Grant(new), window, cx);
            return;
        }
        let work = move |feed: &Feed| {
            let proof = confirm(feed, new.act(), new.why())?;
            grant(feed, &new, proof)
        };
        let then = |shell: &mut Self, result: Said, _: &mut Window, _: &mut Context<Self>| {
            // Sesudah izin pertama yang tampil pekerjaannya, jadi dimulai dari nama aplikasi dan pilihan bagiannya.
            if result.is_ok() {
                shell.scroll.to_top();
            }
            shell.notice = said(result);
        };
        self.run("Menunggu verifikasi…", work, then, window, cx);
    }

    fn forbid_app(&mut self, target: &AppGrant, window: &mut Window, cx: &mut Context<Self>) {
        let (id, version) = (target.id.clone(), target.version);
        let work = move |app: &AppService| app.disable_target(&id, version);
        self.act("Mencabut izin…", work, |_, (), _, _| {}, window, cx);
    }
}

// Rencana dari model

impl Shell {
    /// Proyek yang sedang dilihat, atau yang pertama.
    pub(crate) fn current_project(&self) -> Option<String> {
        let board = self.board()?;
        board.view.project_id.clone().or_else(|| Some(board.projects.first()?.id.clone()))
    }

    /// Membaca aplikasinya sekali dan menyiapkan tugas. Model baru dipanggil saat tugasnya dijalankan.
    fn plan_app(&mut self, target_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(goal) = self.desk.as_ref().map(|desk| desk.flows.goal.read(cx).text().to_owned()) else {
            return;
        };
        if goal.trim().is_empty() {
            self.notice = Some(Notice::new(Tone::Attention, "Tulis tujuannya dulu."));
            cx.notify();
            return;
        }
        let Some(project) = self.current_project() else { return };
        let opened = self.snapshot().and_then(|snapshot| snapshot.opened.as_ref());
        let agent = opened.and_then(|opened| opened.office.agents.iter().find(|agent| agent.is_active));
        let agent = agent.map(|agent| agent.id.clone());
        let (key, shown) = (new_id(), project.clone());
        let work = async move |feed: Arc<Feed>| {
            let request = PlanRequest {
                target_id: &target_id,
                project_id: &project,
                agent_id: agent.as_deref(),
                goal: &goal,
            };
            feed.app.plan_with_model(&request, &key).await
        };
        let then =
            |shell: &mut Self, task: Result<_, AppError>, window: &mut Window, cx: &mut Context<Self>| {
                match task {
                    Ok(task) => {
                        if let Some(desk) = &shell.desk {
                            desk.flows.goal.update(cx, |field, cx| field.clear(window, cx));
                        }
                        shell.open_task(shown, task, window, cx);
                    }
                    Err(error) => shell.note(&error),
                }
            };
        self.run_async("Membaca aplikasi…", work, then, window, cx);
    }

    /// Menyimpan jawaban model sebagai workflow yang belum aktif, lalu memperlihatkannya untuk ditinjau.
    pub(crate) fn accept_plan(&mut self, run_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let work = move |app: &AppService| app.accept_plan(&run_id);
        let then = |shell: &mut Self, id: String, window: &mut Window, cx: &mut Context<Self>| {
            shell.open_workflow(id, window, cx);
        };
        self.act("Memeriksa usulan…", work, then, window, cx);
    }

    /// Dari halaman lain. Langkah yang sedang disusun tidak dibuang.
    pub(crate) fn open_workflow(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.turn_to(Page::Workflows, window, cx);
        self.show_workflow(id, window, cx);
    }
}

// Workflow dan run

fn read(version: Option<&WorkflowVersion>) -> Option<Definition> {
    Definition::read(&version?.definition).ok()
}

/// Satu kolom untuk tiap pertanyaan versi yang aktif, diisi dengan `written` selama jumlahnya masih cocok.
pub(crate) fn answers_for(
    workflow: &Workflow,
    written: &[String],
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<(String, Entity<TextField>)> {
    let active = read(workflow.active.as_ref());
    let asks: Vec<_> = active
        .iter()
        .flat_map(|active| active.asks().map(move |ask| (active, ask)))
        .map(|(active, (number, question, is_long))| {
            let is_typed = active.steps[number - 1].action.is_on_screen();
            (question.to_owned(), is_long, if is_typed { TYPED_CHARS } else { VALUE_CHARS })
        })
        .collect();
    let written = if written.len() == asks.len() { written } else { &[] };
    let answers = ANSWERS.iter().zip(asks).enumerate().map(|(index, (id, (question, is_long, most)))| {
        let label = SharedString::from(spelled(&question).into_owned());
        let kind = if is_long { Kind::Lines } else { Kind::Text };
        let rows = if is_long { 4 } else { 1 };
        let field = cx.new(|cx| TextField::new(id, kind, label, "Jawaban", most, cx).rows(rows).roomy());
        if let Some(text) = written.get(index) {
            field.update(cx, |field, cx| field.set_text(text, window, cx));
        }
        (question, field)
    });
    answers.collect()
}

impl Shell {
    pub(crate) fn find_workflow(&self, id: &str) -> Option<&Workflow> {
        self.board()?.workflows.iter().find(|workflow| workflow.id == id)
    }

    pub(crate) fn show_workflow(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let workflow = self.find_workflow(&id).cloned();
        let answers = workflow.map(|workflow| answers_for(&workflow, &[], window, cx)).unwrap_or_default();
        self.show_in_workflows(Shown::Workflow(id), cx);
        self.change_flows(|flows| flows.answers = answers, cx);
    }

    fn name_workflow(&mut self, cx: &mut Context<Self>) {
        if self.show_in_workflows(Shown::Guide, cx) {
            self.change_flows(|flows| flows.is_naming = true, cx);
        }
    }

    /// Dari kartu pilihannya. Kolom namanya ada di daftar kiri, jadi langsung difokus.
    pub(crate) fn start_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.name_workflow(cx);
        if let Some(name) =
            self.desk.as_ref().filter(|desk| desk.flows.is_naming).map(|desk| &desk.flows.name)
        {
            name.focus_handle(cx).focus(window, cx);
            self.scroll.follow_focus();
        }
    }

    fn create_workflow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(project), Some(desk)) = (self.current_project(), &self.desk) else { return };
        let (name, key) = (desk.flows.name.read(cx).text().to_owned(), new_id());
        let work = move |app: &AppService| app.create_workflow(&project, &name, &key);
        let then = |shell: &mut Self, id: String, window: &mut Window, cx: &mut Context<Self>| {
            if let Some(desk) = &shell.desk {
                desk.flows.name.update(cx, |field, cx| field.clear(window, cx));
            }
            shell.show_workflow(id.clone(), window, cx);
            shell.compose(&id, cx);
        };
        self.act("Membuat workflow…", work, then, window, cx);
    }

    /// Membuka penyusun dengan langkah versi terbaru.
    fn compose(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(workflow) = self.find_workflow(id) else { return };
        let (id, version, latest) = (workflow.id.clone(), workflow.version, read(workflow.latest.as_ref()));
        let agents = self.opened().into_iter().flat_map(|opened| &opened.office.agents);
        let reporter = agents.filter(|agent| agent.is_active).map(|agent| agent.id.clone()).next();
        let builder = Builder::new(id, version, latest, reporter, cx);
        self.change_flows(|flows| flows.builder = Some(builder), cx);
        self.scroll.to_top();
    }

    fn activate(&mut self, workflow: &Workflow, window: &mut Window, cx: &mut Context<Self>) {
        let Some(latest) = &workflow.latest else { return };
        let (id, version, latest) = (workflow.id.clone(), workflow.version, latest.id.clone());
        let shown = id.clone();
        let then = |shell: &mut Self, (), window: &mut Window, cx: &mut Context<Self>| {
            shell.show_workflow(shown, window, cx);
        };
        let work = move |app: &AppService| app.activate_workflow(&id, version, &latest);
        self.act("Mengaktifkan…", work, then, window, cx);
    }

    fn archive_workflow(&mut self, workflow: &Workflow, window: &mut Window, cx: &mut Context<Self>) {
        let (id, version) = (workflow.id.clone(), workflow.version);
        if self.is_sure(&id, cx) {
            let work = move |app: &AppService| app.set_workflow_state(&id, version, WorkflowState::Archived);
            let then = |shell: &mut Self, (), _: &mut Window, cx: &mut Context<Self>| {
                shell.show_in_workflows(Shown::Guide, cx);
            };
            self.act("Mengarsipkan…", work, then, window, cx);
        }
    }

    /// Mengajukan run dari versi yang aktif. Belum ada yang dijalankan sampai rencananya disetujui.
    fn request_flow(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = &self.desk else { return };
        let answers = desk.flows.answered(cx);
        if answers.iter().any(String::is_empty) {
            self.notice = Some(Notice::new(Tone::Attention, "Jawab semua pertanyaannya dulu."));
            cx.notify();
            return;
        }
        let excess = desk.flows.answers.iter().map(|(_, field)| field.read(cx).excess()).max().unwrap_or(0);
        if excess > 0 {
            let text = format!(
                "Jawabannya {} karakter lebih panjang dari batasnya. Persingkat dulu.",
                text::count(excess)
            );
            self.notice = Some(Notice::new(Tone::Attention, text));
            cx.notify();
            return;
        }
        let key = new_id();
        let work = move |app: &AppService| app.request_flow(&id, &answers, &key);
        self.act("Mengajukan…", work, Self::show_requested, window, cx);
    }

    fn repeat_flow(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let key = new_id();
        let work = move |app: &AppService| app.repeat_flow(&id, &key);
        self.act("Mengajukan…", work, Self::show_requested, window, cx);
    }

    /// Mengajukan langkah yang belum selesai dari run yang berhenti.
    fn resume_flow(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let key = new_id();
        let work = move |app: &AppService| app.resume_flow(&id, &key);
        self.act("Mengajukan…", work, Self::show_requested, window, cx);
    }

    fn show_requested(&mut self, id: String, _: &mut Window, cx: &mut Context<Self>) {
        self.show_in_workflows(Shown::Flow(id), cx);
    }

    fn cancel_flow(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.act("Membatalkan…", move |app| app.cancel_flow(&id), |_, (), _, _| {}, window, cx);
    }

    fn resolve_flow(&mut self, id: String, happened: bool, window: &mut Window, cx: &mut Context<Self>) {
        let work = move |app: &AppService| app.resolve_flow(&id, happened);
        self.act("Menyimpan…", work, |_, (), _, _| {}, window, cx);
    }
}

// Gambar

impl Shell {
    pub(crate) fn workflows_page(
        &self,
        snapshot: &Snapshot,
        opened: &OpenedWorkspace,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (Some(desk), board) = (&self.desk, &*opened.board) else {
            return self.scroll.body().into_any_element();
        };
        let flows = &desk.flows;
        if let Some(consent) = &flows.consent {
            return theme::solidly(|| self.consent_page(consent, cx));
        }
        if let Some(asking) = &flows.control.asking {
            return theme::solidly(|| self.control_page(asking, cx));
        }
        if let Some(asking) = &flows.vigils.asking {
            return theme::solidly(|| self.vigil_page(asking, cx));
        }
        if let Some(asking) = &flows.mission.asking {
            return theme::solidly(|| self.mission_page(asking, cx));
        }
        let runs_apps = self.offers(Part::Apps);
        let is_choosing = flows.shown == Shown::Guide && flows.builder.is_none() && flows.planning.is_none();
        // Di uji coba halaman ini hanya berisi jadwal, dan dibuka dari Tugas.
        let back = if !runs_apps {
            Some(button(
                "ke-tugas",
                "Kembali ke Tugas",
                Look::Secondary,
                true,
                cx.listener(|shell, _, window, cx| shell.turn_to(Page::Tasks, window, cx)),
            ))
        } else if !is_choosing {
            Some(button(
                "semua-pekerjaan",
                "Semua pilihan",
                Look::Secondary,
                true,
                cx.listener(|shell, _, _, cx| _ = shell.show_in_workflows(Shown::Guide, cx)),
            ))
        } else {
            None
        };
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w(px(280.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(title("judul", if runs_apps { "Otomasi" } else { "Jadwal" }))
                    .when(runs_apps && is_choosing, |head| {
                        head.child(muted(
                            "judul-bantuan",
                            "Pilih yang ingin Anda kerjakan di aplikasi atau layanan lain.",
                        ))
                    }),
            )
            .children(back);
        let main = match (&flows.builder, &flows.shown) {
            (Some(builder), _) => self.builder_panel(builder, board, cx),
            _ if let Some(planning) = &flows.planning => self.planning_panel(planning, board, cx),
            (None, Shown::Found(found)) => self.found_panel(found, board, cx),
            (None, Shown::App(id)) => match board.targets.iter().find(|target| target.id == *id) {
                Some(target) => self.app_panel(flows, board, target, cx),
                None => self.start_panel(board, cx),
            },
            (None, Shown::Workflow(id)) => match board.workflows.iter().find(|known| known.id == *id) {
                Some(workflow) => self.workflow_panel(flows, board, workflow, cx),
                None => self.start_panel(board, cx),
            },
            (None, Shown::Schedule(id)) => match board.schedules.iter().find(|known| known.id == *id) {
                Some(schedule) => self.schedule_panel(schedule, board, cx),
                None => self.start_panel(board, cx),
            },
            (None, Shown::Flow(id)) => match board.flows.iter().find(|flow| flow.id == *id) {
                Some(flow) => self.flow_panel(board, flow, cx),
                None => self.start_panel(board, cx),
            },
            (None, Shown::Control(id)) => match board.controls.iter().find(|run| run.run_id == *id) {
                Some(run) => self.control_panel(flows, run, cx),
                None => self.start_panel(board, cx),
            },
            (None, Shown::Vigil(id)) => match board.vigils.iter().find(|vigil| vigil.id == *id) {
                Some(vigil) => self.vigil_panel(vigil, cx),
                None => self.start_panel(board, cx),
            },
            (None, Shown::NewMission) => self.mission_form(flows, board, cx),
            (None, Shown::Mission(id)) => match board.missions.iter().find(|run| run.run_id == *id) {
                Some(run) => self.mission_panel(flows, run, cx),
                None => self.start_panel(board, cx),
            },
            (None, Shown::Guide) => self.start_panel(board, cx),
        };
        let readiness = snapshot.automation.readiness;
        self.scroll
            .body()
            .flex()
            .flex_col()
            .gap_4()
            .child(head)
            .when(runs_apps && snapshot.automation.is_stopped, |page| page.child(self.stopped_panel(cx)))
            .when(runs_apps && !readiness.controls, |page| page.child(self.permission_panel(cx)))
            .when(runs_apps && readiness.controls && !readiness.input, |page| {
                page.child(panel().px_4().py_3().child(line("tanpa-masukan", NO_INPUT)))
            })
            .when(runs_apps && !readiness.screen && needs_screen(board), |page| {
                page.child(self.screen_permission_panel(cx))
            })
            .when(runs_apps && readiness.screen && readiness.reader != Reader::Works, |page| {
                page.child(self.reader_panel(readiness.reader, cx))
            })
            .child(columns_content_first(self.width, self.workflows_side(flows, board, cx), main))
            .into_any_element()
    }

    /// Sebelum ada yang dipilih, dan bila yang dipilih sudah tidak ada.
    fn start_panel(&self, board: &Board, cx: &mut Context<Self>) -> Div {
        if self.offers(Part::Apps) { self.job_choices(board, cx) } else { schedule_guide() }
    }

    fn stopped_panel(&self, cx: &mut Context<Self>) -> Div {
        let is_called_off = self.snapshot().is_none_or(|snapshot| snapshot.automation.is_called_off);
        let why = if is_called_off {
            "Otomasi dihentikan. Selama berhenti, tidak ada run yang bisa diajukan atau disetujui, dan jadwal tidak \
             mengajukan apa pun."
        } else {
            "Otomasi berhenti sementara, karena COSMUS baru dibuka atau baru terkunci. Run yang menunggu tetap \
             tersimpan. Setelah Anda mengizinkannya berjalan, persetujuannya diminta lagi dan aplikasinya diperiksa ulang."
        };
        let row = panel()
            .px_4()
            .py_3()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(div().flex_1().min_w(px(280.)).child(line("berhenti", why)));
        if !self.may(Ability::ReleaseStop) {
            return row;
        }
        row.child(button(
            "lepas-otomasi",
            self.busy.unwrap_or("Aktifkan otomasi"),
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.release_automation(window, cx)),
        ))
    }

    /// Langkah lewat layar baru bisa diandalkan setelah pengenal tulisannya lolos pemeriksaan.
    fn reader_panel(&self, reader: Reader, cx: &mut Context<Self>) -> Div {
        let is_broken = matches!(reader, Reader::Broken | Reader::ReadsOnly);
        let text = match reader {
            Reader::ReadsOnly => {
                "Agen tetap bisa membaca aplikasi, dengan pembaca layar cadangan yang kurang teliti. Menekan dan \
                 mengetik lewat layar menunggu pembaca utama milik macOS. Biasanya ini terjadi karena ruang disk hampir \
                 penuh. Kosongkan ruangnya, lalu buka ulang COSMUS."
            }
            Reader::Broken => {
                "Pembaca layar milik macOS tidak lolos pemeriksaan, jadi langkah lewat layar belum bisa dipakai. COSMUS \
                 mencobanya lagi sendiri. Bila tetap begini, kosongkan ruang disk, lalu buka ulang COSMUS."
            }
            _ => {
                "COSMUS sedang memeriksa pembaca layar milik macOS. Yang pertama bisa memakan waktu beberapa menit. \
                 Langkah yang tidak lewat layar sudah bisa dipakai."
            }
        };
        let again = button(
            "periksa-pembaca",
            "Periksa sekarang",
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(|shell, _, _, cx| {
                shell.feed.app.check_reader_again();
                cx.notify();
            }),
        );
        panel()
            .px_4()
            .py_3()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(div().flex_1().min_w(px(280.)).child(line("pembaca-layar", text)))
            .when(is_broken, |row| row.child(again))
    }

    fn screen_permission_panel(&self, cx: &mut Context<Self>) -> Div {
        let text = "COSMUS belum mendapat izin Perekaman Layar, jadi aplikasi yang tidak menyebutkan kontrolnya belum \
                    bisa dibaca. Berikan di Pengaturan Sistem, bagian Privasi & Keamanan, lalu Perekaman Layar. macOS \
                    bisa meminta COSMUS dibuka ulang sesudahnya.";
        let request = button(
            "minta-izin-layar",
            "Minta izin",
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.request_screen_permission(window, cx)),
        );
        panel()
            .px_4()
            .py_3()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(div().flex_1().min_w(px(280.)).child(line("tanpa-izin-layar", text)))
            .when(self.may(Ability::Automate), |row| row.child(request))
    }

    fn permission_panel(&self, cx: &mut Context<Self>) -> Div {
        let text = "COSMUS belum mendapat izin Aksesibilitas, jadi tidak bisa membaca atau mengisi aplikasi lain. \
                    Berikan di Pengaturan Sistem, bagian Privasi & Keamanan, lalu Aksesibilitas. Izin ini bisa \
                    dicabut di sana kapan saja.";
        let row = panel().px_4().py_3().flex().flex_wrap().items_center().gap_3();
        let row = row.child(div().flex_1().min_w(px(280.)).child(line("tanpa-izin", text)));
        if !self.may(Ability::Automate) {
            return row;
        }
        row.child(button(
            "minta-izin",
            "Minta izin",
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.request_permission(window, cx)),
        ))
    }

    fn workflows_side(&self, flows: &FlowDesk, board: &Board, cx: &mut Context<Self>) -> Div {
        // Selama ada yang disusun, pindah pilihan akan membuang yang sudah ditulis.
        // Selama langkah disusun, pindah tetap bisa. Yang belum disimpan ditanyakan dulu.
        let is_ready = self.busy.is_none() && flows.planning.is_none();
        if !self.offers(Part::Apps) {
            return self.schedule_list(board, &flows.shown, is_ready, cx);
        }
        let may_change = self.may(Ability::Automate);
        let workflows = board.workflows.iter().enumerate().map(|(index, workflow)| {
            let (id, state) = (workflow.id.clone(), state_of(workflow));
            let name = spelled(&workflow.title).into_owned();
            choice_row(
                format!("workflow-{index}"),
                format!("{name}, {}", state.text),
                flows.shown == Shown::Workflow(workflow.id.clone()),
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.show_workflow(id.clone(), window, cx)),
            )
            .child(div().truncate().child(name))
            .child(chip("keadaan", &state))
        });
        let workflows: Vec<_> = workflows.collect();
        let targets = board.targets.iter().enumerate().map(|(index, target)| {
            let (id, state) = (target.id.clone(), grant_state(target));
            let name = spelled(&target.name).into_owned();
            choice_row(
                format!("aplikasi-{index}"),
                format!("{name}, {}", state.text),
                flows.shown == Shown::App(target.id.clone()),
                is_ready,
                cx.listener(move |shell, _, _, cx| shell.show_app(id.clone(), cx)),
            )
            .child(div().truncate().child(name))
            .child(chip("keadaan", &state))
        });
        let targets: Vec<_> = targets.collect();
        let runs = board.flows.iter().enumerate().map(|(index, flow)| {
            let (id, state) = (flow.id.clone(), text::flow_status(flow.status));
            let (name, at) = (spelled(&flow.title).into_owned(), text::when(flow.created_at_ms));
            choice_row(
                format!("run-{index}"),
                format!("{name}, {}, {at}", state.text),
                flows.shown == Shown::Flow(flow.id.clone()),
                is_ready,
                cx.listener(move |shell, _, _, cx| _ = shell.show_in_workflows(Shown::Flow(id.clone()), cx)),
            )
            .child(div().truncate().child(name))
            .child(chip("keadaan", &state))
            .child(muted("waktu", at).text_size(px(13.)))
        });
        let runs: Vec<_> = runs.collect();
        let list = |id, label| div().flex().flex_col().gap_2().child(muted(id, label));
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                list("workflow-label", "Workflow")
                    .when(workflows.is_empty(), |list| {
                        list.child(line("tanpa-workflow", "Belum ada workflow."))
                    })
                    .children(workflows)
                    .when(may_change, |list| list.child(self.new_workflow(flows, board, is_ready, cx))),
            )
            .child(self.schedule_list(board, &flows.shown, is_ready && flows.builder.is_none(), cx))
            .child(
                list("aplikasi-label", "Aplikasi")
                    .when(targets.is_empty(), |list| {
                        list.child(line("tanpa-aplikasi", "Belum ada aplikasi yang terdaftar."))
                    })
                    .children(targets)
                    .when(may_change, |list| {
                        list.child(button(
                            "cari-aplikasi",
                            "Tambah aplikasi",
                            Look::Secondary,
                            is_ready,
                            cx.listener(|shell, _, window, cx| shell.find_apps(window, cx)),
                        ))
                    }),
            )
            .children(self.control_list(board, &flows.shown, is_ready, cx))
            .children(self.vigil_list(board, &flows.shown, is_ready, cx))
            .children(self.mission_list(board, &flows.shown, is_ready, cx))
            .when(!runs.is_empty(), |side| side.child(list("run-label", "Riwayat run").children(runs)))
    }

    fn new_workflow(&self, flows: &FlowDesk, board: &Board, is_ready: bool, cx: &mut Context<Self>) -> Div {
        if board.projects.is_empty() {
            return muted("tanpa-proyek", "Buat proyek di Tugas dulu. Workflow selalu milik sebuah proyek.");
        }
        let column = div().flex().flex_col().gap_2();
        if !flows.is_naming {
            return column.child(button(
                "workflow-baru",
                "Workflow baru",
                Look::Secondary,
                is_ready,
                cx.listener(|shell, _, _, cx| shell.name_workflow(cx)),
            ));
        }
        column.child(flows.name.clone()).child(button(
            "buat-workflow",
            "Buat workflow",
            Look::Primary,
            is_ready,
            cx.listener(|shell, _, window, cx| shell.create_workflow(window, cx)),
        ))
    }

    // Panel aplikasi

    fn found_panel(&self, found: &[FoundApp], board: &Board, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let rows = found.iter().enumerate().map(|(index, found)| {
            let known =
                board.targets.iter().find(|target| target.app == found.app).map(|known| known.id.clone());
            let (id, name) = (found.app.id.clone(), spelled(&found.name).into_owned());
            let label = if known.is_some() { "Lihat" } else { "Daftarkan" };
            let about = format!("{} · {}", found.app.id, text::signer(&found.app.signer));
            div()
                .id(("ditemukan", index))
                .role(Role::Group)
                .aria_label(name.clone())
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(220.))
                        .child(line("nama", name.clone()))
                        .child(muted("asal", about)),
                )
                .child(
                    button(
                        format!("daftarkan-{index}"),
                        label,
                        Look::Secondary,
                        is_ready,
                        cx.listener(move |shell, _, window, cx| match &known {
                            Some(known) => shell.show_app(known.clone(), cx),
                            None => shell.register_app(id.clone(), window, cx),
                        }),
                    )
                    .aria_label(format!("{label} {name}")),
                )
        });
        let rows: Vec<_> = rows.collect();
        section("ditemukan-judul", "Aplikasi yang sedang berjalan")
            .child(muted(
                "ditemukan-bantuan",
                "Nama aplikasi bisa ditiru, jadi cocokkan identitas dan penanda tangannya. Terminal, pengelola \
                 password, pengaturan sistem, pengelola file, dan aplikasi yang tidak bertanda tangan resmi tidak \
                 ditawarkan. Buka dulu aplikasinya bila belum ada di sini.",
            ))
            .when(rows.is_empty(), |list| list.child(line("tidak-ada", "Tidak ada aplikasi yang bisa didaftarkan.")))
            .children(rows)
    }

    fn app_panel(&self, flows: &FlowDesk, board: &Board, target: &AppGrant, cx: &mut Context<Self>) -> Div {
        let (offered, may_change) = (offered(target), self.may(Ability::Automate));
        let is_ready = self.busy.is_none() && may_change;
        let shown = |key: &ActionKey| {
            if may_change { flows.allowed.contains(key) } else { target.allowed.contains(key) }
        };
        let mut toggle = |key: ActionKey| {
            let is_chosen = shown(&key);
            button(
                format!("aksi-{}", key.as_str()),
                text::action_key(key),
                if is_chosen { Look::Chosen } else { Look::Secondary },
                is_ready,
                cx.listener(move |shell, _, _, cx| shell.toggle_action(key, cx)),
            )
            .role(Role::CheckBox)
            .aria_toggled(is_chosen.into())
        };
        let (reading, changing): (Vec<_>, Vec<_>) = offered.iter().copied().partition(|key| only_reads(*key));
        let reading: Vec<_> = reading.into_iter().map(&mut toggle).collect();
        let changing: Vec<_> = changing.into_iter().map(&mut toggle).collect();
        let row = |id, label| div().id(id).role(Role::Group).aria_label(label).flex().flex_wrap().gap_2();
        let is_talk = talk_app(&target.name).is_some();
        // Tugas yang sedang dibuka menunggu aplikasi ini.
        let back = (target.is_enabled && self.lack(board).is_some()).then(|| {
            button(
                "kembali-ke-tugas",
                "Kembali ke tugas yang menunggu",
                Look::Secondary,
                true,
                cx.listener(|shell, _, window, cx| shell.turn_to(Page::Tasks, window, cx)),
            )
        });
        let can_read = flows.allowed.iter().copied().any(only_reads);
        let is_direct = if may_change { flows.is_direct() } else { target.reads_on_request };
        let is_changed = !target.is_enabled
            || flows.allowed != target.allowed
            || flows.is_direct() != target.reads_on_request;
        let direct = self.offers(Part::Telegram).then(|| {
            button(
                "langsung-baca",
                "Langsung baca saat saya minta",
                if is_direct { Look::Chosen } else { Look::Secondary },
                is_ready && can_read,
                cx.listener(|shell, _, _, cx| {
                    shell.change_flows(|flows| flows.reads_on_request = !flows.reads_on_request, cx);
                }),
            )
            .role(Role::CheckBox)
            .aria_toggled(is_direct.into())
        });
        let (permitted, forbidden) = (target.clone(), target.clone());
        let permit = button(
            "izinkan-aplikasi",
            self.busy.unwrap_or(if target.is_enabled { "Simpan izin" } else { "Izinkan" }),
            Look::Primary,
            is_ready && is_changed,
            cx.listener(move |shell, _, window, cx| shell.permit_app(&permitted, window, cx)),
        );
        let forbid = button(
            "cabut-aplikasi",
            "Cabut izin",
            Look::Secondary,
            is_ready,
            cx.listener(move |shell, _, window, cx| shell.forbid_app(&forbidden, window, cx)),
        );
        let is_browser = standing(&target.app, false) == Standing::Browser;
        let may_plan = may_change
            && target.is_enabled
            && target.allowed.iter().any(|key| ActionKey::READING.contains(key));
        let parts = parts_of(target, may_change, may_plan);
        let head = self.app_head(flows, target, &parts, chip("aplikasi-izin", &grant_state(target)), cx);
        let page = div().flex().flex_col().gap_4().child(head);
        match flows.part_among(&parts) {
            AppPart::Steer => {
                return page.child(self.control_card(flows, board, target, cx)).children(back.map(alone));
            }
            AppPart::Watch => return page.child(self.vigil_card(flows, board, target, cx)),
            AppPart::Plan => return page.child(self.plan_panel(flows, board, target, cx)),
            AppPart::Permit => {}
        }
        let card = panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(widgets::heading("izin-judul", "Yang boleh dilakukan COSMUS di sini"))
            .child(fact("identitas", "Identitas", widgets::mono("identitas-nilai", &target.app.id)))
            .child(fact("penanda", "Penanda tangan", line("penanda-nilai", text::signer(&target.app.signer))))
            .child(muted(
                "aksi-bantuan",
                if is_browser {
                    "Yang diperlukan untuk membaca sudah dipilihkan. Mengisi dan menekan di browser hanya bisa di dalam \
                     halaman https yang disebut langkahnya, dan AI tidak bisa melakukannya sendiri."
                } else {
                    "Yang diperlukan untuk membaca sudah dipilihkan. Mengubah izin ini membatalkan run yang belum \
                     selesai."
                },
            ))
            .child(line("aksi-baca-label", "Membaca isinya"))
            .child(row("aksi", "Membaca isinya").children(reading))
            .child(muted(
                "aksi-layar-bantuan",
                if is_talk { format!("{ON_SCREEN} {SEEN_TALK}") } else { ON_SCREEN.to_owned() },
            ))
            .children(direct.map(|direct| {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(line("langsung-label", "Bila diminta dari Telegram"))
                    .child(div().flex().child(direct))
                    .child(muted("langsung-bantuan", if is_direct { DIRECT } else { ASKED }))
            }))
            .when(!changing.is_empty(), |panel| {
                panel
                    .child(line("aksi-ubah-label", "Membuka, mengisi, dan menekan"))
                    .child(row("aksi-ubah", "Membuka, mengisi, dan menekan").children(changing))
                    .child(muted(
                        "aksi-ubah-bantuan",
                        "Tidak diperlukan untuk laporan. Setiap ketikan dan klik tetap ditanyakan satu per satu.",
                    ))
            })
            .when(may_change, |panel| {
                panel.child(
                    div().flex().flex_wrap().gap_3().child(permit).when(target.is_enabled, |row| row.child(forbid)).children(back),
                )
            });
        page.child(card)
    }

    fn plan_panel(&self, flows: &FlowDesk, board: &Board, target: &AppGrant, cx: &mut Context<Self>) -> Div {
        let card = panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(widgets::heading("rencana-judul", "Rencanakan dengan AI"));
        if board.projects.is_empty() {
            return card.child(muted("rencana-tanpa-proyek", "Buat proyek di Tugas dulu."));
        }
        let id = target.id.clone();
        card.child(muted(
            "rencana-bantuan",
            "COSMUS membaca aplikasinya sekali, lalu menyiapkan tugas. Model baru dipanggil saat Anda menjalankan tugas \
             itu. Jawabannya hanya usulan yang Anda tinjau, dan setiap perubahan tetap menunggu persetujuan Anda. \
             Pembacaan layar yang pertama bisa memakan waktu sekitar satu menit.",
        ))
        .child(flows.goal.clone())
        .children(self.talk_button("bicara-rencana", &flows.goal, cx))
        .children(self.phrase_button("frasa-rencana", &flows.goal, cx))
        .child(div().flex().child(button(
            "rencanakan",
            self.busy.unwrap_or("Baca aplikasi dan siapkan tugas"),
            Look::Primary,
            self.busy.is_none(),
            cx.listener(move |shell, _, window, cx| shell.plan_app(id.clone(), window, cx)),
        )))
    }

    // Panel workflow

    fn workflow_panel(
        &self,
        flows: &FlowDesk,
        board: &Board,
        workflow: &Workflow,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_ready = self.busy.is_none();
        let may_change = self.may(Ability::Automate);
        let active = read(workflow.active.as_ref());
        let is_asking = self.desk.as_ref().is_some_and(|desk| desk.asking.as_ref() == Some(&workflow.id));
        let edited = workflow.id.clone();
        let archived = workflow.clone();
        let changes = button(
            "ubah-langkah",
            "Ubah langkah",
            Look::Secondary,
            is_ready,
            cx.listener(move |shell, _, _, cx| shell.compose(&edited, cx)),
        );
        let archive = button(
            "arsip-workflow",
            if is_asking { "Ya, arsipkan" } else { "Arsipkan" },
            Look::Plain,
            is_ready,
            cx.listener(move |shell, _, window, cx| shell.archive_workflow(&archived, window, cx)),
        );
        let steps = active.as_ref().map(|active| {
            let rows = active.steps.iter().enumerate();
            rows.map(|(index, step)| step_row(board, index, step)).collect::<Vec<_>>()
        });
        let is_unread = workflow.active.is_some() && active.is_none();
        div().flex().flex_col().gap_4().children(self.proposed(board, workflow, active.as_ref(), cx)).child(
            panel()
                .flex()
                .flex_col()
                .gap_4()
                .child(widgets::heading("workflow-nama", spelled(&workflow.title).into_owned()))
                .child(chip("workflow-keadaan", &state_of(workflow)))
                .when(is_unread, |panel| {
                    let text = "Versi yang aktif tidak bisa dibaca, jadi tidak bisa dijalankan.";
                    panel.child(notice("rusak", &Notice::new(Tone::Danger, text)))
                })
                .when_some(active.as_ref(), |panel, active| {
                    panel.child(chip("workflow-risiko", &text::risk(active.risk())))
                })
                .children(steps.map(step_list))
                .children(active.iter().flat_map(outline))
                .children(active.as_ref().and_then(|active| self.reported(active)))
                .children(active.as_ref().and_then(|active| chat_command(board, workflow, active)))
                .when_some(active.filter(|_| self.may(Ability::RequestRun)), |panel, _| {
                    panel.child(self.request_form(flows, workflow, cx))
                })
                .when(may_change, |panel| {
                    panel.child(div().flex().flex_wrap().gap_3().child(changes).child(archive))
                }),
        )
    }

    /// Yang terjadi sesudah semua langkahnya selesai.
    fn reported(&self, definition: &Definition) -> Option<Div> {
        let report = definition.report.as_ref()?;
        let mut agents = self.opened()?.office.agents.iter();
        let agent = agents.find(|agent| agent.id == report.agent_id && agent.is_active);
        Some(after(agent.map(|agent| agent.name.as_str()), &report.instructions))
    }

    /// Versi terbaru yang belum aktif, dengan bedanya dari versi yang aktif.
    fn proposed(
        &self,
        board: &Board,
        workflow: &Workflow,
        active: Option<&Definition>,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let version = workflow.latest.as_ref()?;
        if workflow.active.as_ref().is_some_and(|active| active.id == version.id) {
            return None;
        }
        let heading = widgets::heading("versi-baru", format!("Versi {} belum aktif", version.number));
        let card = panel().id("versi-usulan").flex().flex_col().gap_4().child(heading);
        let author = match version.author {
            Some(Author::ModelSuggestion) => Some("Usulan model · belum ditinjau"),
            Some(Author::Import) => Some("Dari cadangan atau impor · belum ditinjau"),
            Some(Author::User) => None,
            None => Some("Asalnya tidak dikenal · belum ditinjau"),
        };
        let card = card
            .child(muted(
                "versi-oleh",
                format!("Disimpan {} oleh {}", text::when(version.created_at_ms), spelled(&version.by)),
            ))
            .children(author.map(|author| chip("versi-asal", &Notice::new(Tone::Attention, author))));
        let Some(latest) = read(Some(version)) else {
            let text = "Versi ini tidak bisa dibaca, jadi tidak bisa diaktifkan.";
            return Some(card.child(notice("versi-rusak", &Notice::new(Tone::Danger, text))));
        };
        let rows = latest.changes(active).into_iter().enumerate().map(|(index, (change, step))| {
            let mark = match change {
                Change::Same => Notice::new(Tone::Info, "Tetap"),
                Change::Added => Notice::new(Tone::Good, "Baru"),
                Change::Removed => Notice::new(Tone::Danger, "Dihapus"),
            };
            step_row(board, index, step).child(chip("perubahan", &mark))
        });
        let rows = rows.collect();
        let chosen = workflow.clone();
        let may_change = self.may(Ability::Automate);
        Some(
            card.child(muted(
                "versi-bantuan",
                "Periksa setiap langkah dan nilainya. Mengaktifkan versi ini belum menjalankan apa pun, dan \
                 membatalkan run yang belum selesai.",
            ))
            .child(chip("versi-risiko", &text::risk(latest.risk())))
            .child(step_list(rows))
            .children(outline(&latest))
            .children(self.reported(&latest))
            .when(may_change, |card| {
                card.child(div().flex().child(button(
                    "aktifkan",
                    format!("Aktifkan versi {}", version.number),
                    Look::Primary,
                    self.busy.is_none(),
                    cx.listener(move |shell, _, window, cx| shell.activate(&chosen, window, cx)),
                )))
            }),
        )
    }

    fn request_form(&self, flows: &FlowDesk, workflow: &Workflow, cx: &mut Context<Self>) -> Div {
        let (id, scheduled) = (workflow.id.clone(), workflow.id.clone());
        let is_stopped = self.is_automation_stopped();
        let answers = flows.answers.iter().enumerate().map(|(index, (question, field))| {
            div()
                .id(("jawaban", index))
                .flex()
                .flex_col()
                .gap_1()
                .child(line("pertanyaan", spelled(question).into_owned()))
                .child(field.clone())
        });
        let answers: Vec<_> = answers.collect();
        div()
            .pt_4()
            .border_t_1()
            .border_color(theme::now().border)
            .flex()
            .flex_col()
            .gap_3()
            .children(answers)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(button(
                        "ajukan",
                        self.busy.unwrap_or("Ajukan run"),
                        Look::Primary,
                        self.busy.is_none() && !is_stopped,
                        cx.listener(move |shell, _, window, cx| shell.request_flow(id.clone(), window, cx)),
                    ))
                    .child(button(
                        "jadwalkan-workflow",
                        "Jadwalkan",
                        Look::Secondary,
                        self.busy.is_none(),
                        cx.listener(move |shell, _, window, cx| {
                            shell.schedule_workflow(scheduled.clone(), window, cx);
                        }),
                    )),
            )
            .child(muted(
                "ajukan-bantuan",
                if is_stopped {
                    "Otomasi sedang berhenti. Tekan Aktifkan otomasi dulu di atas."
                } else {
                    "Sesudah diajukan, Anda meninjau rencananya. Belum ada yang dijalankan sebelum itu."
                },
            ))
    }

    // Panel run

    fn flow_panel(&self, board: &Board, flow: &Flow, cx: &mut Context<Self>) -> Div {
        let steps = flow.plan.steps.iter().zip(&flow.steps).enumerate().map(|(index, (step, run))| {
            let app = spelled(&step.target.name).into_owned();
            let mut details = told(&step.action);
            details.extend(origin(step));
            details.extend(waits(step.wait_s));
            let row = row(flow.plan.number(index + 1), text::deed(&step.target.name, &step.action), details);
            row.child(chip("hasil", &text::step_status(run.status)))
                .children(run.read.as_ref().map(|read| outside(&app, read, run.is_cut)))
                .when(run.is_gone, |row| {
                    let text = "Yang terbaca sudah dihapus karena masa simpannya tujuh hari.";
                    row.child(muted("terhapus", text))
                })
        });
        let steps = steps.collect();
        let end = flow.code.as_deref().map(text::flow_end);
        let is_ready = self.busy.is_none();
        let may_request = self.may(Ability::RequestRun);
        let is_unsure = flow.status == FlowStatus::NeedsConfirmation;
        let run = |id: &str| (id.to_owned(), is_ready);
        let (asked, may_ask) = run(&flow.id);
        // Tahap berikutnya yang sudah menunggu jawaban.
        let next = flow.next.as_ref().and_then(|id| board.flows.iter().find(|known| known.id == *id));
        let next = next.filter(|next| is_waiting(next) && self.may(Ability::Approve));
        let actions = div()
            .flex()
            .flex_wrap()
            .gap_3()
            .when(is_waiting(flow) && self.may(Ability::Approve), |row| {
                let step = flow.steps.iter().position(|step| step.status == StepStatus::AwaitingApproval);
                let label = step.map_or("Tinjau rencana".into(), |at| {
                    format!("Tinjau langkah {}", flow.plan.number(at + 1))
                });
                row.child(button(
                    "tinjau",
                    self.busy.map_or(label, Into::into),
                    Look::Primary,
                    may_ask,
                    cx.listener(move |shell, _, window, cx| shell.open_consent(asked.clone(), window, cx)),
                ))
            })
            .when_some(next, |row, next| {
                let (id, is_ready) = run(&next.id);
                row.child(button(
                    "tinjau-lanjutan",
                    format!("Tinjau langkah {}", next.plan.number(1)),
                    Look::Primary,
                    is_ready,
                    cx.listener(move |shell, _, window, cx| shell.open_consent(id.clone(), window, cx)),
                ))
            })
            .when(may_request && !flow.status.is_final(), |row| {
                let (id, is_ready) = run(&flow.id);
                row.child(button(
                    "batalkan-run",
                    "Batalkan",
                    Look::Secondary,
                    is_ready,
                    cx.listener(move |shell, _, window, cx| shell.cancel_flow(id.clone(), window, cx)),
                ))
            })
            .when(may_request && flow.can_resume(), |row| {
                let (id, is_ready) = run(&flow.id);
                let is_ready = is_ready && !self.is_automation_stopped();
                row.child(button(
                    "lanjutkan-run",
                    format!("Lanjutkan dari langkah {}", flow.plan.number(flow.done() + 1)),
                    Look::Primary,
                    is_ready,
                    cx.listener(move |shell, _, window, cx| shell.resume_flow(id.clone(), window, cx)),
                ))
            })
            .when(may_request && flow.status.is_final() && !is_unsure, |row| {
                let (id, is_ready) = run(&flow.id);
                row.child(button(
                    "ajukan-lagi",
                    "Ajukan lagi",
                    Look::Secondary,
                    is_ready,
                    cx.listener(move |shell, _, window, cx| shell.repeat_flow(id.clone(), window, cx)),
                ))
            });
        // Run yang lebih lama bisa sudah tidak ada di riwayat yang tampil.
        let link = |id: &'static str, label: &'static str, run: &Option<String>, cx: &mut Context<Self>| {
            let run = run.clone().filter(|run| board.flows.iter().any(|known| known.id == *run))?;
            Some(button(
                id,
                label,
                Look::Plain,
                is_ready,
                cx.listener(move |shell, _, _, cx| _ = shell.show_in_workflows(Shown::Flow(run.clone()), cx)),
            ))
        };
        let before = link("run-sebelumnya", "Lihat run sebelumnya", &flow.resumed_from, cx);
        let after = link("run-lanjutan", "Lihat lanjutannya", &flow.next, cx);
        let report = flow.report.as_ref().and_then(|id| {
            let project_id =
                board.workflows.iter().find(|known| known.id == flow.workflow_id)?.project_id.clone();
            let id = id.clone();
            Some(button(
                "buka-laporan",
                "Buka laporannya",
                Look::Primary,
                is_ready,
                cx.listener(move |shell, _, window, cx| {
                    shell.open_task(project_id.clone(), id.clone(), window, cx);
                }),
            ))
        });
        let has_link = before.is_some() || after.is_some() || report.is_some();
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(widgets::heading("run-nama", spelled(&flow.title).into_owned()))
            .child(chip("run-status", &text::flow_status(flow.status)))
            .child(muted(
                "run-asal",
                format!(
                    "Versi {} · diajukan {} oleh {}",
                    flow.number,
                    text::when(flow.created_at_ms),
                    text::requester(flow)
                ),
            ))
            .children(progress(board, flow))
            .children(end.filter(|_| !is_unsure).map(|end| line("run-akhir", end)))
            .when(may_request && flow.can_resume(), |panel| {
                panel.child(muted(
                    "lanjutkan-bantuan",
                    "Langkah yang sudah selesai tidak diulang. Sisanya Anda tinjau dan setujui lagi.",
                ))
            })
            .when(is_waiting(flow) && !self.may(Ability::Approve), |panel| {
                let text = "Hanya pemilik, admin, atau peninjau yang bisa menyetujui.";
                panel.child(line("bukan-peninjau", text))
            })
            .when(is_unsure, |panel| panel.child(self.unsure(flow, may_request, cx)))
            .when(!is_unsure, |panel| panel.child(actions))
            .when(has_link, |panel| {
                panel
                    .child(div().flex().flex_wrap().gap_3().children(report).children(before).children(after))
            })
            .child(step_list(steps))
    }

    /// Hanya orang yang bisa memastikan efek yang tidak terbaca COSMUS.
    fn unsure(&self, flow: &Flow, may_answer: bool, cx: &mut Context<Self>) -> Div {
        let steps = flow.plan.steps.iter().zip(&flow.steps);
        let step =
            steps.clone().find(|(_, run)| run.status == StepStatus::NeedsConfirmation).map(|(step, _)| step);
        let text = step.map_or_else(
            || "Periksa aplikasinya sebelum mengajukan lagi.".into(),
            |step| {
                format!(
                    "COSMUS tidak bisa memastikan langkah ini: {}. Buka {} dan periksa. COSMUS tidak akan \
                     mengulanginya sendiri.",
                    text::deed(&step.target.name, &step.action),
                    spelled(&step.target.name)
                )
            },
        );
        let answer = |id: &'static str, label: &'static str, happened: bool, cx: &mut Context<Self>| {
            let run_id = flow.id.clone();
            button(
                id,
                label,
                Look::Secondary,
                self.busy.is_none(),
                cx.listener(move |shell, _, window, cx| {
                    shell.resolve_flow(run_id.clone(), happened, window, cx);
                }),
            )
        };
        let card = div().flex().flex_col().gap_3();
        let card = card.child(notice("perlu-verifikasi", &Notice::new(Tone::Danger, text)));
        if !may_answer {
            return card;
        }
        card.child(
            div()
                .flex()
                .flex_wrap()
                .gap_3()
                .child(answer("sudah-terjadi", "Sudah terjadi", true, cx))
                .child(answer("tidak-terjadi", "Tidak terjadi", false, cx)),
        )
    }
}

/// Yang dibaca sebelum ada yang dipilih di uji coba. Di sana hanya tugas yang bisa dijadwalkan.
fn schedule_guide() -> Div {
    section("panduan", "Cara kerjanya")
        .child(line("panduan-1", "1. Buka sebuah tugas, lalu pilih Jadwalkan untuk mengulangnya."))
        .child(line(
            "panduan-2",
            "2. Setiap kali waktunya tiba, COSMUS membuat tugas baru dengan isi yang sama.",
        ))
        .child(line("panduan-3", "3. Hasilnya menunggu Anda tinjau di Tugas, seperti tugas lain."))
        .child(muted(
            "panduan-batas",
            "Jadwal bekerja di perangkat ini selama COSMUS terbuka dan masa uji coba masih berlaku.",
        ))
}

/// Satu tombol yang tidak melebar mengikuti halamannya.
fn alone(button: widgets::Control) -> Div {
    div().flex().child(button)
}

/// Ada aplikasi yang diizinkan memakai aksi lewat layar.
fn needs_screen(board: &Board) -> bool {
    let is_on_screen = |key: &ActionKey| {
        matches!(
            key,
            ActionKey::ScreenRead
                | ActionKey::ScreenType
                | ActionKey::ScreenPress
                | ActionKey::ScreenDrag
                | ActionKey::ScreenScroll
                | ActionKey::ScreenTour
                | ActionKey::ScreenReply
        )
    };
    board.targets.iter().any(|target| target.is_enabled && target.allowed.iter().any(is_on_screen))
}

fn state_of(workflow: &Workflow) -> Notice {
    match (&workflow.active, &workflow.latest) {
        (Some(active), _) => Notice::new(Tone::Good, format!("Aktif: versi {}", active.number)),
        (None, Some(_)) => Notice::new(Tone::Attention, "Belum ada versi yang aktif"),
        (None, None) => Notice::new(Tone::Info, "Belum punya langkah"),
    }
}

fn grant_state(target: &AppGrant) -> Notice {
    if target.is_enabled {
        Notice::new(Tone::Good, "Diizinkan")
    } else {
        Notice::new(Tone::Info, "Belum diizinkan")
    }
}

/// Teks dari luar COSMUS, berbingkai dengan asalnya supaya tidak menyamar sebagai COSMUS.
pub(crate) fn outside(app: &str, read: &str, is_cut: bool) -> Div {
    let label = if is_cut { format!("Dari {app}, dipotong") } else { format!("Dari {app}") };
    let exact = if read.is_empty() { Cow::Borrowed("(kosong)") } else { spelled(read) };
    div()
        .w_full()
        .p_3()
        .rounded(px(theme::RADIUS_INSET))
        .bg(theme::now().muted)
        .border_1()
        .border_color(theme::now().border)
        .child(muted("asal", label))
        .child(passage("terbaca", exact))
}

/// Laporan yang ditulis dengan teks yang dibaca, dan siapa yang menulisnya.
pub(crate) fn after(agent: Option<&str>, instructions: &str) -> Div {
    let agent = agent.map_or_else(
        || "Sesudah selesai, tugas laporannya menunggu Anda memilih agen, karena agennya sudah tidak bekerja.".into(),
        |agent| format!("Sesudah selesai, yang dibaca dilaporkan oleh {}:", spelled(agent)),
    );
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(line("sesudah-selesai", agent))
        .child(passage("laporan-diminta", spelled(instructions)))
}

pub(crate) fn step_list(rows: Vec<Stateful<Div>>) -> Stateful<Div> {
    div().id("langkah").role(Role::List).aria_label("Langkah").flex().flex_col().gap_3().children(rows)
}

/// Berapa lama kontrolnya ditunggu, bila penyusunnya memilih sendiri.
pub(crate) fn waits(seconds: Option<u16>) -> Option<Div> {
    seconds.map(|seconds| muted("tunggu", format!("Ditunggu sampai {seconds} detik.")))
}

pub(crate) fn row(number: usize, deed: String, details: Vec<Div>) -> Stateful<Div> {
    div()
        .id(("baris-langkah", number))
        .role(Role::ListItem)
        .p_3()
        .rounded(px(theme::RADIUS_INSET))
        .border_1()
        .border_color(theme::now().border)
        .flex()
        .flex_col()
        .gap_2()
        .child(line("kalimat", format!("{number}. {deed}")))
        .children(details)
}

/// Satu langkah dari sebuah definisi, dengan nilai literalnya.
pub(crate) fn step_row(board: &Board, index: usize, step: &StepDraft) -> Stateful<Div> {
    let target = board.targets.iter().find(|target| target.id == step.target_id);
    let app = target.map_or("aplikasi yang tidak terdaftar", |target| target.name.as_str());
    let mut details = match (&step.ask, &step.fill) {
        (Some(question), _) => {
            vec![muted("ditanyakan", format!("Ditanyakan setiap kali: “{}”", spelled(question)))]
        }
        (None, Some(name)) => {
            vec![muted("diisi", format!("Diisi dengan nilai “{}” yang dibaca sebelumnya.", spelled(name)))]
        }
        (None, None) => told(&step.action),
    };
    details.extend(notes(step));
    details.extend(waits(step.wait_s));
    row(index + 1, text::deed(app, &step.action), details)
}

/// Cara mengajukannya dari chat, hanya selama ada chat yang terpasang.
fn chat_command(board: &Board, workflow: &Workflow, active: &Definition) -> Option<Div> {
    board.telegram.bot.as_ref().filter(|bot| bot.chat.is_some())?;
    Some(if active.asks().next().is_some() {
        muted("perintah-chat", "Workflow ini meminta isian, jadi hanya bisa diajukan dari komputer.")
    } else {
        let command = format!("/run {}", workflow.slug);
        fact("perintah-chat", "Dari Telegram", widgets::mono("perintah-chat-nilai", &command))
    })
}
