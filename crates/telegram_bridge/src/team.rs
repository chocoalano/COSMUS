//! Kabar untuk chat yang mengelola tim. Yang disimpan hanya ID. Judul, nama agen, dan isinya dibaca dari database tepat
//! sebelum dikirim, sehingga yang sudah dihapus tidak ikut terkirim.

use std::fmt::Write;

use cosmus_domain::{cost::about, crew::stuck, work::TaskStatus};
use serde::{Deserialize, Serialize};

use crate::{
    TEXT_CHARS,
    report::{Why, refusal, status_name, words},
};

/// Isi satu bagian hasil. Sisanya untuk kepala dan penutupnya.
const PART_CHARS: usize = 3_300;
const TITLE_CHARS: usize = 120;
/// Catatan pemeriksa di bawah hasilnya. Lengkapnya ada di komputer.
const NOTES_CHARS: usize = 300;
/// Sesudah sepanjang ini, sisa daftarnya hanya disebut jumlahnya.
const LIST_CHARS: usize = 3_500;

words!(
    task_event: super::TaskEvent,
    flow_event: super::FlowEvent,
    office_event: super::OfficeEvent,
    reply_event: super::ReplyEvent,
    why: super::Why
);

cosmus_domain::keyed! {
    TaskEvent {
        Given = "given",
        Started = "started",
        /// Selesai dikerjakan, dan sekarang diperiksa agen lain.
        Checking = "checking",
        /// Pemeriksanya meminta perbaikan.
        Returned = "returned",
        Failed = "failed",
        Stopped = "stopped",
        Accepted = "accepted",
        Revising = "revising",
        Edited = "edited",
        Archived = "archived",
        /// Tidak ada model di perangkat ini, dan cloud belum diizinkan.
        NoModel = "no_model",
        /// Butuh model cloud, tetapi komputernya terkunci.
        Locked = "locked",
        /// Usulan langkah untuk aplikasi lain, yang hanya bisa ditinjau di desktop.
        Planned = "planned",
        /// Pengirimannya ke cloud ditolak orangnya.
        Declined = "declined",
        /// Aplikasinya belum bisa dibaca. Kodenya alasan dari [`Why`].
        Unread = "unread",
        /// Balasannya tidak jadi dikirim, dan tugasnya masih menunggu keputusan.
        Unwanted = "unwanted",
    }
    /// Yang terjadi pada balasan yang tombol Kirim-nya ditekan.
    ReplyEvent {
        Sending = "sending",
        Sent = "sent",
        /// Mungkin sudah terkirim, dan hanya orangnya yang bisa memastikan.
        Unsure = "unsure",
        /// Pasti tidak terkirim. Kodenya alasannya.
        Unsent = "unsent",
        Cancelled = "cancelled",
    }
    FlowEvent {
        Waiting = "waiting",
        /// Menunggu, tetapi aplikasinya terkunci.
        WaitingLocked = "waiting_locked",
        /// Menunggu, tetapi otomasinya sedang dihentikan. Mengunci aplikasinya juga menghentikannya.
        WaitingStopped = "waiting_stopped",
        Step = "step",
        Done = "done",
        Ended = "ended",
        Cancelled = "cancelled",
        Unsure = "unsure",
    }
    /// Yang terjadi di kantor, di luar satu tugas atau run.
    OfficeEvent {
        /// COSMUS di komputer terkunci, dan otomasinya ikut berhenti.
        Locked = "locked",
        /// Orangnya menghentikan otomasi.
        Stopped = "stopped",
        Released = "released",
        AgentJoined = "agent_joined",
        AgentPaused = "agent_paused",
        AgentResumed = "agent_resumed",
        AgentLeft = "agent_left",
        /// Jadwal yang tidak berjalan pada waktunya. Kodenya alasannya.
        ScheduleHeld = "schedule_held",
        /// Tugas dari jadwal sudah dibuat, tetapi harus dimulai orangnya.
        ScheduleDrafted = "schedule_drafted",
        /// Syarat sebuah pantauan terpenuhi.
        VigilMet = "vigil_met",
        /// Pantauannya berakhir tanpa itu. Kodenya alasannya, dan kosong bila waktunya habis.
        VigilEnded = "vigil_ended",
    }
    /// Yang dilakukan sebuah tombol di pesan kerja.
    Act {
        SendCloud = "send_cloud",
        DeclineCloud = "decline_cloud",
        ShowResult = "show_result",
        AcceptResult = "accept_result",
        AcceptAndDelegate = "accept_and_delegate",
        /// Menyetujui, lalu mengerjakan isi hasilnya sebagai tugas baru.
        AcceptAndGoOn = "accept_and_go_on",
        /// Membaca aplikasinya, lalu mengerjakan tugas yang sama dengan isinya.
        ReadAndGoOn = "read_and_go_on",
        /// Mengirim balasan yang tampil, persis seperti itu, ke penerima yang tampil.
        SendReply = "send_reply",
        DropReply = "drop_reply",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Team {
    Welcome,
    /// Tugas yang aplikasinya ternyata tidak bisa dibaca.
    Refused {
        #[serde(with = "why")]
        why: Why,
    },
    Help,
    Agents,
    Tasks,
    Task {
        task_id: String,
        #[serde(with = "task_event")]
        event: TaskEvent,
        code: Option<String>,
    },
    /// Satu bagian hasil sebuah run.
    Result {
        run_id: String,
        part: usize,
    },
    /// Hasil yang bahannya dari aplikasi lain. Isinya menunggu tombol.
    Held {
        run_id: String,
    },
    Cloud(CloudQuestion),
    /// Semua langkah dan nilainya, dengan tombol.
    Consent {
        approval_id: String,
        run_id: String,
    },
    /// Pertanyaan yang tidak muat di satu pesan.
    AtDesk {
        run_id: String,
    },
    Flow {
        run_id: String,
        #[serde(with = "flow_event")]
        event: FlowEvent,
        /// Nomor langkahnya, atau alasan berhentinya.
        code: Option<String>,
    },
    /// Kabar balasan yang dikirim run itu. Penerimanya dibaca dari rencananya.
    Reply {
        run_id: String,
        #[serde(with = "reply_event")]
        event: ReplyEvent,
        code: Option<String>,
    },
    Office {
        #[serde(with = "office_event")]
        event: OfficeEvent,
        /// Agen atau jadwalnya. Namanya dibaca tepat sebelum dikirim.
        subject_id: Option<String>,
        code: Option<String>,
    },
}

/// Semua yang dibutuhkan untuk menyusun ulang pengiriman yang sama saat tombolnya ditekan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudQuestion {
    pub run_id: String,
    pub task_id: String,
    pub task_version: i64,
    pub profile_id: String,
    pub profile_version: i64,
    pub digest: String,
    pub host: String,
    pub model: String,
    /// Hasil tugas sebelumnya yang ikut dikirim.
    pub results: usize,
    pub excerpts: usize,
    /// Teks yang dibaca dari aplikasi lain.
    pub readings: usize,
    pub characters: usize,
    pub input_ceiling: i64,
    /// Biaya terbesarnya, dalam sepersejuta dolar. Kosong pada pertanyaan dari versi yang belum menghitungnya.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<i64>,
    pub output_tokens: i64,
    /// Untuk memeriksa hasil agen lain, bukan mengerjakannya. Hanya ditulis bila benar, karena pesan yang tersimpan harus
    /// terbaca persis seperti saat ditulis.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_check: bool,
}

/// Yang diketahui tentang sebuah tugas saat kabarnya dikirim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskFacts {
    pub reference: String,
    /// Kosong bila judulnya bisa memuat isi aplikasi lain.
    pub title: Option<String>,
    /// Agennya, seperti anggota grup: "Rani · Analis".
    pub sign: Option<String>,
    /// Agen yang mengusulkan tugas ini.
    pub asked_by: Option<String>,
    /// Kosong bila tugasnya dikerjakan satu agen saja.
    pub crew: Option<CrewFacts>,
}

/// Pembagian sebuah tugas menurut perencananya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewFacts {
    pub planner: String,
    pub worker: String,
    pub checker: String,
    /// Agen yang disebut perintahnya, bila bukan perencana atau pemeriksanya.
    pub told: Option<String>,
    /// Tugasnya membutuhkan isi aplikasi lain.
    pub reads: bool,
    pub is_reply: bool,
}

/// Yang dikatakan pemeriksa tentang sebuah hasil.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// Kosong bila hasilnya tidak sempat diperiksa.
    pub by: Option<String>,
    pub is_good: bool,
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentLine {
    pub name: String,
    pub role: String,
    pub is_active: bool,
    pub working_on: Option<TaskFacts>,
    pub waiting: usize,
    pub in_review: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRow {
    pub facts: TaskFacts,
    pub status: TaskStatus,
    /// Jawaban terakhirnya bukan hasil, dan agennya menunggu keterangan.
    pub is_stuck: bool,
}

/// Yang bisa dilakukan dengan hasil yang menunggu tinjauan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices {
    /// Tugas untuk agen lain yang diusulkannya.
    pub orders: usize,
    /// Isinya bisa dikerjakan sebagai tugas baru.
    pub can_go_on: bool,
    pub missing: Option<Missing>,
    /// Agennya tidak bisa menyelesaikannya, jadi tidak ada hasil untuk disetujui.
    pub is_stuck: bool,
    /// Kosong untuk tugas tanpa alur tim.
    pub check: Option<Check>,
    /// Hasilnya balasan yang siap dikirim.
    pub draft: Option<DraftFacts>,
}

/// Balasan yang siap dikirim, persis seperti yang akan diketik.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftFacts {
    pub name: String,
    pub app: String,
    pub text: String,
    /// Aplikasinya sudah diizinkan untuk dikirimi balasan.
    pub is_allowed: bool,
}

/// Aplikasi yang diminta tugasnya, tetapi belum pernah dibaca.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    pub app: String,
    /// Aplikasinya sudah didaftarkan di komputer.
    pub is_allowed: bool,
}

impl Choices {
    /// Tombolnya. Yang menjadi buntu tanpa izin aplikasinya tidak ditawarkan.
    pub fn acts(&self) -> Vec<Act> {
        if let Some(draft) = &self.draft {
            return if draft.is_allowed { vec![Act::SendReply, Act::DropReply] } else { Vec::new() };
        }
        let is_closed = self.missing.as_ref().is_some_and(|missing| !missing.is_allowed);
        let mut acts = Vec::new();
        if self.missing.is_some() && !is_closed {
            acts.push(Act::ReadAndGoOn);
        }
        if self.is_stuck {
            return acts;
        }
        acts.push(Act::AcceptResult);
        if self.can_go_on && !is_closed {
            acts.push(Act::AcceptAndGoOn);
        }
        if self.orders > 0 {
            acts.push(Act::AcceptAndDelegate);
        }
        acts
    }
}

/// Satu persetujuan, dengan semua yang akan dilakukan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsentFacts {
    pub reference: String,
    pub title: String,
    /// Kosong untuk rencana lengkapnya.
    pub step: Option<(usize, usize)>,
    pub lines: Vec<String>,
    pub risk: &'static str,
    /// Agen yang menulis laporannya sesudah ini, dan yang diminta darinya.
    pub report: Option<(Option<String>, String)>,
    /// Pertanyaannya tidak perlu muncul bila pemiliknya menyalakan Langsung baca untuk aplikasinya.
    pub can_be_direct: bool,
}

impl Team {
    /// Untuk daftar pesan di Pengaturan. Tanpa judul dan isi.
    pub(crate) fn summary(&self) -> String {
        let code = |id: &str| crate::reference(id).to_owned();
        match self {
            Self::Welcome => "Chat ini boleh mengelola tim".into(),
            Self::Refused { .. } => "Jawaban atas tugas yang belum bisa dikerjakan".into(),
            Self::Help => "Daftar perintah".into(),
            Self::Agents => "Daftar agen".into(),
            Self::Tasks => "Daftar tugas".into(),
            Self::Task { task_id, .. } => format!("Kabar tugas {}", code(task_id)),
            Self::Result { run_id, part } => format!("Hasil {}, bagian {part}", code(run_id)),
            Self::Held { run_id } => format!("Pengumuman hasil {}", code(run_id)),
            Self::Cloud(question) => {
                format!("Permintaan kirim ke cloud untuk tugas {}", code(&question.task_id))
            }
            Self::Consent { run_id, .. } => format!("Pertanyaan persetujuan run {}", code(run_id)),
            Self::AtDesk { run_id } | Self::Flow { run_id, .. } => format!("Kabar run {}", code(run_id)),
            Self::Reply { run_id, .. } => format!("Kabar balasan {}", code(run_id)),
            Self::Office { .. } => "Kabar kantor".into(),
        }
    }
}

impl Act {
    /// Tulisan di tombolnya.
    pub const fn label(self) -> &'static str {
        match self {
            Self::SendCloud => "Kirim ke cloud",
            Self::DeclineCloud => "Jangan kirim",
            Self::ShowResult => "Kirim isi",
            Self::AcceptResult => "Setujui",
            Self::AcceptAndDelegate => "Setujui dan tugaskan",
            Self::AcceptAndGoOn => "Setujui dan kerjakan",
            Self::ReadAndGoOn => "Baca aplikasinya dan lanjutkan",
            Self::SendReply => "Kirim",
            Self::DropReply => "Jangan kirim",
        }
    }
}

impl TaskFacts {
    fn name(&self) -> String {
        match &self.title {
            Some(title) => format!("“{}” ({})", short(title, TITLE_CHARS), self.reference),
            None => format!("tugas {}", self.reference),
        }
    }

    fn signed(&self, text: &str) -> String {
        signed(self.sign.as_deref(), text)
    }
}

impl CrewFacts {
    /// Rencana yang ditulis perencananya begitu menerima tugas.
    fn plan(&self, name: &str, asked_by: Option<&str>) -> String {
        let Self { worker, checker, .. } = self;
        let asker = asked_by.map(|agent| format!(" dari {agent}")).unwrap_or_default();
        let from = match &self.told {
            Some(told) => format!("Menerima {name}{asker}. {told} meneruskannya kepada saya untuk dibagi."),
            None => format!("Menerima {name}{asker}."),
        };
        let mut steps = Vec::new();
        if self.reads {
            steps.push("COSMUS membaca aplikasinya".to_owned());
        }
        let work = if self.is_reply { "menulis balasannya" } else { "mengerjakannya" };
        steps.push(format!("{worker} {work}"));
        steps.push(format!("{checker} memeriksa hasilnya"));
        steps.push(if self.is_reply {
            "Balasannya ditampilkan di sini, dan baru dikirim bila Anda menekan Kirim".into()
        } else {
            "Hasilnya dikirim ke sini, dan Anda yang memutuskan".into()
        });
        let mut text = format!("{from}\n\nRencana:");
        for (number, step) in (1..).zip(steps) {
            let _ = write!(text, "\n{number}. {step}");
        }
        text
    }
}

impl Check {
    fn line(&self) -> String {
        match (&self.by, self.is_good) {
            (Some(by), true) => format!("Sudah diperiksa {by}: layak."),
            (Some(by), false) => {
                format!("Catatan {by} yang belum diperbaiki:\n{}", short(&self.notes, NOTES_CHARS))
            }
            (None, _) => "Belum diperiksa QA, jadi periksa sendiri sebelum dipakai.".into(),
        }
    }
}

fn signed(sign: Option<&str>, text: &str) -> String {
    format!("{}\n{text}", sign.unwrap_or("COSMUS"))
}

fn short(text: &str, chars: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= chars {
        return text.into();
    }
    text.chars().take(chars - 1).chain(['…']).collect()
}

pub fn welcome() -> String {
    format!("Chat ini sekarang boleh mengelola tim Anda.\n\n{}", help())
}

pub fn refused(why: Why) -> String {
    refusal(why).into()
}

pub fn help() -> String {
    "Menugaskan dan memantau:\n\
     /agents - agen dan yang sedang dikerjakannya\n\
     /task <nama agen> <tugasnya> - memberi tugas. @nama tugasnya juga bisa. Planner membaginya, QA memeriksa \
     hasilnya, lalu Anda yang memutuskan\n\
     /tasks - tugas yang belum selesai, dengan kodenya\n\
     /result <kode tugas> - mengirim hasilnya lagi\n\
     /revise <catatan> - meminta perbaikan, langsung dikerjakan. Membalas pesan tugasnya dengan kalimat biasa juga bisa\n\
     /accept <kode tugas> - menyetujui hasilnya\n\
     /work <kode tugas> - mengerjakan tugas yang siap. Tambahkan cloud untuk memakai model cloud\n\n\
     Aplikasi dan persetujuan:\n\
     /approvals - menanyakan lagi yang menunggu persetujuan\n\
     /run <kode workflow> - mengajukan workflow\n\
     /cancel <kode run> - membatalkan run\n\
     /status - keadaan COSMUS\n\n\
     Sebut nama aplikasinya di tugas, misalnya WhatsApp. Yang diizinkan dengan Langsung baca dibaca saat itu juga dan \
     laporannya dikirim ke sini, selama komputernya menyala dan tidak terkunci. Yang lain ditanyakan dulu.\n\n\
     Balasan pesan ditulis agen, diperiksa QA, lalu ditampilkan lengkap di sini. Kirim mengirim persis yang tampil ke \
     penerima yang tampil. Tombol itu dan Kirim ke cloud berlaku selama komputernya tidak terkunci.\n\n\
     Mengetik dan menekan tombol di aplikasi lain ditanyakan satu per satu. Jawabannya hanya diterima selama COSMUS di \
     komputer tidak terkunci."
        .into()
}

pub fn agents(agents: &[AgentLine]) -> String {
    if agents.is_empty() {
        return "Belum ada agen. Tambahkan di halaman Agen di komputer.".into();
    }
    let mut text = "Tim Anda:".to_owned();
    for (index, agent) in agents.iter().enumerate() {
        if text.encode_utf16().count() > LIST_CHARS {
            let _ = write!(text, "\n\nDan {} agen lain di komputer.", agents.len() - index);
            break;
        }
        let _ = write!(text, "\n\n{} · {}", agent.name, agent.role);
        if !agent.is_active {
            text.push_str("\nNonaktif");
            continue;
        }
        match &agent.working_on {
            Some(task) => {
                let _ = write!(text, "\nMengerjakan {}", task.name());
            }
            None => text.push_str("\nTidak sedang mengerjakan tugas"),
        }
        if agent.waiting + agent.in_review > 0 {
            let _ = write!(text, "\n{} menunggu, {} perlu ditinjau", agent.waiting, agent.in_review);
        }
    }
    text.push_str("\n\nBeri tugas dengan /task lalu nama agen dan tugasnya.");
    text
}

pub fn tasks(rows: &[TaskRow], more: usize) -> String {
    if rows.is_empty() {
        return "Tidak ada tugas yang belum selesai.".into();
    }
    let (mut text, mut more) = ("Tugas yang belum selesai:".to_owned(), more);
    for (index, TaskRow { facts, status, is_stuck }) in rows.iter().enumerate() {
        if text.encode_utf16().count() > LIST_CHARS {
            more += rows.len() - index;
            break;
        }
        let agent = facts.sign.as_deref().unwrap_or("belum ada agen");
        let title =
            facts.title.as_deref().map_or("laporan dari aplikasi lain".into(), |title| short(title, 80));
        let status = if *is_stuck { "butuh bantuan Anda" } else { status_name(*status) };
        let _ = write!(text, "\n\n{} · {title}\n{agent} · {status}", facts.reference);
    }
    if more > 0 {
        let _ = write!(text, "\n\nDan {more} lainnya di komputer.");
    }
    text
}

/// Yang kurang sebelum sebuah aplikasi bisa dibaca, dan yang harus dilakukan orangnya. Kosong bila perintahnya tidak
/// bisa berlanjut sendiri.
const fn missing(why: Why) -> Option<(&'static str, &'static str)> {
    Some(match why {
        Why::AppNotReady => (
            "aplikasinya belum diizinkan",
            "Di komputer, buka Kantor dan tekan Izinkan di kartu Menunggu izin Anda. Cukup sekali untuk tiap aplikasi.",
        ),
        Why::AppNotOpen => {
            ("aplikasinya tidak terbuka atau jendelanya tidak terlihat", "Buka aplikasinya di komputer.")
        }
        Why::AppChanged => (
            "aplikasinya baru diperbarui atau diganti",
            "Tutup aplikasinya di komputer, lalu buka lagi. Bila tetap begitu, izinkan lagi di halaman Otomasi, bagian Izin.",
        ),
        Why::NeedsControls => {
            ("COSMUS belum mendapat izin Aksesibilitas", "Di komputer, buka Kantor dan tekan Minta izin.")
        }
        Why::NeedsScreen => (
            "COSMUS belum mendapat izin Perekaman Layar",
            "Di komputer, buka Kantor dan tekan Minta izin. Buka ulang COSMUS bila sistemnya memintanya.",
        ),
        Why::NoTalks => {
            ("daftar percakapannya tidak terbaca", "Tampilkan daftar percakapannya di jendela aplikasinya.")
        }
        Why::WhichChat => (
            "belum jelas percakapan mana yang harus dibalas",
            "Balas pesan ini dengan nama percakapannya, seperti yang tertulis di daftar percakapan aplikasinya.",
        ),
        Why::ChatMissing => (
            "percakapan dengan nama itu tidak ketemu di daftar percakapannya",
            "Balas pesan ini dengan namanya, persis seperti di aplikasinya. Atau buka percakapannya di komputer, lalu \
             balas dengan nama yang sama. Percakapan yang diarsipkan tidak ikut dicari.",
        ),
        Why::ManyChats => (
            "lebih dari satu percakapan cocok dengan nama yang Anda tulis",
            "Balas pesan ini dengan nama lengkap percakapannya, seperti yang tertulis di aplikasinya.",
        ),
        Why::NoReader => (
            "pembaca layar milik sistem di komputer sedang tidak bekerja",
            "COSMUS mencobanya lagi sendiri. Bila dalam sepuluh menit belum ada kabar, kosongkan ruang disk komputernya, lalu buka ulang COSMUS.",
        ),
        Why::Locked => (
            "COSMUS di komputer terkunci",
            "Buka kuncinya. Supaya lain kali tetap dikerjakan selagi terkunci, nyalakan Langsung baca di izin aplikasinya.",
        ),
        Why::Asleep => ("komputernya terkunci atau sedang tidur", "Buka kunci komputernya."),
        Why::Stopped => ("otomasi sedang dihentikan", "Di komputer, tekan Aktifkan otomasi."),
        _ => return None,
    })
}

pub fn task(facts: &TaskFacts, event: TaskEvent, code: Option<&str>) -> String {
    let (name, reference) = (facts.name(), &facts.reference);
    if let Some(crew) = &facts.crew {
        match event {
            TaskEvent::Given => {
                let plan = crew.plan(&name, facts.asked_by.as_deref());
                return signed(Some(&format!("{} · Planner", crew.planner)), &plan);
            }
            TaskEvent::Returned => {
                let text = format!("Meminta perbaikan untuk {name}. {} mengerjakannya lagi.", crew.worker);
                return signed(Some(&format!("{} · QA", crew.checker)), &text);
            }
            TaskEvent::Checking => {
                let text = format!("Selesai mengerjakan {name}. Berikutnya diperiksa {}.", crew.checker);
                return facts.signed(&text);
            }
            _ => {}
        }
    }
    facts.signed(&match event {
        TaskEvent::Checking => format!("Selesai mengerjakan {name}. Hasilnya sedang diperiksa."),
        TaskEvent::Returned => format!("Mengerjakan lagi {name}, karena pemeriksaannya meminta perbaikan."),
        TaskEvent::Given => {
            let from = facts.asked_by.as_ref().map(|agent| format!(" dari {agent}")).unwrap_or_default();
            format!("Menerima {name}{from}.")
        }
        TaskEvent::Started => format!("Mulai mengerjakan {name}."),
        TaskEvent::Failed => {
            let why = reason(code.unwrap_or_default());
            format!("Belum berhasil mengerjakan {name}. {why}\n\nKirim /work {reference} untuk mencoba lagi.")
        }
        TaskEvent::Stopped => format!("Berhenti mengerjakan {name}, karena dibatalkan."),
        TaskEvent::Accepted => format!("Hasil {name} sudah disetujui."),
        TaskEvent::Revising => format!("Menerima catatan revisi untuk {name}."),
        TaskEvent::Edited => format!("Isi {name} diubah di komputer."),
        TaskEvent::Archived => format!("{} diarsipkan.", capitalized(&name)),
        TaskEvent::NoModel => format!(
            "Belum bisa mengerjakan {name}, karena belum ada model AI yang bisa dipakai. Pasang model di Model AI, atau \
             izinkan dan hubungkan model cloud di Pengaturan. Sesudah itu kirim /work {reference}."
        ),
        TaskEvent::Locked => format!(
            "Siap mengerjakan {name} dengan model cloud, tetapi komputernya terkunci atau sedang tidur. Buka komputernya, \
             lalu kirim /work {reference} cloud."
        ),
        TaskEvent::Declined => format!(
            "Tidak mengirim {name} ke cloud. Kirim /work {reference} cloud bila Anda berubah pikiran."
        ),
        TaskEvent::Unwanted => format!(
            "Balasan untuk {name} tidak dikirim. Balas pesan ini bila isinya harus diubah.\n\n/result {reference} \
             menampilkannya lagi, dan /accept {reference} menutup tugasnya tanpa mengirim."
        ),
        TaskEvent::Planned => format!("Usulan langkah untuk {name} sudah jadi. Tinjau di komputer."),
        TaskEvent::Unread => {
            let Some(code) = code else {
                return facts.signed(&format!(
                    "Bahan untuk {name} belum ada, karena aplikasinya belum dibaca.\n\nKirim /work {reference} untuk \
                     membacanya."
                ));
            };
            let why = Why::parse(code).unwrap_or(Why::Failed);
            match missing(why) {
                Some((cause, remedy)) => format!(
                    "Menyimpan {name}, karena {cause}.\n\n{remedy} Sesudah itu saya lanjutkan sendiri, jadi tidak \
                     perlu dikirim ulang."
                ),
                None if why == Why::Failed => format!(
                    "Bahan untuk {name} belum bisa disiapkan. COSMUS mencobanya lagi sendiri. Sebabnya dicatat di \
                     komputer: Pengaturan, bagian Catatan kerja.\n\nKirim /work {reference} untuk mencobanya sekarang."
                ),
                None => format!(
                    "Bahan untuk {name} belum ada. {}\n\nKirim /work {reference} untuk mencoba lagi.",
                    refusal(why)
                ),
            }
        }
    })
}

/// Alasan yang bisa ditindaklanjuti dari ponsel. Sisanya dibaca di komputer.
fn reason(code: &str) -> &'static str {
    match code {
        "INPUT_TOO_LONG" => "Bahannya terlalu panjang untuk model ini.",
        "MODEL_TIMEOUT" => "Modelnya tidak menjawab sampai batas waktu.",
        "RATE_LIMITED" => "Provider sedang membatasi permintaan. Tunggu sebentar.",
        "PROVIDER_QUOTA" => "Saldo atau kuota akun di provider sudah habis.",
        "PROVIDER_UNREACHABLE" => "Provider tidak bisa dihubungi.",
        "CREDENTIAL_REJECTED" | "CREDENTIAL_MISSING" => "Kunci API-nya perlu diperiksa di Pengaturan.",
        "NETWORK_DISABLED" => "Pengiriman ke cloud sedang dimatikan.",
        "COST_UNKNOWN" => refusal(Why::NoPrice),
        "COST_DAILY_LIMIT" | "COST_MONTHLY_LIMIT" => refusal(Why::CostLimit),
        "APPROVAL_EXPIRED" | "APPROVAL_REQUIRED" => "Persetujuan kirimnya sudah tidak berlaku.",
        "INTERRUPTED" => "COSMUS tertutup di tengah jalan.",
        "MEMORY_LIMIT" => "Modelnya butuh memori lebih banyak dari batas amannya.",
        _ => "Alasannya ada di halaman tugas di komputer.",
    }
}

/// Mengapa sebuah run berhenti, untuk yang bisa ditindaklanjuti dari jauh.
fn stopped(code: &str) -> &'static str {
    match code {
        "stopped" => "Otomasi sedang dihentikan di komputer.",
        "paused" | "device_locked" => "COSMUS atau komputernya terkunci saat langkahnya akan berjalan.",
        "session_not_fresh" | "session_changed" => "Sesi masuk di komputer perlu diperiksa.",
        "approval_required" | "approval_expired" | "presence_required" | "approver_not_allowed" => {
            "Persetujuannya sudah tidak berlaku. Ajukan lagi."
        }
        "plan_changed" | "step_changed" => "Workflow-nya berubah sejak disetujui. Ajukan lagi.",
        "target_missing" => "Aplikasinya tidak sedang terbuka.",
        "target_disabled" | "target_changed" => "Izin aplikasinya perlu diperiksa di komputer.",
        "target_moved" | "target_covered" => "Jendela aplikasinya bergeser atau tertutup jendela lain.",
        "element_missing" | "element_ambiguous" => {
            "Tulisan atau tombol yang dituju tidak ditemukan, atau ada lebih dari satu."
        }
        "permission_missing" | "screen_permission_missing" => {
            "macOS belum memberi COSMUS izin Aksesibilitas atau Perekaman Layar."
        }
        "person_active" => "Mouse atau papan ketik komputernya sedang dipakai, jadi COSMUS mengalah.",
        "prohibited" | "prohibited_here" => "Tindakan itu hanya boleh Anda lakukan sendiri.",
        "restarted" => "COSMUS tertutup sebelum semuanya selesai.",
        _ => "Alasannya ada di halaman Otomasi di komputer.",
    }
}

/// Membagi hasil menjadi beberapa pesan, sedapat mungkin di akhir baris. Dihitung sebagai UTF-16, seperti Telegram.
pub fn parts(text: &str) -> Vec<&str> {
    let mut rest = text.trim();
    let mut parts = Vec::new();
    while !rest.is_empty() {
        let mut room = PART_CHARS;
        let fits = rest.char_indices().find(|(_, c)| {
            let size = c.len_utf16();
            let is_full = size > room;
            room = room.saturating_sub(size);
            is_full
        });
        let Some((limit, _)) = fits else {
            parts.push(rest);
            break;
        };
        // Baris yang sangat panjang dipotong di spasi, atau di batasnya.
        let head = &rest[..limit];
        let least = limit / 2;
        let cut = [head.rfind("\n\n"), head.rfind('\n'), head.rfind(' ')]
            .into_iter()
            .flatten()
            .find(|at| *at >= least)
            .unwrap_or(limit);
        parts.push(rest[..cut].trim_end());
        rest = rest[cut..].trim_start();
    }
    if parts.is_empty() {
        parts.push("(hasilnya kosong)");
    }
    parts
}

/// `choices` kosong bila hasilnya tidak sedang menunggu tinjauan.
pub fn result(facts: &TaskFacts, text: &str, part: usize, choices: Option<&Choices>) -> Option<String> {
    if let Some(Choices { draft: Some(reply), check, .. }) = choices {
        return (part == 1).then(|| draft(facts, reply, check.as_ref()));
    }
    let parts = parts(text);
    let body = parts.get(part.checked_sub(1)?)?;
    let mut message = if let Some(why) = stuck(text).filter(|_| parts.len() == 1) {
        let why = if why.is_empty() { "Sebabnya tidak disebutkan." } else { why };
        facts.signed(&format!("Belum bisa mengerjakan {}.\n\n{why}", facts.name()))
    } else if parts.len() == 1 {
        facts.signed(&format!("Hasil {}:\n\n{body}", facts.name()))
    } else {
        facts.signed(&format!("Hasil {}, bagian {part} dari {}:\n\n{body}", facts.name(), parts.len()))
    };
    if let Some(choices) = choices.filter(|_| part == parts.len()) {
        message.push_str("\n\n—");
        if let Some(Missing { app, is_allowed }) = &choices.missing {
            let _ = write!(message, "\nBahan belum ada: {app} belum dibaca untuk tugas ini. ");
            if *is_allowed {
                message.push_str(
                    "Baca aplikasinya dan lanjutkan akan menanyakan izin membacanya, lalu mengerjakan tugas ini lagi \
                     dengan isinya.\n",
                );
            } else {
                let _ = writeln!(
                    message,
                    "Izinkan {app} dulu di halaman Otomasi di komputer, lalu kirim /revise {} dengan catatan Anda.",
                    facts.reference
                );
            }
        }
        if choices.is_stuck {
            let _ = write!(
                message,
                "\nBalas pesan ini dengan kalimat biasa, dan tugasnya langsung dikerjakan lagi. Kode tugasnya {}.",
                facts.reference
            );
            return Some(message);
        }
        if let Some(check) = &choices.check {
            let _ = write!(message, "\n{}\n", check.line());
        }
        let acts = choices.acts();
        if acts.contains(&Act::AcceptAndGoOn) {
            message.push_str(
                "\nSetujui menutup tugas ini. Setujui dan kerjakan juga membuat tugas lanjutan yang mengerjakan isinya.",
            );
        } else {
            message.push_str("\nSetujui menutup tugas ini.");
        }
        message.push_str(" Untuk memintanya diperbaiki, balas pesan ini dengan catatan Anda.");
        let orders = choices.orders;
        if orders > 0 {
            let _ = write!(
                message,
                "\n\nHasil ini mengusulkan {orders} tugas untuk agen lain, di baris yang diawali TUGASKAN."
            );
        }
    }
    Some(message)
}

/// Balasan yang menunggu tombolnya. Yang tampil di antara kepala dan garisnya adalah seluruh isi yang akan dikirim.
pub fn draft(facts: &TaskFacts, draft: &DraftFacts, check: Option<&Check>) -> String {
    let DraftFacts { name, app, text, is_allowed } = draft;
    let reference = &facts.reference;
    let mut message =
        facts.signed(&format!("Balasan untuk {name} di {app} (tugas {reference}):\n\n{text}\n\n—"));
    if let Some(check) = check {
        let _ = write!(message, "\n{}\n", check.line());
    }
    if *is_allowed {
        let _ = write!(
            message,
            "\nKirim mengirim persis tulisan di atas ke {name} atas nama Anda, lalu tugasnya selesai. Untuk mengubahnya, \
             balas pesan ini dengan catatan Anda."
        );
    } else {
        let _ = write!(
            message,
            "\nCOSMUS belum diizinkan mengirim lewat {app}. Di komputer, buka Kantor dan tekan Izinkan di kartu Menunggu \
             izin Anda. Cukup sekali. Sesudah itu balasan ini datang lagi dengan tombol Kirim.\n\nUntuk mengubahnya, balas \
             pesan ini dengan catatan Anda. /accept {reference} menutup tugasnya tanpa mengirim."
        );
    }
    message
}

/// Kabar sebuah balasan sesudah tombolnya ditekan.
pub fn reply(facts: &TaskFacts, (name, app): (&str, &str), event: ReplyEvent, code: Option<&str>) -> String {
    let reference = &facts.reference;
    let text = match event {
        ReplyEvent::Sending => {
            format!("Mengirim balasan ke {name} di {app}. Jangan memakai komputernya sampai selesai.")
        }
        ReplyEvent::Sent => format!("Balasan terkirim ke {name} di {app}. Tugas {reference} selesai."),
        ReplyEvent::Unsure => format!(
            "Balasan ke {name} mungkin sudah terkirim, tetapi COSMUS belum bisa memastikannya. Periksa percakapannya di \
             {app}. COSMUS tidak mengirimnya lagi sendiri.\n\nBila sudah terkirim, kirim /accept {reference}. Bila belum, \
             balas pesan ini, dan balasannya disusun lagi."
        ),
        ReplyEvent::Unsent => {
            format!("Balasan ke {name} tidak terkirim. {}", unsent(code.unwrap_or_default()))
        }
        ReplyEvent::Cancelled => format!(
            "Balasan ke {name} dibatalkan dan tidak terkirim. Kirim /result {reference} untuk menampilkannya lagi."
        ),
    };
    signed(None, &text)
}

/// Mengapa sebuah balasan pasti tidak terkirim, dan yang bisa dilakukan orangnya.
fn unsent(code: &str) -> &'static str {
    match code {
        "element_missing" => {
            "Percakapannya tidak terlihat di daftar percakapan. Tampilkan daftarnya di komputer, lalu tekan Kirim lagi."
        }
        "element_ambiguous" => {
            "Ada lebih dari satu percakapan dengan nama itu, jadi penerimanya tidak pasti."
        }
        "target_moved" => "Percakapan yang terbuka bukan yang dituju, atau jendelanya bergeser.",
        "field_unproven" => "Kolom pesannya tidak bisa dipastikan.",
        "field_occupied" => {
            "Kolom pesannya sudah berisi tulisan lain. Kosongkan dulu di komputer, lalu tekan Kirim lagi."
        }
        "text_altered" => {
            "Tulisan di kolom pesannya tidak sama dengan yang Anda setujui, jadi dibatalkan. Jangan mengetik di komputer \
             selama balasannya dikirim."
        }
        "not_sent" => "Aplikasinya tidak menerima Enter, jadi tulisannya ditarik lagi.",
        "person_active" => {
            "Mouse atau papan ketik komputernya sedang dipakai, jadi pesannya tidak dikirim. Tekan Kirim lagi bila sudah \
             selesai."
        }
        "approval_expired" => {
            "Waktunya 5 menit sesudah tombol ditekan sudah lewat, atau izinnya berubah. Tekan Kirim lagi."
        }
        _ => stopped(code),
    }
}

/// Tanpa judul, supaya nama aplikasi atau percakapannya tidak ikut.
pub fn held(facts: &TaskFacts, is_stuck: bool) -> String {
    let what = if is_stuck {
        format!("Tugas {} belum bisa diselesaikan, dan penjelasannya sudah ditulis.", facts.reference)
    } else {
        format!("Laporan untuk tugas {} sudah jadi.", facts.reference)
    };
    facts.signed(&format!(
        "{what} Bahannya berasal dari aplikasi lain di komputer Anda, jadi isinya baru dikirim ke Telegram bila Anda \
         menekan tombol di bawah. Tombolnya berlaku 24 jam."
    ))
}

/// Kabar kantor. `name` adalah nama agen dengan perannya, judul jadwalnya, atau aplikasi yang dipantau.
pub fn office(event: OfficeEvent, name: Option<&str>, code: Option<&str>) -> String {
    let titled = || name.map_or("Jadwal".into(), |name| format!("Jadwal “{}”", short(name, TITLE_CHARS)));
    match event {
        OfficeEvent::Locked => signed(
            None,
            "COSMUS di komputer terkunci. Tugas dengan model di komputer dan aplikasi dengan izin Langsung baca tetap \
             dikerjakan selama komputernya sendiri tidak terkunci. Tombol Kirim ke cloud dan Kirim untuk balasan juga \
             tetap berlaku. Persetujuan lain menunggu sampai kunci COSMUS dibuka.",
        ),
        OfficeEvent::Stopped => signed(
            None,
            "Otomasi dihentikan. Aplikasi lain tidak dibaca atau disentuh sampai Anda menekan Aktifkan otomasi di \
             komputer.",
        ),
        OfficeEvent::Released => {
            signed(None, "Otomasi diizinkan berjalan lagi. Agen bisa membaca aplikasi yang Anda setujui.")
        }
        OfficeEvent::AgentJoined => {
            signed(name, "Bergabung dengan tim. Beri tugas dengan /task lalu nama saya.")
        }
        OfficeEvent::AgentPaused => signed(
            name,
            "Dinonaktifkan. Tugas yang sedang berjalan diselesaikan, tetapi tugas baru tidak diterima.",
        ),
        OfficeEvent::AgentResumed => signed(name, "Aktif lagi dan siap menerima tugas."),
        OfficeEvent::AgentLeft => signed(name, "Keluar dari tim. Riwayat pekerjaannya tetap tersimpan."),
        OfficeEvent::ScheduleHeld => {
            signed(None, &format!("{} tidak berjalan. {}", titled(), unfired(code.unwrap_or_default())))
        }
        OfficeEvent::ScheduleDrafted => signed(
            None,
            &format!(
                "{} sudah membuat tugasnya, tetapi belum ada model AI di komputer untuk mengerjakannya. Lihat kodenya \
                 dengan /tasks.",
                titled()
            ),
        ),
        OfficeEvent::VigilMet => signed(
            None,
            &format!(
                "Pantauan di {} terpenuhi. Yang terlihat ada di halaman Otomasi di komputer, karena isi jendelanya \
                 tidak dikirim ke sini.",
                watched(name)
            ),
        ),
        OfficeEvent::VigilEnded => {
            let why = match code {
                None => "waktunya habis dan syaratnya belum terpenuhi",
                Some("restarted") => "COSMUS sempat tertutup, jadi yang muncul selama itu tidak terlihat",
                Some("stopped") => "otomasi dihentikan",
                Some(_) => "aplikasinya atau izinnya berubah",
            };
            signed(None, &format!("Pantauan di {} berakhir: {why}.", watched(name)))
        }
    }
}

fn watched(name: Option<&str>) -> String {
    name.map_or_else(|| "sebuah aplikasi".into(), |name| short(name, TITLE_CHARS))
}

/// Mengapa sebuah jadwal tidak berjalan.
fn unfired(code: &str) -> &'static str {
    match code {
        "late" => "COSMUS tertutup, komputernya tidur, atau sesinya tidak berlaku saat itu.",
        "still_waiting" => "Yang sebelumnya masih menunggu jawaban Anda.",
        "stopped" => "Otomasi sedang dihentikan.",
        "FORBIDDEN" => "Akses pembuatnya tidak lagi mengizinkannya.",
        _ => "Alasannya ada di halaman Otomasi di komputer.",
    }
}

fn capitalized(text: &str) -> String {
    let mut rest = text.chars();
    rest.next().map_or_else(String::new, |first| first.to_uppercase().chain(rest).collect())
}

pub fn cloud(facts: &TaskFacts, question: &CloudQuestion) -> String {
    let CloudQuestion { host, model, results, excerpts, readings, .. } = question;
    let mut sent = vec!["judul dan instruksi tugasnya".to_owned()];
    for (count, what) in [
        (results, "hasil tugas sebelumnya"),
        (excerpts, "cuplikan dokumen"),
        (readings, "bacaan dari aplikasi lain"),
    ] {
        if *count > 0 {
            sent.push(format!("{count} {what}"));
        }
    }
    let (what, sign, afterwards) = match facts.crew.as_ref().filter(|_| question.is_check) {
        Some(crew) => (
            format!("hasil {} ke model cloud untuk diperiksa", facts.name()),
            Some(format!("{} · QA", crew.checker)),
            "Bila tidak dijawab, hasilnya dikirim ke sini tanpa pemeriksaan.".to_owned(),
        ),
        None => (
            format!("{} ke model cloud", facts.name()),
            facts.sign.clone(),
            format!("Sesudah itu kirim /work {} cloud.", facts.reference),
        ),
    };
    let cost =
        question.cost.map_or_else(String::new, |cost| format!("\nBiaya paling banyak {}", about(cost)));
    let text = format!(
        "Minta izin mengirim {what}.\n\nTujuan: {host}\nModel: {model}\nYang dikirim: {}, seluruhnya {} huruf\nPaling \
         banyak {} token masukan dan {} token jawaban{cost}\n\nIsi lengkapnya bisa dilihat di halaman tugas di komputer. \
         Tombol ini berlaku 5 menit. {afterwards}",
        sent.join(", "),
        crate::report::grouped(i64::try_from(question.characters).unwrap_or(i64::MAX)),
        crate::report::grouped(question.input_ceiling),
        crate::report::grouped(question.output_tokens),
    );
    signed(sign.as_deref(), &text)
}

/// Kosong bila tidak muat di satu pesan, karena yang terpotong tidak boleh disetujui.
pub fn consent(facts: &ConsentFacts) -> Option<String> {
    let what = match facts.step {
        None => format!("Setujui rencana run {}?", facts.reference),
        Some((number, all)) => format!("Setujui langkah {number} dari {all}, run {}?", facts.reference),
    };
    let mut text = format!("COSMUS\n{what}\n\nWorkflow: {}\nAkibat: {}\n", facts.title, facts.risk);
    for line in &facts.lines {
        let _ = write!(text, "\n{line}");
    }
    if let Some((agent, wanted)) = &facts.report {
        let agent = agent.as_deref().unwrap_or("agen yang Anda pilih nanti");
        let _ = write!(text, "\n\nSesudahnya {agent} menulis laporan: {wanted}");
    }
    if facts.can_be_direct {
        text.push_str(
            "\n\nSupaya aplikasi ini langsung dibaca tanpa ditanya, nyalakan Langsung baca di izin aplikasinya di \
             komputer.",
        );
    }
    if facts.step.is_none() {
        text.push_str(
            "\n\nTiap langkah yang mengubah atau membuka sesuatu masih ditanyakan lagi satu per satu.",
        );
    }
    text.push_str("\n\nTombol ini berlaku 5 menit. Jangan memakai komputernya selama langkahnya berjalan.");
    (text.encode_utf16().count() <= TEXT_CHARS).then_some(text)
}

pub fn at_desk(reference: &str) -> String {
    format!(
        "COSMUS\nRun {reference} menunggu persetujuan, tetapi isinya terlalu panjang untuk satu pesan. Jawab di komputer, \
         supaya semuanya terbaca."
    )
}

/// `title` adalah judul workflow yang ditulis orangnya.
pub fn flow(reference: &str, title: &str, event: FlowEvent, code: Option<&str>, steps: usize) -> String {
    let name = format!("“{}” ({reference})", short(title, TITLE_CHARS));
    let text = match event {
        FlowEvent::Waiting => format!("{name} menunggu persetujuan Anda."),
        FlowEvent::WaitingLocked => format!(
            "{name} menunggu persetujuan. COSMUS sedang terkunci. Buka kuncinya di komputer, lalu tekan Aktifkan otomasi \
             di halaman Otomasi. Pertanyaannya menyusul di sini."
        ),
        FlowEvent::WaitingStopped => format!(
            "{name} menunggu persetujuan, tetapi otomasi sedang dihentikan. Tekan Aktifkan otomasi di halaman Otomasi di \
             komputer. Pertanyaannya menyusul di sini."
        ),
        FlowEvent::Step => {
            format!("Menjalankan langkah {} dari {steps} di {name}.", code.unwrap_or("berikutnya"))
        }
        FlowEvent::Done => format!("{name} selesai."),
        FlowEvent::Ended => format!("{name} berhenti. {}", stopped(code.unwrap_or_default())),
        FlowEvent::Cancelled => format!("{name} dibatalkan."),
        FlowEvent::Unsure => {
            format!(
                "{name} berhenti di langkah yang hasilnya belum pasti. Periksa aplikasinya, lalu jawab di komputer."
            )
        }
    };
    signed(None, &text)
}
