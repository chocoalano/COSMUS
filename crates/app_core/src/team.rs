//! Mengelola tim dari chat Telegram: perintahnya, tombolnya, serta kabar dan pertanyaan yang dikirim tanpa diminta.
//! Aturannya di `docs/06-security.md` bagian "Mengelola tim dari Telegram".
//!
//! Tugas boleh dimulai selagi aplikasinya terkunci, karena hanya memakai aturan dan model di perangkat ini. Pengiriman
//! ke cloud dan langkah di aplikasi lain menunggu tombol, dan tombolnya hanya berlaku selagi tidak terkunci. Pembacaan
//! yang boleh langsung berjalan ada di `orders`.

use cosmus_domain::{
    crew::{addressed, orders},
    errand::wants_reading,
    new_id,
    work::{Ability, Decision, Priority, Role, TaskStatus, Template},
};
use cosmus_storage_sqlite::{
    Actor, Agent, FoundTask, Lack, ModelProfile, NewReview, RunRequest, StoreError, TaskDraft, Terms,
    Workspace,
};
use cosmus_telegram_bridge::{
    Command, Report, Team, Why,
    team::{Act, CloudQuestion, FlowEvent, OfficeEvent, TaskEvent},
};

use crate::{
    AppError, AppService,
    cloud::{CloudPreview, must_allow_cloud},
    errand::TITLE_CHARS,
    scope::Part,
    telegram::{Reply, Served},
};

/// Proyek untuk tugas yang diberikan lewat chat.
const PROJECT: &str = "Dari Telegram";

/// Tugas yang melanjutkan sebuah hasil yang disetujui.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Continued {
    pub task_id: String,
    /// Aplikasinya harus dibaca dulu, dan sudah didaftarkan.
    pub reads_first: bool,
}

/// Tugas yang baru diberikan kepada agen lain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandedOut {
    pub count: usize,
    /// Tugas pertama yang aplikasinya harus dibaca dulu, dan sudah didaftarkan.
    pub reads_first: Option<String>,
}

impl AppService {
    /// Meminta revisi, lalu langsung mengerjakannya lagi dengan bahan yang sama. `false` bila harus dimulai orangnya:
    /// pengerjaan sebelumnya di cloud, modelnya tidak ada lagi di perangkat ini, atau bahannya masih harus dibaca.
    pub fn revise(&self, task_id: &str, review: &NewReview<'_>) -> Result<bool, AppError> {
        self.change(Ability::Review, "task.review", |workspace, by| {
            workspace.review(by, review)?;
            let role = workspace.role_of(by.principal_id)?.as_deref().and_then(Role::parse);
            if !role.is_some_and(|role| role.can(Ability::ChangeWork)) {
                return Ok(false);
            }
            let Some(task) = workspace.found_task(task_id)?.filter(|task| !task.was_cloud) else {
                return Ok(false);
            };
            if workspace.lack_of(task_id)?.is_some_and(|lack| lack.target_id.is_some()) {
                return Ok(false);
            }
            // Catatannya sudah tersimpan, jadi kegagalan memulai tidak menggagalkan revisinya.
            self.start_here(workspace, by, &task, &new_id())
                .or_else(|error| if error.is_storage_down() { Err(error) } else { Ok(false) })
        })
    }

    /// Menyetujui hasil dan membuat tugas yang diusulkannya untuk agen lain.
    pub fn accept_and_delegate(&self, review: &NewReview<'_>) -> Result<HandedOut, AppError> {
        self.change(Ability::Review, "task.review", |workspace, by| {
            let made = workspace.accept_and_delegate(by, review)?;
            let mut reads_first = None;
            for id in &made {
                if reads_first.is_none() && readable(workspace, id)?.is_some() {
                    reads_first = Some(id.clone());
                }
            }
            Ok(HandedOut { count: made.len(), reads_first })
        })
    }

    /// Menyetujui hasil dan membuat tugas yang mengerjakan isinya.
    pub fn accept_and_go_on(&self, review: &NewReview<'_>) -> Result<Continued, AppError> {
        self.change(Ability::Review, "task.review", |workspace, by| {
            workspace.accept_and_go_on(by, review).and_then(|id| continued(workspace, id))
        })
    }

    /// Mengerjakan isi hasil yang sudah disetujui sebelumnya.
    pub fn go_on(&self, run_id: &str) -> Result<Continued, AppError> {
        self.change(Ability::ChangeWork, "task.go_on", |workspace, by| {
            workspace.go_on(by, run_id).and_then(|id| continued(workspace, id))
        })
    }

    /// Mengerjakannya di perangkat ini. `false` bila tidak ada model untuk itu.
    pub(crate) fn start_here(
        &self,
        workspace: &Workspace,
        by: &Actor<'_>,
        task: &FoundTask,
        key: &str,
    ) -> Result<bool, StoreError> {
        let Some(chosen) = self.on_device(workspace, task.kind, None, by.now_ms)? else {
            return Ok(false);
        };
        let request = RunRequest {
            task_id: &task.id,
            expected_version: task.version,
            how: chosen.how(),
            sources: &task.sources,
            request_key: key,
        };
        workspace.start_run(by, &request)?;
        self.wake.notify_one();
        Ok(true)
    }

    /// Mengantrekan kabar dan pertanyaan baru untuk chat yang mengelola tim. Yang gagal dicoba lagi di putaran
    /// berikutnya, tanpa menahan yang lain.
    pub(crate) fn brief_team(&self) {
        self.for_team(|served, open| {
            let has_news = served.brief(&open.workspace);
            has_news.then(|| self.refresh(open).ok())
        });
    }
}

impl Served<'_> {
    /// `true` bila ada pesan baru.
    fn brief(&self, workspace: &Workspace) -> bool {
        let (app, now_ms) = (self.app, self.by.now_ms);
        let mut has_news = workspace.tell_team(now_ms).unwrap_or(false);
        has_news |= self.tell_automation(workspace).unwrap_or(false);
        let role = workspace.role_of(self.by.principal_id).ok().flatten().and_then(|role| Role::parse(&role));
        let may = |ability| role.is_some_and(|role| role.can(ability));
        if may(Ability::Approve) {
            // Mengunci aplikasinya juga menghentikan otomasi, jadi keduanya tidak pernah menjadi pertanyaan.
            let held = if self.is_locked {
                Some(FlowEvent::WaitingLocked)
            } else {
                app.automation_stop().is_engaged.then_some(FlowEvent::WaitingStopped)
            };
            for run in workspace.unasked_flows(now_ms).unwrap_or_default() {
                // Perintahnya sudah menjadi persetujuannya. Hanya penghentian oleh orangnya yang menahannya.
                if !app.is_called_off() && workspace.is_ordered(&run).unwrap_or(false) {
                    continue;
                }
                has_news |= match held {
                    Some(event) => workspace.tell_waiting(&run, event, now_ms).unwrap_or(false),
                    None => self.ask(workspace, &run).is_ok(),
                };
            }
        }
        if may(Ability::ChangeWork) && app.local_models().is_empty() {
            for task in workspace.unoffered_tasks(&self.by).unwrap_or_default() {
                // Selagi terkunci hanya diberitahukan. Pertanyaannya menyusul begitu kuncinya dibuka.
                let kind = if self.is_locked { "locked" } else { "offer" };
                let key = format!("{kind}:{}:{}", task.id, task.version);
                has_news |= self.ask_cloud(workspace, &task, &key).unwrap_or(false);
            }
        }
        has_news
    }

    /// Terkunci, dihentikan orangnya, atau diizinkan lagi. Satu kali untuk tiap perubahan, dan hanya yang terakhir.
    fn tell_automation(&self, workspace: &Workspace) -> Result<bool, StoreError> {
        let stop = self.app.automation_stop();
        let event = if self.is_locked {
            OfficeEvent::Locked
        } else if !stop.is_engaged {
            OfficeEvent::Released
        } else if self.app.is_called_off() {
            OfficeEvent::Stopped
        } else {
            // Baru dibuka atau baru lepas dari kunci. Yang menunggu izin diceritakan pertanyaannya sendiri.
            return Ok(false);
        };
        let key = format!("automation:{}:{}", stop.epoch, event.as_str());
        workspace.tell_chat(&key, Team::Office { event, subject_id: None, code: None }, self.by.now_ms)
    }

    /// Menanyakan yang ditunggu sebuah run, dan mencatat letak targetnya seperti pertanyaan di desktop.
    pub(crate) fn ask(&self, workspace: &Workspace, run_id: &str) -> Result<(), StoreError> {
        if let Some(ask) = workspace.ask_in_chat(&self.by, run_id)?
            && ask.ordinal.is_some()
        {
            self.app.keep_in_sight(&ask);
        }
        Ok(())
    }

    /// Perintah yang hanya dilayani untuk chat yang mengelola tim.
    pub(crate) fn manage(
        &self,
        workspace: &Workspace,
        command: Command,
        update_id: i64,
    ) -> Result<Reply, StoreError> {
        let team = |about| Ok(Reply::done(Report::Team { about }));
        match command {
            Command::Agents => team(Team::Agents),
            Command::Tasks => team(Team::Tasks),
            Command::Task(text) => self.assign(workspace, &text, update_id),
            Command::Result(code) => {
                let Some(task) = workspace.task_by_reference(&code)? else { return Ok(Why::NoTask.into()) };
                let Some(run_id) = &task.result_of else { return Ok(Why::NoResult.into()) };
                workspace.resend_result(&self.by, run_id)?;
                Ok(Reply::silent())
            }
            Command::Accept(code) => {
                self.review(workspace, &code, Decision::Approved, "").map(|reviewed| match reviewed {
                    Ok(_) => Reply::silent(),
                    Err(why) => why.into(),
                })
            }
            Command::Revise { task, note } => self.revise(workspace, &task, &note, update_id),
            Command::Work { task, is_cloud } => {
                if let Some(why) = self.is_entitled(workspace, Ability::ChangeWork, "telegram.work")? {
                    return Ok(why.into());
                }
                let Some(task) = workspace.task_by_reference(&task)? else { return Ok(Why::NoTask.into()) };
                if !matches!(task.status, TaskStatus::Ready | TaskStatus::RevisionRequested)
                    || !task.has_agent
                {
                    return Ok(Why::WrongStage.into());
                }
                match workspace.lack_of(&task.id)? {
                    Some(lack) => self.read_into(workspace, task.id, &lack),
                    None => self.work(workspace, &task, is_cloud, &self.key(update_id)),
                }
            }
            _ => Ok(Why::UnknownCommand.into()),
        }
    }

    fn assign(&self, workspace: &Workspace, text: &str, update_id: i64) -> Result<Reply, StoreError> {
        if let Some(why) = self.is_entitled(workspace, Ability::ChangeWork, "telegram.task")? {
            return Ok(why.into());
        }
        let agents = workspace.agents()?;
        let names: Vec<&str> = agents.iter().map(|agent| agent.name.as_str()).collect();
        let Some((index, order)) = addressed(text, &names) else { return Ok(Why::NoAgent.into()) };
        let agent = &agents[index];
        if !agent.is_active {
            return Ok(Why::AgentInactive.into());
        }
        if wants_reading(order) {
            // Tugasnya langsung ada, dan perintahnya menunggu di sana sampai aplikasinya terbaca.
            return match self.new_task(workspace, &agent.id, order, false, update_id)? {
                Ok(task) => self.order(workspace, &task.id),
                Err(why) => Ok(why.into()),
            };
        }
        self.give(workspace, &agent.id, order, update_id)
    }

    fn order(&self, workspace: &Workspace, task_id: &str) -> Result<Reply, StoreError> {
        workspace.order_reading(&self.by, task_id)?;
        self.app.wake_flow.notify_one();
        Ok(Reply::silent())
    }

    /// Mengapa aplikasi lain belum boleh dilihat sekarang.
    fn cannot_read(&self, workspace: &Workspace) -> Result<Option<Why>, StoreError> {
        if let Some(why) = self.is_entitled(workspace, Ability::Automate, "telegram.task")? {
            return Ok(Some(why));
        }
        let held = if self.is_locked {
            Some(Why::Locked)
        } else {
            self.app.automation_stop().is_engaged.then_some(Why::Stopped)
        };
        Ok(held)
    }

    /// Mencatat perintah membaca untuk tugas yang bahannya belum ada. Yang sudah diajukan ditanyakan lagi.
    fn read_into(&self, workspace: &Workspace, task_id: String, lack: &Lack) -> Result<Reply, StoreError> {
        let Some(run_id) = &lack.run_id else { return self.order(workspace, &task_id) };
        if workspace.is_ordered(run_id)? {
            return Ok(Reply::silent());
        }
        if let Some(why) = self.cannot_read(workspace)? {
            return Ok(Reply::done(Report::Team { about: unread(task_id, why) }));
        }
        self.ask(workspace, run_id)?;
        Ok(Reply::silent())
    }

    /// Membuat tugasnya, dan langsung mengerjakannya bila modelnya ada di perangkat ini.
    fn give(
        &self,
        workspace: &Workspace,
        agent_id: &str,
        order: &str,
        update_id: i64,
    ) -> Result<Reply, StoreError> {
        match self.new_task(workspace, agent_id, order, true, update_id)? {
            Ok(task) if task.status == TaskStatus::Ready => {
                self.app.start_here(workspace, &self.by, &task, &self.key(update_id))?;
            }
            Ok(_) => {}
            Err(why) => return Ok(why.into()),
        }
        Ok(Reply::silent())
    }

    fn new_task(
        &self,
        workspace: &Workspace,
        agent_id: &str,
        order: &str,
        starts_itself: bool,
        update_id: i64,
    ) -> Result<Result<FoundTask, Why>, StoreError> {
        let Some(first) = order.lines().map(str::trim).find(|line| !line.is_empty()) else {
            return Ok(Err(Why::TaskUsage));
        };
        let title: String = first.chars().take(TITLE_CHARS).collect();
        let key = self.key(update_id);
        let project = chat_project(workspace, &self.by, &key)?;
        let draft = TaskDraft {
            title: title.trim(),
            instructions: order,
            agent_id: Some(agent_id),
            template: Template::General,
            waits_for: &[],
            // Tanpa model lokal, tugasnya ditawarkan ke cloud oleh `brief`.
            terms: Terms { starts_itself, due_on: None, priority: Priority::Normal },
        };
        let id = workspace.create_task(&self.by, &project, &draft, &key)?;
        Ok(Ok(workspace.found_task(&id)?.ok_or(StoreError::Missing)?))
    }

    /// Di perangkat ini bila bisa. Selain itu, atau bila diminta, pengirimannya ke cloud ditanyakan dulu.
    fn work(
        &self,
        workspace: &Workspace,
        task: &FoundTask,
        is_cloud: bool,
        key: &str,
    ) -> Result<Reply, StoreError> {
        if is_cloud || !self.app.start_here(workspace, &self.by, task, key)? {
            self.ask_cloud(workspace, task, key)?;
        }
        Ok(Reply::silent())
    }

    /// Catatan revisi langsung dikerjakan lagi, dengan bahan dan jenis model yang sama seperti sebelumnya.
    fn revise(
        &self,
        workspace: &Workspace,
        code: &str,
        note: &str,
        update_id: i64,
    ) -> Result<Reply, StoreError> {
        let task = match self.review(workspace, code, Decision::RevisionRequested, note)? {
            Ok(task) => task,
            Err(why) => return Ok(why.into()),
        };
        match workspace.lack_of(&task.id)? {
            Some(lack) => self.read_into(workspace, task.id, &lack),
            None => self.work(workspace, &task, task.was_cloud, &self.key(update_id)),
        }
    }

    /// Meninjau hasil terakhir sebuah tugas. Hasilnya tugas itu sesudah ditinjau.
    fn review(
        &self,
        workspace: &Workspace,
        code: &str,
        decision: Decision,
        note: &str,
    ) -> Result<Result<FoundTask, Why>, StoreError> {
        if let Some(why) = self.is_entitled(workspace, Ability::Review, "telegram.review")? {
            return Ok(Err(why));
        }
        let Some(task) = workspace.task_by_reference(code)? else { return Ok(Err(Why::NoTask)) };
        let Some(run_id) = task.result_of.as_deref().filter(|_| task.status == TaskStatus::Review) else {
            return Ok(Err(Why::WrongStage));
        };
        let review = NewReview { run_id, expected_version: task.version, decision, note };
        workspace.review(&self.by, &review)?;
        Ok(Ok(workspace.found_task(&task.id)?.ok_or(StoreError::Missing)?))
    }

    /// Menanyakan pengiriman tugas ini ke model cloud, dengan tujuan dan ukuran isinya. Belum ada yang dikirim. `true`
    /// bila ada pesan baru untuk `key`.
    fn ask_cloud(&self, workspace: &Workspace, task: &FoundTask, key: &str) -> Result<bool, StoreError> {
        let news = |event, code: Option<&str>| Team::Task {
            task_id: task.id.clone(),
            event,
            code: code.map(str::to_owned),
        };
        let about = match cloud_profile(workspace)?.filter(|_| self.app.offers(Part::Cloud)) {
            None => news(TaskEvent::NoModel, None),
            Some(_) if self.is_locked => news(TaskEvent::Locked, None),
            Some(profile) => {
                let blank = CloudPreview::blank(
                    new_id(),
                    (&task.id, task.version),
                    &task.sources,
                    (&profile.id, profile.version),
                );
                match blank.previewed(workspace, &self.by) {
                    Ok((preview, job)) => Team::Cloud(preview.question(&job)),
                    Err(AppError::Store(error)) => return Err(error),
                    Err(AppError::InputTooLong) => news(TaskEvent::Failed, Some("INPUT_TOO_LONG")),
                    Err(error) => news(TaskEvent::Failed, Some(error.code())),
                }
            }
        };
        workspace.tell_chat(key, about, self.by.now_ms)
    }

    /// Menekan tombol kerja.
    pub(crate) fn press(
        &self,
        workspace: &Workspace,
        data: &str,
        act: Act,
        asked: &Report,
    ) -> Result<Reply, StoreError> {
        let needed: &[Ability] = match act {
            Act::SendCloud | Act::DeclineCloud | Act::ShowResult => &[Ability::ChangeWork],
            Act::AcceptResult | Act::AcceptAndDelegate => &[Ability::Review],
            Act::AcceptAndGoOn | Act::ReadAndGoOn => &[Ability::Review, Ability::ChangeWork],
        };
        for ability in needed {
            if let Some(why) = self.is_entitled(workspace, *ability, "telegram.press")? {
                return Ok(why.into());
            }
        }
        let question = match asked.team() {
            Some(Team::Cloud(question)) => Some(question),
            _ => None,
        };
        match (act, question) {
            // Isi aplikasi lain tidak keluar selagi terkunci. Tombolnya tidak terpakai, jadi bisa ditekan lagi.
            (Act::ShowResult, _) if self.is_locked => Ok(Why::Locked.into()),
            (Act::SendCloud, Some(question)) if self.is_locked => {
                let news =
                    Team::Task { task_id: question.task_id.clone(), event: TaskEvent::Locked, code: None };
                Ok(Reply::done(Report::Team { about: news }))
            }
            (Act::SendCloud, Some(question)) => self.send_to_cloud(workspace, data, question),
            (Act::SendCloud, None) => Ok(Why::Expired.into()),
            (Act::DeclineCloud, Some(question)) => {
                workspace.press(&self.by, data)?;
                let news =
                    Team::Task { task_id: question.task_id.clone(), event: TaskEvent::Declined, code: None };
                Ok(Reply::done(Report::Team { about: news }))
            }
            _ => {
                // Tugas lanjutan yang bahannya sudah ada mulai sendiri, atau ditawarkan ke cloud oleh `brief`.
                for next in workspace.press(&self.by, data)? {
                    if let Some(lack) = workspace.lack_of(&next)? {
                        self.read_into(workspace, next, &lack)?;
                    }
                }
                Ok(Reply::silent())
            }
        }
    }

    /// Menyusun ulang isinya, membandingkannya dengan yang ditanyakan, lalu memasukkannya ke antrean.
    fn send_to_cloud(
        &self,
        workspace: &Workspace,
        data: &str,
        question: &CloudQuestion,
    ) -> Result<Reply, StoreError> {
        if must_allow_cloud(workspace).is_err() || !self.app.offers(Part::Cloud) {
            return Ok(Why::NoModel.into());
        }
        let Some(task) = workspace.found_task(&question.task_id)? else { return Ok(Why::Changed.into()) };
        let blank = CloudPreview::blank(
            question.run_id.clone(),
            (&question.task_id, question.task_version),
            &task.sources,
            (&question.profile_id, question.profile_version),
        );
        let now = match blank.previewed(workspace, &self.by) {
            Ok((preview, job)) if preview.question(&job) == *question => preview,
            Err(AppError::Store(error)) if error.is_storage_down() => return Err(error),
            _ => return Ok(Why::Changed.into()),
        };
        workspace.start_cloud_from_chat(&self.by, &now.request(), data)?;
        self.app.wake_cloud.notify_one();
        Ok(Reply::silent())
    }

    /// Satu untuk tiap update, sehingga perintah yang dibaca dua kali hanya dikerjakan sekali.
    fn key(&self, update_id: i64) -> String {
        format!("telegram:{}:{update_id}", self.bot.id)
    }
}

/// Tugas yang diusulkan sebuah hasil untuk agen lain: nama agennya dan isi tugasnya.
pub fn proposed_orders(text: &str, agents: &[Agent]) -> Vec<(String, String)> {
    let names: Vec<_> =
        agents.iter().filter(|agent| agent.is_active).map(|agent| agent.name.as_str()).collect();
    orders(text, &names).into_iter().map(|order| (names[order.agent].to_owned(), order.text)).collect()
}

fn continued(workspace: &Workspace, task_id: String) -> Result<Continued, StoreError> {
    let reads_first = readable(workspace, &task_id)?.is_some();
    Ok(Continued { task_id, reads_first })
}

/// Bahan yang belum ada, dan aplikasinya sudah didaftarkan.
fn readable(workspace: &Workspace, task_id: &str) -> Result<Option<Lack>, StoreError> {
    Ok(workspace.lack_of(task_id)?.filter(|lack| lack.target_id.is_some()))
}

pub(crate) fn unread(task_id: String, why: Why) -> Team {
    Team::Task { task_id, event: TaskEvent::Unread, code: Some(why.as_str().into()) }
}

fn chat_project(workspace: &Workspace, by: &Actor<'_>, key: &str) -> Result<String, StoreError> {
    match workspace.projects()?.into_iter().find(|project| project.name == PROJECT) {
        Some(project) => Ok(project.id),
        None => workspace.create_project(by, PROJECT, key),
    }
}

/// Model cloud yang terakhir dipakai, atau yang pertama. Kosong bila cloud belum diizinkan.
fn cloud_profile(workspace: &Workspace) -> Result<Option<ModelProfile>, StoreError> {
    if !workspace.is_cloud_allowed()? {
        return Ok(None);
    }
    let last = workspace.last_cloud_profile()?;
    let mut profiles = workspace.profiles()?;
    profiles.retain(|profile| profile.cloud.is_some());
    let index = profiles.iter().position(|profile| Some(&profile.id) == last.as_ref()).unwrap_or(0);
    Ok((index < profiles.len()).then(|| profiles.swap_remove(index)))
}
