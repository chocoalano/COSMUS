//! Command untuk proyek, tugas, tinjauan, dan sumber. Tiap command memeriksa sesi, role, lalu versinya.

use std::path::Path;

use cosmus_domain::work::{Ability, Role, TITLE_CHARS, Template};
use cosmus_sso_client::Need;
use cosmus_storage_sqlite::{
    Actor, Agent, Cancel, Impact, Item, Limits, NewDocument, NewReview, RunRequest, Source, StoreError,
    TaskDraft, Terms, Workspace,
};

use crate::{AppError, AppService, Imported, Open, Part, View, actor, import};

const OUTPUT_TOKENS: i64 = 2_048;
const IMPORT: &str = "document.import";

/// Batas satu run lokal. Masukan dan keluaran bersama-sama tidak pernah melebihi konteks modelnya.
pub fn local_limits(context_tokens: i64) -> Limits {
    let output_tokens = OUTPUT_TOKENS.min(context_tokens / 4);
    Limits { input_tokens: context_tokens - output_tokens, output_tokens, model_calls: 1 }
}

const EXAMPLE_FACTS: &str = "\
# Catatan produk

Produk: Kopi Susu Pagi.
Harga: Rp18.000.
Buka setiap hari pukul 07.00.
";

/// Yang terjadi saat sebuah tugas dimulai dari luar halamannya.
enum Begun {
    Run(String),
    Lacking,
    NoModel,
}

/// Bahan pengerjaan terakhirnya, tanpa dokumen yang sudah dihapus.
fn last_sources(workspace: &Workspace, task_id: &str) -> Result<Vec<Source>, StoreError> {
    let last = workspace.task_detail(task_id)?.runs.into_iter().find(|run| !run.is_check);
    let used = last.map(|run| run.sources).unwrap_or_default().into_iter();
    Ok(used.filter(|used| !used.is_gone).map(|used| used.source).collect())
}

impl AppService {
    /// Menjalankan `body` bila role anggota mengizinkannya. Penolakan karena role ikut tercatat di audit.
    pub(crate) fn change<T>(
        &self,
        ability: Ability,
        action: &str,
        body: impl FnOnce(&Workspace, &Actor<'_>) -> Result<T, StoreError>,
    ) -> Result<T, AppError> {
        self.change_with(Need::Local, ability, action, body)
    }

    /// Seperti [`Self::change`], untuk tindakan yang membutuhkan sesi yang baru dibenarkan ESAS.
    pub(crate) fn change_now<T>(
        &self,
        ability: Ability,
        action: &str,
        body: impl FnOnce(&Workspace, &Actor<'_>) -> Result<T, StoreError>,
    ) -> Result<T, AppError> {
        self.change_with(Need::Fresh, ability, action, body)
    }

    pub(crate) fn change_with<T>(
        &self,
        need: Need,
        ability: Ability,
        action: &str,
        body: impl FnOnce(&Workspace, &Actor<'_>) -> Result<T, StoreError>,
    ) -> Result<T, AppError> {
        self.change_open(need, ability, action, |open, by| body(&open.workspace, by))
    }

    /// Seperti [`Self::change`], untuk yang juga mengubah keadaan di luar database.
    pub(crate) fn change_open<T>(
        &self,
        need: Need,
        ability: Ability,
        action: &str,
        body: impl FnOnce(&mut Open, &Actor<'_>) -> Result<T, StoreError>,
    ) -> Result<T, AppError> {
        self.settle();
        let session = self.sessions.authorize(need)?;
        self.must_offer_for(action)?;
        let mut open = self.open();
        let open = open.as_mut().ok_or(StoreError::Missing)?;
        let by = actor(&session);
        let role = open.workspace.role_of(by.principal_id)?.ok_or(StoreError::Missing)?;
        let done = if Role::parse(&role).is_some_and(|role| role.can(ability)) {
            body(open, &by).map_err(AppError::from)
        } else {
            open.workspace.record_denial(&by, action)?;
            Err(AppError::Forbidden)
        };
        // Juga setelah gagal, supaya layar menampilkan versi yang membuat permintaan itu ditolak.
        self.refresh(open)?;
        done
    }

    /// Mengganti yang sedang dilihat.
    pub fn look(&self, view: View) -> Result<(), AppError> {
        self.settle();
        self.sessions.authorize(Need::Local)?;
        let mut open = self.open();
        let open = open.as_mut().ok_or(StoreError::Missing)?;
        open.view = view;
        self.refresh(open)
    }

    // Proyek dan tugas

    pub fn create_project(&self, name: &str, request_key: &str) -> Result<String, AppError> {
        self.change(Ability::ChangeWork, "project.create", |workspace, by| {
            workspace.create_project(by, name, request_key)
        })
    }

    pub fn archive_project(&self, id: &str, expected_version: i64) -> Result<(), AppError> {
        self.change(Ability::ChangeWork, "project.archive", |workspace, by| {
            workspace.archive_project(by, id, expected_version)
        })
    }

    pub fn create_task(
        &self,
        project_id: &str,
        draft: &TaskDraft<'_>,
        request_key: &str,
    ) -> Result<String, AppError> {
        self.change(Ability::ChangeWork, "task.create", |workspace, by| {
            workspace.create_task(by, project_id, draft, request_key)
        })
    }

    pub fn update_task(
        &self,
        id: &str,
        expected_version: i64,
        draft: &TaskDraft<'_>,
    ) -> Result<(), AppError> {
        self.change(Ability::ChangeWork, "task.update", |workspace, by| {
            workspace.update_task(by, id, expected_version, draft)
        })
    }

    /// `releasing` adalah tugas menunggu yang tadi dilihat pengguna dan boleh dilepas dari tugas ini.
    pub fn archive_task(
        &self,
        id: &str,
        expected_version: i64,
        releasing: &[String],
    ) -> Result<(), AppError> {
        self.change(Ability::ChangeWork, "task.archive", |workspace, by| {
            workspace.archive_task(by, id, expected_version, releasing)
        })
    }

    // Penghapusan

    /// Yang ikut terpengaruh bila sesuatu dihapus. Dihitung ulang saat penghapusannya dijalankan.
    pub fn impact(&self, item: Item<'_>) -> Result<Impact, AppError> {
        self.settle();
        self.sessions.authorize(Need::Local)?;
        Ok(self.open().as_ref().ok_or(StoreError::Missing)?.workspace.impact(item)?)
    }

    pub fn delete_task(&self, id: &str, expected_version: i64, releasing: &[String]) -> Result<(), AppError> {
        self.change(Ability::ChangeWork, "task.delete", |workspace, by| {
            workspace.delete_task(by, id, expected_version, releasing)
        })
    }

    pub fn delete_document(&self, id: &str, expected_latest: i64) -> Result<(), AppError> {
        self.change(Ability::ChangeWork, "document.delete", |workspace, by| {
            workspace.delete_document(by, id, expected_latest)
        })
    }

    /// `name` diketik pengguna. Hanya untuk proyek yang sudah diarsipkan.
    pub fn delete_project(&self, id: &str, expected_version: i64, name: &str) -> Result<(), AppError> {
        self.change(Ability::ChangeWork, "project.delete", |workspace, by| {
            workspace.delete_project(by, id, expected_version, name)
        })
    }

    pub fn reopen_project(&self, id: &str, expected_version: i64) -> Result<(), AppError> {
        self.change(Ability::ChangeWork, "project.reopen", |workspace, by| {
            workspace.reopen_project(by, id, expected_version)
        })
    }

    /// Memasukkan satu run ke antrean. Jenis tugas menentukan apakah aturan atau model yang mengerjakannya. Tanpa
    /// `model_ref` dipakai model lokal yang pertama.
    pub fn start_task(
        &self,
        task_id: &str,
        expected_version: i64,
        model_ref: Option<&str>,
        sources: &[Source],
        request_key: &str,
    ) -> Result<String, AppError> {
        let started = self.change(Ability::ChangeWork, "run.start", |workspace, by| {
            let kind = workspace.kind_of_task(task_id)?;
            let Some(chosen) = self.on_device(workspace, kind, model_ref, by.now_ms)? else {
                return Ok(None);
            };
            let request = RunRequest { task_id, expected_version, how: chosen.how(), sources, request_key };
            workspace.start_run(by, &request).map(Some)
        })?;
        self.wake.notify_one();
        started.ok_or(AppError::NoModel)
    }

    /// Memulai tugas dari luar halamannya. Tanpa `sources`, bahannya sama dengan pengerjaan terakhirnya. `None` bila
    /// isinya masih harus dibaca dari aplikasi lain, dan tidak ada yang dimulai.
    pub fn start_ready(
        &self,
        task_id: &str,
        expected_version: i64,
        model_ref: Option<&str>,
        sources: Option<&[Source]>,
        request_key: &str,
    ) -> Result<Option<String>, AppError> {
        let started = self.change(Ability::ChangeWork, "run.start", |workspace, by| {
            if self.offers(Part::Apps) && workspace.lack_of(task_id)?.is_some() {
                return Ok(Begun::Lacking);
            }
            let last = match sources {
                Some(_) => Vec::new(),
                None => last_sources(workspace, task_id)?,
            };
            let kind = workspace.kind_of_task(task_id)?;
            let Some(chosen) = self.on_device(workspace, kind, model_ref, by.now_ms)? else {
                return Ok(Begun::NoModel);
            };
            let sources = sources.unwrap_or(&last);
            let request = RunRequest { task_id, expected_version, how: chosen.how(), sources, request_key };
            workspace.start_run(by, &request).map(Begun::Run)
        })?;
        match started {
            Begun::Run(id) => {
                self.wake.notify_one();
                Ok(Some(id))
            }
            Begun::Lacking => Ok(None),
            Begun::NoModel => Err(AppError::NoModel),
        }
    }

    /// Run yang antre langsung batal. Yang sedang berjalan diminta berhenti, dan statusnya menyusul.
    pub fn cancel_run(&self, run_id: &str) -> Result<(), AppError> {
        let cancel =
            self.change(Ability::ChangeWork, "run.cancel", |workspace, by| workspace.cancel_run(by, run_id))?;
        if cancel == Cancel::Asked {
            self.stop_running(run_id);
        }
        Ok(())
    }

    /// Keputusan manusia atas satu hasil. Mengembalikan XP yang diberikan.
    pub fn review(&self, review: &NewReview<'_>) -> Result<i64, AppError> {
        self.change(Ability::Review, "task.review", |workspace, by| workspace.review(by, review))
    }

    // Sumber

    /// Menyimpan tulisan sebuah berkas sebagai sumber. Berkasnya sendiri tidak disimpan.
    pub fn import_file(
        &self,
        project_id: &str,
        path: &Path,
        request_key: &str,
    ) -> Result<Imported, AppError> {
        let file = self.read_for_import(path)?;
        let title: String = file.title.chars().take(TITLE_CHARS).collect();
        let new = NewDocument { title: &title, kind: file.kind, text: &file.text };
        let id = self.change(Ability::ChangeWork, IMPORT, |workspace, by| {
            workspace.import_document(by, project_id, &new, request_key)
        })?;
        Ok(Imported { id, notes: file.notes })
    }

    /// Berkasnya baru dibuka sesudah hak orangnya pasti, dan ruang kerjanya tidak ikut menunggu selama dibaca.
    fn read_for_import(&self, path: &Path) -> Result<import::Text, AppError> {
        self.change(Ability::ChangeWork, IMPORT, |_, _| Ok(()))?;
        Ok(import::read(path)?)
    }

    /// Mengizinkan atau melarang tugas baru merujuk hasil yang sudah disetujui. Hasilnya tetap disimpan.
    pub fn set_recalls(&self, is_on: bool) -> Result<(), AppError> {
        self.change(Ability::ChangeWork, "knowledge.recall", |workspace, by| workspace.set_recalls(by, is_on))
    }

    /// Menambah versi dari file. Versi lama dan cuplikan yang memakainya tidak berubah.
    pub fn import_version(
        &self,
        document_id: &str,
        expected_latest: i64,
        path: &Path,
    ) -> Result<Imported, AppError> {
        let file = self.read_for_import(path)?;
        let id = self.change(Ability::ChangeWork, IMPORT, |workspace, by| {
            workspace.add_version(by, document_id, expected_latest, &file.text)
        })?;
        Ok(Imported { id, notes: file.notes })
    }

    /// Proyek contoh: brief, naskah, lalu checklist lokal. Permintaan yang terhenti dilanjutkan dengan kunci yang
    /// sama.
    pub fn create_example(&self, request_key: &str) -> Result<String, AppError> {
        let id = self.change(Ability::ChangeWork, "project.create", |workspace, by| {
            let agents = workspace.agents()?;
            let agent = |role: &str| {
                let fits = |agent: &&Agent| agent.role_key == role && agent.is_active;
                agents.iter().find(fits).map(|agent| agent.id.as_str())
            };
            let key = |part: &str| format!("{request_key}/{part}");
            let project = workspace.create_project(by, "Contoh: promosi kopi", request_key)?;
            let notes = NewDocument { title: "Catatan produk", kind: "markdown", text: EXAMPLE_FACTS };
            workspace.import_document(by, &project, &notes, &key("sumber"))?;
            let brief = TaskDraft {
                title: "Brief promosi",
                instructions: "Susun brief promosi untuk Kopi Susu Pagi, harga Rp18.000, buka pukul 07.00.",
                agent_id: agent("planner"),
                template: Template::Brief,
                waits_for: &[],
                terms: Terms::default(),
            };
            let brief = [workspace.create_task(by, &project, &brief, &key("brief"))?];
            let script = TaskDraft {
                title: "Naskah promosi",
                instructions: "Tulis naskah 30 detik dari brief yang sudah disetujui.",
                agent_id: agent("coder"),
                template: Template::Script,
                waits_for: &brief,
                terms: Terms::default(),
            };
            let script = [workspace.create_task(by, &project, &script, &key("naskah"))?];
            let checklist = TaskDraft {
                title: "Checklist tayang",
                instructions: "cari: Kopi Susu Pagi\ncari: Rp18.000\ncari: 07.00",
                agent_id: agent("qa"),
                template: Template::Checklist,
                waits_for: &script,
                terms: Terms::default(),
            };
            workspace.create_task(by, &project, &checklist, &key("checklist"))?;
            Ok(project)
        })?;
        self.look(View { project_id: Some(id.clone()), ..View::default() })?;
        Ok(id)
    }
}
