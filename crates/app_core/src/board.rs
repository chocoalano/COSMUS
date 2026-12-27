//! Isi workspace yang sedang dilihat. Disusun ulang setelah tiap perubahan, lalu dibaca layar tanpa menyentuh
//! database.

use std::collections::HashMap;

use cosmus_ai_gateway::Model;
use cosmus_domain::phrase::folded;
use cosmus_storage_sqlite::{
    ActivityFilter, ActivityPage, AppGrant, Archive, Assignment, AuditEntry, BackupState, Connector,
    ControlRun, Costs, Document, Flow, Hit, Ledger, LedgerFilter, MissionRun, ModelProfile, Phrase, Project,
    Pulse, ReadyWork, Schedule, StoreError, Task, TaskDetail, Version, VigilRun, Workflow, Workspace,
};

use crate::{
    Inbox, Telegram,
    plans::{self, Judged},
};

/// Bagian dokumen yang dibaca sekali tampil, sama dengan cuplikan terpanjang.
pub const PAGE_CHARS: usize = cosmus_domain::work::EXCERPT_CHARS;
const AUDIT_SHOWN: usize = 20;
const FLOWS_SHOWN: usize = 20;
const CONTROLS_SHOWN: usize = 10;
const VIGILS_SHOWN: usize = 10;
const MISSIONS_SHOWN: usize = 10;
/// Aktivitas terbaru di Kantor.
const RECENT_SHOWN: usize = 8;

/// Pilihan di layar. ID yang tidak ada di workspace ini dilepas.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct View {
    pub project_id: Option<String>,
    pub task_id: Option<String>,
    /// Versi dokumen yang dibaca, dan nomor karakter awalnya.
    pub reading: Option<(String, usize)>,
    pub query: String,
    pub usage: LedgerFilter,
    pub history: ActivityFilter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    pub view: View,
    pub projects: Vec<Project>,
    pub archive: Archive,
    /// Tugas proyek yang dipilih.
    pub tasks: Vec<Task>,
    pub detail: Option<TaskDetail>,
    /// Usulan langkah tiap run tugas yang dipilih, yang belum menjadi workflow: jumlah langkahnya, atau yang membuatnya
    /// belum bisa dipakai. Diperiksa terhadap izin aplikasinya sekarang.
    pub plans: Vec<Judged>,
    pub documents: Vec<Document>,
    pub reading: Option<Reading>,
    pub hits: Vec<Hit>,
    pub ledger: Ledger,
    /// Token kerja seluruh workspace, tanpa saringan.
    pub work_tokens: i64,
    /// XP tiap agen yang pernah memperolehnya.
    pub xp: HashMap<String, i64>,
    /// Pekerjaan tiap agen dari semua proyek.
    pub assignments: HashMap<String, Assignment>,
    /// Tugas yang siap dari semua proyek, supaya bisa dimulai dari Kantor.
    pub ready: Vec<ReadyWork>,
    pub backup: BackupState,
    pub audit_is_intact: bool,
    pub audit: Vec<AuditEntry>,
    /// Tanpa saringan.
    pub recent: ActivityPage,
    pub history: ActivityPage,
    pub pulse: Pulse,
    /// Model di perangkat ini yang siap dipakai. Tanpa model hanya tugas aturan dan cloud yang bisa dijalankan.
    pub local: Vec<Model>,
    /// Model lokal yang pernah dipakai dan koneksi cloud yang aktif di workspace ini.
    pub models: Vec<ModelProfile>,
    /// Izin workspace ini untuk mengirim isi ke provider cloud.
    pub is_cloud_allowed: bool,
    /// Biaya model cloud hari ini dan bulan ini, bersama batasnya. Diisi terpisah, karena harinya berganti walaupun
    /// databasenya tidak berubah.
    pub costs: Costs,
    /// Tugas model yang dimulai tanpa cuplikan merujuk hasil yang sudah disetujui.
    pub recalls: bool,
    /// Sesi Kendali AI yang baru direkam.
    pub records: bool,
    /// Frasa singkat dan tulisan panjangnya.
    pub phrases: Vec<Phrase>,
    /// Aplikasi yang terdaftar untuk otomasi.
    pub targets: Vec<AppGrant>,
    pub workflows: Vec<Workflow>,
    pub schedules: Vec<Schedule>,
    /// Run otomasi, yang terbaru lebih dulu.
    pub flows: Vec<Flow>,
    /// Sesi Kendali AI, yang masih berjalan lebih dulu.
    pub controls: Vec<ControlRun>,
    /// Pantauan layar, yang masih berjalan lebih dulu.
    pub vigils: Vec<VigilRun>,
    pub connectors: Vec<Connector>,
    /// Pekerjaan dengan connector, yang masih berjalan lebih dulu.
    pub missions: Vec<MissionRun>,
    pub inbox: Inbox,
    pub telegram: Telegram,
}

/// Satu bagian dari satu versi dokumen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub document_id: String,
    pub title: String,
    pub versions: Vec<Version>,
    pub version: Version,
    pub start: usize,
    pub text: String,
}

impl Board {
    /// Frasa yang sama persis dengan seluruh `text`.
    pub fn phrase_for(&self, text: &str) -> Option<&Phrase> {
        let wanted = folded(text);
        self.phrases.iter().find(|phrase| folded(&phrase.phrase) == wanted)
    }

    /// `known` adalah papan sebelumnya bila databasenya belum berubah sejak itu. Yang tidak bergantung pada pilihan di
    /// layar lalu tidak dibaca lagi.
    pub(crate) fn of(
        workspace: &Workspace,
        mut view: View,
        audit_is_intact: bool,
        local: Vec<Model>,
        inbox: Inbox,
        telegram: Telegram,
        known: Option<&Self>,
    ) -> Result<Self, StoreError> {
        let projects = known.map_or_else(|| workspace.projects(), |known| Ok(known.projects.clone()))?;
        if !projects.iter().any(|project| Some(&project.id) == view.project_id.as_ref()) {
            view.project_id = projects.first().map(|project| project.id.clone());
        }
        let project = view.project_id.clone().unwrap_or_default();
        let same_project = known.filter(|known| known.view.project_id == view.project_id);
        let tasks = same_project.map_or_else(|| workspace.tasks(&project), |same| Ok(same.tasks.clone()))?;
        view.task_id = view.task_id.filter(|id| tasks.iter().any(|task| task.id == *id));
        let detail = match same_project.filter(|same| same.view.task_id == view.task_id) {
            Some(same) => same.detail.clone(),
            None => view.task_id.as_ref().map(|id| workspace.task_detail(id)).transpose()?,
        };
        let plans = match same_project.filter(|same| same.view.task_id == view.task_id) {
            Some(same) => same.plans.clone(),
            None => detail
                .as_ref()
                .map(|detail| plans::judged(workspace, detail))
                .transpose()?
                .unwrap_or_default(),
        };

        let documents =
            same_project.map_or_else(|| workspace.documents(&project), |same| Ok(same.documents.clone()))?;
        let reading = match view.reading.take() {
            Some((version, start)) => read(workspace, &project, &documents, &version, start)?,
            None => None,
        };
        view.reading = reading.as_ref().map(|reading| (reading.version.id.clone(), reading.start));
        let history = match known.filter(|known| known.view.history == view.history) {
            Some(known) => known.history.clone(),
            None => workspace.activities(&view.history)?,
        };
        view.history.page = history.page;
        let hits = match same_project.filter(|same| same.view.query == view.query) {
            Some(same) => same.hits.clone(),
            None => workspace.search(&project, &view.query)?,
        };
        let ledger = match known.filter(|known| known.view.usage == view.usage) {
            Some(known) => known.ledger.clone(),
            None => workspace.usage(&view.usage)?,
        };
        if let Some(known) = known {
            return Ok(Self {
                view,
                projects,
                tasks,
                detail,
                plans,
                documents,
                reading,
                hits,
                ledger,
                history,
                audit_is_intact,
                local,
                inbox,
                telegram,
                ..known.clone()
            });
        }
        let latest = ActivityFilter { per_page: RECENT_SHOWN, ..ActivityFilter::default() };
        Ok(Self {
            recent: workspace.activities(&latest)?,
            history,
            pulse: workspace.pulse()?,
            hits,
            ledger,
            archive: workspace.archive()?,
            work_tokens: workspace.work_tokens()?,
            xp: workspace.agent_xp()?,
            assignments: workspace.assignments()?,
            ready: workspace.ready_work()?,
            models: workspace.profiles()?,
            is_cloud_allowed: workspace.is_cloud_allowed()?,
            costs: Costs::default(),
            recalls: workspace.recalls()?,
            records: workspace.records()?,
            phrases: workspace.phrases()?,
            targets: workspace.targets()?,
            workflows: workspace.workflows()?,
            schedules: workspace.schedules()?,
            flows: workspace.flows(FLOWS_SHOWN)?,
            controls: workspace.control_runs(CONTROLS_SHOWN)?,
            vigils: workspace.vigils(VIGILS_SHOWN)?,
            connectors: workspace.connectors()?,
            missions: workspace.mission_runs(MISSIONS_SHOWN)?,
            backup: workspace.backup_state()?,
            audit: workspace.audit_events(AUDIT_SHOWN)?,
            audit_is_intact,
            local,
            inbox,
            telegram,
            projects,
            tasks,
            detail,
            plans,
            documents,
            reading,
            view,
        })
    }
}

fn read(
    workspace: &Workspace,
    project: &str,
    documents: &[Document],
    version: &str,
    start: usize,
) -> Result<Option<Reading>, StoreError> {
    let document = match workspace.document_of(project, version) {
        Err(StoreError::Missing) => return Ok(None),
        id => id?,
    };
    let Some(document) = documents.iter().find(|known| known.id == document) else { return Ok(None) };
    let versions = workspace.versions(&document.id)?;
    let Some(version) = versions.iter().find(|known| known.id == version).cloned() else { return Ok(None) };
    let start = start.min(version.chars.saturating_sub(1));
    Ok(Some(Reading {
        document_id: document.id.clone(),
        title: document.title.clone(),
        text: workspace.version_part(project, &version.id, start, PAGE_CHARS)?,
        versions,
        version,
        start,
    }))
}
