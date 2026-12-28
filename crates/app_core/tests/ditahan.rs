//! Bagian yang ditahan selama uji coba: tindakannya ditolak, dan tidak ada yang sampai ke aplikasi lain, kalender,
//! Telegram, atau provider, juga untuk yang disiapkan sebelum bagiannya ditutup.
#![cfg(feature = "pilot")]

mod alat;

use std::{sync::Arc, time::Duration};

use alat::{
    agenda::FakeAgenda,
    code,
    common::{
        Esas,
        perangkat::{DAY, MemoryVault, T0, TestClock},
    },
    layar::{FakeDesktop, editor},
    lokal::{
        Rig,
        penyedia::{Provider as Fake, Script},
    },
    mcp::Mcp,
    suara::FakeVoice,
    telegram::{FakeTelegram, OWNER, TOKEN},
};
use cosmus_ai_gateway::Simulator;
use cosmus_app_core::{
    AppService, Board, Brain, Checked, Confirmation, DeviceState, Entrance, Hearing, MissionRequest,
    NewModel, NewService, Part, SourceKey, TaskDraft, Terms, View, call_act, control_act, new_id,
    pilot::{Consented, Legal, PilotConfig, Stage},
    whole_workspace,
};
use cosmus_domain::work::{Provider, RunStatus, Template};
use cosmus_egress::{BotEgress, ConnectorEgress, Limits, ProviderEgress};
use cosmus_pilot::{Claims, SCOPE, SigningKey, hex_digest};
use cosmus_presence::{Act, Proof, Purpose};
use secrecy::SecretString;

const LEGAL: Legal = Legal {
    version: "1.0",
    effective: "9 Januari 2027",
    terms: "# Syarat\n\nVersi {{VERSI}}.",
    privacy: "# Privasi\n\nData tetap di perangkat.",
};
const LIMITS: Limits =
    Limits { connect: Duration::from_millis(500), total: Duration::from_secs(5), body: 1024 * 1024 };

fn proof(act: impl Into<Act>) -> Confirmation {
    Confirmation::Os(Proof::for_test(act, Duration::ZERO))
}

struct Trial {
    esas: Esas,
    dir: tempfile::TempDir,
    vault: Arc<MemoryVault>,
    clock: Arc<TestClock>,
    screen: Arc<FakeDesktop>,
    agenda: Arc<FakeAgenda>,
    telegram: FakeTelegram,
    provider: Fake,
    mcp: Mcp,
    app: Arc<AppService>,
}

impl Trial {
    /// Peserta yang sudah berada di Kantor, dengan bagian itu yang dibuka.
    async fn licensed(open: &[Part]) -> Self {
        let (esas, dir) = (Esas::start().await, tempfile::tempdir().unwrap());
        let (vault, clock) = (Arc::<MemoryVault>::default(), Arc::<TestClock>::default());
        let (screen, agenda) = (Arc::<FakeDesktop>::default(), Arc::<FakeAgenda>::default());
        let (telegram, provider) =
            (FakeTelegram::start(), Fake::answering([Script::stream(&["data: {}\n\n"])]));
        let mcp = Mcp::start();
        let app = Arc::new(Self::assemble(
            &esas, &dir, &vault, &clock, &screen, &agenda, &telegram, &provider, &mcp, open,
        ));
        app.save_participant("UND-7", "Sitti", "", "").unwrap();
        let shown = app.pilot_config().unwrap().documents().unwrap();
        let evidence_id = app.decide_terms(Consented::Accepted, &shown).unwrap();
        let claims = Claims {
            id: "LIC-1".into(),
            participant_id: "UND-7".into(),
            evidence_sha256: hex_digest(&app.evidence_pdf(&evidence_id).unwrap()),
            evidence_id,
            scope: SCOPE.into(),
            starts_at_ms: T0,
            expires_at_ms: T0 + 14 * DAY,
            issued_at_ms: T0,
            installation_id: None,
            reference: None,
        };
        app.activate_license(&key().issue(&claims)).unwrap();
        assert_eq!(app.pilot_status().unwrap().stage, Stage::Active);
        app.opened().unwrap().expect("langsung di Kantor");
        Self { esas, dir, vault, clock, screen, agenda, telegram, provider, mcp, app }
    }

    #[allow(clippy::too_many_arguments, reason = "satu tempat merakit, dipakai dua kali")]
    fn assemble(
        esas: &Esas,
        dir: &tempfile::TempDir,
        vault: &Arc<MemoryVault>,
        clock: &Arc<TestClock>,
        screen: &Arc<FakeDesktop>,
        agenda: &Arc<FakeAgenda>,
        telegram: &FakeTelegram,
        provider: &Fake,
        mcp: &Mcp,
        open: &[Part],
    ) -> AppService {
        let config = PilotConfig {
            owner: None,
            issuer: Some(key().public()),
            support: None,
            facts: [].into(),
            open: open.to_vec(),
            legal: Some(LEGAL),
        };
        let app = AppService::assemble(
            esas.client(),
            ProviderEgress::reaching(provider.base(), false, LIMITS).unwrap(),
            dir.path().to_owned(),
            vault.clone(),
            clock.clone(),
            Arc::new(Simulator::new(Duration::ZERO)),
            Rig::default().parts(dir.path()),
        );
        let app = app.unwrap().with_desktop(screen.clone()).with_agenda(agenda.clone());
        let app = app.with_bots(BotEgress::reaching(telegram.base(), false, LIMITS).unwrap());
        let app = app.with_services(ConnectorEgress::reaching(mcp.base.clone(), false, LIMITS).unwrap());
        app.with_pilot(config).unwrap()
    }

    /// Dibuka lagi dengan konfigurasi yang berbeda, seperti setelah pemutakhiran.
    fn reopen(&mut self, open: &[Part]) {
        self.clock.reboot();
        let Self { esas, dir, vault, clock, screen, agenda, telegram, provider, mcp, .. } = &*self;
        self.app =
            Arc::new(Self::assemble(esas, dir, vault, clock, screen, agenda, telegram, provider, mcp, open));
        self.app.unlock(Proof::for_test(Purpose::UnlockApp, Duration::ZERO)).unwrap();
        self.app.enter_office().unwrap().unwrap();
    }

    fn task(&self) -> String {
        let agent = self.app.opened().unwrap().unwrap().office.agents[0].id.clone();
        let project = self.app.create_project("Kampanye", &new_id()).unwrap();
        let draft = TaskDraft {
            title: "Brief",
            instructions: "Tulis brief.",
            agent_id: Some(&agent),
            template: Template::Brief,
            waits_for: &[],
            terms: Terms::default(),
        };
        self.app.create_task(&project, &draft, &new_id()).unwrap()
    }

    fn board(&self) -> Arc<Board> {
        self.app.opened().unwrap().unwrap().board
    }

    fn untouched(&self) {
        let screen = self.screen.screen();
        assert_eq!((screen.asked_permission, screen.asked_screen, screen.looks), (0, 0, 0));
        assert!(screen.effects.is_empty(), "aplikasi lain disentuh");
        assert_eq!(self.telegram.book().paths, [""; 0], "Telegram dihubungi");
        assert_eq!(self.provider.connections(), 0, "provider dihubungi");
        assert!(self.mcp.state().seen.is_empty(), "connector dihubungi");
    }
}

fn key() -> SigningKey {
    SigningKey::from_seed(&[7; 32])
}

fn model() -> NewModel {
    let key = SecretString::from("kunci-uji-rahasia-123");
    NewModel::new(Provider::OpenAi, None, None, "model-uji", &key, alat::PRICE).unwrap()
}

#[tokio::test]
async fn a_held_part_refuses_every_way_in() {
    let trial = Trial::licensed(&[]).await;
    let app = &trial.app;
    assert!(Part::ALL.iter().all(|part| !app.offers(*part)));

    let id = new_id();
    let new = model();
    let connecting = proof(new.act());
    let service = NewService::new(
        "Catatan",
        "https://catatan.contoh.example/mcp",
        Entrance::Token(SecretString::from("token-uji-123")),
    );
    let service = service.unwrap();
    let refused = [
        ("tempat pantauan", code(app.vigil_places(&id).await)),
        ("agen coding", code(app.add_guest("Claude Code", &id))),
        ("rekaman layar", code(app.set_records(true))),
        ("langkah kendali", code(app.allow_control(&id, proof(control_act(&id))))),
        ("connector", code(app.add_connector(&service, proof(service.act())))),
        ("masuk connector", code(app.begin_connector_sign_in(&id).await)),
        ("alat connector", code(app.read_connector(&id).await)),
        ("pilihan alat", code(app.choose_tools(&id, &[], None))),
        ("panggilan connector", code(app.allow_call(&id, proof(call_act(&id))))),
        ("izin aksesibilitas", code(app.request_automation_permission())),
        ("izin layar", code(app.request_screen_permission())),
        ("mendaftarkan aplikasi", code(app.register_app(&editor().id).await)),
        ("workflow", code(app.create_workflow(&id, "Isi laporan", &id))),
        ("melepas penghentian", code(app.release_automation(proof(Purpose::ReleaseStop)))),
        ("izin kalender", code(app.request_source_permission(SourceKey::Calendar))),
        ("bot", code(app.connect_bot(&SecretString::from(TOKEN)).await)),
        ("chat", code(app.begin_pairing(&id, proof(Act::on(Purpose::PairTelegram, &id))))),
        ("koneksi model", code(app.connect_model(&new, connecting))),
        ("cloud", code(app.allow_cloud(proof(whole_workspace())))),
        ("pratinjau cloud", code(app.preview_cloud(&id, 1, &[], (&id, 1)))),
    ];
    for (what, code) in refused {
        assert_eq!(code, "PART_HELD", "{what}");
    }
    assert_eq!(app.source_access(SourceKey::Calendar), cosmus_app_core::AgendaAccess::Unsupported);
    assert!(app.stop_automation().is_ok(), "menghentikan selalu boleh");
    assert!(app.forbid_cloud().is_ok(), "mencabut selalu boleh");
    assert!(app.set_records(false).is_ok(), "mematikan rekaman selalu boleh");
    trial.untouched();
}

#[tokio::test]
async fn work_that_stays_on_the_device_is_not_held() {
    let trial = Trial::licensed(&[]).await;
    let task = trial.task();
    trial.app.look(View { task_id: Some(task.clone()), ..View::default() }).unwrap();
    trial.app.start_task(&task, 1, None, &[], &new_id()).unwrap();
    let watch = tokio::spawn(trial.app.clone().watch(DeviceState::default, || {}));
    for _ in 0..1_000 {
        let board = trial.board();
        if board.detail.as_ref().is_some_and(|detail| detail.runs[0].status == RunStatus::Succeeded) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    watch.abort();
    assert_eq!(trial.board().detail.as_ref().unwrap().runs[0].status, RunStatus::Succeeded);
    trial.untouched();
}

#[tokio::test]
async fn closing_a_part_silences_what_was_prepared_while_it_was_open() {
    let mut trial = Trial::licensed(&[Part::Telegram, Part::Cloud]).await;
    let task = trial.task();
    {
        let app = &trial.app;
        app.connect_bot(&SecretString::from(TOKEN)).await.unwrap();
        let new = model();
        let connection = app.connect_model(&new, proof(new.act())).unwrap();
        app.allow_cloud(proof(whole_workspace())).unwrap();
        let version = trial.board().models.iter().find(|model| model.id == connection).unwrap().version;
        let preview = app.preview_cloud(&task, 1, &[], (&connection, version)).unwrap();
        app.send_to_cloud(&preview, proof(preview.act())).unwrap();
    }
    assert!(!trial.telegram.book().paths.is_empty(), "sewaktu dibuka, Telegram memang dihubungi");
    trial.telegram.book().paths.clear();

    trial.reopen(&[]);
    trial.telegram.say(OWNER, "/status", trial.app.now_ms());
    let watch = tokio::spawn(trial.app.clone().watch(DeviceState::default, || {}));
    tokio::time::sleep(Duration::from_millis(600)).await;
    watch.abort();
    trial.untouched();

    // Yang lama masih bisa dicabut.
    let bot = trial.board().telegram.bot.clone().unwrap();
    trial.app.disconnect_bot(&bot.id).unwrap();
    assert!(!trial.vault.entries.lock().unwrap().keys().any(|name| name.starts_with("telegram/")));
}

/// Agen coding yang ditambahkan sewaktu bagiannya terbuka tidak menemukan pintu sesudah bagian itu ditutup.
#[cfg(unix)]
#[tokio::test]
async fn coding_agents_find_no_door_once_the_part_is_closed() {
    let mut trial = Trial::licensed(&[Part::Guests]).await;
    let guest = trial.app.add_guest("Claude Code", &new_id()).unwrap();
    let socket = trial.app.guests().unwrap().door.unwrap().socket;
    let reaches = || std::os::unix::net::UnixStream::connect(&socket).is_ok();

    let watch = tokio::spawn(trial.app.clone().watch(DeviceState::default, || {}));
    for _ in 0..1_000 {
        if reaches() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(reaches(), "sewaktu dibuka, pintunya memang ada");
    watch.abort();
    let _ = watch.await;

    trial.reopen(&[]);
    let watch = tokio::spawn(trial.app.clone().watch(DeviceState::default, || {}));
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(!reaches() && !socket.exists(), "pintunya terbuka padahal bagiannya ditahan");
    watch.abort();
    assert!(trial.app.remove_guest(&guest).is_ok(), "mencabut selalu boleh");
    trial.untouched();
}

/// Membuka semua bagian lain tidak ikut membuka mikrofon dan pembacanya.
#[tokio::test]
async fn the_microphone_stays_closed_while_everything_else_is_open() {
    let open: Vec<_> = Part::ALL.into_iter().filter(|part| *part != Part::Voice).collect();
    let Trial { app, .. } = Trial::licensed(&open).await;
    let voice = Arc::<FakeVoice>::default();
    let app = Arc::into_inner(app).unwrap().with_voice(voice.clone());
    assert_eq!((app.hearing(), app.can_read_aloud()), (Hearing::Unsupported, false));
    assert_eq!(code(app.dictate(|_| {}).await), "PART_HELD");
    let (_next, presses) = tokio::sync::watch::channel(0);
    assert_eq!(code(app.converse(presses, |_| {}).await), "PART_HELD");
    assert_eq!(code(app.prepare_voice()), "PART_HELD");
    assert_eq!(code(app.read_result(&new_id()).await), "PART_HELD");
    app.end_dictation();
    let checks = app.check_up().unwrap();
    let is_voice = |checked: &Checked| matches!(checked, Checked::Hearing(_) | Checked::ReadingAloud(_));
    assert!(!checks.iter().any(is_voice), "yang ditahan tidak disebut: {checks:?}");
    let state = voice.state();
    assert_eq!((state.listens, state.prepares, state.read.len()), (0, 0, 0));
}

/// Membuka semua bagian lain, termasuk otomasinya, tidak ikut membuka connectors.
#[tokio::test]
async fn connectors_stay_closed_while_everything_else_is_open() {
    let trial = Trial::licensed(&[Part::Apps, Part::Agenda, Part::Telegram, Part::Cloud]).await;
    let app = &trial.app;
    app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
    let agent = app.opened().unwrap().unwrap().office.agents[0].id.clone();
    let project = app.create_project("Kampanye", &new_id()).unwrap();
    let request = MissionRequest {
        project_id: &project,
        agent_id: &agent,
        connector_ids: &[new_id()],
        goal: "Cari catatan rapat.",
        brain: &Brain::Here(None),
        calls: 5,
        minutes: 5,
    };
    assert_eq!(code(app.preview_mission(&request)), "PART_HELD");
    assert!(
        app.decline_call(&new_id()).is_err_and(|error| error.code() != "PART_HELD"),
        "menolak selalu boleh"
    );
    assert!(trial.mcp.state().seen.is_empty());
}
