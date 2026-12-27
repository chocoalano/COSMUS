//! Perintah dari chat yang bahannya harus dibaca dari aplikasi lain. Perintahnya disimpan bersama tugasnya, dan
//! dikerjakan sendiri begitu yang kurang sudah ada. Aturannya di `docs/06-security.md` bagian "Langsung baca".

use cosmus_approval::Denied;
use cosmus_domain::work::{Ability, Role};
use cosmus_platform_bridge::OsSession;
use cosmus_sso_client::Need;
use cosmus_storage_sqlite::{Draft, Order, StoreError, Unfound, Workspace};
use cosmus_telegram_bridge::Why;

use crate::{
    AppError, AppService, Open, SessionError,
    errand::Errand,
    flows::{active, grant_of, plan_of},
    scope::Part,
    team::unread,
    telegram::{Served, duty_in},
};

/// Untuk sebab yang diketahui tanpa menyentuh aplikasinya, misalnya izin yang belum diberikan.
const CHEAP_WAIT_MS: i64 = 2_000;
const FIRST_WAIT_MS: i64 = 15_000;
/// Menunggu orangnya membuka aplikasinya atau menampilkan daftar percakapannya.
const OPENED_WAIT_MS: i64 = 60_000;
const LONGEST_WAIT_MS: i64 = 30 * 60_000;

/// Perintah yang belum bisa dikerjakan. Hanya di memori, jadi sesudah COSMUS dibuka lagi semuanya langsung dicoba.
#[derive(Debug, Clone)]
pub(crate) struct Held {
    why: Why,
    /// Percobaan ulang karena sebab yang sama. Sebab yang baru mulai dari awal lagi.
    tries: u32,
    again_at_ms: i64,
    pub(crate) unmet: Option<Unmet>,
}

/// Izin yang ditunggu sebuah perintah dari chat, untuk ditampilkan kepada orang yang ada di komputernya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unmet {
    pub needed: Needed,
    /// Kosong bila aplikasinya disebut tanpa nama yang dikenal.
    pub app: Option<String>,
    /// Kosong bila aplikasinya belum didaftarkan.
    pub target_id: Option<String>,
    pub agent_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needed {
    App,
    Controls,
    Screen,
    /// Balasannya sudah ditulis, tetapi mengirimnya belum diizinkan.
    Sending,
}

impl Unmet {
    pub(crate) fn to_send(draft: Draft) -> Self {
        let Draft { app, target_id, agent_id, .. } = draft;
        Self { needed: Needed::Sending, app: Some(app), target_id: Some(target_id), agent_id }
    }

    fn of(order: &Order, why: Why) -> Option<Self> {
        let needed = match why {
            Why::AppNotReady => Needed::App,
            Why::NeedsControls => Needed::Controls,
            Why::NeedsScreen => Needed::Screen,
            _ => return None,
        };
        let lack = order.lack.as_ref();
        Some(Self {
            needed,
            app: lack.map(|lack| lack.app.clone()),
            target_id: lack.and_then(|lack| lack.target_id.clone()),
            agent_id: lack.map(|lack| lack.agent_id.clone()),
        })
    }
}

impl Held {
    /// Mencoba lagi pada putaran berikutnya.
    pub(crate) const fn hurry(&mut self) {
        self.again_at_ms = 0;
    }

    fn after(before: Option<&Self>, order: &Order, why: Why, now_ms: i64) -> Self {
        let tries = before.filter(|before| before.why == why).map_or(0, |before| before.tries + 1);
        let grown = FIRST_WAIT_MS << tries.min(7);
        let wait = match why {
            Why::Locked | Why::Stopped | Why::Asleep | Why::NeedsControls | Why::NeedsScreen => CHEAP_WAIT_MS,
            Why::AppNotReady if order.lack.is_some() => CHEAP_WAIT_MS,
            Why::AppNotOpen | Why::AppChanged | Why::NoTalks | Why::NoReader => grown.min(OPENED_WAIT_MS),
            _ => grown.min(LONGEST_WAIT_MS),
        };
        Self { why, tries, again_at_ms: now_ms + wait, unmet: Unmet::of(order, why) }
    }
}

/// Yang ditemukan sesudah melihat aplikasinya.
enum Prepared {
    /// Workflow yang membacanya sudah siap diajukan.
    Workflow(String),
    /// Tugasnya tidak menyebut aplikasi yang harus dibaca.
    NoApp,
}

impl AppService {
    /// Melayani chat yang mengelola tim, selama sesinya segar dan izinnya masih ada.
    pub(crate) fn for_team<T>(&self, body: impl FnOnce(&Served<'_>, &mut Open) -> Option<T>) -> Option<T> {
        let present = self.present()?;
        let now_ms = self.sessions.now_ms();
        let mut open = self.open();
        let open = open.as_mut()?;
        let (duty, bot) = duty_in(open, &present, now_ms)?;
        duty.pairing_id?;
        bot.chat.as_ref().filter(|chat| chat.manages_team)?;
        let by = present.actor(now_ms);
        body(&Served { app: self, bot: &bot, by, is_locked: present.is_locked }, open)
    }

    /// Mencoba semua perintah yang tertahan sekarang juga, karena izinnya baru berubah.
    pub(crate) fn retry_orders(&self) {
        if let Some(open) = self.open().as_mut() {
            open.line.held.values_mut().for_each(Held::hurry);
        }
        self.wake_flow.notify_one();
    }

    /// Mengajukan pembacaan untuk satu perintah yang menunggu. `true` bila ada yang dicoba.
    pub(crate) async fn follow_orders(&self) -> bool {
        if !self.offers(Part::Telegram) {
            return false;
        }
        let next = self.for_team(|served, open| {
            let orders = open.workspace.waiting_orders(&served.by).ok()?;
            let held = open.line.held.len();
            open.line.held.retain(|id, _| orders.iter().any(|order| order.task_id == *id));
            let has_gone = open.line.held.len() < held;
            // Kartunya ikut hilang bersama perintahnya.
            if has_gone {
                self.refresh(open).ok()?;
            }
            let is_due = |order: &Order| {
                open.line.held.get(&order.task_id).is_none_or(|held| held.again_at_ms <= served.by.now_ms)
            };
            Some((has_gone, orders.into_iter().find(is_due)))
        });
        let Some((has_gone, order)) = next else { return false };
        let Some(order) = order else { return has_gone };
        let prepared = self.prepare(&order).await;
        self.for_team(|served, open| {
            let settled = served.settle(&open.workspace, &order, prepared).unwrap_or_else(|error| {
                // Kabarnya sendiri belum tentu bisa ditulis, jadi sebabnya hanya masuk catatan kerja.
                Some(self.unread(&error.into()))
            });
            if let Some(why) = settled {
                let held = Held::after(open.line.held.get(&order.task_id), &order, why, served.by.now_ms);
                open.line.held.insert(order.task_id.clone(), held);
            } else {
                open.line.held.remove(&order.task_id);
            }
            self.wake_outbox.notify_one();
            self.refresh(open).ok()
        });
        true
    }

    /// Melihat aplikasinya dan menyusun langkah yang membacanya. Belum ada yang diklik atau dibaca isinya.
    async fn prepare(&self, order: &Order) -> Result<Prepared, Why> {
        let Some(lack) = &order.lack else {
            let is_blind = self.has_unregistered_source(&order.text).await;
            return if is_blind { Err(Why::AppNotReady) } else { Ok(Prepared::NoApp) };
        };
        // Dijawab orangnya dulu, lalu perintahnya dimulai lagi dengan kata-katanya.
        if let Some(unfound) = order.unfound {
            return Err(match unfound {
                Unfound::Missing => Why::ChatMissing,
                Unfound::Several => Why::ManyChats,
            });
        }
        let target_id = match &lack.target_id {
            Some(id) => id.clone(),
            None => self.renamed_app(&lack.app).await.ok_or(Why::AppNotReady)?,
        };
        if self.is_called_off() {
            return Err(Why::Stopped);
        }
        if self.desktop.session() != OsSession::Interactive {
            return Err(Why::Asleep);
        }
        let grant = self
            .change_with(Need::Away, Ability::Automate, "target.inspect", |workspace, _| {
                grant_of(workspace, &target_id)
            })
            .map_err(|error| self.unread(&error))?;
        // Izinnya disebut lebih dulu, karena tanpa itu membuka kunci atau mengizinkan otomasi tidak ada gunanya.
        if !grant.is_enabled {
            return Err(Why::AppNotReady);
        }
        // Aplikasi yang selalu ditanyakan tidak dilihat selama orangnya tidak bisa menjawab.
        let is_direct = order.is_own && grant.reads_on_request;
        if !is_direct {
            if self.present().is_none_or(|present| present.is_locked) {
                return Err(Why::Locked);
            }
            if self.automation_stop().is_engaged {
                return Err(Why::Stopped);
            }
        }
        let errand = Errand {
            project_id: lack.project_id.clone(),
            target_id,
            agent_id: lack.agent_id.clone(),
            text: lack.text.clone(),
            task_id: Some(order.task_id.clone()),
        };
        let key = format!("order:{}:{}", order.task_id, order.ordered_at_ms);
        let need = if is_direct { Need::Away } else { Need::Local };
        self.reading_workflow(&errand, &key, need)
            .await
            .map(Prepared::Workflow)
            .map_err(|error| self.unread(&error))
    }

    /// Sebabnya untuk orangnya. Yang tidak punya kalimat sendiri dicatat dengan kodenya, supaya tetap bisa dicari.
    fn unread(&self, error: &AppError) -> Why {
        let why = why_unread(error);
        if why == Why::Failed {
            self.journal.failure(self.now_ms(), "order.failed", error.code());
        }
        why
    }

    /// Menjalankan yang diperintahkan dari chat: pembacaan aplikasi yang boleh langsung dibaca, dan balasan yang tombol
    /// Kirim-nya ditekan. `true` bila ada yang maju.
    pub(crate) fn go_ahead(&self) -> bool {
        if self.is_called_off() || self.desktop.session() != OsSession::Interactive {
            return false;
        }
        self.for_team(|served, open| {
            let workspace = &open.workspace;
            let runs = workspace.ordered_flows().ok().filter(|runs| !runs.is_empty())?;
            let role = workspace.role_of(served.by.principal_id).ok()??;
            Role::parse(&role).filter(|role| role.can(Ability::Approve))?;
            let mut has_moved = false;
            for run in runs {
                has_moved |= workspace.go_ahead(&served.by, &run).is_ok();
            }
            has_moved.then(|| self.refresh(open).ok())
        })
        .is_some()
    }
}

impl Served<'_> {
    /// Mengajukan pembacaannya, atau langsung mengerjakan tugas yang ternyata tidak butuh aplikasi. Hasilnya alasan
    /// perintahnya masih menunggu, yang dikabarkan satu kali.
    fn settle(
        &self,
        workspace: &Workspace,
        order: &Order,
        prepared: Result<Prepared, Why>,
    ) -> Result<Option<Why>, StoreError> {
        // Kabar tugasnya sendiri sampai lebih dulu.
        workspace.tell_team(self.by.now_ms)?;
        let why = match prepared {
            Ok(Prepared::Workflow(id)) => {
                let workflow = active(workspace, |workflow| workflow.id == id)?;
                match plan_of(workspace, &workflow, |_| Some(Vec::new()))? {
                    Ok(plan) => {
                        let epoch = self.app.automation_stop().epoch;
                        workspace.request_ordered(&self.by, order, &plan, epoch)?;
                        return Ok(None);
                    }
                    Err(_) => Why::Failed,
                }
            }
            Ok(Prepared::NoApp) => {
                workspace.drop_order(&self.by, &order.task_id)?;
                let task = workspace.found_task(&order.task_id)?.ok_or(StoreError::Missing)?;
                let key = format!("order:{}:{}", order.task_id, order.ordered_at_ms);
                // Tanpa model lokal, tugasnya ditawarkan ke cloud oleh `brief`.
                self.app.start_here(workspace, &self.by, &task, &key)?;
                return Ok(None);
            }
            Err(why) => why,
        };
        let key = format!("held:{}:{}:{}", order.task_id, order.ordered_at_ms, why.as_str());
        workspace.tell_chat(&key, unread(order.task_id.clone(), why), self.by.now_ms)?;
        Ok(Some(why))
    }
}

/// Mengapa sebuah aplikasi tidak bisa dibaca, untuk orang yang jauh dari komputernya.
fn why_unread(error: &AppError) -> Why {
    match error {
        AppError::NoTalks => Why::NoTalks,
        AppError::WhichChat => Why::WhichChat,
        AppError::ManyChats => Why::ManyChats,
        AppError::Forbidden => Why::Role,
        AppError::Session(SessionError::Refused(_)) => Why::Locked,
        AppError::NothingToPoint => Why::AppNotOpen,
        AppError::Store(StoreError::Denied(denied)) => match denied {
            Denied::PermissionMissing => Why::NeedsControls,
            Denied::ScreenPermissionMissing => Why::NeedsScreen,
            Denied::TargetMissing | Denied::TargetAmbiguous => Why::AppNotOpen,
            Denied::TargetChanged => Why::AppChanged,
            Denied::TargetDisabled => Why::AppNotReady,
            Denied::ScreenUnreadable => Why::NoReader,
            Denied::Stopped => Why::Stopped,
            // Mengizinkannya lagi tidak menolong, jadi orangnya tidak disuruh melakukan itu.
            _ => Why::Failed,
        },
        _ => Why::Failed,
    }
}
