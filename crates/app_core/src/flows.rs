//! Workflow aplikasi perangkat: izin aplikasi, persetujuan, penghentian, dan pelaksananya. Hanya di sini langkah yang
//! disetujui diserahkan ke `platform_bridge`. Aturannya di `docs/06-security.md`.

use std::{
    path::PathBuf,
    pin::pin,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use cosmus_approval::{
    Action, App, ApprovedStep, Case, Denied, Document, Frame, Live, Lock, Plan, PlanError, SeenApp,
    SeenElement, Session, Spot, Standing, Step, StepScope, Stop, Target, authorize, judge, standing,
};
use cosmus_domain::{
    SessionState,
    automation::{APPEAR_SECONDS, ActionKey, LABEL_CHARS, Purpose, WorkflowState},
    errand::mentions,
    is_readable, trimmed,
    work::{Ability, ExecutionKind, Role},
};
use cosmus_platform_bridge::{BridgeError, Desktop, FoundApp, OsSession, Outcome, Permission, picked_file};
use cosmus_presence::Act;
use cosmus_sso_client::{Confirmation, Need};
use cosmus_storage_sqlite::{
    Allowance, AppGrant, Ask, Flow, NOTHING_LEFT, NewProof, ReadText, Registry, StepEnd, StoreError, Verdict,
    Wanted, Workflow, Workspace,
};
use cosmus_workflow_engine::{Definition, FlowError, Report, SeenText, Stuck};
use tokio::{select, task::spawn_blocking, time::sleep};

use crate::{AppError, AppService, Look, Open, schedules::OnDevice};

const LOOK_AGAIN: Duration = Duration::from_millis(200);
/// Lamanya mencari yang dipilih modelnya dari layar yang baru saja dilihat.
const FIND_FOR: Duration = Duration::from_secs(2);
/// Seberapa sering izin sebuah langkah yang sedang berjalan diperiksa lagi.
const RECHECK: Duration = Duration::from_millis(100);

// Izin aplikasi dan workflow

impl AppService {
    /// Izin OS untuk mengendalikan aplikasi lain.
    pub fn has_automation_permission(&self) -> bool {
        self.desktop.permission() == Permission::Granted
    }

    /// Menampilkan dialog izin milik OS.
    pub fn request_automation_permission(&self) -> Result<(), AppError> {
        self.change(Ability::Automate, "target.permission", |_, _| Ok(()))?;
        self.desktop.request_permission();
        Ok(())
    }

    /// Izin OS untuk melihat jendela aplikasi lain.
    pub fn has_screen_permission(&self) -> bool {
        self.desktop.screen_permission() == Permission::Granted
    }

    /// Seperti [`Self::request_automation_permission`].
    pub fn request_screen_permission(&self) -> Result<(), AppError> {
        self.change(Ability::Automate, "target.permission", |_, _| Ok(()))?;
        self.desktop.request_screen_permission();
        Ok(())
    }

    /// Aplikasi berjalan yang boleh didaftarkan.
    pub async fn running_apps(&self) -> Result<Vec<FoundApp>, AppError> {
        self.change(Ability::Automate, "target.discover", |_, _| Ok(()))?;
        let mut apps = self.on_desktop(|desktop| desktop.running()).await?;
        apps.retain(|app| standing(&app.app, app.is_developer_tool) != Standing::Blocked);
        Ok(apps)
    }

    /// Mendaftarkan aplikasi yang sedang berjalan, dalam keadaan mati. Identitasnya dibaca dari OS, bukan dari layar.
    pub async fn register_app(&self, id: &str) -> Result<String, AppError> {
        self.change(Ability::Automate, "target.add", |_, _| Ok(()))?;
        let apps = self.on_desktop(|desktop| desktop.running()).await?;
        let found = apps.into_iter().find(|found| found.app.id == id).ok_or(Denied::TargetMissing)?;
        if standing(&found.app, found.is_developer_tool) == Standing::Blocked {
            return Err(Denied::TargetBlocked.into());
        }
        self.change(Ability::Automate, "target.add", |workspace, by| {
            workspace.add_target(by, &found.app, name_of(&found))
        })
    }

    /// Aplikasi yang sudah terdaftar tetapi namanya masih ID-nya, karena nama aslinya dulu ditolak. Namanya diperbaiki,
    /// dan izinnya tidak berubah. Kosong bila tidak ada aplikasi seperti itu yang sedang berjalan dengan nama ini.
    pub(crate) async fn renamed_app(&self, name: &str) -> Option<String> {
        const ACTION: &str = "target.add";
        let nameless = |workspace: &Workspace| -> Result<Vec<App>, StoreError> {
            let targets = workspace.targets()?.into_iter();
            Ok(targets.filter(|grant| grant.name == grant.app.id).map(|grant| grant.app).collect())
        };
        let known =
            self.change_with(Need::Away, Ability::Automate, ACTION, |workspace, _| nameless(workspace));
        let known = known.ok().filter(|known| !known.is_empty())?;
        let running = self.on_desktop(|desktop| desktop.running()).await.ok()?;
        let is_it = |found: &&FoundApp| known.contains(&found.app) && mentions(name_of(found), name);
        let found = running.iter().find(is_it)?;
        self.change_with(Need::Away, Ability::Automate, ACTION, |workspace, by| {
            workspace.add_target(by, &found.app, name_of(found))
        })
        .ok()
    }

    /// Mengizinkan aksi pada satu aplikasi. Penanda tangannya diperiksa lagi di sini.
    pub async fn enable_target(
        &self,
        id: &str,
        expected_version: u32,
        allowance: impl Into<Allowance<'_>>,
        proof: Confirmation,
    ) -> Result<(), AppError> {
        let allowance = allowance.into();
        self.confirmed(&proof, Act::on(Purpose::GrantTarget, id))?;
        let grant = self.grant(Ability::Automate, "target.enable", id)?;
        self.verified_app(&grant.app).await?;
        self.change_now(Ability::Automate, "target.enable", |workspace, by| {
            let seen = grant_of(workspace, id)?;
            if seen.app != grant.app {
                return Err(Denied::TargetChanged.into());
            }
            workspace.enable_target(by, id, expected_version, allowance, &stored(&proof))
        })?;
        self.retry_orders();
        Ok(())
    }

    pub fn disable_target(&self, id: &str, expected_version: u32) -> Result<(), AppError> {
        self.change(Ability::Automate, "target.disable", |workspace, by| {
            workspace.disable_target(by, id, expected_version)
        })
    }

    /// Yang bisa ditunjuk di aplikasi sekarang, untuk menyusun langkah. Isi field tidak ikut, dan tidak ada yang
    /// disimpan. Hanya cara yang diizinkan untuk aplikasi ini yang dipakai.
    pub async fn inspect_app(&self, id: &str) -> Result<Look, AppError> {
        let grant = self.grant(Ability::Automate, "target.inspect", id)?;
        let allowed = if grant.is_enabled { &grant.allowed[..] } else { &[] };
        let look = self.look_at(&grant.app, allowed).await?;
        self.change(Ability::Automate, "target.inspect", |workspace, by| {
            workspace.record_inspection(by, id, look.controls.len() + look.marks.len())
        })?;
        Ok(look)
    }

    /// Berkas yang baru dipilih orangnya, untuk langkah yang membukanya. Isinya hanya dibaca untuk sidiknya.
    pub async fn pick_file(&self, path: PathBuf) -> Result<Document, AppError> {
        self.sessions.authorize(Need::Local)?;
        let picked = spawn_blocking(move || picked_file(&path)).await.ok().flatten();
        Ok(picked.ok_or(FlowError::Plan(PlanError::BadFile))?)
    }

    /// Melihat jendela sebuah aplikasi sejauh izinnya. Identitas aplikasinya diperiksa lebih dulu.
    pub(crate) async fn look_at(&self, app: &App, allowed: &[ActionKey]) -> Result<Look, AppError> {
        let (may_read, may_see) =
            (allowed.contains(&ActionKey::Read), allowed.contains(&ActionKey::ScreenRead));
        if !may_read && !may_see {
            return Err(Denied::TargetDisabled.into());
        }
        let reads = may_read && self.has_automation_permission();
        let sees = may_see && self.has_screen_permission();
        if !reads && !sees {
            let missing = if may_see { Denied::ScreenPermissionMissing } else { Denied::PermissionMissing };
            return Err(missing.into());
        }
        self.verified_app(app).await?;
        let app = app.clone();
        let (controls, marks) = self
            .on_desktop(move |desktop| {
                (reads.then(|| desktop.controls(&app)), sees.then(|| desktop.marks(&app)))
            })
            .await?;
        if let Some(Err(error)) = &marks {
            self.note_unreadable(*error);
        }
        // Aplikasi yang tidak menyebutkan kontrolnya masih bisa dibaca dari layarnya, dan sebaliknya.
        let has_controls = matches!(&controls, Some(Ok(controls)) if !controls.is_empty());
        match (controls, marks) {
            (Some(Err(error)), None) => Err(unseen(error).into()),
            (_, Some(Err(error))) if !has_controls => Err(unseen(error).into()),
            (controls, marks) => Ok(Look {
                controls: controls.and_then(Result::ok).unwrap_or_default(),
                marks: marks.and_then(Result::ok).unwrap_or_default(),
            }),
        }
    }

    pub fn create_workflow(
        &self,
        project_id: &str,
        title: &str,
        request_key: &str,
    ) -> Result<String, AppError> {
        self.change(Ability::Automate, "workflow.create", |workspace, by| {
            workspace.create_workflow(by, project_id, title, request_key)
        })
    }

    /// Menyimpan versi baru yang belum aktif.
    pub fn save_workflow(
        &self,
        id: &str,
        expected_version: i64,
        definition: &Definition,
    ) -> Result<String, AppError> {
        definition.check()?;
        let saved = self.change(Ability::Automate, "workflow.save", |workspace, by| {
            let targets = workspace.targets()?;
            let is_known = |step: &str| targets.iter().any(|target| target.id == step);
            if !definition.steps.iter().all(|step| is_known(&step.target_id)) {
                return Ok(None);
            }
            workspace.save_workflow_version(by, id, expected_version, &definition.to_json()).map(Some)
        })?;
        saved.ok_or(AppError::Flow(FlowError::UnknownTarget))
    }

    /// Orang yang mengaktifkan sebuah versi adalah orang yang meninjaunya.
    pub fn activate_workflow(
        &self,
        id: &str,
        expected_version: i64,
        version_id: &str,
    ) -> Result<(), AppError> {
        self.change(Ability::Automate, "workflow.activate", |workspace, by| {
            workspace.activate_workflow(by, id, expected_version, version_id)
        })
    }

    pub fn set_workflow_state(
        &self,
        id: &str,
        expected_version: i64,
        state: WorkflowState,
    ) -> Result<(), AppError> {
        self.change(Ability::Automate, "workflow.state", |workspace, by| {
            workspace.set_workflow_state(by, id, expected_version, state)
        })
    }

    pub(crate) fn grant(&self, ability: Ability, action: &str, id: &str) -> Result<AppGrant, AppError> {
        self.change(ability, action, |workspace, _| grant_of(workspace, id))
    }

    /// Aplikasinya masih dari penanda tangan yang sama dan tidak terlarang.
    pub(crate) async fn verified_app(&self, app: &App) -> Result<(), AppError> {
        let wanted = app.clone();
        let seen = self.on_desktop(move |desktop| desktop.app(&wanted)).await?;
        // Yang tertutup juga terlihat, dari berkasnya. Tanpa ini ia disangka berganti.
        let seen = seen.filter(|seen| seen.copies > 0).ok_or(Denied::TargetMissing)?;
        if standing(app, seen.is_developer_tool) == Standing::Blocked {
            return Err(Denied::TargetBlocked.into());
        }
        if seen.signer.as_ref() != Some(&app.signer) {
            return Err(Denied::TargetChanged.into());
        }
        Ok(())
    }

    /// Pertanyaan ke OS bisa menunggu aplikasi lain, jadi tidak pernah di thread antarmuka.
    pub(crate) async fn on_desktop<T: Send + 'static>(
        &self,
        ask: impl FnOnce(&dyn Desktop) -> T + Send + 'static,
    ) -> Result<T, AppError> {
        let desktop = self.desktop.clone();
        Ok(spawn_blocking(move || ask(&*desktop)).await.map_err(|_| Denied::TargetMissing)?)
    }
}

// Run dan persetujuan

impl AppService {
    /// Mengajukan run dari versi yang aktif. `values` menjawab pertanyaan workflow-nya. Belum ada yang dijalankan.
    pub fn request_flow(
        &self,
        workflow_id: &str,
        values: &[String],
        request_key: &str,
    ) -> Result<String, AppError> {
        self.submit(request_key, |workspace| {
            let workflow = active(workspace, |workflow| workflow.id == workflow_id)?;
            plan_of(workspace, &workflow, |_| Some(values.to_vec()))
        })
    }

    /// Mengajukan ulang run lama dengan nilai yang sama dan izin yang sekarang.
    pub fn repeat_flow(&self, run_id: &str, request_key: &str) -> Result<String, AppError> {
        self.submit(request_key, |workspace| {
            // Sebuah lanjutan hanya memuat sisa langkahnya. Jawaban pengaju ada di run pertamanya.
            let flow = flow_of(workspace, &workspace.first_flow(run_id)?)?;
            let workflow = active(workspace, |workflow| workflow.id == flow.workflow_id)?;
            plan_of(workspace, &workflow, |definition| definition.values_in(&flow.plan))
        })
    }

    /// Mengajukan sisa langkah sebuah run yang berhenti, dari langkah pertama yang belum terbukti selesai. Lanjutannya
    /// menunggu persetujuan baru untuk rencananya dan untuk tiap langkah tulis.
    pub fn resume_flow(&self, run_id: &str, request_key: &str) -> Result<String, AppError> {
        let stop = self.automation_stop();
        self.change(Ability::RequestRun, "flow.resume", |workspace, by| {
            if stop.is_engaged {
                return Err(Denied::Stopped.into());
            }
            let flow = flow_of(workspace, run_id)?;
            if !flow.awaits_a_stage() {
                return workspace.resume_flow(by, run_id, None, stop.epoch, request_key).map(Ok);
            }
            match stage_after(workspace, &flow)? {
                Ok(Some(stage)) => {
                    workspace.resume_flow(by, run_id, Some(stage), stop.epoch, request_key).map(Ok)
                }
                Ok(None) => {
                    workspace.cannot_follow(run_id, NOTHING_LEFT, by.now_ms)?;
                    Ok(Ok(run_id.to_owned()))
                }
                Err(error) => Ok(Err(error)),
            }
        })?
        .map_err(Into::into)
    }

    fn submit(
        &self,
        request_key: &str,
        plan: impl FnOnce(&Workspace) -> Result<Result<Plan, FlowError>, StoreError>,
    ) -> Result<String, AppError> {
        let stop = self.automation_stop();
        let requested = self.change(Ability::RequestRun, "flow.request", |workspace, by| {
            if stop.is_engaged {
                return Err(Denied::Stopped.into());
            }
            match plan(workspace)? {
                Ok(plan) => workspace.request_flow(by, &plan, stop.epoch, request_key).map(Ok),
                Err(error) => Ok(Err(error)),
            }
        })?;
        Ok(requested?)
    }

    /// Membuka permintaan persetujuan. Baru di sini permintaannya dibuat, dan berlaku lima menit.
    pub fn ask_approval(&self, run_id: &str) -> Result<Ask, AppError> {
        let ask = self.change_now(Ability::Approve, "approval.ask", |workspace, by| {
            self.must_run()?;
            workspace.ask_approval(by, run_id)
        })?;
        self.keep_in_sight(&ask);
        Ok(ask)
    }

    /// Mulai mengingat letak target pertanyaan ini.
    pub(crate) fn keep_in_sight(&self, ask: &Ask) {
        let step = ask.ordinal.and_then(|ordinal| ask.plan.step(ordinal));
        // Yang membuka sesuatu tidak menunjuk tempat apa pun di layar.
        let has_place = |step: &&Step| !step.action.opens();
        *self.asked() = step.filter(has_place).map(|step| Asked {
            ask_id: ask.id.clone(),
            step: step.clone(),
            sight: Sighting::Waiting,
        });
        self.wake_flow.notify_one();
    }

    /// Menyimpan jawaban atas yang tampil di `ask`. Bukti kehadiran harus untuk objek yang disebut `ask.proof`.
    pub fn decide(&self, ask: &Ask, approve: bool, proof: Option<Confirmation>) -> Result<(), AppError> {
        let verdict = Verdict {
            approval_id: &ask.id,
            plan_digest: ask.plan_digest,
            scope_digest: ask.scope_digest,
            approve,
        };
        if !approve {
            return self.change(Ability::Approve, "approval.reject", |workspace, by| {
                workspace.decide(by, &verdict, None)
            });
        }
        self.change_now(Ability::Approve, "approval.approve", |workspace, by| {
            self.must_run()?;
            // Bukti untuk objek lain diperlakukan sebagai tidak ada.
            let is_meant =
                |proof: &&Confirmation| ask.proof.as_ref().is_some_and(|act| proof.is_for(act.clone()));
            let proof = proof.as_ref().filter(is_meant).map(stored);
            if ask.proof.is_some() && proof.is_none() {
                return Err(Denied::PresenceRequired.into());
            }
            workspace.decide(by, &verdict, proof.as_ref())
        })?;
        self.wake_flow.notify_one();
        Ok(())
    }

    /// Langkah yang sudah terkirim tidak bisa ditarik, dan ditandai menunggu kepastian.
    pub fn cancel_flow(&self, run_id: &str) -> Result<(), AppError> {
        self.change(Ability::RequestRun, "flow.cancel", |workspace, by| workspace.cancel_flow(by, run_id))
    }

    /// Jawaban seseorang yang sudah memeriksa aplikasinya.
    pub fn resolve_flow(&self, run_id: &str, happened: bool) -> Result<(), AppError> {
        self.change(Ability::RequestRun, "flow.resolve", |workspace, by| {
            workspace.resolve_step(by, run_id, happened)
        })
    }

    fn must_run(&self) -> Result<(), StoreError> {
        if self.automation_stop().is_engaged { Err(Denied::Stopped.into()) } else { Ok(()) }
    }
}

// Rencana bertahap

impl AppService {
    /// Mengajukan tahap berikutnya dari semua run yang sudah selesai membaca. Yang dibuat hanya usulan, dan tiap
    /// tahap meminta persetujuannya sendiri. Yang tidak pasti dicatat alasannya dan tidak ditebak.
    pub(crate) fn propose_stages(&self, workspace: &Workspace, now_ms: i64) -> Result<(), StoreError> {
        for run_id in workspace.due_stages()? {
            let flow = flow_of(workspace, &run_id)?;
            // Orang yang menghentikan otomasi tidak menunggu usulan baru. Ia bisa memintanya sendiri nanti.
            if self.is_called_off() {
                workspace.cannot_follow(&run_id, Denied::Stopped.as_str(), now_ms)?;
                continue;
            }
            let epoch = self.automation_stop().epoch;
            let code = match stage_after(workspace, &flow) {
                Ok(Ok(Some(stage))) => match workspace.follow_flow(&run_id, &stage, epoch, now_ms) {
                    Ok(_) => continue,
                    Err(StoreError::Denied(denied)) => denied.as_str(),
                    Err(error) => return Err(error),
                },
                Ok(Ok(None)) => NOTHING_LEFT,
                Ok(Err(FlowError::Stuck(stuck))) => stuck.as_str(),
                Ok(Err(FlowError::UnknownTarget)) => Denied::TargetDisabled.as_str(),
                Ok(Err(_)) => Stuck::WrongKind.as_str(),
                Err(StoreError::Denied(denied)) => denied.as_str(),
                Err(error) => return Err(error),
            };
            workspace.cannot_follow(&run_id, code, now_ms)?;
        }
        Ok(())
    }

    /// Membuat tugas laporan untuk semua run yang selesai membaca. Dengan model lokal tugasnya langsung dikerjakan.
    /// Tanpa itu tugasnya siap, dan menunggu orang menyetujui pengirimannya ke cloud. Yang gagal ditulis dicoba lagi
    /// saat ruang kerjanya dibuka atau langkah berikutnya selesai.
    pub(crate) fn write_reports(&self, workspace: &Workspace, now_ms: i64) {
        for due in workspace.due_reports(now_ms).unwrap_or_default() {
            let Ok(definition) = Definition::read(&due.definition) else { continue };
            let Some(Report { instructions, agent_id, task_id }) = definition.report else { continue };
            let chosen = self.on_device(workspace, ExecutionKind::Model, None, now_ms).ok().flatten();
            let how = chosen.as_ref().map(OnDevice::how);
            let wanted =
                Wanted { instructions: &instructions, agent_id: &agent_id, task_id: task_id.as_deref() };
            if workspace.create_report(&due, wanted, how.as_ref(), now_ms).is_err() {
                self.journal.failure(now_ms, "report.unsaved", "STORAGE_UNAVAILABLE");
            }
            self.wake.notify_one();
        }
    }
}

/// Rencana sesudah `flow`, dari yang dibaca di tahap-tahap sebelumnya. `None` bila semua sisanya dilewati.
fn stage_after(workspace: &Workspace, flow: &Flow) -> Result<Result<Option<Plan>, FlowError>, StoreError> {
    let workflow = active(workspace, |workflow| workflow.id == flow.workflow_id)?;
    let version = workflow.active.filter(|version| version.id == flow.plan.version_id);
    let version = version.ok_or(Denied::PlanChanged)?;
    let definition = match Definition::read(&version.definition) {
        Ok(definition) => definition,
        Err(error) => return Ok(Err(error)),
    };
    let seen: Vec<_> = workspace
        .read_texts(&flow.id)?
        .into_iter()
        .map(|ReadText { number, text, is_cut }| SeenText { number, text, is_cut })
        .collect();
    let answers = flow.plan.part.as_ref().map_or(&[][..], |part| &part.answers);
    let from = flow.plan.number(flow.plan.steps.len()) + 1;
    Ok(definition.stage(&version.id, &targets_of(workspace)?, answers, &seen, from))
}

/// Nama yang ditampilkan, atau ID-nya bila namanya bisa menyesatkan.
fn name_of(found: &FoundApp) -> &str {
    let name = trimmed(&found.name);
    if is_readable(name, LABEL_CHARS) { name } else { &found.app.id }
}

// Penghentian

impl AppService {
    /// Keadaan yang tidak bisa dibaca dianggap berhenti.
    pub fn automation_stop(&self) -> Stop {
        read_stop(&self.registry)
    }

    /// Bisa dipanggil pada semua keadaan sesi, juga sebelum masuk dan saat terkunci. Disimpan dulu, baru diumumkan.
    pub fn stop_automation(&self) -> Result<(), AppError> {
        let stopped = self.sessions.stop_automation("user");
        self.settle();
        Ok(stopped?)
    }

    /// Tidak menghidupkan run atau persetujuan lama. Ditolak selama ada catatan audit yang pernah diubah.
    pub fn release_automation(&self, proof: Confirmation) -> Result<(), AppError> {
        self.confirmed(&proof, Purpose::ReleaseStop)?;
        self.change_now(Ability::ReleaseStop, "automation.release", |workspace, _| {
            let is_intact = workspace.audit_intact()? && self.registry().events_intact()?;
            if is_intact { Ok(()) } else { Err(StoreError::AuditBroken) }
        })?;
        self.sessions.release_automation(&proof)?;
        self.settle();
        self.retry_orders();
        Ok(())
    }

    /// Epoch terakhir ketika orang menghentikan otomasi. Yang tidak bisa dibaca dianggap baru saja terjadi.
    pub(crate) fn last_call(&self) -> i64 {
        read_call(&self.registry).epoch
    }

    /// Apakah orang yang menghentikan otomasinya. Yang tidak bisa dibaca dianggap begitu.
    pub fn is_called_off(&self) -> bool {
        read_call(&self.registry).is_engaged
    }

    /// Mengakhiri run dari epoch sebelumnya, atau menyimpan sisanya bila aplikasinya hanya terkunci. Mengembalikan
    /// `true` bila ada yang berubah.
    pub(crate) fn follow_stop(&self, open: &mut Open) -> bool {
        let epoch = self.automation_stop().epoch;
        if epoch == open.epoch {
            return false;
        }
        match open.workspace.halt_flows(epoch, self.last_call(), self.sessions.now_ms()) {
            Ok(halted) => {
                open.epoch = epoch;
                halted > 0
            }
            // Dicoba lagi pada pemeriksaan berikutnya. Gerbang 1 tetap menolak epoch lama.
            Err(_) => false,
        }
    }
}

fn read_stop(registry: &Mutex<Registry>) -> Stop {
    let registry = registry.lock().unwrap_or_else(PoisonError::into_inner);
    let (is_engaged, epoch) = registry.automation_stop().unwrap_or((true, 0));
    Stop { is_engaged, epoch }
}

/// Penghentian oleh orangnya saja. Yang tidak bisa dibaca dianggap baru saja terjadi.
fn read_call(registry: &Mutex<Registry>) -> Stop {
    let registry = registry.lock().unwrap_or_else(PoisonError::into_inner);
    let (is_engaged, epoch) = registry.automation_call().unwrap_or((true, i64::MAX));
    Stop { is_engaged, epoch }
}

/// Seperti gerbang 1, untuk langkah yang sudah lolos.
fn is_running(registry: &Mutex<Registry>, epoch: i64, is_ordered: bool) -> bool {
    if is_ordered {
        let call = read_call(registry);
        return !call.is_engaged && call.epoch <= epoch;
    }
    read_stop(registry) == Stop { is_engaged: false, epoch }
}

// Pelaksana

/// Hasil langkah yang belum bisa ditulis. Selama masih ada, tidak ada langkah lain yang dijalankan di workspace-nya.
pub(crate) struct Unsettled {
    workspace_id: String,
    step_id: String,
    outcome: Outcome,
    was_stopped: bool,
}

impl Unsettled {
    fn end(&self) -> StepEnd<'_> {
        match &self.outcome {
            Outcome::Read(text) => StepEnd::Verified { read: Some(text) },
            Outcome::Verified => StepEnd::Verified { read: None },
            Outcome::NotDone(BridgeError::Withdrawn) if self.was_stopped => {
                StepEnd::Failed { code: Denied::Stopped.as_str() }
            }
            Outcome::NotDone(error) => StepEnd::Failed { code: undone(*error) },
            Outcome::Uncertain => StepEnd::Uncertain { code: "uncertain" },
            Outcome::Partial => StepEnd::Uncertain { code: "partial" },
        }
    }
}

/// Target langkah yang persetujuannya sedang atau baru saja diminta. Hanya ada di memori, seperti layarnya.
pub(crate) struct Asked {
    ask_id: String,
    step: Step,
    sight: Sighting,
}

#[derive(Clone, PartialEq, Eq)]
enum Sighting {
    Waiting,
    /// Kosong bila targetnya belum terlihat ketika ditanyakan.
    Done(Option<SeenElement>),
}

/// Tempat sebuah langkah akan bekerja, seperti yang terlihat ketika persetujuannya diminta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scene {
    Looking,
    /// Aplikasi, jendela, atau kontrolnya belum ada, atau lebih dari satu yang cocok.
    Unseen,
    Seen {
        window: String,
        /// Tulisan di dialognya, bila tombolnya menjawab sebuah dialog.
        question: Vec<String>,
        /// Tombolnya sudah pasti ditolak di tempat itu.
        refused: Option<Denied>,
    },
}

/// Yang terlihat di OS untuk satu langkah.
#[derive(Default)]
pub(crate) struct Seen {
    pub(crate) app: Option<SeenApp>,
    pub(crate) element: Option<SeenElement>,
}

impl Seen {
    fn of(desktop: &dyn Desktop, Step { target, action, .. }: &Step) -> Self {
        let app = desktop.app(&target.app);
        let is_running = app.as_ref().is_some_and(|app| app.copies == 1);
        // Berkasnya diperiksa di disk, juga ketika aplikasinya belum berjalan.
        let has_target = match action {
            Action::Launch | Action::OpenUrl { .. } => false,
            Action::OpenFile { .. } => true,
            _ => is_running,
        };
        let element = if has_target { desktop.element(&target.app, action) } else { None };
        Self { app, element }
    }

    /// Menunggu tidak akan mengubah jawabannya.
    fn is_settled(&self, action: &Action) -> bool {
        let Some(app) = &self.app else { return true };
        let is_there = self.element.as_ref().is_some_and(|element| element.matches > 0 && element.can_do);
        action.opens() || app.signer.is_none() || app.copies > 1 || is_there
    }
}

impl AppService {
    /// Menjalankan paling banyak satu langkah. `false` bila tidak ada yang siap.
    pub(crate) async fn drive_once(&self, on_change: impl Fn()) -> bool {
        self.settle();
        if !self.settle_steps() {
            return false;
        }
        // Selama sebuah sesi kendali berjalan, workflow menunggu gilirannya.
        if self.is_controlled() {
            return false;
        }
        if self.note_spot().await {
            on_change();
        }
        let (has_tried, has_moved) = (self.follow_orders().await, self.go_ahead());
        if has_tried || has_moved {
            on_change();
        }
        let Some((workspace_id, case)) = self.next_case() else { return false };
        let step = case.plan.step(case.ordinal).cloned();
        let seen = match step {
            Some(step) => self.look_for(step, &case).await,
            None => Seen::default(),
        };
        let permit = self.permit_step(&workspace_id, &case, seen);
        on_change();
        let Some(permit) = permit else { return true };
        // Persetujuan yang sudah terpakai ditandai sebelum efeknya, sehingga salinan database yang lebih lama tidak bisa
        // memakainya lagi.
        self.keep_anchors().await;

        let step_id = permit.scope().step_run_id.clone();
        let is_allowed = || self.is_still_allowed(&workspace_id, &step_id, &case);
        let outcome = self.carry_to_end(permit, case.epoch, case.follows_the_chat(), &is_allowed).await;
        if let Outcome::NotDone(error) = outcome {
            self.note_unreadable(error);
        }
        let was_stopped = self.automation_stop().is_engaged;
        self.unsettled().push(Unsettled { workspace_id, step_id, outcome, was_stopped });
        if !self.settle_steps() {
            self.journal.failure(self.now_ms(), "step.unsaved", "STORAGE_UNAVAILABLE");
        }
        true
    }

    /// Menjalankan satu izin sampai akhirnya. Ketikan panjang berlangsung beberapa detik, dan berhenti begitu otomasinya
    /// dihentikan atau `is_allowed` tidak lagi benar.
    pub(crate) async fn carry_to_end(
        &self,
        permit: ApprovedStep,
        epoch: i64,
        is_ordered: bool,
        is_allowed: &(dyn Fn() -> bool + Send + Sync),
    ) -> Outcome {
        let registry = self.registry.clone();
        let is_withdrawn = Arc::new(AtomicBool::new(false));
        let withdrawn = is_withdrawn.clone();
        let may_go_on =
            move || !withdrawn.load(Ordering::Acquire) && is_running(&registry, epoch, is_ordered);
        let mut performing = pin!(self.on_desktop(move |desktop| desktop.perform(permit, &may_go_on)));
        loop {
            select! {
                // Bila pelaksananya gagal di tengah jalan, tidak ada yang tahu apakah efeknya sudah terjadi.
                outcome = &mut performing => break outcome.unwrap_or(Outcome::Uncertain),
                () = sleep(RECHECK) => if !is_allowed() {
                    is_withdrawn.store(true, Ordering::Release);
                },
            }
        }
    }

    fn is_controlled(&self) -> bool {
        self.open().as_ref().is_some_and(|open| open.workspace.is_controlled().unwrap_or(true))
    }

    /// Yang terlihat untuk satu langkah kendali. Ditunggu sebentar saja, karena langkahnya disusun dari layar ini.
    pub(crate) async fn find(&self, step: &Step) -> Seen {
        let since = Instant::now();
        loop {
            let wanted = step.clone();
            let seen = self.on_desktop(move |desktop| Seen::of(desktop, &wanted)).await.unwrap_or_default();
            let is_late = since.elapsed() >= FIND_FOR;
            if seen.is_settled(&step.action) || self.is_blind(&step.action) || is_late {
                return seen;
            }
            sleep(LOOK_AGAIN).await;
        }
    }

    fn unsettled(&self) -> MutexGuard<'_, Vec<Unsettled>> {
        self.unsettled.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Menulis hasil langkah yang sudah diketahui. `false` bila masih ada yang gagal ditulis untuk workspace yang
    /// terbuka. Hasil untuk workspace yang tertutup menunggu sampai dibuka lagi.
    fn settle_steps(&self) -> bool {
        let mut waiting = self.unsettled();
        let mut is_clear = true;
        waiting.retain(|ended| {
            let mut is_open = false;
            let settled = self.within(&ended.workspace_id, |open, now_ms| {
                is_open = true;
                let settled = open.workspace.settle_step(&ended.step_id, ended.end(), now_ms);
                // Yang gagal ditulis dicoba lagi saat ruang kerjanya dibuka, atau diminta orangnya.
                let _ = self.propose_stages(&open.workspace, now_ms);
                self.write_reports(&open.workspace, now_ms);
                let _ = self.refresh(open);
                settled
            });
            // Orang bisa lebih dulu menjawab apa yang terjadi.
            let is_kept = !matches!(settled, Ok(()) | Err(StoreError::InvalidState));
            is_clear &= !(is_kept && is_open);
            is_kept
        });
        is_clear
    }

    /// Mencatat letak target sejak pertanyaannya tampil, supaya yang bergeser sebelum dijalankan ditolak.
    async fn note_spot(&self) -> bool {
        let waiting = {
            let asked = self.asked();
            let asked = asked.as_ref().filter(|asked| asked.sight == Sighting::Waiting);
            asked.map(|asked| (asked.ask_id.clone(), asked.step.clone()))
        };
        let Some((ask_id, step)) = waiting else { return false };
        let is_blind = self.is_blind(&step.action);
        let look =
            self.on_desktop(move |desktop| if is_blind { None } else { Seen::of(desktop, &step).element });
        let element = look.await.ok().flatten().filter(|element| element.matches == 1);
        if let Some(asked) = self.asked().as_mut().filter(|asked| asked.ask_id == ask_id) {
            asked.sight = Sighting::Done(element);
            return true;
        }
        false
    }

    /// Yang terlihat untuk pertanyaan yang sedang tampil. `None` bila langkahnya tidak menunjuk apa pun.
    pub fn scene(&self, ask: &Ask) -> Option<Scene> {
        let asked = self.asked();
        let asked = asked.as_ref().filter(|asked| asked.ask_id == ask.id)?;
        let element = match &asked.sight {
            Sighting::Waiting => return Some(Scene::Looking),
            Sighting::Done(None) => return Some(Scene::Unseen),
            Sighting::Done(Some(element)) => element,
        };
        let refused = judge(&asked.step.action, element).err();
        let dialog = element.around.as_ref().filter(|around| around.frame == Frame::Dialog);
        Some(Scene::Seen {
            window: element.window.clone().unwrap_or_default(),
            question: dialog.map(|dialog| dialog.texts.clone()).unwrap_or_default(),
            refused,
        })
    }

    pub(crate) fn asked(&self) -> MutexGuard<'_, Option<Asked>> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Langkahnya belum dibatalkan, dan orangnya masih ada. Pembacaan dan balasan atas perintah dari chat cukup
    /// dengan komputer yang terbuka, dan berhenti begitu izinnya dicabut.
    fn is_still_allowed(&self, workspace_id: &str, step_id: &str, case: &Case) -> bool {
        let is_ordered = case.follows_the_chat();
        let is_open = if is_ordered {
            self.desktop.session() == OsSession::Interactive
        } else {
            self.sessions.status().is_ok_and(|status| status.lock.is_none())
        };
        let is_wanted = |open: &mut Open, _| {
            let is_meant = !is_ordered || open.workspace.is_ordered(&case.run_id)?;
            Ok(is_meant && open.workspace.is_dispatching(step_id)?)
        };
        is_open && self.within(workspace_id, is_wanted).is_ok_and(|is_wanted| is_wanted)
    }

    fn next_case(&self) -> Option<(String, Case)> {
        let now_ms = self.sessions.now_ms();
        let mut open = self.open();
        let open = open.as_mut()?;
        let before = open.workspace.connection().total_changes();
        let _ = open.workspace.expire_flows(now_ms);
        let case = open.workspace.flow_case().ok().flatten();
        if open.workspace.connection().total_changes() != before {
            let _ = self.refresh(open);
        }
        case.map(|case| (open.info.id.clone(), case))
    }

    /// Mencari aplikasi dan kontrolnya. Berhenti menunggu begitu otomasi dihentikan.
    async fn look_for(&self, step: Step, case: &Case) -> Seen {
        let since = Instant::now();
        let patience = Duration::from_secs(step.wait_s.unwrap_or(APPEAR_SECONDS).into());
        loop {
            let wanted = step.clone();
            let seen = self.on_desktop(move |desktop| Seen::of(desktop, &wanted)).await.unwrap_or_default();
            let is_released = is_running(&self.registry, case.epoch, case.follows_the_chat());
            if seen.is_settled(&step.action)
                || !is_released
                || self.is_blind(&step.action)
                || since.elapsed() >= patience
            {
                return seen;
            }
            sleep(LOOK_AGAIN).await;
        }
    }

    /// OS tidak akan menjawab, jadi tidak ada gunanya menunggu.
    fn is_blind(&self, action: &Action) -> bool {
        let is_only_looking = matches!(action, Action::ScreenRead { .. });
        (action.is_on_screen() && !self.has_screen_permission())
            || (!is_only_looking && !self.has_automation_permission())
            || (!is_only_looking && action.is_on_screen() && !self.readiness().input)
    }

    /// Menjalankan dua belas gerbang dengan catatan yang dibaca ulang. Penolakan mengakhiri run-nya.
    fn permit_step(&self, workspace_id: &str, expected: &Case, seen: Seen) -> Option<ApprovedStep> {
        let now_ms = self.sessions.now_ms();
        let mut open = self.open();
        let open = open.as_mut().filter(|open| open.info.id == workspace_id)?;
        // Sesi kendali yang baru mulai didahulukan. Workflow ini mencoba lagi sesudahnya.
        if open.workspace.is_controlled().unwrap_or(true) {
            return None;
        }
        // Selama mencari kontrol, run-nya bisa dibatalkan atau dihentikan.
        let case = open.workspace.flow_case().ok().flatten();
        let case = case.filter(|case| case.step_run_id == expected.step_run_id)?;
        let run_id = case.run_id.clone();
        let ask_id = case.step_approval.as_ref().map(|approval| approval.id.as_str());
        let asked = self.asked().take_if(|asked| Some(asked.ask_id.as_str()) == ask_id);
        let asked_spot = asked.and_then(|asked| match asked.sight {
            Sighting::Waiting => None,
            Sighting::Done(element) => element?.spot,
        });
        let room = Room {
            app: self,
            workspace: &open.workspace,
            run_id: &run_id,
            seen,
            asked_spot,
            now_ms,
            holder: Holder::Flow,
        };
        let permit = authorize(case, &room);
        if let Err(denied) = permit {
            let _ = open.workspace.block_flow(&run_id, denied, now_ms);
        }
        let _ = self.refresh(open);
        permit.ok()
    }
}

/// Sumber jawaban untuk gerbang, dibaca pada saat yang sama dengan pemakaian persetujuannya.
pub(crate) struct Room<'a> {
    pub(crate) app: &'a AppService,
    pub(crate) workspace: &'a Workspace,
    pub(crate) run_id: &'a str,
    pub(crate) seen: Seen,
    pub(crate) asked_spot: Option<Spot>,
    pub(crate) now_ms: i64,
    pub(crate) holder: Holder,
}

/// Yang meminta izinnya.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Holder {
    /// Langkah workflow.
    Flow,
    /// Langkah sebuah sesi kendali.
    Control,
    /// Sekali melihat untuk sebuah pantauan.
    Vigil,
}

impl Live for Room<'_> {
    fn now_ms(&self) -> i64 {
        self.now_ms
    }

    fn stop(&self) -> Stop {
        self.app.automation_stop()
    }

    fn call(&self) -> Stop {
        read_call(&self.app.registry)
    }

    fn session(&self) -> Option<Session> {
        let status = self.app.sessions.status().ok()?;
        Some(Session { id: status.session_id?, is_fresh: status.state == SessionState::Online })
    }

    fn lock(&self) -> Lock {
        Lock {
            is_os_interactive: self.app.desktop.session() == OsSession::Interactive,
            is_app_unlocked: self.app.sessions.status().is_ok_and(|status| status.lock.is_none()),
        }
    }

    fn role_of(&self, principal_id: &str) -> Option<Role> {
        self.workspace.role_of(principal_id).ok().flatten().and_then(|role| Role::parse(&role))
    }

    fn app(&self, _: &App) -> Option<SeenApp> {
        self.seen.app.clone()
    }

    fn is_permitted(&self) -> bool {
        self.app.has_automation_permission()
    }

    fn can_see_screen(&self) -> bool {
        self.app.has_screen_permission()
    }

    fn element(&self, _: &Action) -> Option<SeenElement> {
        self.seen.element.clone()
    }

    fn asked_spot(&self) -> Option<Spot> {
        self.asked_spot
    }

    fn other_runs(&self) -> usize {
        let others = match self.holder {
            Holder::Flow => self.workspace.other_started_flows(self.run_id),
            // Workflow yang menunggu persetujuan tidak menghalangi sesi kendali, karena ia tidak maju selama sesinya
            // berjalan.
            Holder::Control => self.workspace.other_hands(self.run_id),
            // Membaca tidak mengganggu yang lain.
            Holder::Vigil => Ok(0),
        };
        others.unwrap_or(usize::MAX)
    }

    fn consume(&self, scope: &StepScope) -> Result<(), Denied> {
        let dispatched = match self.holder {
            Holder::Flow => self.workspace.dispatch_step(scope, self.now_ms),
            Holder::Control => self.workspace.dispatch_control_step(scope, self.now_ms),
            Holder::Vigil => self.workspace.look_vigil(scope, self.now_ms),
        };
        dispatched.map_err(|_| Denied::ApprovalRequired)
    }
}

pub(crate) fn unseen(error: BridgeError) -> Denied {
    match error {
        BridgeError::PermissionMissing => Denied::PermissionMissing,
        BridgeError::ScreenPermissionMissing => Denied::ScreenPermissionMissing,
        BridgeError::Unreadable => Denied::ScreenUnreadable,
        BridgeError::Forbidden => Denied::TargetBlocked,
        BridgeError::Ambiguous => Denied::TargetAmbiguous,
        BridgeError::AppChanged => Denied::TargetChanged,
        _ => Denied::TargetMissing,
    }
}

/// Mengapa langkahnya dibatalkan sebelum ada efek, supaya orangnya tahu apa yang harus diperbaiki.
pub(crate) fn undone(error: BridgeError) -> &'static str {
    match error {
        BridgeError::NotFound => Denied::ElementMissing,
        BridgeError::Ambiguous => Denied::ElementAmbiguous,
        BridgeError::SecretField => Denied::SecretField,
        BridgeError::Covered => Denied::TargetCovered,
        BridgeError::Moved => Denied::TargetMoved,
        BridgeError::Unproven => Denied::FieldUnproven,
        BridgeError::Occupied => Denied::FieldOccupied,
        BridgeError::Altered => Denied::TextAltered,
        BridgeError::Unsent => Denied::NotSent,
        BridgeError::PersonActive => Denied::PersonActive,
        BridgeError::Refused => Denied::ProhibitedHere,
        BridgeError::AppChanged => Denied::TargetChanged,
        BridgeError::FileChanged => Denied::FileChanged,
        BridgeError::Forbidden => Denied::TargetBlocked,
        BridgeError::PermissionMissing => Denied::PermissionMissing,
        BridgeError::ScreenPermissionMissing => Denied::ScreenPermissionMissing,
        BridgeError::Unreadable => Denied::ScreenUnreadable,
        BridgeError::Withdrawn => return "withdrawn",
        BridgeError::TargetUnavailable => return "unanswered",
        BridgeError::NotWritable | BridgeError::Unsupported => return "not_done",
    }
    .as_str()
}

pub(crate) fn stored(proof: &Confirmation) -> NewProof<'static> {
    NewProof { method: proof.method(), age_ms: i64::try_from(proof.age().as_millis()).unwrap_or(i64::MAX) }
}

pub(crate) fn grant_of(workspace: &Workspace, id: &str) -> Result<AppGrant, StoreError> {
    workspace.targets()?.into_iter().find(|target| target.id == id).ok_or(StoreError::Missing)
}

fn flow_of(workspace: &Workspace, id: &str) -> Result<Flow, StoreError> {
    workspace.flow(id)?.ok_or(StoreError::Missing)
}

pub(crate) fn active(
    workspace: &Workspace,
    is_meant: impl Fn(&Workflow) -> bool,
) -> Result<Workflow, StoreError> {
    workspace.workflows()?.into_iter().find(is_meant).ok_or(StoreError::Missing)
}

pub(crate) fn plan_of(
    workspace: &Workspace,
    workflow: &Workflow,
    values: impl FnOnce(&Definition) -> Option<Vec<String>>,
) -> Result<Result<Plan, FlowError>, StoreError> {
    let version = workflow.active.as_ref().ok_or(StoreError::InvalidState)?;
    let definition = match Definition::read(&version.definition) {
        Ok(definition) => definition,
        Err(error) => return Ok(Err(error)),
    };
    let Some(values) = values(&definition) else { return Err(StoreError::VersionConflict) };
    Ok(definition.plan(&version.id, &targets_of(workspace)?, &values))
}

fn targets_of(workspace: &Workspace) -> Result<Vec<Target>, StoreError> {
    let target = |grant: AppGrant| Target {
        id: grant.id,
        name: grant.name,
        app: grant.app,
        grant_version: grant.version,
    };
    Ok(workspace.targets()?.into_iter().map(target).collect())
}
