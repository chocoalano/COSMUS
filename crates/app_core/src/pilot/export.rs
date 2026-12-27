//! Data kerja peserta sesudah uji coba: diekspor dalam format terbuka, atau dihapus.
//!
//! Keduanya berjalan tanpa lisensi, karena datanya milik peserta. Gantinya adalah bukti kehadiran di perangkat ini,
//! dan tidak ada pekerjaan yang bisa dimulai dari sini.

use std::{path::Path, sync::PoisonError};

use cosmus_presence::{Proof, Purpose};
use cosmus_sso_client::SessionError;
use cosmus_storage_sqlite::{Actor, Outcome, Principal, StoreError, Workspace};
use serde_json::{Value, json};

use super::{PILOT_ISSUER, PilotError, write_whole};
use crate::AppService;

impl AppService {
    /// Menulis tugas, hasil, dan dokumen dari semua ruang kerja ke satu file JSON. Kunci API, lisensi, token, dan
    /// catatan audit tidak ikut. Mengembalikan jumlah tugasnya.
    pub fn export_work(&self, destination: &Path, proof: &Proof) -> Result<usize, PilotError> {
        if !proof.is_for(Purpose::ExportBackup) {
            return Err(SessionError::ProofRefused.into());
        }
        let account = self.pilot_account()?;
        let entries = self.registry().workspaces(&account.id)?;
        let (mut places, mut count) = (Vec::new(), 0);
        for entry in entries.iter().filter(|entry| entry.is_ready) {
            let binding = self.registry().workspace_binding(&account.id, &entry.id)?;
            let workspace = Workspace::open(&self.data_dir, &*self.vault, &binding)?;
            let mut projects = Vec::new();
            for project in workspace.projects()? {
                let tasks = tasks_of(&workspace, &project.id)?;
                count += tasks.len();
                let documents = documents_of(&workspace, &project.id)?;
                projects.push(json!({ "nama": project.name, "tugas": tasks, "dokumen": documents }));
            }
            places.push(json!({ "ruang_kerja": entry.title, "proyek": projects }));
        }
        let now_ms = self.now_ms();
        let content = json!({
            "format": "cosmus/data-kerja/v1",
            "peserta": account.subject,
            "diekspor": super::moment(now_ms),
            "isi": places,
        });
        let bytes = serde_json::to_vec_pretty(&content).expect("isi JSON selalu bisa ditulis");
        write_whole(destination, &bytes).map_err(PilotError::NotWritten)?;
        self.registry().record_pilot(
            "pilot.work_exported",
            Outcome::Allowed,
            json!({ "tasks": count }),
            now_ms,
        )?;
        Ok(count)
    }

    /// Menghapus semua ruang kerja, salinannya, dan kuncinya, termasuk kunci API dan token bot di dalamnya. Bukti
    /// persetujuan tidak ikut terhapus. Yang terhenti di tengah diselesaikan saat aplikasi dibuka lagi.
    pub fn erase_work(&self, proof: &Proof) -> Result<usize, PilotError> {
        if !proof.is_for(Purpose::EraseData) {
            return Err(SessionError::ProofRefused.into());
        }
        let account = self.pilot_account()?;
        let session = self.registry().current_session()?.ok_or(PilotError::NotYet)?;
        let now_ms = self.now_ms();
        let by = Actor { principal_id: &account.id, session_id: &session.id, now_ms };
        *self.open() = None;
        let _one = self.restoring.lock().unwrap_or_else(PoisonError::into_inner);
        let entries = self.registry().workspaces(&account.id)?;
        for entry in &entries {
            self.registry().delete_workspace(&by, "os_local_auth", &entry.id, &entry.title)?;
            self.forget_workspace(&entry.id);
        }
        self.registry().finish_deletions(&self.data_dir, &*self.vault, now_ms)?;
        let details = json!({ "workspaces": entries.len() });
        self.registry().record_pilot("pilot.work_erased", Outcome::Allowed, details, now_ms)?;
        Ok(entries.len())
    }

    /// Akun peserta, tanpa sesi yang hidup.
    fn pilot_account(&self) -> Result<Principal, PilotError> {
        self.pilot()?;
        let session = self.registry().current_session()?;
        let account = session.map(|session| session.principal).ok_or(PilotError::NotYet)?;
        if account.issuer == PILOT_ISSUER { Ok(account) } else { Err(PilotError::NotYet) }
    }
}

fn tasks_of(workspace: &Workspace, project: &str) -> Result<Vec<Value>, StoreError> {
    let tasks = workspace.tasks(project)?;
    let tasks = tasks.iter().map(|task| {
        let detail = workspace.task_detail(&task.id)?;
        let runs: Vec<_> = detail
            .runs
            .iter()
            .map(|run| {
                json!({
                    "status": run.status.as_str(),
                    "dibuat": super::moment(run.queued_at_ms),
                    "pemeriksaan_qa": run.is_check,
                    "hasil": run.result,
                    "hasil_terpotong": run.partial,
                    "catatan_peninjau": run.review.as_ref().map(|review| &review.note),
                })
            })
            .collect();
        Ok(json!({
            "judul": task.title,
            "instruksi": task.instructions,
            "status": task.status.as_str(),
            "pengerjaan": runs,
        }))
    });
    tasks.collect()
}

fn documents_of(workspace: &Workspace, project: &str) -> Result<Vec<Value>, StoreError> {
    let documents = workspace.documents(project)?;
    let documents = documents.iter().map(|document| {
        let text = workspace.version_text(project, &document.latest.id)?;
        Ok(json!({ "judul": document.title, "versi": document.latest.number, "isi": text }))
    });
    documents.collect()
}
