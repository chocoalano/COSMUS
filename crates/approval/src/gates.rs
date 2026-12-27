//! Dua belas gerbang di docs/06-security.md. Urutannya sama dengan dokumen itu.

use std::time::{Duration, Instant};

use cosmus_domain::{
    automation::{APPROVAL_MS, ActionKey, ApprovalState, Channel, Purpose, RUN_MS, Risk, STEPS_PER_RUN},
    work::{Ability, Role},
};
use thiserror::Error;

use crate::{
    Action, App, Around, Digest, Mark, Plan, Signer, Step, Stroke, is_prohibited, judge_press, looks_same,
    risk::{holds_a_secret, judge_enter, reaches_others},
    standing,
};

/// Izin yang tidak segera dimulai tidak berlaku lagi, karena keadaannya sudah bisa berubah.
const START: Duration = Duration::from_secs(5);
/// Sesudah dimulai: mencari targetnya, memeriksanya lagi, lalu bertindak.
const OPERATION: Duration = Duration::from_secs(10);
/// Tambahan untuk tiap satuan UTF-16 yang diketik. Yang terukur sekitar 4 ms.
const PER_UNIT: Duration = Duration::from_millis(15);
/// Untuk menggulir, menunggu isinya diam, dan membaca satu layar.
const PER_PAGE: Duration = Duration::from_secs(3);
/// Berapa pun panjang masukannya.
const LONGEST: Duration = Duration::from_secs(40);
/// Mencari satu percakapan di daftarnya dan menunggunya terbuka.
const PER_NAME: Duration = Duration::from_secs(8);
/// Menggulir daftarnya untuk satu percakapan yang disebut orangnya sendiri dan belum tampil.
const SEARCH: Duration = Duration::from_secs(35);
/// Batas satu langkah yang membuka beberapa percakapan. Masih muat di waktu kerja satu run.
const LONGEST_TOUR: Duration = Duration::from_secs(240);
/// Batas satu balasan: mencari dan membuka percakapannya, mengetik, memeriksanya lagi, lalu melihat pesannya terkirim.
const LONGEST_REPLY: Duration = Duration::from_secs(95);
/// Selisih letak antara dua pembacaan layar yang tidak berubah.
const JITTER: u32 = 6;

cosmus_domain::keyed! {
    /// Alasan sebuah langkah tidak dijalankan. Katanya disimpan bersama run-nya.
    #[derive(Error)]
    Denied {
        #[error("otomasi dihentikan")]
        Stopped = "stopped",
        #[error("SSO-AUTH belum membenarkan sesi ini")]
        SessionNotFresh = "session_not_fresh",
        #[error("sesi yang menyetujui sudah berganti")]
        SessionChanged = "session_changed",
        #[error("layar atau aplikasi terkunci")]
        DeviceLocked = "device_locked",
        #[error("yang menyetujui tidak lagi berhak")]
        ApproverNotAllowed = "approver_not_allowed",
        #[error("rencananya berubah setelah disetujui")]
        PlanChanged = "plan_changed",
        #[error("langkahnya berubah setelah disetujui")]
        StepChanged = "step_changed",
        #[error("belum ada persetujuan yang cocok")]
        ApprovalRequired = "approval_required",
        #[error("persetujuannya sudah lewat")]
        ApprovalExpired = "approval_expired",
        #[error("kehadiran belum dibuktikan untuk langkah ini")]
        PresenceRequired = "presence_required",
        #[error("izin aplikasinya dimatikan")]
        TargetDisabled = "target_disabled",
        #[error("aplikasinya tidak berjalan atau tidak ditemukan")]
        TargetMissing = "target_missing",
        #[error("lebih dari satu aplikasi yang cocok")]
        TargetAmbiguous = "target_ambiguous",
        #[error("aplikasi atau izinnya berubah")]
        TargetChanged = "target_changed",
        #[error("targetnya bergeser sejak persetujuannya diminta")]
        TargetMoved = "target_moved",
        #[error("targetnya tertutup jendela lain")]
        TargetCovered = "target_covered",
        #[error("aplikasi ini tidak dapat diotomasi")]
        TargetBlocked = "target_blocked",
        #[error("izin Aksesibilitas untuk COSMUS belum diberikan di OS")]
        PermissionMissing = "permission_missing",
        #[error("izin Perekaman Layar untuk COSMUS belum diberikan di OS")]
        ScreenPermissionMissing = "screen_permission_missing",
        #[error("OS tidak bisa membaca tulisan di layar")]
        ScreenUnreadable = "screen_unreadable",
        #[error("kontrol atau jendelanya tidak ditemukan, atau tidak bisa dipakai")]
        ElementMissing = "element_missing",
        #[error("lebih dari satu kontrol yang cocok")]
        ElementAmbiguous = "element_ambiguous",
        #[error("kolom tujuannya tidak bisa dipastikan")]
        FieldUnproven = "field_unproven",
        #[error("kolom pesannya sudah berisi tulisan lain")]
        FieldOccupied = "field_occupied",
        #[error("aplikasinya mengubah tulisan yang diketik")]
        TextAltered = "text_altered",
        #[error("pesannya belum dikirim")]
        NotSent = "not_sent",
        #[error("orangnya sedang memakai mouse atau papan ketik")]
        PersonActive = "person_active",
        #[error("kontrol ini menyimpan rahasia")]
        SecretField = "secret_field",
        #[error("tombol ini di luar cakupan COSMUS")]
        Prohibited = "prohibited",
        #[error("dialog atau formulirnya di luar cakupan COSMUS")]
        ProhibitedHere = "prohibited_here",
        #[error("dampak tombol ini tidak bisa ditentukan")]
        ImpactUnknown = "impact_unknown",
        #[error("berkasnya hilang atau berubah sejak dipilih")]
        FileChanged = "file_changed",
        #[error("run otomasi lain belum selesai")]
        RunActive = "run_active",
        #[error("agen codingnya sudah pergi, permintaannya berakhir, atau sambungannya dicabut")]
        GuestRemoved = "guest_removed",
        #[error("batas 20 langkah atau 10 menit bekerja terlewati")]
        BudgetExceeded = "budget_exceeded",
    }
}

impl Denied {
    /// Kode di `docs/04-api-contract.md`.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Stopped => "AUTOMATION_PAUSED",
            Self::SessionNotFresh => "ONLINE_VERIFICATION_REQUIRED",
            Self::DeviceLocked => "DEVICE_LOCKED",
            Self::ApproverNotAllowed => "FORBIDDEN",
            Self::SessionChanged | Self::ApprovalRequired => "APPROVAL_REQUIRED",
            Self::ApprovalExpired => "APPROVAL_EXPIRED",
            Self::PresenceRequired => "PRESENCE_REQUIRED",
            Self::PlanChanged
            | Self::StepChanged
            | Self::TargetMissing
            | Self::TargetAmbiguous
            | Self::TargetChanged
            | Self::TargetMoved
            | Self::TargetCovered
            | Self::FieldUnproven
            | Self::FieldOccupied
            | Self::TextAltered
            | Self::NotSent
            | Self::PersonActive
            | Self::FileChanged
            | Self::ElementMissing
            | Self::ElementAmbiguous => "TARGET_CHANGED",
            Self::TargetDisabled | Self::PermissionMissing | Self::ScreenPermissionMissing => {
                "PERMISSION_REQUIRED"
            }
            Self::TargetBlocked
            | Self::SecretField
            | Self::Prohibited
            | Self::ProhibitedHere
            | Self::ImpactUnknown => "TARGET_BLOCKED",
            Self::ScreenUnreadable => "RUNTIME_UNAVAILABLE",
            Self::GuestRemoved => "CONTROL_AGENT_GONE",
            Self::RunActive | Self::BudgetExceeded => "INVALID_STATE",
        }
    }
}

/// Yang tercatat di database untuk satu langkah. Isinya belum dipercaya sampai lolos gerbang.
#[derive(Debug, Clone)]
pub struct Case {
    pub run_id: String,
    pub step_run_id: String,
    /// Dimulai dari 1.
    pub ordinal: usize,
    /// Epoch penghentian saat run dibuat.
    pub epoch: i64,
    /// Waktu kerja yang sudah terpakai sebelum `active_since_ms`.
    pub active_ms: i64,
    /// Sejak keputusan terakhir. Menunggu orang tidak dihitung.
    pub active_since_ms: i64,
    pub plan: Plan,
    /// Digest yang disimpan saat run dibuat.
    pub plan_digest: Digest,
    pub step_digest: Digest,
    pub plan_approval: Option<Approval>,
    pub step_approval: Option<Approval>,
    pub grant: Grant,
    /// Orangnya sendiri yang memerintahkannya dari chat yang mengelola tim, untuk aplikasi yang boleh langsung dibaca.
    pub is_ordered: bool,
}

#[derive(Debug, Clone)]
pub struct Approval {
    pub id: String,
    pub state: ApprovalState,
    pub run_id: String,
    /// Kosong untuk persetujuan rencana.
    pub step_run_id: Option<String>,
    pub risk: Risk,
    pub plan_digest: Digest,
    pub scope_digest: Digest,
    pub session_id: String,
    pub epoch: i64,
    pub created_at_ms: i64,
    pub expires_at_ms: i64,
    pub decided: Option<Decided>,
}

#[derive(Debug, Clone)]
pub struct Decided {
    pub principal_id: String,
    pub session_id: String,
    pub channel: Channel,
    /// Pertanyaannya dibuat untuk chat yang sekarang masih boleh mengelola tim. Bukti kehadirannya diberikan pemilik
    /// saat menyalakan izin itu.
    pub is_chat_in_charge: bool,
    pub is_approved: bool,
    pub at_ms: i64,
    pub proof: Option<Proof>,
}

impl Decided {
    fn is_by_chat_in_charge(&self) -> bool {
        self.channel == Channel::Telegram && self.is_chat_in_charge
    }
}

/// Bukti kehadiran yang tersimpan bersama keputusannya.
#[derive(Debug, Clone)]
pub struct Proof {
    pub purpose: Purpose,
    pub subject: String,
    pub principal_id: String,
    pub session_id: String,
    pub verified_at_ms: i64,
    pub expires_at_ms: i64,
}

/// Izin aplikasi menurut database sekarang.
#[derive(Debug, Clone)]
pub struct Grant {
    pub is_enabled: bool,
    pub version: u32,
    pub app: App,
    pub allowed: Vec<ActionKey>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stop {
    pub is_engaged: bool,
    pub epoch: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    /// ESAS membenarkannya paling lama 90 detik lalu.
    pub is_fresh: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lock {
    /// Sesi OS ini yang sedang dipakai orang, dan layarnya tidak terkunci.
    pub is_os_interactive: bool,
    pub is_app_unlocked: bool,
}

/// Aplikasi menurut OS sekarang.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenApp {
    /// Kosong bila tanda tangannya tidak ada atau tidak sah.
    pub signer: Option<Signer>,
    /// Jumlah proses yang berjalan dengan identitas itu.
    pub copies: usize,
    pub is_developer_tool: bool,
}

/// Kontrol menurut OS sekarang. Untuk memfokuskan jendela, ini jendelanya.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeenElement {
    pub matches: usize,
    pub is_secret: bool,
    /// Kontrolnya aktif dan menerima aksi itu.
    pub can_do: bool,
    pub label: Option<String>,
    /// Judul jendelanya.
    pub window: Option<String>,
    /// Hanya untuk tombol. Kosong bila sekitarnya tidak terbaca.
    pub around: Option<Around>,
    /// Hanya untuk yang ditunjuk lewat layar.
    pub spot: Option<Spot>,
    /// Tombol utama jendelanya, yaitu yang ditekan Enter. Hanya diisi untuk langkah yang menekan Enter.
    pub enters: Option<String>,
    /// Situs halaman yang memuatnya, dibaca dari halamannya sendiri.
    pub origin: Option<String>,
}

/// Letak sebuah tulisan di jendelanya, dalam titik layar. Jendela yang dipindahkan utuh tidak mengubahnya.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    pub window: u32,
    pub size: (i32, i32),
    pub at: (i32, i32),
}

impl Spot {
    pub fn is_same_place(self, other: Self) -> bool {
        let is_near = |one: i32, other: i32| one.abs_diff(other) <= JITTER;
        self.window == other.window
            && self.size == other.size
            && is_near(self.at.0, other.at.0)
            && is_near(self.at.1, other.at.1)
    }
}

/// Keadaan yang ditanyakan langsung ke sumbernya, tepat sebelum langkah berjalan. Semua metode wajib, sehingga
/// sumber yang terlupa gagal dikompilasi.
pub trait Live {
    fn now_ms(&self) -> i64;
    fn stop(&self) -> Stop;
    /// Penghentian oleh orangnya: apakah masih berlaku, dan epoch terakhirnya. Aplikasi yang terkunci atau baru dibuka
    /// tidak termasuk.
    fn call(&self) -> Stop;
    fn session(&self) -> Option<Session>;
    fn lock(&self) -> Lock;
    /// Role anggota aktif. Kosong bila ia bukan anggota lagi.
    fn role_of(&self, principal_id: &str) -> Option<Role>;
    fn app(&self, app: &App) -> Option<SeenApp>;
    /// OS mengizinkan COSMUS membaca dan mengendalikan aplikasi lain.
    fn is_permitted(&self) -> bool;
    /// OS mengizinkan COSMUS menangkap jendela aplikasi lain.
    fn can_see_screen(&self) -> bool;
    fn element(&self, action: &Action) -> Option<SeenElement>;
    /// Letak targetnya ketika persetujuan langkah ini diminta. Kosong bila saat itu belum terlihat.
    fn asked_spot(&self) -> Option<Spot>;
    /// Run lain yang sudah dimulai dan belum selesai.
    fn other_runs(&self) -> usize;
    /// Terakhir: memakai persetujuannya dan menandai langkahnya `dispatching` dalam satu transaksi.
    fn consume(&self, scope: &StepScope) -> Result<(), Denied>;
}

/// Langkah yang diizinkan, lengkap dengan aplikasi, kontrol, dan nilainya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepScope {
    pub run_id: String,
    pub step_run_id: String,
    /// `scope_digest` di `docs/03-database.md`.
    pub digest: Digest,
    pub step: Step,
}

/// Izin untuk satu langkah. Field privat dan tanpa `Clone`.
#[derive(Debug)]
#[must_use = "izin yang tidak dipakai berarti langkahnya sudah tercatat dispatching tanpa efek"]
pub struct ApprovedStep {
    scope: StepScope,
    spot: Option<Spot>,
    since: Instant,
}

impl ApprovedStep {
    pub(crate) fn new(scope: StepScope, spot: Option<Spot>) -> Self {
        Self { scope, spot, since: Instant::now() }
    }

    pub fn scope(&self) -> &StepScope {
        &self.scope
    }

    /// Memakai izinnya. Kosong bila sudah terlalu lama menunggu.
    pub fn start(self, now: Instant) -> Option<StartedStep> {
        let is_prompt = now.saturating_duration_since(self.since) < START;
        let until = now + time_for(&self.scope.step.action);
        is_prompt.then_some(StartedStep { scope: self.scope, spot: self.spot, until })
    }
}

/// Langkah yang sedang dikerjakan. Batas waktunya berbeda dari batas untuk memulainya, supaya masukan panjang selesai
/// tanpa memperpanjang umur izin yang belum dipakai.
#[derive(Debug)]
pub struct StartedStep {
    scope: StepScope,
    spot: Option<Spot>,
    until: Instant,
}

impl StartedStep {
    pub const fn scope(&self) -> &StepScope {
        &self.scope
    }

    /// Letak targetnya saat gerbang mengizinkan.
    pub const fn spot(&self) -> Option<Spot> {
        self.spot
    }

    /// Ditanyakan sebelum tiap efek, dan sebelum tiap potongan ketikan.
    pub fn is_current_at(&self, now: Instant) -> bool {
        now < self.until
    }
}

fn time_for(action: &Action) -> Duration {
    if let Action::ScreenTour { names, pages, .. } = action {
        let each = PER_NAME.saturating_add(PER_PAGE.saturating_mul((*pages).into()));
        let all = each.saturating_mul(u32::try_from(names.len()).unwrap_or(u32::MAX));
        let search = if names.len() == 1 { SEARCH } else { Duration::ZERO };
        return OPERATION.saturating_add(search).saturating_add(all).min(LONGEST_TOUR);
    }
    let typing = |value: &str| {
        PER_UNIT.saturating_mul(u32::try_from(value.encode_utf16().count()).unwrap_or(u32::MAX))
    };
    if let Action::ScreenReply { value, .. } = action {
        let around =
            SEARCH.saturating_add(PER_NAME.saturating_mul(2)).saturating_add(PER_PAGE.saturating_mul(3));
        return OPERATION.saturating_add(around).saturating_add(typing(value)).min(LONGEST_REPLY);
    }
    let more = match action {
        Action::ScreenType { value, .. } => typing(value),
        Action::ScreenScroll { pages, .. } => PER_PAGE.saturating_mul((*pages).into()),
        _ => Duration::ZERO,
    };
    OPERATION.saturating_add(more).min(LONGEST)
}

/// Satu-satunya jalan untuk memperoleh [`ApprovedStep`]. Berhenti pada penolakan pertama.
pub fn authorize(case: Case, live: &dyn Live) -> Result<ApprovedStep, Denied> {
    not_stopped(&case, live)?;
    same_fresh_session(&case, live.session())?;
    unlocked(&case, live.lock())?;
    approver_may(&case, live)?;
    plan_unchanged(&case)?;
    let scope = step_unchanged(&case)?;
    let now = live.now_ms();
    approved(&case, &scope, now)?;
    person_present(&case, now)?;
    target_allowed(&case.grant, &scope.step, live)?;
    let spot = element_found(&scope.step.action, live)?;
    within_budget(&case, live)?;
    live.consume(&scope)?;
    Ok(ApprovedStep::new(scope, spot))
}

impl Case {
    fn approvals(&self) -> impl Iterator<Item = &Approval> {
        self.plan_approval.iter().chain(&self.step_approval)
    }

    /// Perintah dari chat hanya berlaku bila seluruh rencananya membaca, atau hanya mengirim satu balasan yang tombolnya
    /// ditekan orangnya. Dihitung di sini lagi, bukan dari database.
    pub fn follows_the_chat(&self) -> bool {
        let reads = |step: &Step| ActionKey::ON_REQUEST.contains(&step.action.key());
        let steps = self.plan.steps.as_slice();
        let is_reply = matches!(steps, [step] if step.action.key() == ActionKey::ScreenReply);
        self.is_ordered && (is_reply || steps.iter().all(reads))
    }
}

/// Gerbang 1. Epoch naik setiap kali otomasi dihentikan atau dilepas, jadi izin lama tidak hidup lagi. Yang
/// diperintahkan dari chat hanya mengikuti penghentian oleh orangnya, karena berjalan juga selagi COSMUS terkunci.
fn not_stopped(case: &Case, live: &dyn Live) -> Result<(), Denied> {
    let (stop, mut epochs) =
        (live.stop(), case.approvals().map(|approval| approval.epoch).chain([case.epoch]));
    let is_running = if case.follows_the_chat() {
        let call = live.call();
        !call.is_engaged && epochs.all(|epoch| (call.epoch..=stop.epoch).contains(&epoch))
    } else {
        !stop.is_engaged && epochs.all(|epoch| epoch == stop.epoch)
    };
    ensure(is_running, Denied::Stopped)
}

/// Gerbang 2.
fn same_fresh_session(case: &Case, session: Option<Session>) -> Result<(), Denied> {
    let session = session.filter(|session| session.is_fresh).ok_or(Denied::SessionNotFresh)?;
    let is_same = case.approvals().all(|approval| {
        approval.session_id == session.id
            && approval.decided.as_ref().is_none_or(|decided| decided.session_id == session.id)
    });
    ensure(is_same, Denied::SessionChanged)
}

/// Gerbang 3. Komputernya sendiri tidak pernah boleh terkunci.
fn unlocked(case: &Case, lock: Lock) -> Result<(), Denied> {
    let is_open = lock.is_app_unlocked || case.follows_the_chat();
    ensure(lock.is_os_interactive && is_open, Denied::DeviceLocked)
}

/// Gerbang 4.
fn approver_may(case: &Case, live: &dyn Live) -> Result<(), Denied> {
    let may = |decided: &Decided| {
        live.role_of(&decided.principal_id).is_some_and(|role| role.can(Ability::Approve))
    };
    ensure(
        case.approvals().filter_map(|approval| approval.decided.as_ref()).all(may),
        Denied::ApproverNotAllowed,
    )
}

/// Gerbang 5.
fn plan_unchanged(case: &Case) -> Result<(), Denied> {
    let digest = case.plan.digest();
    let is_same = digest == case.plan_digest
        && case.approvals().all(|approval| approval.plan_digest == digest)
        && case.plan_approval.as_ref().is_none_or(|approval| approval.scope_digest == digest);
    ensure(is_same && case.plan.step(case.ordinal).is_some(), Denied::PlanChanged)
}

/// Gerbang 6. Yang dikembalikan disusun dari rencana yang digest-nya baru saja dihitung.
fn step_unchanged(case: &Case) -> Result<StepScope, Denied> {
    let (Some(step), Some(digest)) = (case.plan.step(case.ordinal), case.plan.scope_digest(case.ordinal))
    else {
        return Err(Denied::PlanChanged);
    };
    let is_same = digest == case.step_digest
        && case.step_approval.as_ref().is_none_or(|approval| approval.scope_digest == digest);
    ensure(is_same, Denied::StepChanged)?;
    Ok(StepScope {
        run_id: case.run_id.clone(),
        step_run_id: case.step_run_id.clone(),
        digest,
        step: step.clone(),
    })
}

/// Gerbang 7.
fn approved(case: &Case, scope: &StepScope, now: i64) -> Result<(), Denied> {
    let plan_risk = case.plan.risk();
    let is_plan_approved = case.plan_approval.as_ref().is_some_and(|approval| {
        approval.state == ApprovalState::Consumed
            && approval.step_run_id.is_none()
            && approval.was_given(&case.run_id, plan_risk, plan_risk.is_read_only())
    });
    ensure(is_plan_approved, Denied::ApprovalRequired)?;
    let risk = scope.step.action.risk();
    if risk.is_read_only() {
        return Ok(());
    }
    let approval = case.step_approval.as_ref().ok_or(Denied::ApprovalRequired)?;
    let is_step_approved = approval.state == ApprovalState::Approved
        && approval.step_run_id.as_deref() == Some(&case.step_run_id)
        && approval.was_given(&case.run_id, risk, false);
    ensure(is_step_approved, Denied::ApprovalRequired)?;
    ensure(is_within(approval.created_at_ms, approval.expires_at_ms, now), Denied::ApprovalExpired)
}

impl Approval {
    fn was_given(&self, run_id: &str, risk: Risk, may_be_remote: bool) -> bool {
        let is_given = self.decided.as_ref().is_some_and(|decided| {
            let is_allowed = match decided.channel {
                Channel::Desktop => true,
                Channel::Telegram => may_be_remote || decided.is_chat_in_charge,
            };
            decided.is_approved && is_allowed
        });
        is_given && self.run_id == run_id && self.risk == risk
    }
}

/// Persetujuan dan bukti kehadiran berumur paling lama lima menit, apa pun batas yang tertulis di catatannya.
pub(crate) fn is_within(from: i64, until: i64, now: i64) -> bool {
    from <= now && now < until && now - from <= APPROVAL_MS
}

/// Gerbang 8.
fn person_present(case: &Case, now: i64) -> Result<(), Denied> {
    for approval in case.approvals().filter(|approval| !approval.risk.is_read_only()) {
        let is_step = approval.step_run_id.is_some();
        let (purpose, subject) = if is_step && approval.risk == Risk::ExternalSend {
            (Purpose::ExternalSend, &approval.id)
        } else {
            (Purpose::AutomationRun, &case.run_id)
        };
        // Untuk rencana cukup hadir saat memutuskan. Langkahnya harus dibuktikan masih berlaku sekarang.
        let is_present = approval.decided.as_ref().is_some_and(|decided| {
            // Umur jawabannya tetap sama dengan jawaban di desktop, dan izin chat-nya dibaca ulang barusan.
            if decided.is_by_chat_in_charge() {
                return is_within(approval.created_at_ms, approval.expires_at_ms, decided.at_ms);
            }
            decided.proof.as_ref().is_some_and(|proof| {
                proof.purpose == purpose
                    && proof.subject == *subject
                    && proof.principal_id == decided.principal_id
                    && proof.session_id == decided.session_id
                    && is_within(proof.verified_at_ms, proof.expires_at_ms, decided.at_ms)
                    && (!is_step || is_within(proof.verified_at_ms, proof.expires_at_ms, now))
            })
        });
        ensure(is_present, Denied::PresenceRequired)?;
    }
    Ok(())
}

/// Gerbang 9. Daftar terlarang diperiksa di sini lagi, bukan dari kolom database.
pub(crate) fn target_allowed(grant: &Grant, step: &Step, live: &dyn Live) -> Result<(), Denied> {
    let (app, action) = (&step.target.app, &step.action);
    ensure(grant.is_enabled && grant.allowed.contains(&action.key()), Denied::TargetDisabled)?;
    ensure(grant.version == step.target.grant_version && grant.app == *app, Denied::TargetChanged)?;
    let seen = live.app(app).ok_or(Denied::TargetMissing)?;
    ensure(standing(app, seen.is_developer_tool).lets(action), Denied::TargetBlocked)?;
    ensure(seen.copies <= 1, Denied::TargetAmbiguous)?;
    ensure(seen.copies == 1 || action.opens(), Denied::TargetMissing)?;
    ensure(seen.signer.as_ref() == Some(&app.signer), Denied::TargetChanged)
}

/// Menilai akibat yang ditekan dari yang terlihat di sekitarnya. Gerbang 10 dan pertanyaannya memakai penilaian ini.
pub fn judge(action: &Action, seen: &SeenElement) -> Result<(), Denied> {
    let (label, around) = (seen.label.as_deref(), seen.around.as_ref());
    if action.is_press() {
        judge_press(label, around)?;
    }
    match action {
        Action::Shortcut { .. } => ensure(!label.is_some_and(reaches_others), Denied::ImpactUnknown),
        Action::Key { stroke: Stroke::Enter, .. } => judge_enter(seen.enters.as_deref(), around),
        _ => Ok(()),
    }
}

/// Gerbang 10. Mengembalikan letaknya, supaya pelaksananya bisa memastikan targetnya tidak bergeser lagi.
pub(crate) fn element_found(action: &Action, live: &dyn Live) -> Result<Option<Spot>, Denied> {
    if matches!(action, Action::Launch) {
        return Ok(None);
    }
    ensure(!action.is_on_screen() || live.can_see_screen(), Denied::ScreenPermissionMissing)?;
    // Membaca layar tidak membutuhkan kendali atas aplikasinya.
    let is_only_looking = matches!(action, Action::ScreenRead { .. });
    ensure(is_only_looking || live.is_permitted(), Denied::PermissionMissing)?;
    if matches!(action, Action::OpenFile { .. }) {
        let is_same = live.element(action).is_some_and(|seen| seen.matches == 1 && seen.can_do);
        return ensure(is_same, Denied::FileChanged).map(|()| None);
    }
    // Tidak menunjuk apa pun di layar. Alamatnya bagian dari yang disetujui, dan diperiksa bersama rencananya.
    if matches!(action, Action::OpenUrl { .. }) {
        return Ok(None);
    }
    let seen = live.element(action).ok_or(Denied::ElementMissing)?;
    ensure(seen.matches > 0, Denied::ElementMissing)?;
    ensure(seen.matches == 1, Denied::ElementAmbiguous)?;
    ensure(!seen.is_secret, Denied::SecretField)?;
    ensure(seen.can_do, Denied::ElementMissing)?;
    if let Some(control) = action.control() {
        ensure(control.label.is_none() || control.label == seen.label, Denied::TargetChanged)?;
        ensure(control.origin.is_none() || control.origin == seen.origin, Denied::TargetChanged)?;
    }
    let label = seen.label.as_deref();
    let is_told_a_secret = action.is_on_site() && action.value().is_some();
    ensure(!(is_told_a_secret && label.is_some_and(holds_a_secret)), Denied::SecretField)?;
    let is_click = action.is_press() || action.mark().is_some();
    ensure(!(is_click && label.is_some_and(is_prohibited)), Denied::Prohibited)?;
    let is_same = |mark: &Mark| label.is_some_and(|label| looks_same(label, &mark.text));
    ensure(action.mark().is_none_or(is_same), Denied::TargetChanged)?;
    judge(action, &seen)?;
    if matches!(action, Action::Menu { .. }) {
        let is_same = label.zip(action.label()).is_some_and(|(seen, asked)| looks_same(seen, asked));
        ensure(is_same, Denied::TargetChanged)?;
    }
    let is_in_place =
        |asked: Spot| seen.spot.is_some_and(|now| asked.is_same_place(now)) || !action.has_spot();
    ensure(live.asked_spot().is_none_or(is_in_place), Denied::TargetMoved)?;
    Ok(seen.spot)
}

/// Gerbang 11.
fn within_budget(case: &Case, live: &dyn Live) -> Result<(), Denied> {
    ensure(live.other_runs() == 0, Denied::RunActive)?;
    let lately = live.now_ms() - case.active_since_ms;
    let is_in_time = lately >= 0 && case.active_ms >= 0 && lately.saturating_add(case.active_ms) <= RUN_MS;
    ensure(case.plan.steps.len() <= STEPS_PER_RUN && is_in_time, Denied::BudgetExceeded)
}

pub(crate) fn ensure(is_met: bool, denied: Denied) -> Result<(), Denied> {
    if is_met { Ok(()) } else { Err(denied) }
}
