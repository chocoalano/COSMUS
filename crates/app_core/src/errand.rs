//! Membaca aplikasi lain untuk sebuah tugas. Di sini jendelanya hanya dilihat, lalu disusun workflow yang menunggu
//! persetujuan orangnya. Sesudah disetujui dan selesai membaca, laporannya ditulis agen yang diminta.

use cosmus_approval::{Action, Denied, Pane, Way};
use cosmus_domain::{
    automation::{ActionKey, TOUR_NAMES},
    errand::{Addressee, addressee, is_about_talks, mentions, talk_app, wants_reply},
    plain,
    work::Ability,
};
use cosmus_platform_bridge::Permission;
use cosmus_sso_client::Need;
use cosmus_storage_sqlite::{Actor, AppGrant, Lack, StoreError, Workspace};
use cosmus_telegram_bridge::reference;
use cosmus_workflow_engine::{Definition, Report, StepDraft};

use crate::{
    AppError, AppService,
    flows::{active, grant_of, unseen},
};

pub(crate) const TITLE_CHARS: usize = 80;
/// Percakapan yang dibaca untuk satu tugas.
const TALKS: usize = 20;
/// Layar yang dibaca dari tiap percakapan.
const TALK_PAGES: u8 = 3;
/// Layar yang dibaca dari jendela yang bukan percakapan.
const WINDOW_PAGES: u8 = 5;

/// Tugas yang bahannya dibaca dari sebuah aplikasi lebih dulu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Errand {
    pub project_id: String,
    pub target_id: String,
    pub agent_id: String,
    pub text: String,
    /// Tugas yang sudah ada dan menunggu bahannya. Kosong untuk tugas baru.
    pub task_id: Option<String>,
}

/// Workflow aktif dengan satu versi yang sudah siap diajukan. Hasilnya ID-nya.
pub(crate) fn ready_workflow(
    workspace: &Workspace,
    by: &Actor<'_>,
    (project_id, title): (&str, &str),
    definition: &Definition,
    request_key: &str,
) -> Result<String, StoreError> {
    let id = workspace.create_workflow(by, project_id, title, request_key)?;
    let version = || active(workspace, |workflow| workflow.id == id).map(|found| found.version);
    let saved = workspace.save_workflow_version(by, &id, version()?, &definition.to_json())?;
    workspace.activate_workflow(by, &id, version()?, &saved)?;
    Ok(id)
}

impl AppService {
    /// Mengajukan pembacaan aplikasi yang diminta tugas ini, lalu tugas yang sama dikerjakan dengan isinya. Hasil yang
    /// sedang ditinjau dikembalikan sebagai revisi dengan `note`, sesudah aplikasinya ternyata bisa dilihat.
    pub async fn read_into_task(
        &self,
        task_id: &str,
        note: &str,
        request_key: &str,
    ) -> Result<String, AppError> {
        if self.automation_stop().is_engaged {
            return Err(Denied::Stopped.into());
        }
        let lack = self
            .change(Ability::Automate, "task.read_first", |workspace, _| workspace.lack_of(task_id))?
            .ok_or(StoreError::InvalidState)?;
        let Lack { project_id, agent_id, text, target_id, run_id, .. } = lack;
        if let Some(run_id) = run_id {
            return Ok(run_id);
        }
        let target_id = target_id.ok_or(Denied::TargetDisabled)?;
        let errand = Errand { project_id, target_id, agent_id, text, task_id: Some(task_id.into()) };
        let workflow = self.reading_workflow(&errand, request_key, Need::Local).await?;
        self.change(Ability::Review, "task.review", |workspace, by| {
            workspace.reopen_for_reading(by, task_id, note)
        })?;
        self.request_flow(&workflow, &[], request_key)
    }

    /// Mengajukan pembacaannya. Hasilnya run yang menunggu persetujuan. Belum ada yang diklik atau dibaca isinya.
    pub async fn read_for_task(&self, errand: &Errand, request_key: &str) -> Result<String, AppError> {
        let workflow = self.reading_workflow(errand, request_key, Need::Local).await?;
        self.request_flow(&workflow, &[], request_key)
    }

    /// Mendaftarkan aplikasi bernama itu yang sedang berjalan, dalam keadaan mati. Hasilnya kosong bila tidak ada yang
    /// cocok atau ada lebih dari satu, karena nama bisa ditiru dan orangnya yang harus memilih.
    pub async fn register_named(&self, name: &str) -> Result<Option<String>, AppError> {
        let running = self.running_apps().await?;
        let mut named = running.iter().filter(|found| mentions(&found.name, name));
        match (named.next(), named.next()) {
            (Some(found), None) => {
                let id = self.register_app(&found.app.id).await?;
                self.retry_orders();
                Ok(Some(id))
            }
            _ => Ok(None),
        }
    }

    /// Aplikasi yang harus dibaca untuk tugas ini belum pernah didaftarkan.
    pub(crate) async fn has_unregistered_source(&self, text: &str) -> bool {
        if talk_app(text).is_some() {
            return true;
        }
        let running = self.on_desktop(|desktop| desktop.running()).await.unwrap_or_default();
        running.iter().any(|found| mentions(text, &found.name))
    }

    /// Workflow aktif yang membaca aplikasinya dan meminta laporannya. Belum ada run yang diajukan. `need` hanya
    /// [`Need::Away`] untuk aplikasi yang boleh langsung dibaca atas perintah dari chat.
    pub(crate) async fn reading_workflow(
        &self,
        errand: &Errand,
        request_key: &str,
        need: Need,
    ) -> Result<String, AppError> {
        let grant = self.change_with(need, Ability::Automate, "target.inspect", |workspace, _| {
            grant_of(workspace, &errand.target_id)
        })?;
        let steps = self.reading_steps(&grant, &errand.text, need).await?;
        let (title, instructions) = match &errand.task_id {
            None => {
                let lines = errand.text.lines().map(str::trim);
                let first = lines.into_iter().find(|line| !line.is_empty()).unwrap_or_default();
                (first.chars().take(TITLE_CHARS).collect(), errand.text.trim().to_owned())
            }
            // Isi tugasnya tetap di tugasnya.
            Some(id) => {
                let (app, code) = (plain(&grant.name), reference(id));
                let title = format!("Baca {app} untuk tugas {code}").chars().take(TITLE_CHARS).collect();
                (title, format!("Tulis hasil tugas {code} dari isi {app} yang dibaca."))
            }
        };
        let mut report = Report::new(instructions, &errand.agent_id);
        report.task_id.clone_from(&errand.task_id);
        let definition = Definition::new(steps).reporting(Some(report));
        definition.check()?;
        let title: String = title;
        self.change_with(need, Ability::Automate, "workflow.activate", |workspace, by| {
            ready_workflow(workspace, by, (&errand.project_id, &title), &definition, request_key)
        })
    }

    async fn reading_steps(
        &self,
        grant: &AppGrant,
        text: &str,
        need: Need,
    ) -> Result<Vec<StepDraft>, AppError> {
        let may = |key| grant.is_enabled && grant.allowed.contains(&key);
        let (may_tour, may_scroll) = (may(ActionKey::ScreenTour), may(ActionKey::ScreenScroll));
        let is_reply = wants_reply(text);
        let is_about_talks = is_reply || is_about_talks(text);
        let is_enough = may_tour || !is_about_talks && (may_scroll || may(ActionKey::ScreenRead));
        if !is_enough {
            return Err(Denied::TargetDisabled.into());
        }
        if !self.has_screen_permission() {
            return Err(Denied::ScreenPermissionMissing.into());
        }
        if (may_tour || may_scroll) && self.desktop.input_permission() == Permission::Missing {
            return Err(Denied::PermissionMissing.into());
        }
        self.verified_app(&grant.app).await?;
        let app = grant.app.clone();
        let (talks, marks) = self
            .on_desktop(move |desktop| {
                let talks = if may_tour { desktop.talks(&app)? } else { Vec::new() };
                // Jendelanya sendiri hanya dilihat bila tidak ada daftar percakapan di sana.
                let marks = if talks.is_empty() { desktop.marks(&app)? } else { Vec::new() };
                Ok((talks, marks))
            })
            .await?
            .map_err(|error| {
                self.note_unreadable(error);
                AppError::from(unseen(error))
            })?;
        self.change_with(need, Ability::Automate, "target.inspect", |workspace, by| {
            workspace.record_inspection(by, &grant.id, talks.len() + marks.len())
        })?;
        let step = |action| StepDraft::new(&grant.id, action);
        if talks.is_empty() {
            if is_about_talks {
                return Err(AppError::NoTalks);
            }
            // Jendela yang paling depan ditulis lebih dulu.
            let window = marks.first().ok_or(AppError::NothingToPoint)?.window.clone();
            let action = if may_scroll {
                Action::ScreenScroll { window, pane: Pane::Middle, way: Way::Down, pages: WINDOW_PAGES }
            } else {
                Action::ScreenRead { window }
            };
            return Ok(vec![step(action)]);
        }
        let window = talks[0].window.clone();
        let mut names: Vec<_> = talks.into_iter().map(|mark| mark.text).collect();
        if is_reply {
            // Penerimanya hanya dari kata-kata orangnya, dan hanya satu.
            names = match addressee(text, &names) {
                Addressee::One(name) => vec![name],
                Addressee::Several => return Err(AppError::ManyChats),
                Addressee::Nobody => return Err(AppError::WhichChat),
            };
        }
        // Yang disebut namanya di tugas saja, bila ada.
        if !is_reply && names.iter().any(|name| mentions(text, name)) {
            names.retain(|name| mentions(text, name));
        }
        names.truncate(TALKS);
        let tour = |names: &[String]| {
            let (window, names) = (window.clone(), names.to_vec());
            step(Action::ScreenTour { window, names, way: Way::Up, pages: TALK_PAGES })
        };
        Ok(names.chunks(TOUR_NAMES).map(tour).collect())
    }
}
