//! Pengaturan perangkat di registry, serta agen dan preferensi kantor di workspace. AC-02, AC-13, AC-31.

mod common;

use common::{MemoryVault, registry_as_of};
use cosmus_domain::{OfficeView, Theme, principal_id};
use cosmus_storage_sqlite::{
    Binding, DeviceSettings, Guide, GuidePart, NewAgent, OfficePreferences, Registry, SignIn, StoreError,
    Workspace,
};

const ISSUER: &str = "https://esas.contoh";
const T0: i64 = 1_800_000_000_000;
const CREW: &[NewAgent] = &[
    NewAgent { name: "Raka", role_key: "planner", home_room: "planner", sprite: "raka" },
    NewAgent { name: "Nara", role_key: "coder", home_room: "coder", sprite: "nara" },
];

fn registry(dir: &tempfile::TempDir, vault: &MemoryVault) -> Registry {
    Registry::open(dir.path(), vault).unwrap()
}

fn sign_in(registry: &Registry) -> String {
    registry
        .sign_in(&SignIn {
            session_id: "s-1",
            refresh_ref: "session/s-1",
            issuer: ISSUER,
            subject: "akun-1",
            name: None,
            email: None,
            tenants: &[],
            auth_time_s: T0 / 1000,
            now_ms: T0,
        })
        .unwrap();
    principal_id(ISSUER, "akun-1")
}

#[test]
fn a_device_starts_with_fifteen_minutes_and_the_system_theme() {
    // Uji coba dimulai dari warna perkenalannya, yang gelap.
    let theme = if cfg!(feature = "pilot") { Theme::Dark } else { Theme::System };
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let found = registry(&dir, &vault).device_settings().unwrap();
    assert_eq!(
        found,
        DeviceSettings {
            lock_after_minutes: 15,
            theme,
            unload_model_after_minutes: 5,
            keep_running: false,
            notifies: true,
            notify_sound: false,
            reads_dictated: false,
            is_calm: false,
        }
    );
}

/// Registry dari versi sebelum ada pengaturan: akun dan catatannya tetap ada setelah aplikasi diperbarui.
#[test]
fn a_registry_from_the_first_version_is_upgraded_in_place() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let old = registry(&dir, &vault);
    let principal = sign_in(&old);
    registry_as_of(old.connection(), 1);
    drop(old);

    let upgraded = registry(&dir, &vault);
    let count = |table: &str| -> i64 {
        let sql = format!("SELECT count(*) FROM {table}");
        upgraded.connection().query_row(&sql, [], |row| row.get(0)).unwrap()
    };
    assert_eq!((count("principals"), count("sso_sessions")), (1, 1));
    assert_eq!(upgraded.device_settings().unwrap(), DeviceSettings::default());
    let wanted = DeviceSettings { lock_after_minutes: 5, theme: Theme::Dark, ..DeviceSettings::default() };
    upgraded.save_device_settings(&principal, "s-1", &wanted, T0).unwrap();
    assert_eq!(upgraded.device_settings().unwrap(), wanted);
}

#[test]
fn changed_settings_survive_a_restart_and_are_on_record() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let registry = registry(&dir, &vault);
    let account = sign_in(&registry);
    for (minutes, theme) in [(5, Theme::Dark), (60, Theme::Light), (1, Theme::System)] {
        let wanted = DeviceSettings { lock_after_minutes: minutes, theme, ..DeviceSettings::default() };
        registry.save_device_settings(&account, "s-1", &wanted, T0).unwrap();
        assert_eq!(registry.device_settings().unwrap(), wanted);
    }
    drop(registry);
    let registry = Registry::open(dir.path(), &vault).unwrap();
    assert_eq!(registry.device_settings().unwrap().lock_after_minutes, 1);
    let recorded: Vec<String> = registry
        .connection()
        .prepare("SELECT details_json FROM security_events WHERE action = 'device.settings_changed' ORDER BY sequence")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(recorded.len(), 3);
    assert!(recorded[1].contains(r#""lock_after_minutes":60"#), "{recorded:?}");
    assert!(registry.events_intact().unwrap());
}

/// Perkenalan selesai sebelum ada yang masuk, jadi penandanya tidak membutuhkan akun.
#[test]
fn the_introduction_is_remembered_before_anyone_signs_in() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let first = registry(&dir, &vault);
    assert!(!first.has_seen_intro().unwrap());
    first.intro_was_seen(T0).unwrap();
    first.intro_was_seen(T0 + 1).unwrap();
    drop(first);
    let again = registry(&dir, &vault);
    assert!(again.has_seen_intro().unwrap());
    let seen_at: i64 =
        again.connection().query_row("SELECT seen_at_ms FROM device_intro", [], |row| row.get(0)).unwrap();
    assert_eq!(seen_at, T0, "waktu pertamanya yang disimpan");
}

/// Registry dari M9: akun dan pengaturannya tetap ada, dan perkenalannya belum pernah dilihat.
#[test]
fn a_registry_from_the_fourth_version_has_not_seen_the_introduction() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let old = registry(&dir, &vault);
    let principal = sign_in(&old);
    let kept = DeviceSettings { lock_after_minutes: 5, keep_running: true, ..DeviceSettings::default() };
    old.save_device_settings(&principal, "s-1", &kept, T0).unwrap();
    registry_as_of(old.connection(), 4);
    drop(old);
    let upgraded = registry(&dir, &vault);
    assert_eq!(upgraded.device_settings().unwrap(), kept);
    assert!(!upgraded.has_seen_intro().unwrap());
    upgraded.intro_was_seen(T0).unwrap();
    assert!(upgraded.has_seen_intro().unwrap());
}

/// Registry sebelum ada pemberitahuan: pengaturan lamanya tetap, dan pemberitahuannya menyala tanpa suara.
#[test]
fn a_registry_from_the_eighth_version_keeps_its_settings_and_notifies_quietly() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let old = registry(&dir, &vault);
    let principal = sign_in(&old);
    let kept = DeviceSettings { lock_after_minutes: 5, keep_running: true, ..DeviceSettings::default() };
    old.save_device_settings(&principal, "s-1", &kept, T0).unwrap();
    registry_as_of(old.connection(), 8);
    drop(old);
    let upgraded = registry(&dir, &vault);
    assert_eq!(upgraded.device_settings().unwrap(), kept);
    let wanted = DeviceSettings { notifies: false, notify_sound: true, ..kept };
    upgraded.save_device_settings(&principal, "s-1", &wanted, T0).unwrap();
    assert_eq!(upgraded.device_settings().unwrap(), wanted);
}

/// Registry sebelum ada suara: pengaturan lamanya tetap, dan tidak ada yang dibacakan sampai dinyalakan.
#[test]
fn a_registry_from_the_ninth_version_reads_nothing_aloud() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let old = registry(&dir, &vault);
    let principal = sign_in(&old);
    let kept = DeviceSettings { lock_after_minutes: 5, notify_sound: true, ..DeviceSettings::default() };
    old.save_device_settings(&principal, "s-1", &kept, T0).unwrap();
    registry_as_of(old.connection(), 9);
    drop(old);
    let upgraded = registry(&dir, &vault);
    let found = upgraded.device_settings().unwrap();
    assert_eq!((found, found.reads_dictated), (kept, false));
    let wanted = DeviceSettings { reads_dictated: true, is_calm: true, ..kept };
    upgraded.save_device_settings(&principal, "s-1", &wanted, T0).unwrap();
    assert_eq!(upgraded.device_settings().unwrap(), wanted);
}

/// Panduan awal hanya dicatat sebagai selesai. Registry sebelumnya belum pernah menyelesaikannya.
#[test]
fn a_registry_from_the_eleventh_version_has_not_finished_the_guide() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let old = registry(&dir, &vault);
    old.intro_was_seen(T0).unwrap();
    registry_as_of(old.connection(), 11);
    drop(old);
    let first = registry(&dir, &vault);
    assert!(first.has_seen_intro().unwrap());
    assert_eq!(first.guide().unwrap(), Guide::default());
    first.guide_finished(GuidePart::Setup, T0).unwrap();
    first.guide_finished(GuidePart::Setup, T0 + 1).unwrap();
    assert_eq!(first.guide().unwrap(), Guide { is_set_up: true, is_toured: false });
    drop(first);
    let again = registry(&dir, &vault);
    again.guide_finished(GuidePart::Tour, T0 + 2).unwrap();
    assert_eq!(again.guide().unwrap(), Guide { is_set_up: true, is_toured: true });
    let sql = "SELECT group_concat(part || ' ' || (done_at_ms - ?1), ', ') FROM (SELECT * FROM device_guide ORDER BY part)";
    let kept: String = again.connection().query_row(sql, [T0], |row| row.get(0)).unwrap();
    assert_eq!(kept, "setup 0, tour 2", "waktu pertamanya yang disimpan");
    let other = again.connection().execute("INSERT INTO device_guide VALUES ('lain', 0)", []);
    assert!(other.unwrap_err().to_string().contains("CHECK"));
}

/// Kunci otomatis tidak bisa dimatikan, juga tidak lewat database.
#[test]
fn the_lock_cannot_be_switched_off() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let registry = registry(&dir, &vault);
    let account = sign_in(&registry);
    for minutes in [0, 61, 255] {
        let wanted =
            DeviceSettings { lock_after_minutes: minutes, theme: Theme::System, ..DeviceSettings::default() };
        let refused = registry.save_device_settings(&account, "s-1", &wanted, T0);
        assert!(matches!(refused, Err(StoreError::InvalidSetting)), "{minutes}: {refused:?}");
        let direct = registry.connection().execute(
            "INSERT INTO device_settings (slot, lock_after_minutes, theme, changed_by, updated_at_ms) \
             VALUES (1, ?1, 'system', ?2, 0)",
            (minutes, &account),
        );
        assert!(direct.unwrap_err().to_string().contains("CHECK"), "{minutes}");
    }
    assert_eq!(registry.device_settings().unwrap().lock_after_minutes, 15);
}

fn workspace(dir: &tempfile::TempDir, vault: &MemoryVault) -> Workspace {
    let binding = Binding {
        workspace_id: "0190f3c8-7b7a-7c3e-9d64-0a1b2c3d4e5f".into(),
        issuer: ISSUER.into(),
        tenant_id: "t-1".into(),
    };
    Workspace::create(dir.path(), vault, &binding, T0).unwrap()
}

#[test]
fn the_crew_is_registered_once_and_keeps_its_order() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let ws = workspace(&dir, &vault);
    assert!(ws.agents().unwrap().is_empty());
    ws.ensure_office(CREW, T0).unwrap();
    let first = ws.agents().unwrap();
    let seen: Vec<_> =
        first.iter().map(|a| (a.name.as_str(), a.role_key.as_str(), a.home_room.as_str())).collect();
    assert_eq!(seen, [("Raka", "planner", "planner"), ("Nara", "coder", "coder")]);

    ws.connection().execute("UPDATE agents SET active = 0 WHERE display_name = 'Raka'", []).unwrap();
    ws.ensure_office(CREW, T0 + 1).unwrap();
    let kept: Vec<_> = ws.agents().unwrap().into_iter().map(|agent| (agent.name, agent.is_active)).collect();
    let wanted = [("Raka".to_owned(), false), ("Nara".to_owned(), true)];
    assert_eq!(kept, wanted, "agen yang dinonaktifkan tidak dihidupkan lagi atau digandakan");
}

#[test]
fn office_preferences_change_only_from_the_version_that_was_seen() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let ws = workspace(&dir, &vault);
    ws.ensure_office(CREW, T0).unwrap();
    let first = ws.office_preferences().unwrap();
    assert_eq!(
        first,
        OfficePreferences { view: OfficeView::Map, reduce_motion: false, show_xp: true, version: 1 }
    );

    let wanted = OfficePreferences { view: OfficeView::List, reduce_motion: true, show_xp: false, ..first };
    let second = ws.save_office_preferences(&wanted, T0).unwrap();
    assert_eq!(second, OfficePreferences { version: 2, ..wanted });
    assert_eq!(ws.office_preferences().unwrap(), second);
    let stale = ws.save_office_preferences(&first, T0);
    assert!(matches!(stale, Err(StoreError::VersionConflict)), "{stale:?}");
    assert_eq!(ws.office_preferences().unwrap(), second);

    let mode = "SELECT egress_mode FROM workspace_preferences";
    let mode: String = ws.connection().query_row(mode, [], |row| row.get(0)).unwrap();
    assert_eq!(mode, "local_only", "preferensi lain tidak ikut berubah");
}
