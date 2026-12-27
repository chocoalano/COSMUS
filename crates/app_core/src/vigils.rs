//! Pantau layar: satu tempat dilihat berkala, dan orangnya dikabari begitu syaratnya terpenuhi. Yang menilai izinnya
//! `cosmus_approval`, dan yang menilai syaratnya kode di sini, tanpa model. Aturannya di `docs/06-security.md` bagian
//! "Pantau layar".

use std::{
    collections::{BTreeMap, HashMap},
    hash::{DefaultHasher, Hash, Hasher},
};

use cosmus_approval::{
    Action, ApprovedStep, Control, ControlKind, Denied, Step, Target, Until, Vigil, authorize_vigil, plain,
};
use cosmus_domain::{
    automation::{ActionKey, Purpose, VigilStatus},
    new_id,
    work::Ability,
};
use cosmus_platform_bridge::{BridgeError, OsSession, Outcome};
use cosmus_presence::Act;
use cosmus_sso_client::Confirmation;
use cosmus_storage_sqlite::{StoreError, VigilEnd, VigilRun, Workspace};

use crate::{
    AppError, AppService, Look, Open,
    flows::{Holder, Room, Seen, stored, undone},
    scope::Part,
};

/// Jarak antara dua kali melihat tempat yang sama.
const EVERY_MS: i64 = 15_000;
const MINUTE_MS: i64 = 60_000;
/// Kolom yang ditawarkan, supaya daftarnya masih bisa dibaca.
const FIELDS: usize = 12;
/// Tulisan yang hilang harus tidak terlihat sebanyak ini berturut-turut, karena layar bisa sebentar kosong.
const GONE_AFTER: u8 = 2;
const RESTARTED: &str = "restarted";

/// Yang ditampilkan sebelum sebuah pantauan disetujui. Belum ada yang berubah.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VigilPreview {
    vigil: Vigil,
    id: String,
    epoch: i64,
}

impl VigilPreview {
    /// Aplikasi, tempat, syarat, dan lamanya yang disetujui.
    pub const fn vigil(&self) -> &Vigil {
        &self.vigil
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// Yang dibuktikan orangnya.
    pub fn act(&self) -> Act {
        Act::on(Purpose::AutomationRun, &*self.id)
    }
}

impl AppService {
    /// Jendela dan kolom yang bisa dipantau di satu aplikasi, menurut izinnya dan yang terlihat sekarang.
    pub async fn vigil_places(&self, target_id: &str) -> Result<Vec<Action>, AppError> {
        let grant = self.grant(Ability::Automate, "vigil.places", target_id)?;
        if !grant.is_enabled {
            return Err(Denied::TargetDisabled.into());
        }
        Ok(places(self.look_at(&grant.app, &grant.allowed).await?))
    }

    /// Menyiapkan persetujuannya. Tempatnya harus sedang terlihat, dan isinya belum dibaca.
    pub async fn preview_vigil(
        &self,
        target_id: &str,
        action: &Action,
        until: &Until,
        minutes: u16,
    ) -> Result<VigilPreview, AppError> {
        if self.automation_stop().is_engaged {
            return Err(Denied::Stopped.into());
        }
        let epoch = self.last_call();
        let grant = self.grant(Ability::Automate, "vigil.preview", target_id)?;
        if !grant.is_enabled || !grant.allowed.contains(&action.key()) {
            return Err(Denied::TargetDisabled.into());
        }
        let vigil = Vigil {
            target: Target { id: grant.id, name: grant.name, app: grant.app, grant_version: grant.version },
            action: action.clone(),
            until: until.clone(),
            minutes,
        };
        vigil.check()?;
        self.verified_app(&vigil.target.app).await?;
        let seen = self.find(&step_of(&vigil)).await.element.ok_or(Denied::ElementMissing)?;
        if seen.is_secret {
            return Err(Denied::SecretField.into());
        }
        match seen.matches {
            1 if seen.can_do => Ok(VigilPreview { vigil, id: new_id(), epoch }),
            0 | 1 => Err(Denied::ElementMissing.into()),
            _ => Err(Denied::ElementAmbiguous.into()),
        }
    }

    /// Memulai pantauan yang tampil di `preview`. `proof` harus untuk [`VigilPreview::act`].
    pub fn start_vigil(&self, preview: &VigilPreview, proof: Confirmation) -> Result<(), AppError> {
        self.confirmed(&proof, preview.act())?;
        self.change_now(Ability::Automate, "vigil.start", |workspace, by| {
            if self.automation_stop().is_engaged || self.last_call() != preview.epoch {
                return Err(Denied::Stopped.into());
            }
            workspace.start_vigil(by, &preview.id, &preview.vigil, preview.epoch, &stored(&proof))
        })
    }

    /// Mengakhirinya sebelum waktunya. Berlaku juga selama otomasi dihentikan.
    pub fn stop_vigil(&self, id: &str) -> Result<(), AppError> {
        self.change(Ability::ChangeWork, "vigil.stop", |workspace, by| workspace.stop_vigil(by, id))
    }

    /// Yang ditinggal proses sebelumnya, atau ruang kerja yang ditutup.
    pub(crate) fn leave_vigils(workspace: &Workspace, now_ms: i64) -> Result<(), StoreError> {
        workspace.close_vigils(RESTARTED, now_ms).map(drop)
    }

    /// Melihat satu tempat yang sudah waktunya. `false` bila tidak ada.
    pub(crate) async fn look_once(&self, on_change: &(dyn Fn() + Send + Sync)) -> bool {
        self.settle();
        if !self.offers(Part::Apps) {
            return false;
        }
        let Some((workspace_id, vigil)) = self.next_vigil(on_change) else { return false };
        let glance = self.glance(&workspace_id, &vigil).await;
        let id = &vigil.id;
        let _ = self.within(&workspace_id, |open, now_ms| {
            let Open { workspace, vigils, .. } = &mut *open;
            let memory = vigils.entry(id.clone()).or_default();
            let line;
            let end = match glance {
                Glance::Read(text) => {
                    line = memory.judge(&vigil.vigil.until, &text, now_ms);
                    line.as_deref().map(VigilEnd::Met)
                }
                Glance::Unseen(code) => {
                    memory.miss();
                    workspace.miss_vigil(id, code)?;
                    None
                }
                Glance::Over(code) => Some(VigilEnd::Stopped(code)),
            };
            if let Some(end) = end {
                workspace.end_vigil(id, end, now_ms)?;
                self.wake_outbox.notify_one();
            }
            self.refresh(open).map_err(|_| StoreError::Missing)
        });
        on_change();
        true
    }

    /// Mencari tempatnya, meminta izinnya, lalu membacanya satu kali.
    async fn glance(&self, workspace_id: &str, vigil: &VigilRun) -> Glance {
        // Selama layarnya terkunci tempatnya tidak dicari sama sekali.
        if self.desktop.session() != OsSession::Interactive {
            return Glance::Unseen(Denied::DeviceLocked.as_str());
        }
        let seen = self.find(&step_of(&vigil.vigil)).await;
        let (permit, epoch) = match self.permit_vigil(workspace_id, &vigil.id, seen) {
            Ok(permitted) => permitted,
            Err(denied) if passes(denied) => return Glance::Unseen(denied.as_str()),
            Err(denied) => return Glance::Over(denied.as_str()),
        };
        let is_wanted = || {
            let watching = self.within(workspace_id, |open, _| open.workspace.watching());
            self.desktop.session() == OsSession::Interactive
                && watching.is_ok_and(|all| all.iter().any(|one| one.id == vigil.id))
        };
        match self.carry_to_end(permit, epoch, true, &is_wanted).await {
            Outcome::Read(text) => Glance::Read(text),
            Outcome::NotDone(error) => {
                self.note_unreadable(error);
                let code = undone(error);
                if is_passing(error) { Glance::Unseen(code) } else { Glance::Over(code) }
            }
            _ => Glance::Unseen(undone(BridgeError::TargetUnavailable)),
        }
    }

    /// Yang sudah waktunya dilihat, paling lama tidak dilihat lebih dulu. Yang waktunya habis berakhir di sini, juga
    /// selama layarnya terkunci.
    fn next_vigil(&self, on_change: &(dyn Fn() + Send + Sync)) -> Option<(String, VigilRun)> {
        let now_ms = self.now_ms();
        let mut open = self.open();
        let open = open.as_mut()?;
        let running = open.workspace.watching().ok()?;
        open.vigils.retain(|id, _| running.iter().any(|vigil| vigil.id == *id));
        let (over, running): (Vec<_>, Vec<_>) =
            running.into_iter().partition(|vigil| vigil.ends_at_ms <= now_ms);
        let ended = over
            .iter()
            .filter(|vigil| open.workspace.end_vigil(&vigil.id, VigilEnd::Expired, now_ms).is_ok());
        if ended.count() > 0 {
            let _ = self.refresh(open);
            self.wake_outbox.notify_one();
            on_change();
        }
        let vigils = &mut open.vigils;
        let is_due = |vigil: &VigilRun| {
            let tried = vigils.get(&vigil.id).and_then(|memory| memory.tried_at_ms);
            tried.is_none_or(|at| now_ms.abs_diff(at) >= EVERY_MS.unsigned_abs())
        };
        let vigil = running.into_iter().find(is_due)?;
        vigils.entry(vigil.id.clone()).or_default().tried_at_ms = Some(now_ms);
        Some((open.info.id.clone(), vigil))
    }

    fn permit_vigil(&self, workspace_id: &str, id: &str, seen: Seen) -> Result<(ApprovedStep, i64), Denied> {
        let now_ms = self.now_ms();
        let open = self.open();
        let open = open.as_ref().filter(|open| open.info.id == workspace_id);
        let workspace = &open.ok_or(Denied::SessionNotFresh)?.workspace;
        let case = workspace.vigil_case(id).map_err(|_| Denied::PlanChanged)?;
        let epoch = case.epoch;
        let room =
            Room { app: self, workspace, run_id: id, seen, asked_spot: None, now_ms, holder: Holder::Vigil };
        Ok((authorize_vigil(case, &room)?, epoch))
    }
}

/// Satu kali melihat.
enum Glance {
    Read(String),
    /// Sedang tidak terlihat, dengan alasannya.
    Unseen(&'static str),
    /// Tidak bisa dilanjutkan, dengan alasannya.
    Over(&'static str),
}

/// Keadaan yang bisa membaik sendiri, jadi pantauannya menunggu sampai waktunya habis.
const fn passes(denied: Denied) -> bool {
    matches!(
        denied,
        Denied::SessionNotFresh
            | Denied::DeviceLocked
            | Denied::TargetMissing
            | Denied::TargetAmbiguous
            | Denied::ElementMissing
            | Denied::ElementAmbiguous
            | Denied::ScreenUnreadable
    )
}

const fn is_passing(error: BridgeError) -> bool {
    matches!(
        error,
        BridgeError::NotFound
            | BridgeError::Ambiguous
            | BridgeError::TargetUnavailable
            | BridgeError::Unreadable
            | BridgeError::Withdrawn
    )
}

fn step_of(vigil: &Vigil) -> Step {
    Step { target: vigil.target.clone(), action: vigil.action.clone(), wait_s: None, taken: None }
}

/// Jendela lebih dulu, lalu kolom yang bisa memuat banyak tulisan. Satu-satunya jendela tidak disebut judulnya, supaya
/// judul yang berganti tidak mengakhiri pantauannya.
fn places(Look { controls, marks }: Look) -> Vec<Action> {
    let mut titles: Vec<_> = marks.into_iter().map(|mark| mark.window).collect();
    titles.sort();
    titles.dedup();
    let windows: Vec<_> = match titles.len() {
        0 => Vec::new(),
        1 => vec![Action::ScreenRead { window: None }],
        _ => titles.into_iter().map(|window| Action::ScreenRead { window }).collect(),
    };
    let order = |control: &Control| match control.kind {
        ControlKind::TextArea => 0,
        ControlKind::Text => 1,
        _ => 2,
    };
    let mut fields: Vec<_> = controls.into_iter().filter(|control| !control.kind.is_pressable()).collect();
    fields.sort_by_key(order);
    fields.truncate(FIELDS);
    let fields = fields.into_iter().map(|control| Action::Read { control });
    windows.into_iter().chain(fields).filter(|action| action.check().is_ok()).collect()
}

/// Yang diingat selama sebuah pantauan berjalan. Hanya sidik isinya dan baris yang memuat tulisan yang ditunggu, dan
/// semuanya hilang bersama ruang kerjanya.
#[derive(Default)]
pub(crate) struct Memory {
    tried_at_ms: Option<i64>,
    /// Baris yang memuat tulisannya di dua kali melihat terakhir, dengan jumlahnya. Kosong sebelum pertama kali terlihat.
    known: Option<[BTreeMap<String, usize>; 2]>,
    /// Sidik isi terakhir, dan sejak kapan tidak berubah.
    still: Option<(u64, i64)>,
    /// Berapa kali berturut-turut tulisannya tidak ada, sesudah pernah terlihat.
    gone: Option<u8>,
}

impl Memory {
    /// Baris yang memenuhi syaratnya, atau `None` bila belum.
    fn judge(&mut self, until: &Until, text: &str, now_ms: i64) -> Option<String> {
        let sought: Vec<_> = until.texts().iter().map(|text| plain(text)).collect();
        let found = || {
            text.lines().filter(|line| {
                let line = plain(line);
                sought.iter().any(|text| line.contains(text))
            })
        };
        match until {
            Until::Appears { .. } => {
                let mut now = BTreeMap::new();
                for line in found() {
                    *now.entry(plain(line)).or_default() += 1;
                }
                let Some([before, last]) = self.known.take() else {
                    self.known = Some([BTreeMap::new(), now]);
                    return None;
                };
                let [_, now] = self.known.insert([last.clone(), now]);
                // Baris lama yang satu kali tidak terbaca bukan baris baru.
                let is_new = |line: &&str| {
                    let line = plain(line);
                    now.get(&line) > last.get(&line).max(before.get(&line))
                };
                // Yang paling bawah biasanya yang terbaru.
                found().rfind(is_new).map(|line| line.trim().to_owned())
            }
            Until::Gone { text } => {
                if found().next().is_some() {
                    self.gone = Some(0);
                    return None;
                }
                let gone = self.gone.as_mut()?;
                *gone += 1;
                (*gone >= GONE_AFTER).then(|| text.clone())
            }
            Until::Still { minutes } => {
                let mut print = DefaultHasher::new();
                plain(text).hash(&mut print);
                let print = print.finish();
                match self.still {
                    Some((known, since)) if known == print => {
                        let is_long = now_ms - since >= i64::from(*minutes) * MINUTE_MS;
                        let last = || text.lines().map(str::trim).rfind(|line| !line.is_empty());
                        is_long.then(|| last().unwrap_or_default().to_owned())
                    }
                    _ => {
                        self.still = Some((print, now_ms));
                        None
                    }
                }
            }
        }
    }

    /// Selama tidak terlihat, tidak ada yang tahu apakah isinya berubah.
    fn miss(&mut self) {
        self.still = None;
        self.gone = self.gone.map(|_| 0);
    }
}

pub(crate) type Memories = HashMap<String, Memory>;

/// Untuk layar: pantauan ini masih berjalan.
pub const fn is_watching(vigil: &VigilRun) -> bool {
    matches!(vigil.status, VigilStatus::Watching)
}

/// Aplikasi ini boleh dibaca, jadi bisa dipantau.
pub fn can_watch(allowed: &[ActionKey]) -> bool {
    allowed.iter().any(|key| matches!(key, ActionKey::Read | ActionKey::ScreenRead))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn appears(texts: &[&str]) -> Until {
        Until::Appears { texts: texts.iter().copied().map(Into::into).collect() }
    }

    /// Yang sudah ada saat mulai tidak dihitung, juga sesudah bergeser atau hilang.
    #[test]
    fn only_a_new_line_meets_the_condition() {
        let (until, mut memory) = (appears(&["selesai", "error"]), Memory::default());
        assert_eq!(memory.judge(&until, "tahap 1 selesai\nmembangun…", 0), None);
        assert_eq!(memory.judge(&until, "membangun…\ntahap 1 selesai", 1), None);
        assert_eq!(memory.judge(&until, "membangun…", 2), None);
        let seen = memory.judge(&until, "membangun…\n  Error: berkas tidak ada ", 3);
        assert_eq!(seen.as_deref(), Some("Error: berkas tidak ada"));
    }

    /// Baris yang sama persis dihitung lagi bila jumlahnya bertambah, atau bila muncul lagi sesudah benar-benar hilang.
    #[test]
    fn the_same_line_twice_is_new() {
        let (until, mut memory) = (appears(&["selesai"]), Memory::default());
        assert_eq!(memory.judge(&until, "selesai", 0), None);
        assert_eq!(memory.judge(&until, "selesai\nselesai", 1).as_deref(), Some("selesai"));

        let mut memory = Memory::default();
        assert_eq!(memory.judge(&until, "selesai", 0), None);
        assert_eq!(memory.judge(&until, "", 1), None);
        assert_eq!(memory.judge(&until, "selesai", 2), None, "satu kali tidak terbaca bukan hilang");
        assert_eq!(memory.judge(&until, "membangun…", 3), None);
        assert_eq!(memory.judge(&until, "membangun…", 4), None);
        assert_eq!(memory.judge(&until, "selesai", 5).as_deref(), Some("selesai"));
    }

    /// Hilang berarti pernah terlihat, dan tidak hanya sebentar tidak terbaca.
    #[test]
    fn what_was_never_there_is_not_gone() {
        let (until, mut memory) = (Until::Gone { text: "Memproses".into() }, Memory::default());
        assert_eq!(memory.judge(&until, "siap", 0), None);
        assert_eq!(memory.judge(&until, "siap", 1), None);
        assert_eq!(memory.judge(&until, "memproses 40%", 2), None);
        assert_eq!(memory.judge(&until, "", 3), None);
        assert_eq!(memory.judge(&until, "memproses 90%", 4), None);
        assert_eq!(memory.judge(&until, "siap", 5), None);
        memory.miss();
        assert_eq!(memory.judge(&until, "siap", 6), None, "tidak terlihat bukan hilang");
        assert_eq!(memory.judge(&until, "siap", 7).as_deref(), Some("Memproses"));
    }

    #[test]
    fn stillness_is_counted_only_while_the_place_is_seen() {
        let (until, mut memory) = (Until::Still { minutes: 2 }, Memory::default());
        assert_eq!(memory.judge(&until, "baris 1", 0), None);
        assert_eq!(memory.judge(&until, "baris 2", MINUTE_MS), None);
        assert_eq!(memory.judge(&until, "baris 2", 2 * MINUTE_MS), None);
        memory.miss();
        assert_eq!(memory.judge(&until, "baris 2", 3 * MINUTE_MS), None);
        assert_eq!(memory.judge(&until, "baris 2\n", 5 * MINUTE_MS).as_deref(), Some("baris 2"));
    }

    /// Satu-satunya jendela tidak diikat ke judulnya, dan tombol tidak ditawarkan.
    #[test]
    fn a_single_window_is_watched_whatever_its_title() {
        let mark =
            |window: &str| cosmus_approval::Mark { text: "tulisan".into(), window: Some(window.into()) };
        let control = |kind, label: &str| Control {
            kind,
            identifier: None,
            label: Some(label.into()),
            window: None,
            origin: None,
        };
        let controls = vec![control(ControlKind::Button, "Kirim"), control(ControlKind::TextArea, "Isi")];
        let one = places(Look { controls, marks: vec![mark("zsh"), mark("zsh")] });
        let field = Action::Read { control: control(ControlKind::TextArea, "Isi") };
        assert_eq!(one, [Action::ScreenRead { window: None }, field]);
        let two = places(Look { controls: Vec::new(), marks: vec![mark("zsh"), mark("cargo")] });
        let window = |title: &str| Action::ScreenRead { window: Some(title.into()) };
        assert_eq!(two, [window("cargo"), window("zsh")]);
    }
}
