//! Akun, organisasi, dan sesi di registry. AC-24, AC-27 sampai AC-30.

mod common;

use common::MemoryVault;
use cosmus_domain::{GRACE_MS, RefreshState, SessionState, Tenant, Verification, principal_id};
use cosmus_storage_sqlite::{Registry, SignIn, StoreError, StoredSession};

const ISSUER: &str = "https://esas.contoh";
const T0: i64 = 1_800_000_000_000;

fn tenant(id: &str) -> Tenant {
    Tenant {
        id: id.into(),
        slug: id.into(),
        name: format!("PT {id}"),
        is_admin: false,
        permissions: vec!["cosmus.access".into()],
    }
}

struct Device {
    dir: tempfile::TempDir,
    vault: MemoryVault,
    registry: Registry,
}

fn device() -> Device {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    let registry = Registry::open(dir.path(), &vault).unwrap();
    Device { dir, vault, registry }
}

fn sign_in(registry: &Registry, session: &str, subject: &str, tenants: &[Tenant], now_ms: i64) {
    registry
        .sign_in(&SignIn {
            session_id: session,
            refresh_ref: &format!("session/{session}"),
            issuer: ISSUER,
            subject,
            name: Some("Ani"),
            email: Some("ani@contoh.id"),
            tenants,
            auth_time_s: now_ms / 1000,
            now_ms,
        })
        .unwrap();
}

fn current(registry: &Registry) -> StoredSession {
    registry.current_session().unwrap().expect("ada sesi")
}

fn ids(tenants: &[Tenant]) -> Vec<&str> {
    tenants.iter().map(|t| t.id.as_str()).collect()
}

#[test]
fn a_new_device_has_no_session() {
    assert!(device().registry.current_session().unwrap().is_none());
}

#[test]
fn signing_in_survives_a_restart() {
    let d = device();
    sign_in(&d.registry, "s1", "akun-1", &[tenant("a"), tenant("b")], T0);
    drop(d.registry);
    let registry = Registry::open(d.dir.path(), &d.vault).unwrap();
    let session = current(&registry);
    assert_eq!(session.id, "s1");
    assert_eq!(session.principal.id, principal_id(ISSUER, "akun-1"));
    assert_eq!(
        (session.principal.name.as_str(), session.principal.email.as_deref()),
        ("Ani", Some("ani@contoh.id"))
    );
    assert_eq!((session.state, session.refresh), (SessionState::Online, RefreshState::Ready));
    assert_eq!(session.refresh_ref.as_deref(), Some("session/s1"));
    assert_eq!(session.verification, Verification::at(T0));
    let tenants = registry.tenants_of(&session.principal.id).unwrap();
    assert_eq!(tenants, [tenant("a"), tenant("b")]);
}

/// Login baru menutup yang lama. Token lamanya masih harus dicabut di ESAS.
#[test]
fn a_new_sign_in_replaces_the_old_one_and_leaves_its_token_to_be_revoked() {
    let d = device();
    sign_in(&d.registry, "s1", "akun-1", &[tenant("a")], T0);
    sign_in(&d.registry, "s2", "akun-2", &[tenant("a")], T0 + 1);
    assert_eq!(current(&d.registry).id, "s2");
    assert_eq!(d.registry.pending_revocations().unwrap(), [("s1".into(), "session/s1".into())]);
    d.registry.forget_refresh("s1").unwrap();
    assert_eq!(d.registry.pending_revocations().unwrap(), []);
}

#[test]
fn a_tenant_that_is_no_longer_named_is_revoked_and_can_return() {
    let d = device();
    sign_in(&d.registry, "s1", "akun-1", &[tenant("a"), tenant("b")], T0);
    let account = current(&d.registry).principal.id;
    d.registry.verified("s1", &[tenant("b")], T0 + 60_000).unwrap();
    assert_eq!(ids(&d.registry.tenants_of(&account).unwrap()), ["b"]);
    let session = current(&d.registry);
    assert_eq!(session.verification, Verification::at(T0 + 60_000));
    d.registry.verified("s1", &[tenant("a"), tenant("b")], T0 + 120_000).unwrap();
    assert_eq!(ids(&d.registry.tenants_of(&account).unwrap()), ["a", "b"]);
}

/// Pencabutan untuk satu akun tidak mengubah akses akun lain di perangkat yang sama.
#[test]
fn accounts_on_one_device_have_separate_tenants() {
    let d = device();
    sign_in(&d.registry, "s1", "akun-1", &[tenant("a")], T0);
    sign_in(&d.registry, "s2", "akun-2", &[tenant("b")], T0 + 1);
    d.registry.verified("s2", &[tenant("c")], T0 + 2).unwrap();
    assert_eq!(ids(&d.registry.tenants_of(&principal_id(ISSUER, "akun-1")).unwrap()), ["a"]);
    assert_eq!(ids(&d.registry.tenants_of(&principal_id(ISSUER, "akun-2")).unwrap()), ["c"]);
}

#[test]
fn being_offline_keeps_the_deadline_and_raises_the_clock_mark() {
    let d = device();
    sign_in(&d.registry, "s1", "akun-1", &[tenant("a")], T0);
    d.registry.unverified("s1", T0 + 500_000).unwrap();
    d.registry.unverified("s1", T0 + 400_000).unwrap();
    let session = current(&d.registry);
    assert_eq!(session.state, SessionState::OfflineGrace);
    assert_eq!(session.verification.last_verified_at_ms, T0);
    assert_eq!(session.verification.grace_expires_at_ms, T0 + GRACE_MS);
    assert_eq!(session.verification.clock_high_water_ms, T0 + 500_000);
}

/// Setelah jam dibetulkan mundur, verifikasi yang berhasil memulai catatan jam yang baru.
#[test]
fn a_successful_check_restarts_the_clock_mark() {
    let d = device();
    sign_in(&d.registry, "s1", "akun-1", &[tenant("a")], T0 + 900_000);
    d.registry.verified("s1", &[tenant("a")], T0).unwrap();
    assert_eq!(current(&d.registry).verification, Verification::at(T0));
}

#[test]
fn a_closed_session_keeps_its_reason_and_never_reopens() {
    let d = device();
    sign_in(&d.registry, "s1", "akun-1", &[tenant("a")], T0);
    d.registry.close_session("s1", SessionState::Revoked, "access_ended", T0 + 1).unwrap();
    let session = current(&d.registry);
    assert_eq!((session.state, session.reason.as_deref()), (SessionState::Revoked, Some("access_ended")));
    assert_eq!(session.refresh, RefreshState::None, "token yang sudah ditolak ESAS tidak disimpan");
    assert!(d.registry.verified("s1", &[tenant("a")], T0 + 2).is_err());
    assert!(d.registry.unverified("s1", T0 + 2).is_err());
    assert_eq!(current(&d.registry).state, SessionState::Revoked);
}

#[test]
fn signing_out_or_expiring_leaves_the_token_to_be_revoked() {
    for state in [SessionState::SignedOut, SessionState::Expired] {
        let d = device();
        sign_in(&d.registry, "s1", "akun-1", &[tenant("a")], T0);
        d.registry.close_session("s1", state, "x", T0 + 1).unwrap();
        assert_eq!(d.registry.pending_revocations().unwrap().len(), 1, "{state:?}");
    }
}

/// Token yang mungkin sudah terpakai tidak boleh dikirim lagi, juga bukan untuk dicabut.
#[test]
fn a_token_that_may_have_been_used_is_not_queued_for_anything() {
    for refresh in [RefreshState::InFlight, RefreshState::Lost] {
        let d = device();
        sign_in(&d.registry, "s1", "akun-1", &[tenant("a")], T0);
        d.registry.set_refresh("s1", refresh).unwrap();
        assert_eq!(current(&d.registry).refresh, refresh);
        d.registry.close_session("s1", SessionState::SignedOut, "user", T0 + 1).unwrap();
        assert_eq!(d.registry.pending_revocations().unwrap(), [], "{refresh:?}");
    }
}

#[test]
fn a_change_for_an_unknown_session_is_an_error_and_not_silence() {
    let d = device();
    assert!(d.registry.set_refresh("hilang", RefreshState::Ready).is_err());
    assert!(d.registry.verified("hilang", &[], T0).is_err());
    assert!(d.registry.unverified("hilang", T0).is_err());
    assert!(d.registry.close_session("hilang", SessionState::SignedOut, "x", T0).is_err());
}

/// Login yang gagal ditulis tidak menyisakan setengah data dan tidak menutup sesi yang ada.
#[test]
fn a_failed_sign_in_changes_nothing() {
    let d = device();
    sign_in(&d.registry, "s1", "akun-1", &[tenant("a")], T0);
    let failed = d.registry.sign_in(&SignIn {
        session_id: "s1",
        refresh_ref: "session/lain",
        issuer: ISSUER,
        subject: "akun-2",
        name: None,
        email: None,
        tenants: &[tenant("z")],
        auth_time_s: 1,
        now_ms: T0 + 1,
    });
    assert!(failed.is_err(), "ID sesi yang sama ditolak");
    assert_eq!(current(&d.registry).principal.id, principal_id(ISSUER, "akun-1"));
    assert_eq!(current(&d.registry).state, SessionState::Online);
    assert!(d.registry.tenants_of(&principal_id(ISSUER, "akun-2")).unwrap().is_empty());
}

#[test]
fn every_session_change_is_recorded_in_a_chain_that_shows_tampering() {
    let d = device();
    sign_in(&d.registry, "s1", "akun-1", &[tenant("a")], T0);
    d.registry.verified("s1", &[tenant("a")], T0 + 1).unwrap();
    d.registry.verified("s1", &[tenant("b")], T0 + 2).unwrap();
    d.registry.close_session("s1", SessionState::SignedOut, "user", T0 + 3).unwrap();
    let actions: Vec<String> = d
        .registry
        .connection()
        .prepare("SELECT action FROM security_events ORDER BY sequence")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    // Verifikasi rutin yang tidak mengubah apa pun tidak dicatat.
    assert_eq!(actions, ["session.sign_in", "session.tenants_changed", "session.closed"]);
    assert!(d.registry.events_intact().unwrap());

    let tamper = |sql: &str| {
        let conn = d.registry.connection();
        conn.execute_batch(
            "SAVEPOINT uji; DROP TRIGGER security_events_no_update; DROP TRIGGER security_events_no_delete;",
        )
        .unwrap();
        assert_eq!(conn.execute(sql, []).unwrap(), 1, "{sql}");
        let intact = d.registry.events_intact().unwrap();
        conn.execute_batch("ROLLBACK TO uji; RELEASE uji;").unwrap();
        intact
    };
    for sql in [
        "UPDATE security_events SET outcome='denied' WHERE sequence=2",
        "UPDATE security_events SET created_at_ms=created_at_ms+1 WHERE sequence=1",
        "UPDATE security_events SET principal_id=NULL WHERE sequence=1",
        "UPDATE security_events SET details_json='{}' WHERE sequence=3",
        "DELETE FROM security_events WHERE sequence=1",
        "DELETE FROM security_events WHERE sequence=2",
        "DELETE FROM security_events WHERE sequence=3",
    ] {
        assert!(!tamper(sql), "tidak ketahuan: {sql}");
    }
    assert!(d.registry.events_intact().unwrap());
}

#[test]
fn automation_starts_stopped_and_every_stop_raises_the_epoch() {
    let d = device();
    assert_eq!(d.registry.automation_stop().unwrap(), (true, 1));
    d.registry.stop_automation("session_closed", T0).unwrap();
    d.registry.stop_automation("app_locked", T0 + 1).unwrap();
    assert_eq!(d.registry.automation_stop().unwrap(), (true, 3));
}

/// AC-38: melepas penghentian menaikkan epoch juga, sehingga tidak ada persetujuan lama yang hidup lagi.
#[test]
fn releasing_the_stop_needs_a_session_and_never_returns_to_an_old_epoch() {
    let d = device();
    sign_in(&d.registry, "sesi-1", "akun-1", &[tenant("t1")], T0);
    let session = d.registry.current_session().unwrap().unwrap();
    d.registry.release_automation(&session, "os_local_auth", T0).unwrap();
    assert_eq!(d.registry.automation_stop().unwrap(), (false, 2));
    assert!(
        matches!(d.registry.release_automation(&session, "os_local_auth", T0), Err(StoreError::InvalidState)),
        "yang sudah dilepas tidak dilepas lagi"
    );
    d.registry.stop_automation("user", T0 + 1).unwrap();
    assert_eq!(d.registry.automation_stop().unwrap(), (true, 3));

    d.registry.close_session("sesi-1", SessionState::SignedOut, "user", T0 + 2).unwrap();
    let closed = d.registry.release_automation(&session, "os_local_auth", T0 + 3);
    assert!(matches!(closed, Err(StoreError::SessionClosed)), "{closed:?}");
    assert_eq!(d.registry.automation_stop().unwrap(), (true, 3));
}

/// Aplikasi yang terkunci atau baru dibuka tidak menghapus keputusan orang yang menekan berhenti, dan tidak dianggap
/// sebagai keputusan itu.
#[test]
fn a_pause_is_not_a_call_and_never_hides_one() {
    let d = device();
    sign_in(&d.registry, "sesi-1", "akun-1", &[tenant("t1")], T0);
    let session = d.registry.current_session().unwrap().unwrap();
    d.registry.stop_automation("app_started", T0).unwrap();
    d.registry.stop_automation("app_locked", T0).unwrap();
    assert_eq!(d.registry.automation_call().unwrap(), (false, 1));
    d.registry.release_automation(&session, "os_local_auth", T0).unwrap();
    d.registry.stop_automation("user", T0).unwrap();
    d.registry.stop_automation("app_locked", T0).unwrap();
    d.registry.stop_automation("app_started", T0).unwrap();
    assert_eq!(d.registry.automation_stop().unwrap(), (true, 7));
    assert_eq!(d.registry.automation_call().unwrap(), (true, 5));
    d.registry.release_automation(&session, "os_local_auth", T0).unwrap();
    assert_eq!(d.registry.automation_call().unwrap(), (false, 5));
    for reason in ["session_closed", "audit_broken", "alasan baru"] {
        d.registry.stop_automation(reason, T0).unwrap();
        assert!(d.registry.automation_call().unwrap().0, "{reason}");
        d.registry.release_automation(&session, "os_local_auth", T0).unwrap();
    }
}

/// Pelepasan dan penghentian yang mengubah keadaan tercatat. Kunci aplikasi saat otomasi sudah berhenti tidak.
#[test]
fn stopping_and_releasing_are_written_down() {
    let d = device();
    sign_in(&d.registry, "sesi-1", "akun-1", &[tenant("t1")], T0);
    let session = d.registry.current_session().unwrap().unwrap();
    let actions = || -> Vec<String> {
        let mut rows = d
            .registry
            .connection()
            .prepare(
                "SELECT action || ' ' || details_json FROM security_events WHERE action LIKE 'automation.%'",
            )
            .unwrap();
        rows.query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    };
    d.registry.stop_automation("app_locked", T0).unwrap();
    assert!(actions().is_empty());
    d.registry.release_automation(&session, "sso_reauth", T0).unwrap();
    d.registry.stop_automation("app_locked", T0).unwrap();
    d.registry.stop_automation("user", T0).unwrap();
    let seen = actions();
    assert_eq!(seen.len(), 3, "{seen:?}");
    assert!(seen[0].starts_with("automation.released") && seen[0].contains("sso_reauth"));
    assert!(seen[1].starts_with("automation.stopped") && seen[1].contains("app_locked"));
    assert!(seen[2].starts_with("automation.stopped") && seen[2].contains("user"));
    assert!(d.registry.events_intact().unwrap());
}

/// Disk penuh atau berkas terkunci tidak boleh membuat tombol berhenti kehilangan pengaruhnya.
#[test]
fn a_stop_that_cannot_be_written_still_holds() {
    let d = device();
    sign_in(&d.registry, "sesi-1", "akun-1", &[tenant("t1")], T0);
    let session = d.registry.current_session().unwrap().unwrap();
    d.registry.release_automation(&session, "os_local_auth", T0).unwrap();
    let may_write = |yes: bool| {
        d.registry
            .connection()
            .execute_batch(if yes { "PRAGMA query_only=0" } else { "PRAGMA query_only=1" })
            .unwrap();
    };

    may_write(false);
    assert!(d.registry.stop_automation("user", T0 + 1).is_err());
    assert!(d.registry.automation_stop().unwrap().0);
    assert!(d.registry.release_automation(&session, "os_local_auth", T0 + 2).is_err());
    assert!(d.registry.automation_stop().unwrap().0);

    // Penghentiannya ditulis dulu sebelum dilepas, sehingga epoch lama tidak pernah hidup lagi.
    may_write(true);
    assert!(d.registry.automation_stop().unwrap().0);
    d.registry.release_automation(&session, "os_local_auth", T0 + 3).unwrap();
    assert_eq!(d.registry.automation_stop().unwrap(), (false, 4));
    let sql = "SELECT count(*) FROM security_events WHERE action = 'automation.stopped'";
    let stops: i64 = d.registry.connection().query_row(sql, [], |row| row.get(0)).unwrap();
    assert_eq!(stops, 1);
}
