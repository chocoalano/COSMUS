//! Rencana dari model untuk aplikasi perangkat. Model hanya menerima daftar yang terlihat dan menjawab dengan nomornya.
//! Jawabannya menjadi workflow yang belum ditinjau, dan tidak pernah berjalan sendiri.

use cosmus_approval::{Control, Mark, standing};
use cosmus_domain::{
    is_readable,
    work::{Ability, Template},
};
use cosmus_storage_sqlite::{Sight, StoreError, TaskDetail, TaskDraft, Terms, Workspace};
use cosmus_workflow_engine::{Definition, Offer, SuggestError, instructions};

use crate::{AppError, AppService, flows::grant_of};

const TITLE_CHARS: usize = 60;

/// Yang bisa ditunjuk di sebuah aplikasi sekarang.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    /// Dari aksesibilitas.
    pub controls: Vec<Control>,
    /// Dari membaca layar. Gambarnya sudah dilepas.
    pub marks: Vec<Mark>,
}

#[derive(Debug, Clone, Copy)]
pub struct PlanRequest<'a> {
    pub target_id: &'a str,
    pub project_id: &'a str,
    pub agent_id: Option<&'a str>,
    /// Ditulis pengguna.
    pub goal: &'a str,
}

impl AppService {
    /// Membaca aplikasinya sekali dan menyiapkan tugas untuk model. Tugasnya tetap dijalankan pengguna, dan ke cloud
    /// tetap dengan pratinjau dan persetujuan.
    pub async fn plan_with_model(
        &self,
        request: &PlanRequest<'_>,
        request_key: &str,
    ) -> Result<String, AppError> {
        let title: String =
            request.goal.trim().lines().next().unwrap_or("").chars().take(TITLE_CHARS).collect();
        if !is_readable(title.trim(), TITLE_CHARS) {
            return Err(StoreError::InvalidText.into());
        }
        let grant = self.grant(Ability::Automate, "target.inspect", request.target_id)?;
        let look = self.inspect_app(request.target_id).await?;
        let standing = standing(&grant.app, false);
        let offer = Offer::new(&grant.id, standing, &grant.allowed, &look.controls, &look.marks);
        if offer.is_empty() {
            return Err(AppError::NothingToPoint);
        }
        let draft = TaskDraft {
            title: &title,
            instructions: &instructions(request.goal, &grant.allowed),
            agent_id: request.agent_id,
            template: Template::General,
            waits_for: &[],
            terms: Terms::default(),
        };
        let sight = Sight { target_id: &grant.id, offer: &offer.to_json(), material: &offer.material() };
        self.change(Ability::Automate, "task.plan", |workspace, by| {
            workspace.create_plan_task(by, request.project_id, &draft, &sight, request_key)
        })
    }

    /// Menjadikan jawaban model sebuah workflow yang belum aktif dan belum ditinjau. Diperiksa terhadap izin aplikasinya
    /// sekarang, bukan saat rencananya diminta.
    pub fn accept_plan(&self, run_id: &str) -> Result<String, AppError> {
        let accepted = self.change(Ability::Automate, "workflow.suggest", |workspace, by| {
            match read(workspace, run_id)? {
                Ok(definition) => workspace.accept_suggestion(by, run_id, &definition.to_json()).map(Ok),
                Err(error) => Ok(Err(error)),
            }
        })?;
        accepted.map_err(|error: SuggestError| error.into())
    }
}

/// ID run, dan jumlah langkah yang diusulkannya atau yang membuat usulannya belum bisa dipakai.
pub type Judged = (String, Result<usize, SuggestError>);

/// Membaca jawaban model terhadap izin aplikasinya sekarang.
fn read(workspace: &Workspace, run_id: &str) -> Result<Result<Definition, SuggestError>, StoreError> {
    let suggestion = workspace.suggestion(run_id)?;
    let offer = Offer::read(&suggestion.offer).ok_or(StoreError::Missing)?;
    let grant = grant_of(workspace, offer.target_id())?;
    let allowed = if grant.is_enabled { &grant.allowed[..] } else { &[] };
    Ok(offer.definition(standing(&grant.app, false), allowed, &suggestion.answer))
}

/// Keadaan tiap usulan sebuah tugas. Kosong bila tugasnya tidak menyusun langkah.
pub(crate) fn judged(workspace: &Workspace, detail: &TaskDetail) -> Result<Vec<Judged>, StoreError> {
    if detail.sight.is_none() {
        return Ok(Vec::new());
    }
    let mut plans = Vec::new();
    for run in
        detail.runs.iter().filter(|run| run.result.is_some() && run.workflow_id.is_none() && !run.is_check)
    {
        match read(workspace, &run.id) {
            Ok(plan) => plans.push((run.id.clone(), plan.map(|plan| plan.steps.len()))),
            // Daftarnya sudah dihapus karena masa simpannya, atau aplikasinya tidak lagi terdaftar.
            Err(StoreError::TextGone | StoreError::Missing) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(plans)
}
