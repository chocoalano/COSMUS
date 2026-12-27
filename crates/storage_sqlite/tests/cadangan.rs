//! Paket cadangan berpassphrase dan pemulihannya. AC-16, AC-31, AC-42.

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
};

use common::{DAY, ISSUER, MemoryVault, Studio, T0, account};
use cosmus_domain::{
    Tenant, new_id,
    work::{Decision, TaskStatus, Template},
};
use cosmus_secure_store::{open_with_passphrase, seal_with_passphrase};
use cosmus_storage_sqlite::{
    Actor, BackupState, CopyKind, LedgerFilter, LocalCopy, NewDocument, Registry, Restored, SignIn, Source,
    StagedBackup, StoreError, Workspace, local_copies, prune_copies,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const PASSPHRASE: &str = "kopi hujan lampu 27 sepeda";
const MARKER: &str = "PENANDA-CADANGAN-91c2";
const ARTIFACT: &str = "0198f3a0-0000-7000-8000-0000000000aa";

/// Perangkat lain dengan akun yang masuk dan tenant yang memberinya akses.
struct Device {
    dir: tempfile::TempDir,
    vault: MemoryVault,
    registry: Registry,
    who: String,
}

impl Device {
    fn signed_in(subject: &str, tenants: &[&str]) -> Self {
        let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
        let registry = Registry::open(dir.path(), &vault).unwrap();
        let tenants: Vec<_> = tenants
            .iter()
            .map(|id| Tenant {
                id: (*id).into(),
                slug: (*id).into(),
                name: (*id).into(),
                is_admin: false,
                permissions: vec![],
            })
            .collect();
        let new = SignIn {
            session_id: "s-2",
            refresh_ref: "session/s-2",
            issuer: ISSUER,
            subject,
            name: None,
            email: None,
            tenants: &tenants,
            auth_time_s: 1,
            now_ms: T0,
        };
        registry.sign_in(&new).unwrap();
        Self { dir, vault, registry, who: account(subject).id }
    }

    fn by(&self) -> Actor<'_> {
        Actor { principal_id: &self.who, session_id: "s-2", now_ms: T0 + 2 * DAY }
    }

    fn restore(&self, file: &Path, passphrase: &str) -> Result<String, StoreError> {
        let by = Actor { principal_id: &self.who, session_id: "s-2", now_ms: T0 + 2 * DAY };
        let staged = StagedBackup::read(self.dir.path(), file, passphrase)?;
        let restored =
            self.registry.adopt_backup(self.dir.path(), &self.vault, &by, "os_local_auth", &staged, false)?;
        assert!(!restored.kept_newer);
        Ok(restored.workspace_id)
    }

    fn open(&self, id: &str) -> Workspace {
        let binding = self.registry.workspace_binding(&self.who, id).unwrap();
        Workspace::open(self.dir.path(), &self.vault, &binding).unwrap()
    }

    /// Tidak ada file, kunci, atau rute yang tertinggal selain milik registry.
    fn is_untouched(&self) -> bool {
        let mut names: Vec<_> = fs::read_dir(self.dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| !name.starts_with("registry.db"))
            .collect();
        names.retain(|name| fs::read_dir(self.dir.path().join(name)).unwrap().next().is_some());
        names.is_empty()
            && self.vault.entries.borrow().keys().eq(["registry"])
            && self.registry.workspaces(&self.who).unwrap().is_empty()
    }
}

fn export(studio: &Studio) -> PathBuf {
    let file = studio.dir.path().join(format!("{}.cosmus", new_id()));
    studio.ws.export_backup(&studio.at(100), "os_local_auth", "Studio Utama", PASSPHRASE, &file).unwrap();
    file
}

/// Studio dengan satu tugas yang disetujui, sumbernya, pemakaiannya, dan sebuah artefak.
fn worked() -> (Studio, String) {
    let studio = Studio::new();
    let text = format!("Harga kopi susu 18 ribu. {MARKER}");
    let document = NewDocument { title: "Daftar harga", kind: "text", text: &text };
    studio.ws.import_document(&studio.at(2), &studio.project, &document, "impor").unwrap();
    let version = studio.ws.documents(&studio.project).unwrap()[0].latest.id.clone();
    let task = studio.task("Naskah", Template::Script, &[]);
    let source = Source { version_id: version, start: 0, end: 24 };
    let run = studio.try_start(&task, 10, &[source], "mulai").unwrap();
    studio.work(20, Some((420, 210)));
    studio.review(&task, &run, Decision::Approved);
    studio.ws.write_artifact(ARTIFACT, MARKER.as_bytes()).unwrap();
    (studio, task)
}

/// Membuka paket, mengubah isinya, lalu mengemasnya lagi dengan passphrase yang sama.
fn repack(file: &Path, edit: impl FnOnce(&mut Value, &mut Vec<u8>)) {
    let bytes = fs::read(file).unwrap();
    let (magic, rest) = bytes.split_at(8);
    let (len, rest) = rest.split_at(4);
    let len = u32::from_be_bytes(len.try_into().unwrap()) as usize;
    let (sealed, files) = rest.split_at(len);
    let head = open_with_passphrase(PASSPHRASE, magic, sealed).unwrap();
    let (dek, manifest) = head.split_at(32);
    let (mut manifest, mut files) = (serde_json::from_slice(manifest).unwrap(), files.to_vec());
    edit(&mut manifest, &mut files);
    let head = [dek, manifest.to_string().as_bytes()].concat();
    let sealed = seal_with_passphrase(PASSPHRASE, magic, &head).unwrap();
    let len = u32::try_from(sealed.len()).unwrap().to_be_bytes();
    fs::write(file, [magic, len.as_slice(), &sealed, &files].concat()).unwrap();
}

/// Mengganti database di dalam paket dengan isi workspace sekarang.
fn swap_database(studio: &Studio, file: &Path) {
    let copy = studio.dir.path().join(format!("{}.db", new_id()));
    studio.ws.snapshot_to(&copy).unwrap();
    let database = fs::read(copy).unwrap();
    repack(file, |manifest, files| {
        let old = manifest["files"][0]["bytes"].as_u64().unwrap() as usize;
        let digest: String = Sha256::digest(&database).iter().map(|byte| format!("{byte:02x}")).collect();
        manifest["files"][0] = json!({ "name": "workspace.db", "bytes": database.len(), "sha256": digest });
        files.splice(..old, database);
    });
}

#[test]
fn work_decisions_and_usage_come_back_on_another_device() {
    let (studio, task) = worked();
    let file = export(&studio);
    let device = Device::signed_in("pemilik", &["t-1"]);
    let id = device.restore(&file, PASSPHRASE).unwrap();
    assert_eq!(id, studio.binding.workspace_id);

    let entries = device.registry.workspaces(&device.who).unwrap();
    assert_eq!((entries[0].title.as_str(), entries[0].is_ready), ("Studio Utama", true));
    let back = device.open(&id);
    assert_eq!(back.tasks(&studio.project).unwrap(), studio.ws.tasks(&studio.project).unwrap());
    assert_eq!(back.task_detail(&task).unwrap(), studio.ws.task_detail(&task).unwrap());
    let all = LedgerFilter::default();
    assert_eq!(back.usage(&all).unwrap(), studio.ws.usage(&all).unwrap());
    assert_eq!(back.usage(&all).unwrap().total, 630);
    assert_eq!(back.agent_xp().unwrap(), studio.ws.agent_xp().unwrap());
    assert_eq!(back.search(&studio.project, "kopi").unwrap().len(), 1);
    assert_eq!(back.read_artifact(ARTIFACT).unwrap().as_slice(), MARKER.as_bytes());
    assert!(back.audit_intact().unwrap());
    assert_eq!(back.audit_events(1).unwrap()[0].action, "workspace.restored");
    assert!(device.registry.events_intact().unwrap());
}

#[test]
fn the_file_shows_nothing_and_opens_only_with_its_passphrase() {
    let (studio, _) = worked();
    let file = export(&studio);
    let bytes = fs::read(&file).unwrap();
    let key = studio.vault.entries.borrow()[&format!("workspace/{}", studio.binding.workspace_id)].clone();
    for secret in [MARKER.as_bytes(), studio.binding.workspace_id.as_bytes(), b"Studio Utama", &key] {
        assert!(!bytes.windows(secret.len()).any(|part| part == secret));
    }
    let device = Device::signed_in("pemilik", &["t-1"]);
    let wrong = device.restore(&file, "kopi hujan lampu 28 sepeda");
    assert!(matches!(wrong, Err(StoreError::BackupRefused)), "{wrong:?}");
    assert!(device.is_untouched());
}

#[test]
fn a_changed_cut_or_extended_file_is_refused_and_leaves_nothing() {
    let (studio, _) = worked();
    let file = export(&studio);
    let good = fs::read(&file).unwrap();
    let header = 12 + u32::from_be_bytes(good[8..12].try_into().unwrap()) as usize;
    let device = Device::signed_in("pemilik", &["t-1"]);
    let flipped = |at: usize| {
        let mut bytes = good.clone();
        bytes[at] ^= 1;
        bytes
    };
    let last = good.len() - 1;
    let damaged = [
        ("penanda format", flipped(0)),
        ("salt", flipped(12)),
        ("isi kepala", flipped(header - 1)),
        ("database", flipped(header + 5_000)),
        ("artefak", flipped(last)),
        ("terpotong", good[..last].to_vec()),
        ("kelebihan isi", [good.clone(), vec![0]].concat()),
        ("kosong", Vec::new()),
        ("panjang kepala palsu", [&good[..8], &[0xff; 4], &good[12..]].concat()),
    ];
    for (name, bytes) in damaged {
        fs::write(&file, bytes).unwrap();
        let refused = device.restore(&file, PASSPHRASE);
        assert!(matches!(refused, Err(StoreError::BackupRefused)), "{name}: {refused:?}");
        assert!(device.is_untouched(), "{name} meninggalkan sisa");
    }
    fs::write(&file, good).unwrap();
    device.restore(&file, PASSPHRASE).unwrap();
}

/// Pembuat paket pun tidak bisa menulis di luar folder pemulihan atau menyebut ukuran palsu.
/// Membuka pipa menggantung sampai ada yang menulis, dan pemulihan berikutnya ikut menunggu.
#[cfg(unix)]
#[test]
#[expect(clippy::disallowed_types, reason = "hanya untuk membuat pipa dengan mkfifo")]
fn a_pipe_is_refused_without_waiting() {
    let folder = tempfile::tempdir().unwrap();
    let pipe = folder.path().join("cadangan.cosmus");
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let (done, answer) = std::sync::mpsc::channel();
    let (data_dir, file) = (folder.path().to_owned(), pipe.clone());
    let reader = std::thread::spawn(move || {
        let _ = done.send(StagedBackup::read(&data_dir, &file, PASSPHRASE).err());
    });
    let answer = answer.recv_timeout(std::time::Duration::from_secs(5));
    if answer.is_err() {
        // Melepas pembaca yang menggantung supaya tes ini gagal, bukan ikut menggantung.
        fs::write(&pipe, "x").unwrap();
    }
    reader.join().unwrap();
    assert!(matches!(answer, Ok(Some(StoreError::BackupRefused))), "{answer:?}");
}

#[test]
fn names_and_sizes_in_the_manifest_are_not_trusted() {
    let (studio, _) = worked();
    let device = Device::signed_in("pemilik", &["t-1"]);
    type Edit = fn(&mut Value);
    let edits: [(&str, Edit); 5] = [
        ("keluar folder", |manifest| manifest["files"][1]["name"] = json!("../../luar")),
        ("bukan UUID", |manifest| manifest["files"][1]["name"] = json!("artifacts/skrip.sh")),
        ("nama ganda", |manifest| manifest["files"][1]["name"] = json!("workspace.db")),
        ("ukuran palsu", |manifest| manifest["files"][1]["bytes"] = json!(u64::MAX)),
        ("workspace lain", |manifest| {
            manifest["workspace_id"] = json!("0198f3a0-0000-7000-8000-0000000000bb")
        }),
    ];
    for (name, edit) in edits {
        let file = export(&studio);
        repack(&file, |manifest, _| edit(manifest));
        assert!(device.restore(&file, PASSPHRASE).is_err(), "{name}");
        assert!(device.is_untouched(), "{name} meninggalkan sisa");
    }
}

#[test]
fn only_the_same_account_with_tenant_access_can_restore() {
    let (studio, _) = worked();
    let file = export(&studio);
    let someone = Device::signed_in("orang-lain", &["t-1"]);
    assert!(matches!(someone.restore(&file, PASSPHRASE), Err(StoreError::BackupNotYours)));
    assert!(someone.is_untouched());
    // Pemilik kedua workspace yang sama pun bukan akun yang membuat cadangannya.
    studio.member("wakil", "owner");
    let file = export(&studio);
    let partner = Device::signed_in("wakil", &["t-1"]);
    assert!(matches!(partner.restore(&file, PASSPHRASE), Err(StoreError::BackupNotYours)));
    assert!(partner.is_untouched());
    let elsewhere = Device::signed_in("pemilik", &["t-2"]);
    assert!(matches!(elsewhere.restore(&file, PASSPHRASE), Err(StoreError::TenantAccessLost)));
    assert!(elsewhere.is_untouched());
}

#[test]
fn a_member_who_is_no_longer_owner_cannot_restore() {
    let (studio, _) = worked();
    let file = export(&studio);
    studio.member("wakil", "owner");
    studio
        .ws
        .connection()
        .execute("UPDATE workspace_members SET role = 'viewer' WHERE principal_id = ?1", [&studio.owner.id])
        .unwrap();
    swap_database(&studio, &file);
    let device = Device::signed_in("pemilik", &["t-1"]);
    assert!(matches!(device.restore(&file, PASSPHRASE), Err(StoreError::BackupNotYours)));
    assert!(device.is_untouched());
}

#[test]
fn a_package_with_a_weakened_schema_or_edited_audit_is_refused() {
    let edits = [
        ("trigger dicabut", "DROP TRIGGER approval_write_needs_presence"),
        ("tabel tambahan", "CREATE TABLE sisipan (x)"),
        (
            "audit diubah",
            "CREATE TEMP TABLE simpan AS SELECT sql FROM sqlite_master WHERE name = 'audit_no_update';
             DROP TRIGGER audit_no_update; UPDATE audit_events SET action = 'lain' WHERE sequence = 1;",
        ),
        ("relasi putus", "PRAGMA foreign_keys = OFF; DELETE FROM agents; PRAGMA foreign_keys = ON;"),
    ];
    for (name, sql) in edits {
        let (studio, _) = worked();
        let file = export(&studio);
        let conn = studio.ws.connection();
        conn.execute_batch(sql).unwrap();
        if name == "audit diubah" {
            let trigger: String = conn.query_row("SELECT sql FROM simpan", [], |row| row.get(0)).unwrap();
            conn.execute_batch(&trigger).unwrap();
        }
        swap_database(&studio, &file);
        let device = Device::signed_in("pemilik", &["t-1"]);
        let refused = device.restore(&file, PASSPHRASE);
        assert!(matches!(refused, Err(StoreError::BackupRefused)), "{name}: {refused:?}");
        assert!(device.is_untouched(), "{name} meninggalkan sisa");
    }
}

#[test]
fn a_package_from_a_newer_version_says_so() {
    let (studio, _) = worked();
    let file = export(&studio);
    studio.ws.connection().execute_batch("PRAGMA user_version = 99").unwrap();
    swap_database(&studio, &file);
    let device = Device::signed_in("pemilik", &["t-1"]);
    assert!(matches!(device.restore(&file, PASSPHRASE), Err(StoreError::SchemaTooNew)));
    assert!(device.is_untouched());
}

/// Semua yang bisa menghasilkan efek tanpa pertanyaan baru dimatikan. Datanya sendiri tetap ada.
#[test]
fn nothing_that_was_allowed_is_still_allowed_after_a_restore() {
    let (studio, _) = worked();
    let queued = studio.task("Antre", Template::Brief, &[]);
    studio.start(&queued, 60);
    let running = studio.task("Berjalan", Template::Checklist, &[]);
    studio.start(&running, 40);
    studio.ws.claim_run(T0 + 61).unwrap().unwrap();
    let (own, d) = (&studio.owner.id, |digit: &str| digit.repeat(64));
    let sql = format!(
        "INSERT INTO presence_proofs VALUES ('pp','{own}','s','os_local_auth','grant_target','tg',1000000,1300000);
         INSERT INTO presence_proofs VALUES ('pb','{own}','s','os_local_auth','pair_telegram','tc',1000000,1300000);
         INSERT INTO presence_proofs VALUES ('pt','{own}','s','os_local_auth','pair_telegram','tp',1000000,1300000);
         INSERT INTO presence_proofs VALUES ('pc','{own}','s','os_local_auth','enable_cloud','workspace',1000000,1300000);
         INSERT INTO presence_proofs VALUES ('pk','{own}','s','os_local_auth','enable_cloud','awan',1,300001);
         INSERT INTO presence_proofs VALUES ('pe','{own}','s','os_local_auth','external_send','rc',1000000,1300000);
         UPDATE workspace_preferences SET egress_mode='cloud_allowed', cloud_proof_id='pc';
         INSERT INTO model_profiles VALUES ('awan','A','cloud','openai','m','vault:1',NULL,'{{}}',1,1,1,NULL,'pk');
         INSERT INTO tasks VALUES ('tk','{project}','{agent}','T','x','model','running',10,1,1,1,'general',NULL,'{own}',NULL,'normal');
         INSERT INTO task_runs VALUES ('rc','tk','{project}','{agent}','{own}','ready','running','cloud','awan',1,'m',9,9,1,'{d1}','{{}}','kk',1,1,NULL,NULL,NULL);
         INSERT INTO egress_approvals VALUES ('eg','rc','{own}','s','{d1}',1000000,2800000,NULL,'pe');
         INSERT INTO automation_targets VALUES ('tg','macos','com.contoh','TEAM',NULL,'standard','A','{{}}','[]',1,'{own}','pp',1,1,0);
         INSERT INTO automation_workflows VALUES ('wf','{project}','alur','Alur','draft',NULL,1,1);
         INSERT INTO workflow_versions VALUES ('v','wf',1,'{own}','user','{own}',1,'{{}}','{d1}',1);
         UPDATE automation_workflows SET state='active', active_version_id='v';
         INSERT INTO schedules VALUES ('sc','{project}','{own}','workflow','wf','Alur','{{\"values\":[]}}','daily 09:00 UTC',1,'active',1,1,1,1);
         INSERT INTO notification_sources VALUES
           ('src','app','cosmus','active','{{}}',1,0,1),
           ('src2','connector','calendar','permission_required','{{}}',1,0,1);
         INSERT INTO notification_rules VALUES ('rule','src',1,'{{}}','triage',NULL,0,0,'A',NULL,'quiet','{own}',0);
         UPDATE notification_rules SET enabled = 1;
         INSERT INTO workflow_runs VALUES ('wr','v','{own}','desktop',NULL,'pending_approval','{{}}','{d2}',1,1,1,1,NULL,NULL,NULL,NULL,0,NULL,NULL,NULL);
         INSERT INTO workflow_step_runs VALUES
           ('st1','wr',1,'ui.read','read_only','tg',1,'{d3}','{d4}',NULL,'pending','{{}}',NULL,NULL,'ui',1),
           ('st2','wr',2,'ui.read','read_only','tg',1,'{d3}','{d4}',NULL,'pending','{{}}',NULL,NULL,'ui',2);
         INSERT INTO approval_requests VALUES ('ap','wr',NULL,'plan','read_only','{d2}','{d2}','pending',0,'s',1,1000000,1300000,NULL);
         INSERT INTO approval_decisions VALUES ('ap','{own}','s','desktop','approve',NULL,'{d2}','{d2}',1000100,'');
         UPDATE approval_requests SET state='approved';
         UPDATE approval_requests SET state='consumed', consumed_at_ms=1000200;
         UPDATE workflow_runs SET status='running', started_at_ms=1000200;
         UPDATE workflow_step_runs SET status='ready';
         UPDATE workflow_step_runs SET status='dispatching' WHERE id='st1';
         INSERT INTO approval_requests VALUES ('ap2','wr',NULL,'plan','read_only','{d2}','{d2}','pending',1,'s',1,1000000,1300000,NULL);
         INSERT INTO telegram_connections VALUES ('tc','77','vault:2','{{}}','pairing',0,1,'contoh_bot',NULL,NULL);
         INSERT INTO telegram_pairings VALUES ('tp','tc','{own}','2','2',0,'pb','active',1000001,'A',NULL);
         UPDATE telegram_pairings SET grant_read_approval = 1, approval_proof_id = 'pt';
         UPDATE telegram_connections SET state = 'active';
         INSERT INTO telegram_callback_grants VALUES ('{d1}','tp','ap2','approve',1300000,NULL);
         INSERT INTO telegram_outbox VALUES ('tx','tp','k','{{\"kind\":\"test\"}}','queued',0,NULL,1,1);
         INSERT INTO presence_proofs VALUES ('pm','{own}','s','os_local_auth','pair_telegram','tp/team',1000000,1300000);
         INSERT INTO chat_managers VALUES ('tp','pm',1000002,0);
         INSERT INTO presence_proofs VALUES ('pr','{own}','s','os_local_auth','grant_target','tg',1000000,1300000);
         UPDATE automation_targets SET reads_on_request = 1, grant_proof_id = 'pr', grant_version = 2;
         INSERT INTO chat_orders VALUES ('{queued}','tp','pm',1000002,NULL);
         INSERT INTO chat_buttons VALUES ('{d2}','tp','tx','show_result','rc','{d1}',1000003,1300000,NULL);
         INSERT INTO recording_settings VALUES (1, 1, 1);",
        project = studio.project,
        agent = studio.agents[0],
        d1 = d("1"),
        d2 = d("2"),
        d3 = d("3"),
        d4 = d("4"),
    );
    let conn = studio.ws.connection();
    conn.execute_batch(&sql).unwrap();
    // Syarat sebuah tekanan diuji di skema.rs. Di sini cukup barisnya ada, lalu syaratnya dipasang lagi.
    let mut guards = Vec::new();
    for name in [
        "chat_replies_come_from_a_press",
        "chat_replies_answer_an_order",
        "control_sessions_need_presence",
        "recording_frames_in_session",
    ] {
        let query = "SELECT sql FROM sqlite_master WHERE type = 'trigger' AND name = ?1";
        guards.push(conn.query_row(query, [name], |row| row.get::<_, String>(0)).unwrap());
        conn.execute_batch(&format!("DROP TRIGGER {name}")).unwrap();
    }
    conn.execute_batch("INSERT INTO chat_replies VALUES ('wr','rc','tp','pm',1000003)").unwrap();
    let film = format!(
        "INSERT INTO control_sessions VALUES ('rc','tg','{{}}','{}','pp',3,1000100,0,NULL);
         INSERT INTO recording_frames VALUES ('33333333-3333-7333-8333-333333333333','rc',1,100,1000300);",
        d("5")
    );
    conn.execute_batch(&film).unwrap();
    for guard in guards {
        conn.execute_batch(&guard).unwrap();
    }
    let powers = [
        "workspace_preferences WHERE egress_mode <> 'local_only' OR cloud_proof_id IS NOT NULL",
        "model_profiles WHERE route = 'cloud' AND active = 1",
        "automation_targets WHERE enabled = 1",
        "automation_targets WHERE reads_on_request = 1",
        "chat_orders",
        "automation_workflows WHERE state = 'active'",
        "schedules WHERE state = 'active' OR next_due_ms IS NOT NULL",
        "tasks WHERE starts_for IS NOT NULL",
        "notification_sources WHERE state IN ('active','permission_required')",
        "notification_rules WHERE enabled = 1",
        "workflow_runs WHERE status NOT IN ('succeeded','failed','cancelled','blocked','needs_confirmation')",
        "workflow_runs WHERE started_at_ms IS NOT NULL AND finished_at_ms IS NULL",
        "workflow_step_runs WHERE status IN ('pending','awaiting_approval','ready','dispatching')",
        "approval_requests WHERE state IN ('pending','approved')",
        "telegram_connections WHERE state = 'active'",
        "telegram_pairings WHERE state = 'active' OR grant_read_approval = 1",
        "telegram_callback_grants",
        "recording_settings WHERE is_on = 1",
        "recording_frames",
        "chat_managers",
        "chat_buttons",
        "chat_replies",
        "telegram_outbox WHERE status IN ('queued','sending')",
        "task_runs WHERE status IN ('queued','running')",
        "egress_approvals WHERE revoked_at_ms IS NULL",
    ];
    let left = |ws: &Workspace| -> Vec<&str> {
        let mut found = powers.to_vec();
        found.retain(|power| {
            let query = format!("SELECT count(*) FROM {power}");
            ws.connection().query_row(&query, [], |row| row.get::<_, i64>(0)).unwrap() > 0
        });
        found
    };
    assert_eq!(left(&studio.ws), powers, "fixture harus menyalakan semuanya dulu");

    let file = export(&studio);
    let device = Device::signed_in("pemilik", &["t-1"]);
    let back = device.open(&device.restore(&file, PASSPHRASE).unwrap());
    assert_eq!(left(&back), [] as [&str; 0]);
    let status: String = back
        .connection()
        .query_row("SELECT group_concat(status, ' ') FROM workflow_step_runs", [], |row| row.get(0))
        .unwrap();
    assert_eq!(status, "needs_confirmation blocked", "langkah yang sempat dikirim tetap perlu dipastikan");
    let tasks = back.tasks(&studio.project).unwrap();
    for id in [&queued, &running] {
        assert_eq!(tasks.iter().find(|task| task.id == *id).unwrap().status, TaskStatus::Ready);
    }
    assert_eq!(back.claim_run(T0 + 3 * DAY).unwrap(), None);
    assert_eq!(back.usage(&LedgerFilter::default()).unwrap().total, 630);
}

#[test]
fn a_workspace_that_still_works_is_never_replaced() {
    let (studio, _) = worked();
    let file = export(&studio);
    let device = Device::signed_in("pemilik", &["t-1"]);
    let id = device.restore(&file, PASSPHRASE).unwrap();
    device.open(&id).create_project(&studio.at(9), "Baru", "baru").unwrap();
    assert!(matches!(device.restore(&file, PASSPHRASE), Err(StoreError::AlreadyExists)));
    assert_eq!(device.open(&id).projects().unwrap().len(), 2);

    // Filenya hilang, sehingga pemulihan boleh mengisi tempatnya.
    fs::remove_dir_all(device.dir.path().join("workspaces").join(&id)).unwrap();
    assert_eq!(device.restore(&file, PASSPHRASE).unwrap(), id);
    assert_eq!(device.open(&id).projects().unwrap().len(), 1);
    assert_eq!(device.registry.workspaces(&device.who).unwrap().len(), 1);
}

#[test]
fn data_whose_key_is_gone_is_kept_beside_the_restored_copy() {
    let (studio, _) = worked();
    let file = export(&studio);
    let device = Device::signed_in("pemilik", &["t-1"]);
    let id = device.restore(&file, PASSPHRASE).unwrap();
    let folder = device.dir.path().join("workspaces");
    let locked = fs::read(folder.join(&id).join("workspace.db")).unwrap();
    device.vault.entries.borrow_mut().remove(&format!("workspace/{id}"));

    let staged = StagedBackup::read(device.dir.path(), &file, PASSPHRASE).unwrap();
    adopt(&device, &staged, true, T0 + 2 * DAY).unwrap();
    device.open(&id);
    let aside: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| !path.ends_with(&id))
        .collect();
    assert_eq!(aside.len(), 1);
    assert_eq!(fs::read(aside[0].join("workspace.db")).unwrap(), locked);
}

#[test]
fn an_export_needs_a_strong_passphrase_and_an_intact_audit() {
    let studio = Studio::new();
    let file = studio.dir.path().join("a.cosmus");
    let export =
        |passphrase| studio.ws.export_backup(&studio.at(1), "sso_reauth", "Studio", passphrase, &file);
    assert!(matches!(export("sebelas hrf"), Err(StoreError::WeakPassphrase)));
    assert!(matches!(export("aaaaaaaaaaaaaaaaaaaa"), Err(StoreError::WeakPassphrase)));
    assert_eq!((file.exists(), studio.ws.backup_state().unwrap()), (false, BackupState::None));

    export("duabelas hrf").unwrap();
    assert_eq!(studio.ws.backup_state().unwrap(), BackupState::Made { at_ms: T0 + 1 });
    assert_eq!(studio.count("presence_proofs WHERE purpose = 'export_backup' AND method = 'sso_reauth'"), 1);

    let conn = studio.ws.connection();
    conn.execute_batch(
        "DROP TRIGGER audit_no_update; UPDATE audit_events SET action = 'x' WHERE sequence = 1",
    )
    .unwrap();
    assert!(matches!(export(PASSPHRASE), Err(StoreError::AuditBroken)));
}

#[test]
fn a_failed_export_keeps_the_previous_file_and_says_so() {
    let studio = Studio::new();
    let missing = studio.dir.path().join("tidak-ada").join("a.cosmus");
    let export =
        |file: &Path| studio.ws.export_backup(&studio.at(1), "os_local_auth", "Studio", PASSPHRASE, file);
    assert!(export(&missing).is_err());
    assert_eq!(studio.ws.backup_state().unwrap(), BackupState::None);
    studio.ws.decline_backup(&studio.at(2)).unwrap();
    assert_eq!(studio.ws.backup_state().unwrap(), BackupState::Declined);

    let file = studio.dir.path().join("lama.cosmus");
    fs::write(&file, "lama").unwrap();
    export(&file).unwrap();
    assert!(fs::read(&file).unwrap().starts_with(b"COSMUSB1"));
    let left: Vec<_> = fs::read_dir(studio.dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.contains(".part"))
        .collect();
    assert_eq!(left, [] as [String; 0]);
    let folder = studio.dir.path().join("workspaces").join(&studio.binding.workspace_id);
    assert!(!folder.join("ekspor.db").exists());
}

fn folder(device: &Device, id: &str) -> PathBuf {
    device.dir.path().join("workspaces").join(id)
}

/// Perangkat dengan workspace yang dipulihkan dari paket, dan satu proyek yang lebih baru daripada paket itu.
fn moved_in() -> (Device, String, PathBuf, Studio) {
    let (studio, _) = worked();
    let file = export(&studio);
    let device = Device::signed_in("pemilik", &["t-1"]);
    let id = device.restore(&file, PASSPHRASE).unwrap();
    device.open(&id).create_project(&studio.at(9), "Lebih baru", "baru").unwrap();
    (device, id, file, studio)
}

fn projects(device: &Device, id: &str) -> usize {
    device.open(id).projects().unwrap().len()
}

fn adopt(device: &Device, staged: &StagedBackup, replace: bool, at: i64) -> Result<Restored, StoreError> {
    let by = Actor { now_ms: at, ..device.by() };
    device.registry.adopt_backup(device.dir.path(), &device.vault, &by, "os_local_auth", staged, replace)
}

/// Mengganti data yang masih bagus hanya bila diminta, dan yang diganti bisa dikembalikan.
#[test]
fn replacing_good_data_is_explicit_and_can_be_undone() {
    let (device, id, file, _studio) = moved_in();
    let binding = device.registry.workspace_binding(&device.who, &id).unwrap();
    let staged = StagedBackup::read(device.dir.path(), &file, PASSPHRASE).unwrap();
    assert!(matches!(adopt(&device, &staged, false, T0 + 3 * DAY), Err(StoreError::AlreadyExists)));
    assert_eq!(projects(&device, &id), 2);
    assert!(!adopt(&device, &staged, true, T0 + 3 * DAY).unwrap().kept_newer);
    drop(staged);
    assert_eq!(projects(&device, &id), 1);

    let copies = local_copies(device.dir.path(), &id).unwrap();
    assert_eq!(copies, [LocalCopy { kind: CopyKind::Replaced, at_ms: T0 + 3 * DAY }]);
    let back =
        StagedBackup::of_copy(device.dir.path(), &device.vault, &binding, copies[0], &device.by()).unwrap();
    adopt(&device, &back, true, T0 + 4 * DAY).unwrap();
    assert_eq!(projects(&device, &id), 2, "data yang diganti kembali");
    assert_eq!(device.registry.workspaces(&device.who).unwrap().len(), 1);
    assert_eq!(device.open(&id).audit_events(1).unwrap()[0].action, "workspace.restored");
}

/// Data yang tidak bisa dibuka tidak menghalangi pemulihan.
#[test]
fn a_damaged_workspace_makes_way_for_a_good_copy() {
    let (device, id, file, _studio) = moved_in();
    let database = folder(&device, &id).join("workspace.db");
    let mut bytes = fs::read(&database).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle..middle + 4096].fill(0x5a);
    fs::write(&database, &bytes).unwrap();
    device.restore(&file, PASSPHRASE).unwrap();
    assert_eq!(projects(&device, &id), 1);
    let kept = &local_copies(device.dir.path(), &id).unwrap()[0];
    assert_eq!(kept.kind, CopyKind::Replaced);
    // Salinan yang rusak itu sendiri ditolak, dan yang sekarang tidak berubah.
    let binding = device.registry.workspace_binding(&device.who, &id).unwrap();
    let refused = StagedBackup::of_copy(device.dir.path(), &device.vault, &binding, *kept, &device.by());
    assert!(matches!(refused.err(), Some(StoreError::BackupRefused)));
    assert_eq!(projects(&device, &id), 1);
}

/// Keychain yang direset tidak berarti kehilangan pekerjaan sejak cadangan terakhir.
#[test]
fn a_backup_gives_a_lost_key_back_to_newer_data() {
    let (device, id, file, _studio) = moved_in();
    for damage in [None, Some(b"bukan kunci".to_vec()), Some(vec![7; 32])] {
        let name = format!("workspace/{id}");
        device.vault.entries.borrow_mut().remove(&name);
        if let Some(odd) = damage.clone() {
            device.vault.entries.borrow_mut().insert(name.clone(), odd);
        }
        let staged = StagedBackup::read(device.dir.path(), &file, PASSPHRASE).unwrap();
        let restored = adopt(&device, &staged, false, T0 + 3 * DAY).unwrap();
        assert!(restored.kept_newer, "{damage:?}");
        assert_eq!(projects(&device, &id), 2);
        assert_eq!(device.open(&id).audit_events(1).unwrap()[0].action, "workspace.key_recovered");
        let kept = device.vault.entries.borrow().get(&format!("{name}.lama-{}", T0 + 3 * DAY)).cloned();
        assert_eq!(kept, damage, "isi vault yang lama tidak dibuang");
        device.vault.entries.borrow_mut().retain(|name, _| !name.contains(".lama-"));
    }
    // Frasa dari cadangan workspace lain tidak membuka apa pun.
    let other = Studio::new();
    let foreign = export(&other);
    device.vault.entries.borrow_mut().remove(&format!("workspace/{id}"));
    repack(&foreign, |manifest, _| manifest["workspace_id"] = json!(id));
    assert!(device.restore(&foreign, PASSPHRASE).is_err());
    assert!(!device.vault.entries.borrow().contains_key(&format!("workspace/{id}")));
}

#[test]
fn a_daily_copy_is_checked_rotated_and_never_replaced_by_a_worse_one() {
    let (mut studio, _) = worked();
    let (data, id) = (studio.dir.path().to_owned(), studio.binding.workspace_id.clone());
    let list = || -> Vec<i64> { local_copies(&data, &id).unwrap().iter().map(|copy| copy.at_ms).collect() };
    assert!(studio.ws.keep_copy(&data, T0).unwrap());
    assert!(!studio.ws.keep_copy(&data, T0 + DAY - 1).unwrap(), "baru satu hari kemudian");
    // Sisa proses yang mati di tengah penulisan dibersihkan dan tidak pernah terdaftar.
    fs::create_dir_all(data.join("cadangan").join(&id).join("5.part")).unwrap();
    for day in 1..10 {
        assert!(studio.ws.keep_copy(&data, T0 + day * DAY).unwrap());
        prune_copies(&data, &studio.vault, &id, T0 + day * DAY).unwrap();
    }
    assert_eq!(list(), (3..10).rev().map(|day| T0 + day * DAY).collect::<Vec<_>>());
    assert!(!data.join("cadangan").join(&id).join("5.part").exists());
    let artifact =
        data.join("cadangan").join(&id).join((T0 + 9 * DAY).to_string()).join("artifacts").join(ARTIFACT);
    assert_eq!(
        fs::read(artifact).unwrap(),
        fs::read(folder_of(&studio).join("artifacts").join(ARTIFACT)).unwrap()
    );

    // Sesudah lama tidak dipakai, yang lewat masanya hilang dan yang terbaru tinggal.
    prune_copies(&data, &studio.vault, &id, T0 + 300 * DAY).unwrap();
    assert_eq!(list(), [T0 + 9 * DAY]);

    // Audit yang diubah tidak menghasilkan salinan baru, dan yang lama tetap ada.
    studio
        .ws
        .connection()
        .execute_batch(
            "DROP TRIGGER audit_no_update; UPDATE audit_events SET action = 'lain' WHERE sequence = 2;",
        )
        .unwrap();
    assert!(matches!(studio.ws.keep_copy(&data, T0 + 301 * DAY), Err(StoreError::AuditBroken)));
    assert_eq!(list(), [T0 + 9 * DAY]);
    studio.reopen();
}

fn folder_of(studio: &Studio) -> PathBuf {
    studio.dir.path().join("workspaces").join(&studio.binding.workspace_id)
}

/// Data yang kuncinya hilang tidak pernah dihapus oleh pembersihan.
#[test]
fn replaced_data_leaves_after_a_month_unless_its_key_is_gone() {
    let (device, id, file, _studio) = moved_in();
    let staged = StagedBackup::read(device.dir.path(), &file, PASSPHRASE).unwrap();
    adopt(&device, &staged, true, T0 + 3 * DAY).unwrap();
    drop(staged);
    let prune = |at| prune_copies(device.dir.path(), &device.vault, &id, at).unwrap();
    assert_eq!(prune(T0 + 33 * DAY), 0);
    let key = device.vault.entries.borrow_mut().remove(&format!("workspace/{id}")).unwrap();
    assert_eq!(prune(T0 + 99 * DAY), 0);
    device.vault.entries.borrow_mut().insert(format!("workspace/{id}"), key);
    assert_eq!(prune(T0 + 99 * DAY), 1);
    assert!(local_copies(device.dir.path(), &id).unwrap().is_empty());
}

/// Salinan yang dibuat selama orang lain menulis tetap utuh, dan penulisnya tidak menunggu.
#[test]
fn a_copy_made_while_data_changes_is_consistent() {
    let (studio, _) = worked();
    let binding = studio.binding.clone();
    let data = studio.dir.path().to_owned();
    let vault = MemoryVault::default();
    *vault.entries.borrow_mut() = studio.vault.entries.borrow().clone();
    let owner = studio.owner.id.clone();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let writer = std::thread::spawn({
        let (stop, data) = (stop.clone(), data.clone());
        move || {
            let ws = Workspace::open(&data, &vault, &binding).unwrap();
            let mut written = 0;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) || written < 5 {
                let by = Actor { principal_id: &owner, session_id: "s-1", now_ms: T0 + 100 + written };
                ws.create_project(&by, &format!("Proyek {written}"), &format!("kunci-{written}")).unwrap();
                written += 1;
            }
            written
        }
    });
    for day in 0..4 {
        assert!(studio.ws.keep_copy(&data, T0 + day * DAY).unwrap());
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(writer.join().unwrap() >= 5);
    assert_eq!(local_copies(&data, &studio.binding.workspace_id).unwrap().len(), 4);
}

/// Registry yang hilang dibangun lagi dari workspace yang memang milik akun ini.
#[test]
fn a_new_registry_finds_only_workspaces_of_this_member() {
    let (device, id, _, studio) = moved_in();
    // Windows tidak bisa memindahkan berkas yang masih dibuka, dan aplikasinya juga memindahkan sebelum membuka.
    let Device { dir, vault, registry, .. } = device;
    drop(registry);
    Registry::set_aside(dir.path(), &vault, T0).unwrap();
    assert!(dir.path().join(format!("registry.db.lama-{T0}")).exists());
    let sign_in = |subject: &str, tenant: &str, session: &str| {
        let registry = Registry::open(dir.path(), &vault).unwrap();
        let tenants = [Tenant {
            id: tenant.into(),
            slug: tenant.into(),
            name: tenant.into(),
            is_admin: false,
            permissions: vec![],
        }];
        registry
            .sign_in(&SignIn {
                session_id: session,
                refresh_ref: &format!("session/{session}"),
                issuer: ISSUER,
                subject,
                name: None,
                email: None,
                tenants: &tenants,
                auth_time_s: 1,
                now_ms: T0,
            })
            .unwrap();
        let who = account(subject).id;
        let by = Actor { principal_id: &who, session_id: session, now_ms: T0 + 9 };
        let found = registry.find_workspaces(dir.path(), &vault, &by).unwrap();
        (found, registry.workspaces(&who).unwrap().len())
    };
    assert_eq!(sign_in("orang-lain", "t-1", "s-3"), (vec![], 0));
    assert_eq!(sign_in("pemilik", "t-2", "s-4"), (vec![], 0));
    let key = vault.entries.borrow_mut().remove(&format!("workspace/{id}")).unwrap();
    assert_eq!(sign_in("pemilik", "t-1", "s-5"), (vec![], 0));
    vault.entries.borrow_mut().insert(format!("workspace/{id}"), key);
    let (found, listed) = sign_in("pemilik", "t-1", "s-6");
    assert_eq!((found.len(), listed), (1, 1));
    assert!(found[0].starts_with("Ruang kerja pulihan: "), "{found:?}");
    assert_eq!(sign_in("pemilik", "t-1", "s-7").0, [""; 0], "yang sudah terdaftar tidak digandakan");
    drop(studio);
}
