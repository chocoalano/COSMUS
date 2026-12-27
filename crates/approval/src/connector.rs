//! Connectors: orangnya menyetujui satu tujuan dengan beberapa connector, lalu model memilih alatnya satu per satu. Yang
//! menentukan apakah sebuah panggilan berjalan, ditanyakan, atau ditolak adalah kode di sini, bukan modelnya dan bukan
//! pengakuan servernya. Aturannya di `docs/06-security.md` bagian "Connectors".

use cosmus_domain::{
    address::BaseUrl,
    automation::{GOAL_CHARS, LABEL_CHARS, Purpose},
    connector::{
        ARGUMENT_BYTES, DOORS_PER_MISSION, MISSION_CALLS, MISSION_MINUTES, TOOL_NAME_CHARS, ToolUse,
    },
    is_readable,
    work::{Ability, Role},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::{Consent, Digest, Session, Stop, Weight, canonical};

const MINUTE_MS: i64 = 60_000;

cosmus_domain::keyed! {
    /// Alasan sebuah panggilan tidak dikirim. Katanya disimpan bersama panggilannya.
    #[derive(Error)]
    Barred {
        #[error("otomasi dihentikan")]
        Stopped = "stopped",
        #[error("SSO-AUTH belum membenarkan sesi ini")]
        SessionNotFresh = "session_not_fresh",
        #[error("sesi yang menyetujui sudah berganti")]
        SessionChanged = "session_changed",
        #[error("yang menyetujui tidak lagi berhak")]
        ApproverNotAllowed = "approver_not_allowed",
        #[error("pekerjaannya berubah setelah disetujui")]
        MissionChanged = "mission_changed",
        #[error("panggilannya berubah setelah diusulkan")]
        CallChanged = "call_changed",
        #[error("connectornya sudah dilepas")]
        ConnectorOff = "connector_off",
        #[error("connectornya berubah setelah disetujui")]
        ConnectorChanged = "connector_changed",
        #[error("alat ini dimatikan")]
        ToolOff = "tool_off",
        #[error("alat ini berubah sejak dipilih")]
        ToolChanged = "tool_changed",
        #[error("alat ini membayar, menghapus, atau mengubah akses")]
        ToolForbidden = "tool_forbidden",
        #[error("panggilan ini belum dijawab orangnya")]
        AnswerRequired = "answer_required",
        #[error("jawabannya sudah lewat")]
        AnswerExpired = "answer_expired",
        #[error("kehadiran belum dibuktikan untuk hal ini")]
        PresenceRequired = "presence_required",
        #[error("panggilan yang sama sebelumnya belum pasti hasilnya")]
        AlreadySent = "already_sent",
        #[error("batas panggilan atau waktunya habis")]
        LimitReached = "limit_reached",
    }
}

impl Barred {
    /// Kode di `docs/04-api-contract.md`.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Stopped => "AUTOMATION_PAUSED",
            Self::SessionNotFresh => "ONLINE_VERIFICATION_REQUIRED",
            Self::ApproverNotAllowed => "FORBIDDEN",
            Self::SessionChanged | Self::AnswerRequired => "APPROVAL_REQUIRED",
            Self::AnswerExpired => "APPROVAL_EXPIRED",
            Self::PresenceRequired => "PRESENCE_REQUIRED",
            Self::MissionChanged | Self::CallChanged | Self::ConnectorChanged | Self::ToolChanged => {
                "CONNECTOR_CHANGED"
            }
            Self::ConnectorOff | Self::ToolOff => "PERMISSION_REQUIRED",
            Self::ToolForbidden => "TARGET_BLOCKED",
            Self::AlreadySent | Self::LimitReached => "INVALID_STATE",
        }
    }
}

/// Connector yang disetujui, dengan alamat dan versi izinnya saat itu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Door {
    pub id: String,
    pub name: String,
    pub host: String,
    pub path: String,
    pub version: u32,
}

/// Yang disetujui untuk satu pekerjaan. Digest-nya mengikat semua isinya, dan untuk model cloud juga menjadi digest
/// pengirimannya.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mission {
    pub goal: String,
    pub doors: Vec<Door>,
    /// Nama modelnya seperti yang dilihat orangnya.
    pub model: String,
    /// Alamat yang menerima isi dari connector. Kosong bila modelnya bekerja di perangkat ini.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub calls: u8,
    pub minutes: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum MissionError {
    #[error("pekerjaannya tidak bisa dibaca")]
    Unreadable,
    #[error("tujuannya kosong, terlalu panjang, atau berisi karakter tak terlihat")]
    BadGoal,
    #[error("pilih satu sampai tiga connector yang berbeda")]
    BadDoors,
    #[error("batas panggilan atau waktunya di luar yang diizinkan")]
    BadLimits,
}

impl Mission {
    /// Menolak field yang tidak dikenal, seperti [`Plan::read`](crate::Plan::read).
    pub fn read(text: &str) -> Result<Self, MissionError> {
        let stored: Value = serde_json::from_str(text).map_err(|_| MissionError::Unreadable)?;
        let mission = Self::deserialize(&stored).map_err(|_| MissionError::Unreadable)?;
        if canonical(&mission.value()) == canonical(&stored) {
            Ok(mission)
        } else {
            Err(MissionError::Unreadable)
        }
    }

    pub fn to_json(&self) -> String {
        canonical(&self.value())
    }

    pub fn digest(&self) -> Digest {
        Digest::of(&self.value())
    }

    pub fn door(&self, id: &str) -> Option<&Door> {
        self.doors.iter().find(|door| door.id == id)
    }

    pub fn check(&self) -> Result<(), MissionError> {
        let is_line = |line: &str| line.is_empty() || is_readable(line, GOAL_CHARS);
        let is_goal = !self.goal.trim().is_empty()
            && self.goal.chars().count() <= GOAL_CHARS
            && self.goal.split(['\n', '\t']).all(is_line);
        let is_apart =
            |(index, door): (usize, &Door)| self.doors[..index].iter().all(|one| one.id != door.id);
        let is_door = |door: &Door| {
            is_readable(&door.name, LABEL_CHARS)
                && BaseUrl::parse(&format!("https://{}{}", door.host, door.path)).is_ok()
        };
        let are_doors = (1..=DOORS_PER_MISSION).contains(&self.doors.len())
            && self.doors.iter().enumerate().all(is_apart)
            && self.doors.iter().all(is_door);
        let is_model = is_readable(&self.model, LABEL_CHARS)
            && self.host.as_ref().is_none_or(|host| is_readable(host, LABEL_CHARS));
        if !is_goal {
            Err(MissionError::BadGoal)
        } else if !are_doors {
            Err(MissionError::BadDoors)
        } else if !MISSION_CALLS.contains(&self.calls) || !MISSION_MINUTES.contains(&self.minutes) {
            Err(MissionError::BadLimits)
        } else if !is_model {
            Err(MissionError::Unreadable)
        } else {
            Ok(())
        }
    }

    fn value(&self) -> Value {
        serde_json::to_value(self).expect("pekerjaan hanya berisi teks dan angka")
    }
}

/// Satu alat seperti yang ditulis servernya. Tidak ada bagiannya yang dipercaya.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub about: String,
    /// Bentuk isiannya.
    pub schema: Value,
    /// Servernya mengaku alat ini hanya membaca.
    pub claims_to_read: bool,
}

impl Tool {
    /// Yang berubah menjadi alat lain bagi orangnya.
    pub fn digest(&self) -> Digest {
        Digest::of(&serde_json::to_value(self).expect("alat hanya berisi JSON"))
    }

    /// Alat yang membayar, menghapus, atau mengubah akses. Tidak pernah dipanggil, apa pun jawabannya.
    pub fn is_forbidden(&self) -> bool {
        let only_looks = |words: &[String]| words.first().is_some_and(|word| LOOKS.contains(&word.as_str()));
        self.names().iter().any(|words| !only_looks(words) && has(words, FORBIDDEN))
    }

    /// Boleh dipilih **Jalan sendiri**. Pengakuan servernya syarat, dan namanya tidak boleh membantahnya.
    pub fn may_run(&self) -> bool {
        self.claims_to_read && !self.is_forbidden() && !self.names().iter().any(|words| has(words, CHANGES))
    }

    fn names(&self) -> Vec<Vec<String>> {
        [Some(&self.name), self.title.as_ref()].into_iter().flatten().map(|name| words(name)).collect()
    }
}

/// Kata pertama nama alat yang hanya menampilkan sesuatu, seperti `list_payments`.
const LOOKS: &[&str] = &[
    "get",
    "list",
    "search",
    "read",
    "fetch",
    "find",
    "query",
    "describe",
    "show",
    "view",
    "count",
    "lookup",
    "retrieve",
    "cari",
    "lihat",
    "baca",
    "daftar",
    "tampilkan",
    "ambil",
    "hitung",
];
const FORBIDDEN: &[&str] = &[
    "delete",
    "remove",
    "erase",
    "destroy",
    "purge",
    "drop",
    "trash",
    "wipe",
    "empty",
    "pay",
    "payment",
    "payments",
    "payout",
    "purchase",
    "buy",
    "checkout",
    "charge",
    "refund",
    "transfer",
    "withdraw",
    "subscribe",
    "login",
    "signin",
    "password",
    "grant",
    "revoke",
    "impersonate",
    "permission",
    "permissions",
    "hapus",
    "menghapus",
    "buang",
    "kosongkan",
    "bayar",
    "membayar",
    "pembayaran",
    "beli",
    "tarik",
    "langganan",
    "izinkan",
    "cabut",
];
const CHANGES: &[&str] = &[
    "send",
    "post",
    "create",
    "add",
    "insert",
    "write",
    "update",
    "edit",
    "modify",
    "set",
    "put",
    "patch",
    "replace",
    "rename",
    "move",
    "copy",
    "upload",
    "import",
    "publish",
    "share",
    "invite",
    "reply",
    "comment",
    "forward",
    "schedule",
    "cancel",
    "archive",
    "restore",
    "merge",
    "close",
    "open",
    "assign",
    "approve",
    "reject",
    "submit",
    "enable",
    "disable",
    "start",
    "stop",
    "run",
    "execute",
    "exec",
    "trigger",
    "deploy",
    "install",
    "sync",
    "reset",
    "save",
    "book",
    "order",
    "call",
    "kirim",
    "buat",
    "tambah",
    "tulis",
    "ubah",
    "ganti",
    "simpan",
    "unggah",
    "terbitkan",
    "bagikan",
    "undang",
    "balas",
    "jadwalkan",
    "batalkan",
    "arsipkan",
    "setujui",
    "tolak",
    "jalankan",
];

fn has(words: &[String], list: &[&str]) -> bool {
    words.iter().any(|word| list.contains(&word.as_str()))
}

/// `sendMessage`, `send_message`, dan "Send message" memberi kata yang sama.
fn words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut was_lower = false;
    for c in name.chars() {
        if !c.is_alphanumeric() || (was_lower && c.is_uppercase()) {
            words.push(String::new());
        }
        if c.is_alphanumeric() {
            words.last_mut().expect("selalu ada satu kata").extend(c.to_lowercase());
        }
        was_lower = c.is_lowercase() || c.is_numeric();
    }
    words.retain(|word| !word.is_empty());
    words
}

/// Izin satu alat menurut database sekarang.
#[derive(Debug, Clone)]
pub struct ToolGrant {
    pub is_on: bool,
    pub door: Door,
    pub tool: Tool,
    pub choice: ToolUse,
    /// Sidik alatnya ketika orangnya memilih.
    pub chosen: Digest,
}

/// Yang tercatat di database untuk satu panggilan. Isinya belum dipercaya sampai lolos gerbang.
#[derive(Debug, Clone)]
pub struct CallCase {
    pub run_id: String,
    pub call_id: String,
    pub mission: Mission,
    pub mission_digest: Digest,
    /// Penghentian terakhir oleh orangnya saat pekerjaannya dimulai.
    pub epoch: i64,
    pub given: Consent,
    /// Waktu yang dipakai menunggu jawaban orangnya.
    pub waited_ms: i64,
    pub connector_id: String,
    pub tool: String,
    pub arguments: Value,
    pub call_digest: Digest,
    /// Jawaban orangnya untuk panggilan ini.
    pub consent: Option<Consent>,
    pub grant: ToolGrant,
    /// Connector yang jawabannya sudah masuk ke pekerjaan ini.
    pub heard: Vec<String>,
    /// Panggilan yang sudah dikirim di pekerjaan ini.
    pub sent: usize,
    /// Panggilan yang sama persis pernah dikirim dan hasilnya belum pasti.
    pub is_unsure: bool,
}

/// Panggilan yang diizinkan, lengkap dengan alamat, alat, dan isiannya.
#[derive(Clone, PartialEq, Eq)]
pub struct CallScope {
    pub run_id: String,
    pub call_id: String,
    pub digest: Digest,
    pub door: Door,
    pub tool: String,
    pub arguments: Value,
}

/// Isiannya bisa berisi pekerjaan orangnya, jadi tidak ikut tercetak.
impl std::fmt::Debug for CallScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CallScope({}, {})", self.door.host, self.digest)
    }
}

/// Izin untuk satu panggilan. Field privat dan tanpa `Clone`.
#[derive(Debug)]
#[must_use = "izin yang tidak dipakai berarti panggilannya sudah tercatat terkirim tanpa dikirim"]
pub struct CallPermit {
    scope: CallScope,
}

impl CallPermit {
    /// Permintaannya disusun dari sini, sehingga tidak bisa berbeda dari yang diizinkan.
    pub const fn scope(&self) -> &CallScope {
        &self.scope
    }
}

/// Keadaan sekarang, dibaca ulang untuk setiap panggilan.
pub trait CallLive {
    fn now_ms(&self) -> i64;
    /// Penghentian oleh orangnya. Aplikasi yang terkunci tidak termasuk.
    fn call(&self) -> Stop;
    fn session(&self) -> Option<Session>;
    /// Role anggota aktif. Kosong bila ia bukan anggota lagi.
    fn role_of(&self, principal_id: &str) -> Option<Role>;
    /// Terakhir: memakai jawabannya dan menandai panggilannya `sending` dalam satu transaksi.
    fn consume(&self, scope: &CallScope) -> Result<(), Barred>;
}

/// Terikat pada pekerjaannya, sehingga tidak berlaku di pekerjaan lain.
pub fn call_digest(mission: &Digest, call_id: &str, door: &Door, tool: &str, arguments: &Value) -> Digest {
    let door = serde_json::to_value(door).expect("connector hanya berisi teks");
    Digest::of(&json!({
        "mission": mission.to_string(), "call_id": call_id, "door": door, "tool": tool, "arguments": arguments,
    }))
}

/// Panggilan yang sama persis, di pekerjaan mana pun.
pub fn same_call(connector_id: &str, tool: &str, arguments: &Value) -> Digest {
    Digest::of(&json!({ "connector": connector_id, "tool": tool, "arguments": arguments }))
}

/// Yang harus dilakukan dengan sebuah panggilan yang tidak terlarang.
pub fn weigh_call(grant: &ToolGrant, heard: &[String]) -> Result<Weight, Barred> {
    bar(!grant.is_on, Barred::ConnectorOff)?;
    bar(grant.choice == ToolUse::Off, Barred::ToolOff)?;
    bar(grant.tool.digest() != grant.chosen, Barred::ToolChanged)?;
    bar(grant.tool.is_forbidden(), Barred::ToolForbidden)?;
    let is_alone = heard.iter().all(|id| *id == grant.door.id);
    let may_run = grant.choice == ToolUse::Runs && grant.tool.may_run() && is_alone;
    Ok(if may_run { Weight::Runs } else { Weight::Asks })
}

/// Satu-satunya jalan untuk memperoleh [`CallPermit`]. Berhenti pada penolakan pertama. Kunci aplikasi tidak menahan
/// panggilan yang jalan sendiri, dan jawaban untuk yang ditanyakan hanya bisa diberikan sesudah dibuka.
pub fn authorize_call(case: CallCase, live: &dyn CallLive) -> Result<CallPermit, Barred> {
    let call = live.call();
    bar(call.is_engaged || call.epoch != case.epoch, Barred::Stopped)?;

    let session = live.session().filter(|session| session.is_fresh).ok_or(Barred::SessionNotFresh)?;
    let mut consents = [Some(&case.given), case.consent.as_ref()].into_iter().flatten();
    bar(!consents.all(|consent| consent.session_id == session.id), Barred::SessionChanged)?;
    let may = |consent: &Consent, ability| {
        live.role_of(&consent.principal_id).is_some_and(|role: Role| role.can(ability))
    };
    bar(!may(&case.given, Ability::Automate), Barred::ApproverNotAllowed)?;
    let is_answerer = case.consent.as_ref().is_none_or(|consent| may(consent, Ability::Approve));
    bar(!is_answerer, Barred::ApproverNotAllowed)?;

    let is_same = case.mission.digest() == case.mission_digest && case.mission.check().is_ok();
    bar(!is_same, Barred::MissionChanged)?;
    let is_given = case.given.proves(Purpose::AutomationRun, &case.run_id, case.given.at_ms);
    bar(!is_given, Barred::PresenceRequired)?;

    let door = case.mission.door(&case.connector_id).ok_or(Barred::CallChanged)?;
    let digest = call_digest(&case.mission_digest, &case.call_id, door, &case.tool, &case.arguments);
    let is_call = digest == case.call_digest
        && case.tool.chars().count() <= TOOL_NAME_CHARS
        && case.arguments.is_object()
        && case.arguments.to_string().len() <= ARGUMENT_BYTES;
    bar(!is_call, Barred::CallChanged)?;
    bar(case.grant.door != *door || case.grant.tool.name != case.tool, Barred::ConnectorChanged)?;

    let now = live.now_ms();
    if weigh_call(&case.grant, &case.heard)? == Weight::Asks {
        let consent = case.consent.as_ref().ok_or(Barred::AnswerRequired)?;
        bar(consent.at_ms > now, Barred::AnswerExpired)?;
        bar(!consent.proves(Purpose::ExternalSend, &case.call_id, now), Barred::PresenceRequired)?;
    }
    bar(case.is_unsure, Barred::AlreadySent)?;
    within_mission(&case, now)?;

    let door = door.clone();
    let CallCase { run_id, call_id, tool, arguments, .. } = case;
    let scope = CallScope { run_id, call_id, digest, door, tool, arguments };
    live.consume(&scope)?;
    Ok(CallPermit { scope })
}

/// Menunggu jawaban orangnya tidak menambah umur pekerjaannya melewati batas terpanjangnya.
fn within_mission(case: &CallCase, now: i64) -> Result<(), Barred> {
    let since = now - case.given.at_ms;
    let working = since.saturating_sub(case.waited_ms);
    let is_in_time = case.waited_ms >= 0
        && working >= 0
        && working <= i64::from(case.mission.minutes) * MINUTE_MS
        && since <= i64::from(*MISSION_MINUTES.end()) * MINUTE_MS;
    bar(case.sent >= usize::from(case.mission.calls) || !is_in_time, Barred::LimitReached)
}

fn bar(is_barred: bool, why: Barred) -> Result<(), Barred> {
    if is_barred { Err(why) } else { Ok(()) }
}
