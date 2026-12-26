//! Pekerjaan yang dimulai COSMUS sendiri: jadwal, dan tugas yang menyambung sesudah prasyaratnya disetujui. Selama
//! pengguna pergi, yang terjadi di sini hanya tugas lokal, draf, dan usulan. Persetujuan tetap menunggu orangnya.

use cosmus_approval::Stop;
use cosmus_domain::{
    schedule::{Due, FireOutcome, Timing},
    work::{Ability, ExecutionKind, Role},
};
use cosmus_sso_client::Need;
use cosmus_storage_sqlite::{
    Deed, Follower, How, Limits, ModelProfile, NewProfile, NewSchedule, Planned, Schedule, StoreError,
    Workspace,
};

use crate::{
    AppError, AppService, Part,
    flows::{active, plan_of},
    work::local_limits,
};

/// Yang boleh menyusul tetap dikerjakan bila terlambat selama ini. Lebih dari itu isinya mungkin sudah basi.
const CATCH_UP_MS: i64 = 24 * 60 * 60 * 1000;
/// Kelambatan yang wajar untuk jadwal yang tidak menyusul.
const PUNCTUAL_MS: i64 = 5 * 60 * 1000;

/// Cara mengerjakan sebuah tugas tanpa keluar dari perangkat ini.
pub(crate) enum OnDevice {
    Rules,
    Model(ModelProfile, Limits),
}

impl OnDevice {
    pub(crate) fn how(&self) -> How<'_> {
        match self {
            Self::Rules => How::Rules,
            Self::Model(profile, limits) => {
                How::Local { profile_id: &profile.id, profile_version: profile.version, limits: *limits }
            }
        }
    }
}

impl AppService {
    pub fn create_schedule(
        &self,
        project_id: &str,
        work: &Planned,
        timing: &Timing,
        catches_up: bool,
        request_key: &str,
    ) -> Result<String, AppError> {
        self.change(needed(work), "schedule.create", |workspace, by| {
            is_plannable(workspace, work)?;
            let new = NewSchedule { project_id, work, timing, catches_up };
            workspace.create_schedule(by, &new, request_key)
        })
    }

    pub fn change_schedule(
        &self,
        id: &str,
        expected_version: i64,
        work: &Planned,
        timing: &Timing,
        catches_up: bool,
    ) -> Result<(), AppError> {
        self.change(needed(work), "schedule.change", |workspace, by| {
            is_plannable(workspace, work)?;
            let known = workspace.schedules()?.into_iter().find(|schedule| schedule.id == id);
            let project_id = known.ok_or(StoreError::Missing)?.project_id;
            let new = NewSchedule { project_id: &project_id, work, timing, catches_up };
            workspace.change_schedule(by, id, expected_version, &new)
        })
    }

    pub fn pause_schedule(&self, id: &str, expected_version: i64) -> Result<(), AppError> {
        self.change(Ability::ChangeWork, "schedule.pause", |workspace, by| {
            workspace.pause_schedule(by, id, expected_version)
        })
    }

    pub fn resume_schedule(&self, id: &str, expected_version: i64) -> Result<(), AppError> {
        self.change(Ability::ChangeWork, "schedule.resume", |workspace, by| {
            workspace.resume_schedule(by, id, expected_version)
        })
    }

    pub fn remove_schedule(&self, id: &str, expected_version: i64) -> Result<(), AppError> {
        self.change(Ability::ChangeWork, "schedule.remove", |workspace, by| {
            workspace.remove_schedule(by, id, expected_version)
        })
    }

    /// Memakai setiap saat yang sudah tiba, lalu memulai tugas yang prasyaratnya baru lengkap. Berlaku juga di balik
    /// layar yang terkunci, selama sesinya masih berlaku. `true` bila ada yang berubah.
    pub(crate) fn start_what_is_due(&self) -> bool {
        self.settle();
        let Ok(session) = self.sessions.authorize(Need::Away) else { return false };
        let stop = self.automation_stop();
        let mut open = self.open();
        let Some(open) = open.as_mut() else { return false };
        let (workspace, now_ms, principal) = (&open.workspace, session.now_ms(), &session.principal().id);
        let role = workspace.role_of(principal).ok().flatten().and_then(|role| Role::parse(&role));
        let may = |ability| role.is_some_and(|role| role.can(ability));
        let mut has_changed = false;
        for schedule in workspace.due_schedules(principal, now_ms).unwrap_or_default() {
            has_changed |= self.fire(workspace, &schedule, may(needed(&schedule.work)), stop, now_ms);
        }
        if may(Ability::ChangeWork) {
            for task in workspace.followers(principal).unwrap_or_default() {
                has_changed |= self.follow(workspace, &task, now_ms);
            }
        }
        if has_changed {
            let _ = self.refresh(open);
            self.wake.notify_one();
        }
        has_changed
    }

    fn fire(
        &self,
        workspace: &Workspace,
        schedule: &Schedule,
        is_allowed: bool,
        stop: Stop,
        now_ms: i64,
    ) -> bool {
        let Some(first_ms) = schedule.next_due_ms else { return false };
        let (due, late_after_ms) = match schedule.timing() {
            Some(timing) => {
                (timing.due(first_ms, now_ms), if schedule.catches_up { CATCH_UP_MS } else { PUNCTUAL_MS })
            }
            // Zona waktunya tidak dikenal lagi. Jadwalnya berakhir dengan alasannya, bukan dicoba terus.
            None => (Due { at_ms: first_ms, earlier: 0, next_ms: None }, i64::MAX),
        };
        let Ok(is_waiting) = workspace.is_schedule_waiting(schedule) else { return false };
        let skip = |code| workspace.fire(schedule, due, &Deed::Nothing(FireOutcome::Skipped, code), now_ms);
        let fail = |code| workspace.fire(schedule, due, &Deed::Nothing(FireOutcome::Failed, code), now_ms);
        let fired = if !is_allowed {
            skip("FORBIDDEN")
        } else if schedule.timing().is_none() {
            fail("timing_unreadable")
        } else if now_ms - due.at_ms > late_after_ms {
            workspace.fire(schedule, due, &Deed::Nothing(FireOutcome::Missed, "late"), now_ms)
        } else if is_waiting {
            skip("still_waiting")
        } else {
            match self.carry_out(workspace, schedule, due, stop, now_ms) {
                Err(AppError::Store(error)) if is_storage_down(&error) => Err(error),
                Err(error) => fail(error.code()),
                Ok(outcome) => Ok(outcome),
            }
        };
        // Yang gagal ditulis belum terpakai, jadi dicoba lagi di putaran berikutnya.
        fired.is_ok()
    }

    fn carry_out(
        &self,
        workspace: &Workspace,
        schedule: &Schedule,
        due: Due,
        stop: Stop,
        now_ms: i64,
    ) -> Result<FireOutcome, AppError> {
        let fire = |deed: &Deed<'_>| Ok(workspace.fire(schedule, due, deed, now_ms)?);
        match &schedule.work {
            // Kunci dan restart juga menghentikan otomasi, tetapi tidak melarang usulan baru. Orang yang melarangnya.
            Planned::Workflow { .. } if self.is_called_off() || !self.offers(Part::Apps) => {
                fire(&Deed::Nothing(FireOutcome::Skipped, "stopped"))
            }
            Planned::Workflow { id, values } => {
                let workflow = active(workspace, |workflow| workflow.id == *id)?;
                let plan = plan_of(workspace, &workflow, |_| Some(values.clone()))??;
                fire(&Deed::Flow { plan: &plan, epoch: stop.epoch })
            }
            Planned::Task(task) => match self.on_device(workspace, task.template.kind(), None, now_ms)? {
                Some(chosen) => fire(&Deed::Task(chosen.how())),
                None => fire(&Deed::Draft("no_local_model")),
            },
        }
    }

    /// Tanpa model lokal, tugasnya tetap siap dan menunggu orang memilih cara mengerjakannya.
    fn follow(&self, workspace: &Workspace, task: &Follower, now_ms: i64) -> bool {
        match self.on_device(workspace, task.template.kind(), None, now_ms) {
            Ok(Some(chosen)) => workspace.follow_task(task, &chosen.how(), now_ms).is_ok(),
            _ => false,
        }
    }

    /// Cara mengerjakan jenis tugas ini di sini. `None` bila butuh model dan yang diminta tidak ada. Tanpa `model_ref`
    /// dipakai model lokal yang pertama.
    pub(crate) fn on_device(
        &self,
        workspace: &Workspace,
        kind: ExecutionKind,
        model_ref: Option<&str>,
        now_ms: i64,
    ) -> Result<Option<OnDevice>, StoreError> {
        if kind == ExecutionKind::Rules {
            return Ok(Some(OnDevice::Rules));
        }
        let mut models = self.local_models().into_iter();
        let Some(model) = models.find(|model| model_ref.is_none_or(|wanted| wanted == model.model_ref))
        else {
            return Ok(None);
        };
        let new = NewProfile { title: &model.title, model_ref: &model.model_ref, scope: &model.scope };
        let profile = workspace.ensure_profile(&new, now_ms)?;
        Ok(Some(OnDevice::Model(profile, local_limits(model.context_tokens))))
    }
}

/// Hak yang sama dengan melakukannya sendiri.
const fn needed(work: &Planned) -> Ability {
    match work {
        Planned::Workflow { .. } => Ability::RequestRun,
        Planned::Task(_) => Ability::ChangeWork,
    }
}

/// Jawaban yang tidak cocok dengan workflow-nya ditolak saat jadwalnya disimpan, bukan setiap kali waktunya tiba.
fn is_plannable(workspace: &Workspace, work: &Planned) -> Result<(), StoreError> {
    let Planned::Workflow { id, values } = work else { return Ok(()) };
    let workflow = active(workspace, |workflow| workflow.id == *id)?;
    plan_of(workspace, &workflow, |_| Some(values.clone()))?.map(drop).map_err(|_| StoreError::InvalidText)
}

fn is_storage_down(error: &StoreError) -> bool {
    matches!(error, StoreError::Database(_) | StoreError::Io(_) | StoreError::Busy)
}
