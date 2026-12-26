//! Sumber notifikasi, inbox, dan aturan triase. Aturannya di `docs/06-security.md` bagian "Notifikasi dan Telegram".
//!
//! Tidak ada jalan dari sini ke model, jaringan, atau aplikasi lain. Yang terjauh adalah draf dan usulan, dan usulan
//! baru menjadi run setelah seseorang mengajukannya.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use chrono::{DateTime, Local, NaiveDate, Timelike};
use cosmus_approval::Denied;
use cosmus_domain::{
    inbox::{NoticeState, RECEIVED_PER_READ, SourceKey, SourceState},
    work::Ability,
};
use cosmus_notifications::{Captured, Filter, Policy};
use cosmus_platform_bridge::{AgendaAccess, AgendaItem, AgendaKind, BridgeError};
use cosmus_sso_client::Need;
use cosmus_storage_sqlite::{
    Notification, NotificationSource, Received, Rule, RuleAction, RuleDraft, StoreError, Workspace,
};
use cosmus_workflow_engine::{Definition, FlowError};
use tokio::task::spawn_blocking;

use crate::{AppError, AppService, Open, flows::plan_of};

const MINUTE_MS: i64 = 60_000;
/// Jarak antara dua pembacaan agenda.
const AGENDA_EVERY_MS: i64 = MINUTE_MS / 2;
const NOTICES_SHOWN: usize = 100;

/// Isi halaman Inbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inbox {
    pub sources: Vec<NotificationSource>,
    /// Yang penting dan yang terbaru lebih dulu.
    pub notifications: Vec<Notification>,
    pub unread: usize,
    pub rules: Vec<Rule>,
    pub discarded: Discarded,
}

/// Yang dibuang sejak ruang kerja ini dibuka. Hanya jumlahnya yang diketahui.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Discarded {
    /// Memuat kode, kata sandi, atau tautan masuk.
    pub sensitive: usize,
    /// Melewati kuota harian sumbernya.
    pub over_limit: usize,
}

impl Inbox {
    /// Berapa notifikasi yang tampil akan cocok dengan `filter`, dan berapa yang datang dari sumbernya.
    pub fn matching(&self, source: SourceKey, filter: &Filter) -> (usize, usize) {
        let from = self.notifications.iter().filter(|notification| notification.source == source);
        let fits = |notification: &&Notification| {
            filter.admits(notification.category, hour(notification.received_at_ms))
        };
        (from.clone().filter(fits).count(), from.count())
    }

    pub(crate) fn of(workspace: &Workspace, discarded: Discarded) -> Result<Self, StoreError> {
        Ok(Self {
            sources: workspace.sources()?,
            notifications: workspace.notifications(NOTICES_SHOWN)?,
            unread: workspace.unread_notifications()?,
            rules: workspace.rules()?,
            discarded,
        })
    }
}

/// Pembacaan sumber untuk ruang kerja yang terbuka.
#[derive(Default)]
pub(crate) struct Capture {
    agenda_read_at_ms: Option<i64>,
    /// Acara yang sudah diserahkan dan masih ada di jendela bacanya. Tanpa ini yang sensitif terhitung berulang, dan
    /// yang sudah dikosongkan kembali lagi.
    known: HashMap<SourceKey, HashSet<(String, i64)>>,
    pub(crate) discarded: Discarded,
}

impl Capture {
    fn count(&mut self, received: Received) -> bool {
        self.discarded.sensitive += received.sensitive;
        self.discarded.over_limit += received.over_limit;
        received != Received::default()
    }
}

const fn agenda_of(key: SourceKey) -> Option<AgendaKind> {
    match key {
        SourceKey::Calendar => Some(AgendaKind::Events),
        SourceKey::Reminders => Some(AgendaKind::Reminders),
        SourceKey::Cosmus | SourceKey::OtherApps => None,
    }
}

/// Acara yang segera atau baru saja dimulai, dan pengingat yang jatuh tempo dalam sehari terakhir.
fn window(kind: AgendaKind, now_ms: i64) -> Range<i64> {
    match kind {
        AgendaKind::Events => now_ms - 5 * MINUTE_MS..now_ms + 10 * MINUTE_MS + 1,
        AgendaKind::Reminders => now_ms - 24 * 60 * MINUTE_MS + 1..now_ms + 1,
    }
}

/// Tanggal dan jam menurut zona waktu perangkat.
pub(crate) fn local(now_ms: i64) -> Option<(NaiveDate, u8)> {
    let at = DateTime::from_timestamp_millis(now_ms)?.with_timezone(&Local);
    Some((at.date_naive(), u8::try_from(at.hour()).ok()?))
}

/// Jam menurut zona waktu perangkat, 0 sampai 23.
fn hour(now_ms: i64) -> u8 {
    local(now_ms).map(|(_, hour)| hour).unwrap_or_default()
}

// Sumber

impl AppService {
    /// Izin OS untuk sebuah sumber. Sumber yang tidak memerlukannya selalu diizinkan.
    pub fn source_access(&self, key: SourceKey) -> AgendaAccess {
        match key {
            SourceKey::Cosmus => AgendaAccess::Granted,
            SourceKey::OtherApps => AgendaAccess::Unsupported,
            SourceKey::Calendar => self.agenda.access(AgendaKind::Events),
            SourceKey::Reminders => self.agenda.access(AgendaKind::Reminders),
        }
    }

    pub(crate) fn supported_sources(&self) -> Vec<SourceKey> {
        let is_supported = |key: &SourceKey| self.source_access(*key) != AgendaAccess::Unsupported;
        SourceKey::ALL.iter().copied().filter(is_supported).collect()
    }

    /// Menampilkan dialog izin milik OS. Sumbernya sendiri tetap mati.
    pub fn request_source_permission(&self, key: SourceKey) -> Result<(), AppError> {
        self.change(Ability::Automate, "source.permission", |_, _| Ok(()))?;
        let kind = agenda_of(key).filter(|_| self.source_access(key) != AgendaAccess::Unsupported);
        let asked = kind.map(|kind| self.agenda.request(kind));
        asked.and_then(Result::ok).ok_or(StoreError::InvalidState)?;
        Ok(())
    }

    /// Menyalakan, mematikan, atau mengubah pilihan sebuah sumber.
    pub fn configure_source(&self, key: SourceKey, on: bool, policy: &Policy) -> Result<(), AppError> {
        let access = self.source_access(key);
        self.change(Ability::Automate, "source.configure", |workspace, by| {
            if on && matches!(access, AgendaAccess::NotAsked | AgendaAccess::Refused) {
                return Ok(Err(AppError::SourcePermission));
            }
            workspace.configure_source(by, key, on, policy).map(Ok)
        })??;
        if let Some(open) = self.open().as_mut() {
            open.capture.agenda_read_at_ms = None;
        }
        Ok(())
    }

    /// Menghapus semua notifikasi yang tersimpan dari satu sumber.
    pub fn clear_source(&self, key: SourceKey) -> Result<usize, AppError> {
        self.change(Ability::Automate, "source.clear", |workspace, by| workspace.clear_source(by, key))
    }

    pub fn mark_notification(&self, id: &str, state: NoticeState) -> Result<(), AppError> {
        self.change(Ability::ChangeWork, "notification.mark", |workspace, by| {
            workspace.mark_notification(by, id, state)
        })
    }
}

// Aturan dan usulan

impl AppService {
    /// Menyimpan aturan baru, atau versi berikutnya dari `known`. Keduanya mati sampai dinyalakan.
    pub fn save_rule(
        &self,
        known: Option<(&str, i64)>,
        draft: &RuleDraft<'_>,
        request_key: &str,
    ) -> Result<String, AppError> {
        let saved = self.change(Ability::Automate, "rule.save", |workspace, by| {
            if let RuleAction::Propose { version_id } = draft.action
                && let Err(error) = proposed_plan(workspace, version_id)?
            {
                return Ok(Err(error));
            }
            workspace.save_rule(by, known, draft, request_key).map(Ok)
        })?;
        Ok(saved?)
    }

    pub fn enable_rule(&self, id: &str, expected_version: i64, on: bool) -> Result<(), AppError> {
        self.change(Ability::Automate, "rule.enable", |workspace, by| {
            workspace.enable_rule(by, id, expected_version, on)
        })
    }

    pub fn remove_rule(&self, id: &str, expected_version: i64) -> Result<(), AppError> {
        self.change(Ability::Automate, "rule.remove", |workspace, by| {
            workspace.remove_rule(by, id, expected_version)
        })
    }

    /// Mengajukan usulan sebuah aturan sebagai run. Run itu menunggu persetujuan seperti run lain.
    pub fn accept_proposal(
        &self,
        notification: &str,
        rule: &str,
        request_key: &str,
    ) -> Result<String, AppError> {
        let stop = self.automation_stop();
        let requested = self.change(Ability::RequestRun, "proposal.accept", |workspace, by| {
            if stop.is_engaged {
                return Err(Denied::Stopped.into());
            }
            let version = workspace.proposed_version(notification, rule)?;
            match proposed_plan(workspace, &version)? {
                Ok(plan) => {
                    workspace.accept_proposal(by, notification, rule, &plan, stop.epoch, request_key).map(Ok)
                }
                Err(error) => Ok(Err(error)),
            }
        })?;
        Ok(requested?)
    }
}

/// Rencana dari versi yang masih aktif. Workflow yang bertanya ditolak, karena usulan tidak punya jawabannya.
fn proposed_plan(
    workspace: &Workspace,
    version_id: &str,
) -> Result<Result<cosmus_approval::Plan, FlowError>, StoreError> {
    let is_meant = |active: &cosmus_storage_sqlite::WorkflowVersion| active.id == version_id;
    let workflows = workspace.workflows()?;
    let workflow = workflows.iter().find(|workflow| workflow.active.as_ref().is_some_and(is_meant));
    plan_of(workspace, workflow.ok_or(StoreError::InvalidState)?, |_: &Definition| Some(Vec::new()))
}

// Penerimaan

/// Satu pembacaan agenda yang sudah waktunya.
struct Errand {
    workspace_id: String,
    key: SourceKey,
    kind: AgendaKind,
    window: Range<i64>,
}

impl AppService {
    /// Mengambil dari semua sumber yang menyala. `true` bila isi layar berubah.
    pub(crate) async fn capture_once(&self) -> bool {
        self.settle();
        let Some((errands, mut has_changed)) =
            self.receiving(None, Need::Away, |open, now_ms| self.take_own(open, now_ms))
        else {
            return false;
        };
        for Errand { workspace_id, key, kind, window } in errands {
            let agenda = self.agenda.clone();
            // Kalender yang besar bisa lama dibaca, jadi tidak pernah di thread antarmuka.
            let Ok(read) = spawn_blocking(move || agenda.between(kind, window)).await else { continue };
            let stored = self.receiving(Some(&workspace_id), Need::Local, |open, now_ms| {
                self.take_agenda(open, key, read, now_ms)
            });
            has_changed |= stored.unwrap_or(false);
        }
        has_changed
    }

    /// `None` bila `need` tidak terpenuhi, sesudah sesinya berakhir, atau bila ruang kerjanya sudah berganti.
    fn receiving<T>(
        &self,
        workspace_id: Option<&str>,
        need: Need,
        body: impl FnOnce(&mut Open, i64) -> Result<T, StoreError>,
    ) -> Option<T> {
        let session = self.sessions.authorize(need).ok()?;
        let mut open = self.open();
        let open = open.as_mut().filter(|open| workspace_id.is_none_or(|id| open.info.id == id))?;
        open.workspace.role_of(&session.principal().id).ok()??;
        body(open, session.now_ms()).ok()
    }

    /// Kejadian di ruang kerja ini, yang diterima juga selama terkunci, dan agenda yang sudah waktunya dibaca lagi.
    /// Agendanya menunggu sampai kuncinya dibuka.
    fn take_own(&self, open: &mut Open, now_ms: i64) -> Result<(Vec<Errand>, bool), StoreError> {
        let received = open.workspace.receive_own(hour(now_ms), now_ms)?;
        let mut has_changed = open.capture.count(received);
        let mut errands = Vec::new();
        let last = open.capture.agenda_read_at_ms;
        let is_due = last.is_none_or(|last| now_ms.abs_diff(last) >= AGENDA_EVERY_MS.unsigned_abs());
        if is_due && self.sessions.authorize(Need::Local).is_ok() {
            open.capture.agenda_read_at_ms = Some(now_ms);
            has_changed |= open.workspace.purge_inbox(now_ms)? > 0;
            for source in open.workspace.sources()? {
                if let (SourceState::Active, Some(kind)) = (source.state, agenda_of(source.key)) {
                    let (workspace_id, window) = (open.info.id.clone(), window(kind, now_ms));
                    errands.push(Errand { workspace_id, key: source.key, kind, window });
                }
            }
        }
        if has_changed {
            self.refresh(open).map_err(|_| StoreError::Missing)?;
        }
        Ok((errands, has_changed))
    }

    fn take_agenda(
        &self,
        open: &mut Open,
        key: SourceKey,
        read: Result<Vec<AgendaItem>, BridgeError>,
        now_ms: i64,
    ) -> Result<bool, StoreError> {
        let has_changed = match read {
            Ok(items) => {
                let name = |item: &AgendaItem| (item.id.clone(), item.at_ms);
                let known = open.capture.known.entry(key).or_default();
                let current: HashSet<_> = items.iter().map(name).collect();
                known.retain(|item| current.contains(item));
                let mut fresh: Vec<_> = items.iter().filter(|item| !known.contains(&name(item))).collect();
                fresh.sort_by_key(|item| item.at_ms);
                // Sisanya diambil pada pembacaan berikutnya.
                fresh.truncate(RECEIVED_PER_READ);
                let captured: Vec<_> = fresh
                    .iter()
                    .filter_map(|item| {
                        let category = *key.categories().first()?;
                        Some(Captured::new(key, category, &item.id, item.at_ms, &item.title))
                    })
                    .collect();
                let received = open.workspace.receive(key, &captured, hour(now_ms), now_ms)?;
                known.extend(fresh.into_iter().map(name));
                open.capture.count(received)
            }
            // Izinnya dicabut di OS. Hanya orang yang menyalakannya lagi.
            Err(BridgeError::PermissionMissing | BridgeError::Unsupported) => {
                open.workspace.suspend_source(key, now_ms)?
            }
            Err(_) => false,
        };
        if has_changed {
            self.refresh(open).map_err(|_| StoreError::Missing)?;
        }
        Ok(has_changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hour_follows_the_device() {
        let noon = Local::now().date_naive().and_hms_opt(12, 30, 0).unwrap();
        let noon = noon.and_local_timezone(Local).unwrap().timestamp_millis();
        assert_eq!((hour(noon), hour(noon + 60 * MINUTE_MS)), (12, 13));
    }
}
