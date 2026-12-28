//! Vault dalam memori untuk tes. Tidak ada padanannya di kode produksi.
#![allow(dead_code, reason = "tiap berkas tes memakai sebagian")]

use std::{cell::Cell, cell::RefCell, collections::HashMap};

use cosmus_domain::{
    new_id, principal_id,
    work::{Decision, ExecutionKind, Route, Template},
};
use cosmus_secure_store::{Vault, VaultError, Zeroizing};
use cosmus_storage_sqlite::{
    Actor, Binding, CallEnd, Finish, How, Job, Limits, ModelProfile, NewAgent, NewProfile, NewReview,
    Principal, RunRequest, Source, StoreError, Task, TaskDraft, Terms, Usage, Workspace,
};

#[derive(Default)]
pub struct MemoryVault {
    pub entries: RefCell<HashMap<String, Vec<u8>>>,
    pub down: Cell<bool>,
}

impl Vault for MemoryVault {
    fn read(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
        if self.down.get() {
            return Err(VaultError::Unavailable);
        }
        Ok(self.entries.borrow().get(name).cloned().map(Zeroizing::new))
    }
    fn write(&self, name: &str, secret: &[u8]) -> Result<(), VaultError> {
        if self.down.get() {
            return Err(VaultError::Unavailable);
        }
        self.entries.borrow_mut().insert(name.into(), secret.into());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), VaultError> {
        self.entries.borrow_mut().remove(name);
        Ok(())
    }
}

pub const ISSUER: &str = "https://esas.contoh";
pub const T0: i64 = 1_800_000_000_000;
pub const DAY: i64 = 86_400_000;

pub const REGISTRY_MIGRATIONS: &[&str] = &[
    include_str!("../../migrations/registry/0001_awal.sql"),
    include_str!("../../migrations/registry/0002_pengaturan.sql"),
    include_str!("../../migrations/registry/0003_model_lokal.sql"),
    include_str!("../../migrations/registry/0004_tetap_menyala.sql"),
    include_str!("../../migrations/registry/0005_perkenalan.sql"),
    include_str!("../../migrations/registry/0006_sambungan.sql"),
    include_str!("../../migrations/registry/0007_penghentian.sql"),
    include_str!("../../migrations/registry/0008_hapus.sql"),
    include_str!("../../migrations/registry/0009_pemberitahuan.sql"),
    include_str!("../../migrations/registry/0010_suara.sql"),
    include_str!("../../migrations/registry/0011_tenang.sql"),
    include_str!("../../migrations/registry/0012_panduan.sql"),
];

/// Membangun ulang sebuah registry dengan migrasi sampai `version` saja. Isi kolom yang sudah ada saat itu tetap.
pub fn registry_as_of(conn: &rusqlite::Connection, version: usize) {
    let words = |sql: &str| -> Vec<String> {
        let mut found = conn.prepare(sql).unwrap();
        found.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
    };
    let columns = |table: &str| words(&format!("SELECT name FROM pragma_table_info('{table}')"));
    let run = |sql: &str| conn.execute_batch(sql).unwrap_or_else(|e| panic!("{e}\n{sql}"));
    let all = |kind: &str| {
        words(&format!(
            "SELECT name FROM main.sqlite_master WHERE type='{kind}' AND name NOT LIKE 'sqlite_%'"
        ))
    };
    run("PRAGMA foreign_keys = OFF");
    let tables = all("table");
    for table in &tables {
        run(&format!("CREATE TEMP TABLE kept_{table} AS SELECT * FROM main.{table} ORDER BY rowid"));
    }
    all("trigger").iter().for_each(|name| run(&format!("DROP TRIGGER {name}")));
    tables.iter().for_each(|name| run(&format!("DROP TABLE main.{name}")));
    REGISTRY_MIGRATIONS[..version].iter().for_each(|sql| run(sql));
    for table in &tables {
        let kept = columns(table);
        if !kept.is_empty() {
            let kept = kept.join(",");
            run(&format!("INSERT INTO main.{table} ({kept}) SELECT {kept} FROM kept_{table} ORDER BY rowid"));
        }
        run(&format!("DROP TABLE kept_{table}"));
    }
    run(&format!("PRAGMA user_version = {version}; PRAGMA foreign_keys = ON"));
}

/// Satu workspace berisi tiga agen, seorang pemilik, seorang operator, dan sebuah proyek.
pub struct Studio {
    pub dir: tempfile::TempDir,
    pub vault: MemoryVault,
    pub binding: Binding,
    pub ws: Workspace,
    pub owner: Principal,
    pub project: String,
    pub agents: Vec<String>,
}

const CREW: &[NewAgent] = &[
    NewAgent { name: "Raka", role_key: "planner", home_room: "planner", sprite: "raka" },
    NewAgent { name: "Nara", role_key: "coder", home_room: "coder", sprite: "nara" },
    NewAgent { name: "Sari", role_key: "qa", home_room: "qa", sprite: "sari" },
];

pub fn account(subject: &str) -> Principal {
    Principal {
        id: principal_id(ISSUER, subject),
        issuer: ISSUER.into(),
        subject: subject.into(),
        name: subject.into(),
        email: None,
    }
}

impl Studio {
    pub fn new() -> Self {
        let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
        let binding = Binding { workspace_id: new_id(), issuer: ISSUER.into(), tenant_id: "t-1".into() };
        let ws = Workspace::create(dir.path(), &vault, &binding, T0).unwrap();
        let owner = account("pemilik");
        ws.ensure_owner(&owner, T0).unwrap();
        ws.ensure_office(CREW, T0).unwrap();
        let agents = ws.agents().unwrap().into_iter().map(|agent| agent.id).collect();
        let mut studio = Self { dir, vault, binding, ws, owner, project: String::new(), agents };
        studio.project = studio.ws.create_project(&studio.at(0), "Kampanye", &new_id()).unwrap();
        studio
    }

    /// Pemilik, `after` milidetik sesudah T0.
    pub fn at(&self, after: i64) -> Actor<'_> {
        Actor { principal_id: &self.owner.id, session_id: "s-1", now_ms: T0 + after }
    }

    /// Proses mati, lalu workspace dibuka lagi dari disk.
    pub fn reopen(&mut self) {
        self.ws = Workspace::open(self.dir.path(), &self.vault, &self.binding).unwrap();
    }

    pub fn draft<'a>(&'a self, title: &'a str, template: Template, waits_for: &'a [String]) -> TaskDraft<'a> {
        let agent = match template {
            Template::Script => 1,
            Template::Checklist => 2,
            Template::General | Template::Brief => 0,
        };
        TaskDraft {
            title,
            instructions: "Kerjakan.",
            agent_id: Some(&self.agents[agent]),
            template,
            waits_for,
            terms: Terms::default(),
        }
    }

    pub fn task(&self, title: &str, template: Template, waits_for: &[String]) -> String {
        let draft = self.draft(title, template, waits_for);
        self.ws.create_task(&self.at(1), &self.project, &draft, &new_id()).unwrap()
    }

    pub fn seen(&self, id: &str) -> Task {
        self.ws.tasks(&self.project).unwrap().into_iter().find(|task| task.id == id).unwrap()
    }

    pub fn profile(&self) -> ModelProfile {
        self.ws
            .ensure_profile(&NewProfile { title: "Simulasi", model_ref: "simulasi", scope: "simulation" }, T0)
            .unwrap()
    }

    pub fn start(&self, task: &str, after: i64) -> String {
        self.try_start(task, after, &[], &new_id()).unwrap()
    }

    pub fn try_start(
        &self,
        task: &str,
        after: i64,
        sources: &[Source],
        key: &str,
    ) -> Result<String, StoreError> {
        let seen = self.seen(task);
        let profile = (seen.template.kind() == ExecutionKind::Model).then(|| self.profile());
        let how = profile.as_ref().map_or(How::Rules, |profile| How::Local {
            profile_id: &profile.id,
            profile_version: profile.version,
            limits: Limits { input_tokens: 4_096, output_tokens: 600, model_calls: 1 },
        });
        self.ws.start_run(
            &self.at(after),
            &RunRequest { task_id: task, expected_version: seen.version, how, sources, request_key: key },
        )
    }

    /// Mengambil run berikutnya dan menyelesaikannya. Yang memakai model mencatat `usage`.
    pub fn work(&self, after: i64, usage: Option<(i64, i64)>) -> Job {
        let now = T0 + after;
        let job = self.ws.claim_run(now).unwrap().expect("ada run yang antre");
        if job.route != Route::Rules {
            let call = self.ws.prepare_call(&job.run_id, "simulation", now).unwrap();
            self.ws.dispatch_call(&call, now).unwrap();
            let usage = usage.map(|(input, output)| tokens(input, output));
            self.ws.settle_call(&call, CallEnd::Completed, usage.as_ref(), now).unwrap();
        }
        self.ws.finish_run(&job.run_id, Finish::Succeeded { text: "Hasil kerja." }, now).unwrap();
        job
    }

    pub fn review(&self, task: &str, run: &str, decision: Decision) -> i64 {
        let version = self.seen(task).version;
        let note = if decision == Decision::Approved { "" } else { "Tambahkan harga." };
        let review = NewReview { run_id: run, expected_version: version, decision, note };
        self.ws.review(&self.at(50), &review).unwrap()
    }

    pub fn count(&self, table: &str) -> i64 {
        self.ws.connection().query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }

    pub fn member(&self, subject: &str, role: &str) -> Principal {
        let member = account(subject);
        self.ws
            .connection()
            .execute(
                "INSERT INTO workspace_members VALUES (?1, ?2, ?3, ?3, ?4, 1, 1)",
                [&member.id, ISSUER, subject, role],
            )
            .unwrap();
        member
    }
}

pub fn tokens(input: i64, output: i64) -> Usage {
    Usage { input, output, cache_read: None, cache_write: None, reasoning: None }
}
