#![cfg(feature = "pilot")]

mod alat;

use std::{path::Path, sync::Arc, time::Duration};

use alat::{
    common::{
        Esas,
        perangkat::{DAY, MINUTE, MemoryVault, T0, TestClock},
    },
    lokal::Rig,
};
use cosmus_ai_gateway::Simulator;
use cosmus_app_core::{
    AppError, AppService, Confirmation, DeviceState, Part, Planned, PlannedTask, Refusal, Repeat,
    SessionError, TaskDraft, Terms, Timing,
    pilot::{
        Consented, Delivery, DeliveryStep, Legal, LegalError, LicenseError, Owner, Phone, PilotConfig,
        PilotError, Stage,
    },
};
use cosmus_domain::{
    new_id,
    work::{RunStatus, TaskStatus, Template},
};
use cosmus_egress::{Limits, ProviderEgress};
use cosmus_pilot::{Claims, SCOPE, SigningKey, hex_digest, marks_of};
use cosmus_presence::{Proof, Purpose};
use cosmus_secure_store::Vault;
use secrecy::SecretString;

const FIRST: Legal = Legal {
    version: "1.0",
    effective: "9 Januari 2027",
    terms: "# Syarat\n\nVersi {{VERSI}}. Kontak {{KONTAK_DUKUNGAN}}.",
    privacy: "# Privasi\n\nData tetap di perangkat.",
};
const SECOND: Legal = Legal { version: "2.0", terms: "# Syarat\n\nNaskah baru.", ..FIRST };

struct Pilot {
    esas: Esas,
    dir: tempfile::TempDir,
    vault: Arc<MemoryVault>,
    clock: Arc<TestClock>,
    key: SigningKey,
    config: PilotConfig,
    delay: Duration,
    app: Arc<AppService>,
}

impl Pilot {
    async fn new() -> Self {
        Self::slow(Duration::ZERO).await
    }

    async fn slow(delay: Duration) -> Self {
        let (esas, dir) = (Esas::start().await, tempfile::tempdir().unwrap());
        let (vault, clock) = (Arc::<MemoryVault>::default(), Arc::<TestClock>::default());
        let key = SigningKey::from_seed(&[7; 32]);
        let config = PilotConfig {
            owner: Some(Owner { name: "Pemilik".into(), phone: Phone::parse("+62 812 3456 7890").unwrap() }),
            issuer: Some(key.public()),
            support: Some("dukungan@contoh.id".into()),
            facts: [("KONTAK_DUKUNGAN".to_owned(), "dukungan@contoh.id".to_owned())].into(),
            open: Vec::new(),
            legal: Some(FIRST),
        };
        let app = start(&esas, dir.path(), &vault, &clock, &config, delay);
        Self { esas, dir, vault, clock, key, config, delay, app }
    }

    fn restart(&mut self) {
        self.clock.reboot();
        self.app = start(&self.esas, self.dir.path(), &self.vault, &self.clock, &self.config, self.delay);
    }

    fn stage(&self) -> Stage {
        self.app.pilot_status().unwrap().stage
    }

    fn accept(&self) -> String {
        self.app.save_participant("UND-7", "Sitti", "PT Contoh", "Manajer").unwrap();
        self.decide(Consented::Accepted).unwrap()
    }

    fn decide(&self, decision: Consented) -> Result<String, PilotError> {
        let shown = self.app.pilot_config().unwrap().documents().unwrap();
        self.app.decide_terms(decision, &shown)
    }

    fn claims(&self, id: &str, evidence_id: &str) -> Claims {
        let pdf = self.app.evidence_pdf(evidence_id).unwrap();
        Claims {
            id: id.into(),
            participant_id: "UND-7".into(),
            evidence_id: evidence_id.into(),
            evidence_sha256: hex_digest(&pdf),
            scope: SCOPE.into(),
            starts_at_ms: T0,
            expires_at_ms: T0 + 14 * DAY,
            issued_at_ms: T0,
            installation_id: None,
            reference: None,
        }
    }

    /// Lisensi pertama untuk bukti yang baru dibuat. Mengembalikan kodenya.
    fn activate(&self) -> String {
        let code = self.key.issue(&self.claims("LIC-1", &self.accept()));
        self.app.activate_license(&code).unwrap();
        code
    }

    fn unlock(&self) {
        self.app.unlock(proof(Purpose::UnlockApp)).unwrap();
    }

    fn has_license(&self) -> bool {
        self.vault.entries.lock().unwrap().contains_key("pilot/lisensi")
    }

    fn refusal(&self) -> Refusal {
        match self.app.workspaces() {
            Err(AppError::Session(SessionError::Refused(refusal))) => refusal,
            other => panic!("seharusnya ditolak: {other:?}"),
        }
    }

    /// Waktu berlalu dalam langkah pendek, seperti aplikasi yang tetap terbuka.
    fn pass(&self, ms: i64) {
        for _ in 0..ms / 15_000 {
            self.clock.step(15_000);
            self.app.input();
            self.app.tick(false);
        }
    }

    fn start_task(&self) -> Result<String, AppError> {
        let app = &self.app;
        let opened = app.opened()?.unwrap();
        let agent = &opened.office.agents[0].id;
        let project = app.create_project("Kampanye", &new_id())?;
        let draft = TaskDraft {
            title: "Tugas",
            instructions: "Tulis brief.",
            agent_id: Some(agent),
            template: Template::Brief,
            waits_for: &[],
            terms: Terms::default(),
        };
        let task = app.create_task(&project, &draft, &new_id())?;
        app.start_task(&task, 1, None, &[], &new_id())
    }
}

fn start(
    esas: &Esas,
    dir: &Path,
    vault: &Arc<MemoryVault>,
    clock: &Arc<TestClock>,
    config: &PilotConfig,
    delay: Duration,
) -> Arc<AppService> {
    let limits = Limits { connect: Duration::from_secs(1), total: Duration::from_secs(1), body: 1024 };
    let app = AppService::assemble(
        esas.client(),
        ProviderEgress::new(true, limits).unwrap(),
        dir.to_owned(),
        vault.clone(),
        clock.clone(),
        Arc::new(Simulator::new(delay)),
        Rig::default().parts(dir),
    );
    Arc::new(app.unwrap().with_pilot(config.clone()).unwrap())
}

fn proof(purpose: Purpose) -> Proof {
    Proof::for_test(purpose, Duration::ZERO)
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[tokio::test]
async fn onboarding_resumes_at_the_last_proven_step_and_ends_in_the_office() {
    let mut pilot = Pilot::new().await;
    assert_eq!(pilot.stage(), Stage::Welcome);
    assert_eq!(pilot.refusal(), Refusal::SignedOut);
    assert!(matches!(pilot.app.save_participant("", "S", "", ""), Err(PilotError::Field(_))));
    let first = pilot.app.save_participant("", "Sitti", "", "").unwrap();
    pilot.restart();
    assert_eq!(pilot.stage(), Stage::Terms);
    let again = pilot.app.save_participant("", "Sitti Aminah", "", "").unwrap();
    assert_eq!(again.id, first.id, "ID peserta tidak berganti saat namanya diperbaiki");

    let id = pilot.accept();
    pilot.restart();
    assert_eq!(pilot.stage(), Stage::Evidence);
    assert_eq!(pilot.refusal(), Refusal::SignedOut);
    let late = pilot.app.save_participant("UND-8", "Lain", "", "");
    assert!(matches!(late, Err(PilotError::NotYet)), "identitas di bukti tidak bisa diganti");

    let code = pilot.key.issue(&pilot.claims("LIC-1", &id));
    pilot.app.activate_license(&format!(" {}\n{} ", &code[..40], &code[40..])).unwrap();
    assert_eq!(pilot.stage(), Stage::Active);
    let opened = pilot.app.opened().unwrap().expect("langsung masuk ke Kantor");
    assert_eq!((opened.tenant_name.as_str(), opened.office.agents.is_empty()), ("PT Contoh", false));

    pilot.restart();
    assert_eq!((pilot.stage(), pilot.refusal()), (Stage::Active, Refusal::Locked));
    pilot.unlock();
    assert_eq!(pilot.app.enter_office().unwrap().unwrap().id, opened.id);
    assert_eq!(pilot.esas.answers().userinfo_requests, 0, "ESAS tidak pernah dihubungi");
}

#[tokio::test]
async fn refusing_the_terms_is_recorded_and_can_be_reconsidered() {
    let mut pilot = Pilot::new().await;
    pilot.app.save_participant("UND-7", "Sitti", "PT Contoh", "Manajer").unwrap();
    pilot.decide(Consented::Declined).unwrap();
    pilot.restart();
    assert_eq!(pilot.stage(), Stage::Declined);
    assert!(pilot.app.pilot_status().unwrap().consent.is_none());
    let id = pilot.decide(Consented::Accepted).unwrap();
    assert_eq!(pilot.stage(), Stage::Evidence);
    assert!(
        matches!(pilot.decide(Consented::Accepted), Err(PilotError::NotYet)),
        "satu persetujuan, satu bukti"
    );
    assert_eq!(pilot.app.pilot_status().unwrap().consent.unwrap().id, id);
}

#[tokio::test]
async fn a_consent_that_cannot_be_stored_does_not_count() {
    let pilot = Pilot::new().await;
    pilot.app.save_participant("UND-7", "Sitti", "PT Contoh", "Manajer").unwrap();
    let store = cosmus_storage_sqlite::PilotStore::open(pilot.dir.path(), &*pilot.vault, T0).unwrap();
    let full = "CREATE TRIGGER penuh BEFORE INSERT ON consents BEGIN SELECT RAISE(ABORT, 'disk penuh'); END";
    store.connection().execute_batch(full).unwrap();
    assert!(matches!(pilot.decide(Consented::Accepted), Err(PilotError::App(_))));
    assert_eq!(pilot.stage(), Stage::Terms);
    store.connection().execute_batch("DROP TRIGGER penuh").unwrap();
    pilot.decide(Consented::Accepted).unwrap();
    assert_eq!(pilot.stage(), Stage::Evidence);
}

#[tokio::test]
async fn unfinished_or_outdated_documents_cannot_be_accepted() {
    let mut pilot = Pilot::new().await;
    pilot.app.save_participant("UND-7", "Sitti", "", "").unwrap();
    let old = pilot.config.documents().unwrap();
    pilot.config.legal = Some(SECOND);
    pilot.restart();
    let stale = pilot.app.decide_terms(Consented::Accepted, &old);
    assert!(matches!(stale, Err(PilotError::NotYet)), "yang disetujui harus yang tampil");
    pilot.config.facts.clear();
    pilot.config.legal = Some(FIRST);
    pilot.restart();
    let blank = pilot.app.pilot_config().unwrap().documents();
    assert_eq!(blank, Err(LegalError::Unfilled(vec!["KONTAK_DUKUNGAN".into()])));
}

#[tokio::test]
async fn the_proof_is_saved_again_unchanged_after_the_terms_change() {
    let mut pilot = Pilot::new().await;
    let id = pilot.accept();
    let (first, second) = (pilot.dir.path().join("a.pdf"), pilot.dir.path().join("b.pdf"));
    let broken = pilot.app.save_evidence(&id, Path::new("/tidak/ada/bukti.pdf"));
    assert!(matches!(broken, Err(PilotError::NotWritten(_))));
    let status = pilot.app.pilot_status().unwrap();
    assert_eq!(
        (status.delivery, status.delivery_failed),
        (Delivery::NotSent, Some(DeliveryStep::SaveFailed))
    );

    pilot.app.save_evidence(&id, &first).unwrap();
    pilot.config.legal = Some(SECOND);
    pilot.restart();
    pilot.app.save_evidence(&id, &second).unwrap();
    let (first, second) = (std::fs::read(first).unwrap(), std::fs::read(second).unwrap());
    assert_eq!(first, second);
    assert_eq!(marks_of(&second).unwrap().evidence_id, id);
}

#[tokio::test]
async fn opening_the_chat_never_counts_as_received() {
    let mut pilot = Pilot::new().await;
    let id = pilot.accept();
    let url = pilot.app.owner_chat(&id).unwrap();
    assert!(url.starts_with("https://wa.me/6281234567890?text=") && url.contains(&id), "{url}");
    assert!(!url.contains("Sitti"), "{url}");
    pilot.app.save_evidence(&id, &pilot.dir.path().join("bukti.pdf")).unwrap();
    pilot.app.chat_was_opened(&id, false).unwrap();
    let status = pilot.app.pilot_status().unwrap();
    assert_eq!((status.delivery, status.delivery_failed), (Delivery::Saved, Some(DeliveryStep::ChatFailed)));
    pilot.app.chat_was_opened(&id, true).unwrap();
    pilot.app.chat_was_opened(&id, true).unwrap();
    pilot.restart();
    assert_eq!(pilot.app.pilot_status().unwrap().delivery, Delivery::AwaitingConfirmation);

    pilot.app.activate_license(&pilot.key.issue(&pilot.claims("LIC-1", &id))).unwrap();
    assert_eq!(pilot.app.pilot_status().unwrap().delivery, Delivery::Received);
    pilot.config.owner = None;
    pilot.restart();
    assert!(matches!(pilot.app.owner_chat(&id), Err(PilotError::NoOwner)));
}

#[tokio::test]
async fn a_license_for_someone_or_something_else_opens_nothing() {
    let pilot = Pilot::new().await;
    let id = pilot.accept();
    let good = pilot.claims("LIC-1", &id);
    let refused = |claims: &Claims| match pilot.app.activate_license(&pilot.key.issue(claims)) {
        Err(PilotError::License(error)) => error,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        refused(&Claims { participant_id: "UND-8".into(), ..good.clone() }),
        LicenseError::OtherParticipant
    );
    assert_eq!(refused(&Claims { evidence_id: "CSM-X".into(), ..good.clone() }), LicenseError::OtherEvidence);
    assert_eq!(
        refused(&Claims { evidence_sha256: "0".repeat(64), ..good.clone() }),
        LicenseError::OtherEvidence
    );
    assert_eq!(
        refused(&Claims { installation_id: Some("lain".into()), ..good.clone() }),
        LicenseError::OtherInstallation
    );
    assert_eq!(refused(&Claims { starts_at_ms: T0 + DAY, ..good.clone() }), LicenseError::NotStarted);
    assert_eq!(
        refused(&Claims { starts_at_ms: T0 - 2, expires_at_ms: T0 - 1, ..good.clone() }),
        LicenseError::Expired
    );
    let forged = SigningKey::from_seed(&[8; 32]).issue(&good);
    let forged = pilot.app.activate_license(&forged);
    assert!(matches!(forged, Err(PilotError::License(LicenseError::Forged))));
    assert_eq!((pilot.stage(), pilot.has_license()), (Stage::Evidence, false));
    assert_eq!(pilot.refusal(), Refusal::SignedOut);
}

#[tokio::test]
async fn a_license_that_ends_while_the_app_is_open_stops_work_and_leaves_the_vault() {
    let pilot = Pilot::slow(Duration::from_secs(60)).await;
    let code = pilot.activate();
    let watch = tokio::spawn(pilot.app.clone().watch(DeviceState::default, || {}));
    let running = pilot.start_task().unwrap();
    let id = pilot.app.opened().unwrap().unwrap().id;
    for _ in 0..500 {
        let opened = pilot.app.opened().unwrap().unwrap();
        if opened.board.assignments.values().any(|assignment| assignment.status == TaskStatus::Running) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    pilot.start_task().unwrap();
    pilot.clock.step(14 * DAY - MINUTE);
    pilot.app.tick(false);
    assert_eq!(pilot.refusal(), Refusal::Locked, "tidur panjang mengunci, lisensinya masih berlaku");
    pilot.clock.step(MINUTE);
    // Menunggu detak yang sedang memeriksa lisensi, berbeda dengan `tick` yang melewatinya.
    pilot.app.retry_license();
    watch.abort();

    assert_eq!(pilot.refusal(), Refusal::Expired);
    assert!(!pilot.app.holds_open_workspace());
    assert!(!pilot.has_license(), "lisensinya hilang dari vault");
    let status = pilot.app.pilot_status().unwrap();
    let license = status.license.unwrap();
    assert_eq!((status.stage, license.ended.unwrap().0.as_str()), (Stage::Ended, "expired"));
    assert!(license.erased_at_ms.is_some());
    assert!(matches!(pilot.start_task(), Err(AppError::Session(SessionError::Refused(Refusal::Expired)))));
    assert!(matches!(pilot.app.activate_license(&code), Err(PilotError::AlreadyEnded)));

    let binding = cosmus_storage_sqlite::Binding {
        workspace_id: id,
        issuer: cosmus_app_core::pilot::PILOT_ISSUER.into(),
        tenant_id: "pilot".into(),
    };
    let workspace =
        cosmus_storage_sqlite::Workspace::open(pilot.dir.path(), &*pilot.vault, &binding).unwrap();
    let status_of = "SELECT status FROM task_runs ORDER BY queued_at_ms, id";
    let runs: Vec<String> = workspace
        .connection()
        .prepare(status_of)
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(runs, [RunStatus::Interrupted.as_str(), RunStatus::Cancelled.as_str()], "{running}");
}

/// Detak latar dan tombol periksa bisa melihat akhir masa aktif pada saat yang sama.
#[tokio::test]
async fn an_end_seen_by_several_threads_is_recorded_once_and_completely() {
    let pilot = Pilot::new().await;
    let evidence_id = pilot.accept();
    for round in 1..=12 {
        let mut claims = pilot.claims(&format!("LIC-{round}"), &evidence_id);
        claims.expires_at_ms = T0 + round * DAY;
        pilot.app.activate_license(&pilot.key.issue(&claims)).unwrap();
        pilot.clock.step(DAY);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| pilot.app.tick(false));
            }
        });
        let status = pilot.app.pilot_status().unwrap();
        let license = status.license.unwrap();
        assert_eq!((status.stage, license.id), (Stage::Ended, claims.id));
        assert!(license.erased_at_ms.is_some(), "putaran {round}");
        assert!(!pilot.has_license());
    }
}

/// Aplikasi mati sesudah lisensinya hilang dari vault, tetapi sebelum riwayatnya sempat dicatat.
#[tokio::test]
async fn an_interrupted_erasure_is_completed_at_the_next_start() {
    let mut pilot = Pilot::new().await;
    pilot.activate();
    {
        let mut entries = pilot.vault.entries.lock().unwrap();
        entries.remove("pilot/lisensi");
        entries.insert("pilot/penanda".into(), format!(r#"{{"seen_ms":{T0},"ended":["LIC-1"]}}"#).into());
    }
    pilot.restart();
    let status = pilot.app.pilot_status().unwrap();
    let license = status.license.unwrap();
    assert_eq!((status.stage, pilot.refusal()), (Stage::Ended, Refusal::Expired));
    assert!(license.ended.is_some() && license.erased_at_ms.is_some());
}

#[tokio::test]
async fn a_license_that_ends_while_the_app_is_closed_is_gone_before_anything_opens() {
    let mut pilot = Pilot::new().await;
    pilot.activate();
    assert!(pilot.has_license());
    pilot.clock.step(15 * DAY);
    pilot.restart();
    assert!(!pilot.has_license());
    assert_eq!((pilot.stage(), pilot.refusal()), (Stage::Ended, Refusal::Expired));
    let unlocked = pilot.app.unlock(proof(Purpose::UnlockApp));
    assert!(matches!(unlocked, Err(AppError::Session(SessionError::Refused(Refusal::Expired)))));
    assert!(pilot.app.enter_office().unwrap().is_none());
}

#[tokio::test]
async fn restored_files_and_a_restored_license_do_not_bring_the_trial_back() {
    let mut pilot = Pilot::new().await;
    let code = pilot.activate();
    let earlier = tempfile::tempdir().unwrap();
    copy(pilot.dir.path(), earlier.path());
    pilot.clock.step(15 * DAY);
    pilot.restart();

    copy(earlier.path(), pilot.dir.path());
    pilot.vault.write("pilot/lisensi", code.as_bytes()).unwrap();
    pilot.restart();
    assert!(!pilot.has_license());
    assert_eq!(pilot.refusal(), Refusal::Expired);
    // Jam yang dimundurkan ke masa aktifnya juga tidak menolong.
    pilot.vault.write("pilot/lisensi", code.as_bytes()).unwrap();
    pilot.clock.step(-14 * DAY);
    pilot.restart();
    assert!(!pilot.has_license());
    assert!(matches!(pilot.app.activate_license(&code), Err(PilotError::AlreadyEnded)));
}

#[tokio::test]
async fn a_clock_turned_back_closes_access_until_it_is_right_again() {
    let mut pilot = Pilot::new().await;
    pilot.activate();
    pilot.pass(12 * MINUTE);
    pilot.clock.step(-DAY);
    pilot.app.tick(false);
    assert_eq!(pilot.refusal(), Refusal::ClockRollback);
    pilot.restart();
    assert_eq!(pilot.refusal(), Refusal::ClockRollback);
    assert!(pilot.has_license(), "jam yang salah tidak menghapus lisensi yang masih berlaku");
    pilot.clock.step(DAY);
    pilot.app.tick(false);
    assert_eq!(pilot.refusal(), Refusal::Locked);
    pilot.unlock();
    assert!(pilot.app.enter_office().unwrap().is_some());
}

#[tokio::test]
async fn a_vault_that_fails_keeps_access_closed_until_the_license_is_erased() {
    use std::sync::atomic::Ordering::SeqCst;
    let mut pilot = Pilot::new().await;
    pilot.activate();
    pilot.vault.down.store(true, SeqCst);
    pilot.clock.step(14 * DAY);
    pilot.app.tick(false);
    assert_eq!(pilot.refusal(), Refusal::Expired);
    let status = pilot.app.pilot_status().unwrap();
    assert!(status.vault_failed && status.license.unwrap().erased_at_ms.is_none());
    pilot.vault.down.store(false, SeqCst);
    assert!(pilot.has_license());
    pilot.clock.step(20_000);
    pilot.app.tick(false);
    assert!(!pilot.has_license());
    assert!(!pilot.app.pilot_status().unwrap().vault_failed);
    pilot.restart();
    assert_eq!(pilot.refusal(), Refusal::Expired);
}

/// Penjadwal bekerja di balik layar terkunci, tetapi tidak di balik lisensi yang habis. Usulan workflow juga ditahan.
#[tokio::test]
async fn a_schedule_works_behind_the_lock_but_never_after_the_license() {
    let mut pilot = Pilot::new().await;
    pilot.activate();
    let app = pilot.app.clone();
    let agent_id = app.opened().unwrap().unwrap().office.agents[0].id.clone();
    let project = app.create_project("Kampanye", &new_id()).unwrap();
    let work = Planned::Task(PlannedTask {
        title: "Laporan harian".into(),
        instructions: "cari: harga".into(),
        agent_id: Some(agent_id),
        template: Template::Checklist,
        sources: Vec::new(),
    });
    let minute = (app.now_ms() / MINUTE + 3) % 1_440;
    let (hour, minute) = (i8::try_from(minute / 60).unwrap(), i8::try_from(minute % 60).unwrap());
    let daily = Timing::new(Repeat::Daily, hour, minute, "UTC").unwrap();
    app.create_schedule(&project, &work, &daily, true, &new_id()).unwrap();
    let flow = Planned::Workflow { id: new_id(), values: Vec::new() };
    assert!(app.create_schedule(&project, &flow, &daily, true, &new_id()).is_err());
    drop(app);

    let watch = tokio::spawn(pilot.app.clone().watch(DeviceState::default, || {}));
    pilot.app.lock();
    pilot.clock.step(4 * MINUTE);
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(pilot.refusal(), Refusal::Locked);
    pilot.unlock();
    let tasks = || pilot.app.opened().unwrap().unwrap().board.tasks.len();
    assert_eq!(tasks(), 1, "yang terjadwal berjalan di balik layar terkunci");

    pilot.clock.step(14 * DAY);
    pilot.app.retry_license();
    tokio::time::sleep(Duration::from_millis(700)).await;
    watch.abort();
    assert_eq!((pilot.stage(), pilot.refusal()), (Stage::Ended, Refusal::Expired));

    // Lisensi berikutnya membuka ruang kerja yang sama. Selama tertutup tidak ada tugas yang bertambah.
    let mut claims = pilot.claims("LIC-2", &pilot.app.pilot_status().unwrap().consent.unwrap().id);
    claims.starts_at_ms = pilot.app.now_ms();
    claims.expires_at_ms = claims.starts_at_ms + DAY;
    claims.issued_at_ms = claims.starts_at_ms;
    let code = pilot.key.issue(&claims);
    pilot.restart();
    pilot.app.activate_license(&code).unwrap();
    pilot.unlock();
    assert_eq!(pilot.app.enter_office().unwrap().unwrap().board.tasks.len(), 1);
}

/// Cadangan yang dibuat selama uji coba mengembalikan pekerjaan yang sama, juga dengan lisensi berikutnya.
#[tokio::test]
async fn a_backup_from_the_trial_brings_the_same_work_back() {
    let pilot = Pilot::new().await;
    pilot.activate();
    pilot.start_task().unwrap();
    let before = pilot.app.opened().unwrap().unwrap();
    let file = pilot.dir.path().join("kantor.cosmus");
    let phrase = SecretString::from("kopi susu gula aren hangat");
    let sure = |purpose| Confirmation::Os(proof(purpose));
    pilot.app.export_backup(&phrase, &file, sure(Purpose::ExportBackup)).unwrap();

    pilot.clock.step(15 * DAY);
    pilot.app.tick(false);
    assert_eq!(pilot.stage(), Stage::Ended);
    let closed = pilot.app.restore_backup(&file, &phrase, sure(Purpose::RestoreBackup), true);
    assert!(closed.is_err(), "tanpa lisensi, cadangan tidak membuka apa pun");
    pilot.app.erase_work(&proof(Purpose::EraseData)).unwrap();

    let mut claims = pilot.claims("LIC-2", &pilot.app.pilot_status().unwrap().consent.unwrap().id);
    claims.starts_at_ms = pilot.app.now_ms();
    claims.expires_at_ms = claims.starts_at_ms + DAY;
    claims.issued_at_ms = claims.starts_at_ms;
    pilot.app.activate_license(&pilot.key.issue(&claims)).unwrap();
    pilot.unlock();
    let restored = pilot.app.restore_backup(&file, &phrase, sure(Purpose::RestoreBackup), true).unwrap();
    pilot.app.open_workspace(&restored.workspace_id).unwrap();
    let after = pilot.app.opened().unwrap().unwrap();
    assert_eq!(after.board.projects[0].name, before.board.projects[0].name);
    assert_eq!(after.board.projects[0].id, before.board.projects[0].id);
    assert!(after.board.audit_is_intact);
}

#[tokio::test]
async fn work_can_be_taken_out_and_erased_after_the_trial_and_a_new_license_continues() {
    let mut pilot = Pilot::new().await;
    let code = pilot.activate();
    pilot.start_task().unwrap();
    pilot.clock.step(15 * DAY);
    pilot.app.tick(false);
    assert_eq!(pilot.stage(), Stage::Ended);

    let file = pilot.dir.path().join("data.json");
    let wrong = pilot.app.export_work(&file, &proof(Purpose::UnlockApp));
    assert!(matches!(wrong, Err(PilotError::App(AppError::Session(SessionError::ProofRefused)))));
    assert_eq!(pilot.app.export_work(&file, &proof(Purpose::ExportBackup)).unwrap(), 1);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("Tulis brief.") && !text.contains(&code), "{text}");

    let id = pilot.app.pilot_status().unwrap().consent.unwrap().id;
    let now = T0 + 15 * DAY;
    let renewed = Claims {
        starts_at_ms: now,
        expires_at_ms: now + DAY,
        issued_at_ms: now,
        ..pilot.claims("LIC-2", &id)
    };
    pilot.app.activate_license(&pilot.key.issue(&renewed)).unwrap();
    assert_eq!(pilot.refusal(), Refusal::Locked, "data lama menunggu orangnya membuktikan diri");
    pilot.unlock();
    let opened = pilot.app.enter_office().unwrap().unwrap();
    assert_eq!(opened.board.projects.len(), 1);

    let known: Vec<_> = pilot.vault.entries.lock().unwrap().keys().cloned().collect();
    assert!(known.iter().any(|name| name == &format!("workspace/{}", opened.id)));
    assert_eq!(pilot.app.erase_work(&proof(Purpose::EraseData)).unwrap(), 1);
    assert!(!pilot.dir.path().join("workspaces").join(&opened.id).exists());
    assert!(!pilot.vault.entries.lock().unwrap().contains_key(&format!("workspace/{}", opened.id)));
    assert!(!pilot.app.evidence_pdf(&id).unwrap().is_empty(), "bukti persetujuan tetap ada");
    pilot.restart();
    pilot.unlock();
    assert_ne!(pilot.app.enter_office().unwrap().unwrap().id, opened.id);
}

#[tokio::test]
async fn the_license_code_is_only_ever_in_the_vault() {
    let pilot = Pilot::new().await;
    let code = pilot.activate();
    pilot.clock.step(15 * DAY);
    pilot.app.tick(false);
    let id = pilot.app.pilot_status().unwrap().consent.unwrap().id;
    let pdf = pilot.app.evidence_pdf(&id).unwrap();
    assert!(!String::from_utf8_lossy(&pdf).contains(&code[8..60]));
    assert!(!pilot.app.diagnosis().contains(&code[8..60]));
    let registry = cosmus_storage_sqlite::Registry::open(pilot.dir.path(), &*pilot.vault).unwrap();
    let events: String = registry
        .connection()
        .query_row("SELECT group_concat(action || details_json) FROM security_events", [], |row| row.get(0))
        .unwrap();
    assert!(events.contains("pilot.license_activated") && events.contains("pilot.license_ended"), "{events}");
    assert!(events.contains("LIC-1") && !events.contains(&code[8..60]), "{events}");
    assert!(registry.events_intact().unwrap());
}

#[test]
fn the_pilot_profile_never_shares_data_or_identity_with_the_sso_build() {
    use cosmus_app_core::{Settings, SettingsError};
    use cosmus_egress::Build;
    let base = Path::new("/data");
    let mut env = std::collections::HashMap::from([
        ("COSMUS_DEV_DATA_DIR".to_owned(), "/data/COSMUS".to_owned()),
        ("COSMUS_DEV_SSO_ISSUER".to_owned(), "http://127.0.0.1:8000".to_owned()),
        ("PILOT_OWNER_NAME".to_owned(), "Pemilik".to_owned()),
        ("PILOT_OWNER_WHATSAPP".to_owned(), "+62 812 3456 7890".to_owned()),
    ]);
    let release = Settings::resolve_pilot(Build::Release, &env, base).unwrap();
    assert_eq!(
        (release.data_dir.to_str(), release.vault_service),
        (Some("/data/COSMUS Pilot"), "COSMUS Pilot")
    );
    assert!(release.issuer.as_str().ends_with(".invalid"));
    assert!(release.pilot.unwrap().owner.is_none(), "build rilis tidak membaca environment");

    let development = Settings::resolve_pilot(Build::Development, &env, base).unwrap();
    assert_ne!(development.data_dir, Path::new("/data/COSMUS"));
    assert_eq!(development.pilot.unwrap().owner.unwrap().phone.to_string(), "+6281234567890");
    env.insert("PILOT_OPEN_PARTS".into(), "telegram, cloud".into());
    let opened = Settings::resolve_pilot(Build::Development, &env, base).unwrap().pilot.unwrap().open;
    assert_eq!(opened, [Part::Telegram, Part::Cloud]);
    // Mengendalikan aplikasi lain tidak bisa dibuka lewat konfigurasi.
    env.insert("PILOT_OPEN_PARTS".into(), "cloud, aplikasi".into());
    let refused = Settings::resolve_pilot(Build::Development, &env, base).err();
    assert_eq!(refused, Some(SettingsError::Invalid("PILOT_OPEN_PARTS")));
    env.remove("PILOT_OPEN_PARTS");
    env.insert("PILOT_OWNER_WHATSAPP".into(), "0812 3456 7890".into());
    let local = Settings::resolve_pilot(Build::Development, &env, base).err();
    assert_eq!(local, Some(SettingsError::Invalid("PILOT_OWNER_WHATSAPP")));
}

/// Naskah yang dikirim bersama aplikasi harus bisa diisi, dicetak, dan dibaca lagi dari PDF-nya.
#[test]
fn the_shipped_documents_can_be_filled_and_printed() {
    let blank = PilotConfig::default().documents().unwrap_err();
    let LegalError::Unfilled(names) = blank else { panic!("{blank:?}") };
    let facts = names.into_iter().map(|name| (name, "Contoh isi".to_owned())).collect();
    let mut config = PilotConfig { facts, ..PilotConfig::default() };
    if let Err(LegalError::Unfilled(more)) = config.documents() {
        config.facts.extend(more.into_iter().map(|name| (name, "Contoh isi".to_owned())));
    }
    let (terms, privacy) = config.documents().unwrap();
    assert!(terms.parts().len() > 40 && privacy.parts().len() > 30);
    let liability = "Pengguna bertanggung jawab atas kerugian yang terbukti disebabkan oleh pelanggaran Syarat Uji \
                     Coba, penggunaan tanpa kewenangan, atau kelalaian pengguna dalam memenuhi kewajiban yang \
                     dijelaskan dalam perjanjian ini.";
    assert!(terms.text.contains(liability));
}
