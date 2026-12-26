//! Pembuatan, pemulihan, dan isolasi workspace. AC-12 dan AC-30.

mod common;

use std::fs;

use common::MemoryVault;
use cosmus_domain::{Tenant, principal_id};
use cosmus_secure_store::Vault;
use cosmus_storage_sqlite::{
    Binding, NewWorkspace, Principal, Registry, SignIn, StoreError, Workspace, WorkspaceEntry,
};

const ISSUER: &str = "https://esas.contoh";
const T0: i64 = 1_800_000_000_000;

fn tenants(ids: &[&str]) -> Vec<Tenant> {
    ids.iter()
        .map(|id| Tenant {
            id: (*id).into(),
            slug: (*id).into(),
            name: format!("PT {id}"),
            is_admin: false,
            permissions: vec![],
        })
        .collect()
}

struct Device {
    dir: tempfile::TempDir,
    vault: MemoryVault,
    registry: Registry,
}

impl Device {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let vault = MemoryVault::default();
        let registry = Registry::open(dir.path(), &vault).unwrap();
        Self { dir, vault, registry }
    }

    fn sign_in(&self, session: &str, subject: &str, ids: &[&str]) -> Principal {
        self.registry
            .sign_in(&SignIn {
                session_id: session,
                refresh_ref: &format!("session/{session}"),
                issuer: ISSUER,
                subject,
                name: Some(subject),
                email: None,
                tenants: &tenants(ids),
                auth_time_s: 1,
                now_ms: T0,
            })
            .unwrap();
        self.registry.current_session().unwrap().unwrap().principal
    }

    fn plan(&self, owner: &Principal, tenant: &str, title: &str, key: &str) -> Result<String, StoreError> {
        self.registry.plan_workspace(&NewWorkspace {
            owner,
            session_id: "s",
            tenant_id: tenant,
            title,
            request_key: key,
            now_ms: T0,
        })
    }

    fn create(&self, owner: &Principal, tenant: &str, title: &str) -> String {
        let id = self.plan(owner, tenant, title, title).unwrap();
        self.finish(owner, &id);
        id
    }

    /// Langkah yang sama dengan pembuatan biasa, juga dipakai untuk melanjutkan yang terhenti.
    fn finish(&self, owner: &Principal, id: &str) {
        let binding = self.registry.workspace_binding(&owner.id, id).unwrap();
        let workspace = Workspace::create(self.dir.path(), &self.vault, &binding, T0).unwrap();
        workspace.ensure_owner(owner, T0).unwrap();
        self.registry.activate_workspace(id).unwrap();
    }

    fn entries(&self, who: &Principal) -> Vec<WorkspaceEntry> {
        self.registry.workspaces(&who.id).unwrap()
    }
}

#[test]
fn a_created_workspace_opens_for_its_owner() {
    let d = Device::new();
    let ani = d.sign_in("s1", "ani", &["a"]);
    let id = d.create(&ani, "a", "Ruang Pertama");
    let [entry] = &d.entries(&ani)[..] else { panic!("harus satu") };
    assert_eq!(
        (entry.id.as_str(), entry.title.as_str(), entry.slug.as_str()),
        (id.as_str(), "Ruang Pertama", "ruang-pertama")
    );
    assert_eq!((entry.tenant_name.as_str(), entry.is_ready, entry.has_access), ("PT a", true, true));
    let binding = d.registry.workspace_binding(&ani.id, &id).unwrap();
    assert_eq!(binding, Binding { workspace_id: id, issuer: ISSUER.into(), tenant_id: "a".into() });
    let workspace = Workspace::open(d.dir.path(), &d.vault, &binding).unwrap();
    assert_eq!(workspace.role_of(&ani.id).unwrap().as_deref(), Some("owner"));
    assert_eq!(workspace.role_of(&principal_id(ISSUER, "budi")).unwrap(), None);
}

#[test]
fn only_a_tenant_that_grants_access_now_can_get_a_workspace() {
    let d = Device::new();
    let ani = d.sign_in("s1", "ani", &["a", "b"]);
    assert!(matches!(d.plan(&ani, "c", "X", "k1"), Err(StoreError::TenantAccessLost)));
    d.registry.verified("s1", &tenants(&["a"]), T0 + 1).unwrap();
    assert!(matches!(d.plan(&ani, "b", "X", "k2"), Err(StoreError::TenantAccessLost)));
    assert!(d.entries(&ani).is_empty());
}

/// Kehilangan satu organisasi hanya menutup workspace organisasi itu, dan akses yang kembali membukanya lagi.
#[test]
fn losing_one_tenant_closes_only_its_workspaces() {
    let d = Device::new();
    let ani = d.sign_in("s1", "ani", &["a", "b"]);
    let (in_a, in_b) = (d.create(&ani, "a", "Satu"), d.create(&ani, "b", "Dua"));
    d.registry.verified("s1", &tenants(&["b"]), T0 + 1).unwrap();
    assert!(matches!(d.registry.workspace_binding(&ani.id, &in_a), Err(StoreError::TenantAccessLost)));
    d.registry.workspace_binding(&ani.id, &in_b).unwrap();
    let access: Vec<(String, bool)> = d.entries(&ani).into_iter().map(|e| (e.id, e.has_access)).collect();
    assert_eq!(access, [(in_a.clone(), false), (in_b, true)]);
    d.registry.verified("s1", &tenants(&["a", "b"]), T0 + 2).unwrap();
    d.registry.workspace_binding(&ani.id, &in_a).unwrap();
}

/// Akun lain di organisasi yang sama tidak melihat workspace itu, bahkan judulnya, dan tidak bisa membedakannya
/// dari workspace yang tidak ada.
#[test]
fn another_account_sees_nothing() {
    let d = Device::new();
    let ani = d.sign_in("s1", "ani", &["a"]);
    let id = d.create(&ani, "a", "Rahasia Ani");
    let budi = d.sign_in("s2", "budi", &["a"]);
    assert!(d.entries(&budi).is_empty());
    assert!(matches!(d.registry.workspace_binding(&budi.id, &id), Err(StoreError::Missing)));
    assert!(matches!(d.registry.workspace_binding(&budi.id, "tidak-ada"), Err(StoreError::Missing)));
    let own = d.create(&budi, "a", "Rahasia Ani");
    assert_ne!(own, id, "judul yang sama tetap workspace yang berbeda");
    assert_eq!(d.entries(&budi).len(), 1);
}

#[test]
fn repeating_a_request_gives_the_same_workspace_and_a_changed_one_is_refused() {
    let d = Device::new();
    let ani = d.sign_in("s1", "ani", &["a", "b"]);
    let id = d.plan(&ani, "a", "Satu", "k1").unwrap();
    assert_eq!(d.plan(&ani, "a", "Satu", "k1").unwrap(), id);
    assert!(matches!(d.plan(&ani, "a", "Dua", "k1"), Err(StoreError::RequestConflict)));
    assert!(matches!(d.plan(&ani, "b", "Satu", "k1"), Err(StoreError::RequestConflict)));
    assert_eq!(d.entries(&ani).len(), 1);
    assert_ne!(d.plan(&ani, "a", "Satu", "k2").unwrap(), id);
}

#[test]
fn a_title_must_be_readable() {
    let d = Device::new();
    let ani = d.sign_in("s1", "ani", &["a"]);
    let long = "x".repeat(161);
    for title in ["", "   ", "dua\nbaris", "balik \u{202E}arah", "nol\u{200B}lebar", &long] {
        assert!(matches!(d.plan(&ani, "a", title, title), Err(StoreError::InvalidTitle)), "{title:?}");
    }
    assert!(d.plan(&ani, "a", &"x".repeat(160), "k").is_ok());
}

/// Proses bisa mati di langkah mana pun. Mengulang langkah yang sama selalu menyelesaikannya.
#[test]
fn a_creation_that_stopped_anywhere_can_be_finished() {
    type Stop = (&'static str, fn(&Device, &Principal, &Binding));
    let stops: [Stop; 6] = [
        ("hanya registry", |_, _, _| {}),
        ("kunci tersimpan", |d, _, b| {
            d.vault.write(&format!("workspace/{}", b.workspace_id), &[7; 32]).unwrap();
        }),
        ("file kosong", |d, _, b| {
            d.vault.write(&format!("workspace/{}", b.workspace_id), &[7; 32]).unwrap();
            let folder = d.dir.path().join("workspaces").join(&b.workspace_id);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("workspace.db"), "").unwrap();
        }),
        ("skema tanpa ikatan", |d, _, b| {
            let w = Workspace::create(d.dir.path(), &d.vault, b, T0).unwrap();
            w.connection().execute("DELETE FROM workspace_meta", []).unwrap();
        }),
        ("tanpa pemilik", |d, _, b| drop(Workspace::create(d.dir.path(), &d.vault, b, T0).unwrap())),
        ("belum diaktifkan", |d, ani, b| {
            Workspace::create(d.dir.path(), &d.vault, b, T0).unwrap().ensure_owner(ani, T0).unwrap();
        }),
    ];
    for (name, stop) in stops {
        let d = Device::new();
        let ani = d.sign_in("s1", "ani", &["a"]);
        let id = d.plan(&ani, "a", "Satu", "k1").unwrap();
        let binding = d.registry.workspace_binding(&ani.id, &id).unwrap();
        stop(&d, &ani, &binding);
        assert!(!d.entries(&ani)[0].is_ready, "{name}: belum boleh tampak siap");
        d.finish(&ani, &id);
        assert!(d.entries(&ani)[0].is_ready, "{name}");
        let workspace = Workspace::open(d.dir.path(), &d.vault, &binding).unwrap();
        assert_eq!(workspace.role_of(&ani.id).unwrap().as_deref(), Some("owner"), "{name}");
    }
}

#[test]
fn a_member_who_was_deactivated_has_no_role() {
    let d = Device::new();
    let ani = d.sign_in("s1", "ani", &["a"]);
    let id = d.create(&ani, "a", "Satu");
    let binding = d.registry.workspace_binding(&ani.id, &id).unwrap();
    let workspace = Workspace::open(d.dir.path(), &d.vault, &binding).unwrap();
    workspace
        .connection()
        .execute_batch(
            "INSERT INTO workspace_members VALUES ('p2','https://esas.contoh','budi','Budi','owner',1,1);
             UPDATE workspace_members SET active = 0 WHERE subject = 'ani';",
        )
        .unwrap();
    assert_eq!(workspace.role_of(&ani.id).unwrap(), None);
    // Melanjutkan pembuatan tidak boleh mengembalikan orang yang sudah dinonaktifkan.
    workspace.ensure_owner(&ani, T0).unwrap();
    assert_eq!(workspace.role_of(&ani.id).unwrap(), None);
}

/// Satu bot hanya melayani satu ruang kerja di perangkat ini, dan pemasangan yang terhenti tidak menahannya selamanya.
#[test]
fn a_bot_belongs_to_one_workspace_on_this_device() {
    let d = Device::new();
    let ani = d.sign_in("s1", "ani", &["a"]);
    let (first, second) = (d.create(&ani, "a", "Satu"), d.create(&ani, "a", "Dua"));
    d.registry.bind_bot("77", &first, "c-1", T0).unwrap();
    d.registry.bind_bot("77", &first, "c-1", T0 + 1).unwrap();
    assert!(matches!(d.registry.bind_bot("77", &second, "c-2", T0), Err(StoreError::BotTaken)));
    d.registry.settle_bots(&first, Some("77"), T0 + 2).unwrap();
    d.registry.settle_bots(&second, None, T0 + 2).unwrap();
    assert!(matches!(d.registry.bind_bot("77", &second, "c-2", T0), Err(StoreError::BotTaken)));
    d.registry.settle_bots(&first, None, T0 + 3).unwrap();
    d.registry.bind_bot("77", &second, "c-2", T0 + 4).unwrap();
}
