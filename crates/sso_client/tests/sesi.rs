//! Keadaan sesi, verifikasi, dan refresh. AC-24, AC-27 sampai AC-30.

mod common;

use std::sync::atomic::Ordering::SeqCst;

use common::perangkat::{DAY, Death, Device, MINUTE, T0};
use cosmus_domain::{RefreshState, SessionState};
use cosmus_sso_client::{Need, Revocation, SessionError};
use serde_json::json;

#[tokio::test]
async fn signing_in_opens_a_fresh_session_and_keeps_the_token_in_the_vault_only() {
    let device = Device::signed_in().await;
    let status = device.status();
    assert_eq!((status.state, status.lock), (SessionState::Online, None));
    assert_eq!(status.account.unwrap().name, "Ani");
    assert_eq!(device.refused(Need::Fresh), None);
    assert_eq!(device.vault.tokens(), ["segar-rahasia"]);

    let registry = device.registry();
    let mut dump = String::new();
    for table in ["sso_sessions", "principals", "tenant_grants", "security_events"] {
        let sql = format!("SELECT * FROM {table}");
        let mut statement = registry.connection().prepare(&sql).unwrap();
        let columns = statement.column_count();
        let mut rows = statement.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for column in 0..columns {
                dump += &format!("{:?}\n", row.get_ref(column).unwrap());
            }
        }
    }
    assert!(!dump.contains("rahasia"), "token bocor ke registry");
}

#[tokio::test]
async fn a_login_that_cannot_be_stored_leaves_nothing_behind() {
    let device = Device::new().await;
    device.vault.down.store(true, SeqCst);
    assert!(matches!(device.sign_in().await, Err(SessionError::VaultUnavailable)));
    assert_eq!(device.status().state, SessionState::SignedOut);
    assert_eq!(device.esas.answers().refresh, None, "token masih berlaku di ESAS");

    let device = Device::new().await;
    device.registry().connection().execute_batch("DROP TABLE tenant_grants").unwrap();
    device.sign_in().await.unwrap_err();
    assert!(device.vault.tokens().is_empty());
    assert_eq!(device.esas.answers().refresh, None);
}

#[tokio::test]
async fn signing_in_again_replaces_the_session_and_revokes_the_old_token() {
    let device = Device::signed_in().await;
    device.sign_in_as("akun-2").await.unwrap();
    assert_eq!(device.status().account.unwrap().subject, "akun-2");
    assert_eq!(device.vault.tokens(), ["segar-rahasia-2"]);
    assert_eq!(device.esas.answers().revoked[0]["token"], "segar-rahasia");
    assert!(device.registry().automation_stop().unwrap().1 > 1, "persetujuan akun lama harus hangus");
}

#[tokio::test]
async fn verification_renews_an_expired_access_token_and_keeps_the_new_pair() {
    let device = Device::signed_in().await;
    device.pass(MINUTE);
    device.esas.answers().access.clear();
    let status = device.sessions.verify().await.unwrap();
    assert_eq!(status.state, SessionState::Online);
    assert_eq!(device.vault.tokens(), ["segar-rahasia-2"]);
    assert_eq!(device.stored().refresh, RefreshState::Ready);

    device.pass(MINUTE);
    device.sessions.verify().await.unwrap();
    assert_eq!(device.refreshes(), 1, "access token baru harus dipakai lagi");
    assert_eq!(device.refused(Need::Fresh), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn fifty_callers_cause_one_refresh() {
    let device = Device::signed_in().await;
    device.pass(MINUTE);
    device.esas.answers().access.clear();
    device.esas.answers().token_delay = std::time::Duration::from_millis(100);
    let callers: Vec<_> = (0..50)
        .map(|_| {
            let sessions = device.sessions.clone();
            tokio::spawn(async move { sessions.verify().await.unwrap().state })
        })
        .collect();
    for caller in callers {
        assert_eq!(caller.await.unwrap(), SessionState::Online);
    }
    assert_eq!(device.refreshes(), 1);
    assert!(!device.esas.answers().reuse_seen);
}

#[tokio::test]
async fn verification_contacts_esas_at_most_every_ten_seconds() {
    let device = Device::signed_in().await;
    let before = device.esas.answers().userinfo_requests;
    device.sessions.verify().await.unwrap();
    device.pass(9_000);
    device.sessions.verify().await.unwrap();
    assert_eq!(device.esas.answers().userinfo_requests, before);
    device.pass(1_000);
    device.sessions.verify().await.unwrap();
    assert_eq!(device.esas.answers().userinfo_requests, before + 1);
}

#[tokio::test]
async fn each_refusal_by_esas_closes_the_session_with_its_reason() {
    type Change = fn(&mut common::Answers);
    let cases: [(&str, Change); 5] = [
        ("grant_refused", |a| a.log_out()),
        ("client_disabled", |a| {
            a.access.clear();
            a.token_error = Some((401, "invalid_client"));
        }),
        ("no_access", |a| a.userinfo_status = 401),
        ("no_access", |a| a.userinfo["tenants"] = json!([])),
        ("account_mismatch", |a| a.userinfo["sub"] = json!("akun-2")),
    ];
    for (reason, change) in cases {
        let device = Device::signed_in().await;
        device.pass(MINUTE);
        change(&mut device.esas.answers());
        let status = device.sessions.verify().await.unwrap();
        assert_eq!((status.state, status.reason.as_deref()), (SessionState::Revoked, Some(reason)));
        assert_eq!(device.refused(Need::Local), Some("SESSION_REVOKED"), "{reason}");
        assert!(device.vault.tokens().is_empty(), "{reason}: token tertinggal");
        let (stopped, epoch) = device.registry().automation_stop().unwrap();
        assert!(stopped && epoch > 1, "{reason}: otomasi harus berhenti");
        assert!(device.registry().events_intact().unwrap());
    }
}

#[tokio::test]
async fn losing_one_organisation_keeps_the_session() {
    let device = Device::signed_in().await;
    let both = json!([
        { "id": "t-1", "slug": "satu", "name": "Satu", "app_role": "user", "permissions": ["cosmus.access"] },
        { "id": "t-2", "slug": "dua", "name": "Dua", "app_role": "user", "permissions": ["cosmus.access"] },
    ]);
    device.esas.answers().userinfo["tenants"] = both;
    device.pass(MINUTE);
    device.sessions.verify().await.unwrap();
    device.esas.answers().userinfo["tenants"].as_array_mut().unwrap().remove(0);
    device.pass(MINUTE);
    assert_eq!(device.sessions.verify().await.unwrap().state, SessionState::Online);
    let account = device.status().account.unwrap();
    let tenants = device.registry().tenants_of(&account.id).unwrap();
    assert_eq!(tenants.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["t-2"]);
}

#[tokio::test]
async fn without_esas_local_work_continues_for_seven_days_only() {
    let device = Device::signed_in().await;
    device.esas.answers().userinfo_status = 503;
    device.pass(89_000);
    device.sessions.verify().await.unwrap();
    assert_eq!(device.refused(Need::Fresh), None);
    device.pass(2_000);
    device.sessions.verify().await.unwrap();
    assert_eq!(device.status().state, SessionState::OfflineGrace);
    assert_eq!(device.refused(Need::Fresh), Some("ONLINE_VERIFICATION_REQUIRED"));
    assert_eq!(device.refused(Need::Local), None);

    device.pass(7 * DAY - 91_000 - MINUTE);
    device.unlock();
    assert_eq!(device.refused(Need::Local), None);
    assert_eq!(device.status().grace_left_ms, Some(MINUTE));
    device.pass(MINUTE);
    assert_eq!(device.refused(Need::Local), Some("SESSION_EXPIRED"), "tanpa menunggu verifikasi berikutnya");
    assert_eq!(device.status().state, SessionState::Expired);
}

/// Layar yang terkunci tidak menghentikan pekerjaan lokal yang sudah diminta. Sesi yang berakhir tetap menghentikannya.
#[tokio::test]
async fn work_asked_for_before_the_lock_goes_on_until_the_session_ends() {
    let device = Device::signed_in().await;
    device.sessions.lock();
    assert_eq!(device.refused(Need::Away), None);
    for need in [Need::Local, Need::Fresh] {
        assert_eq!(device.refused(need), Some("APP_LOCKED"), "{need:?}");
    }
    device.pass(7 * DAY);
    assert_eq!(device.refused(Need::Away), Some("SESSION_EXPIRED"));
}

#[tokio::test]
async fn an_expired_session_is_not_resumed_when_esas_returns() {
    let device = Device::signed_in().await;
    device.sleep(8 * DAY);
    let before = device.esas.answers().userinfo_requests;
    assert_eq!(device.sessions.verify().await.unwrap().state, SessionState::Expired);
    assert_eq!(device.esas.answers().userinfo_requests, before);
    assert_eq!(device.stored().state, SessionState::Expired);

    device.sign_in().await.unwrap();
    assert_eq!(device.refused(Need::Fresh), None);
    assert_eq!(device.esas.answers().revoked[0]["token"], "segar-rahasia");
}

#[tokio::test]
async fn a_clock_moved_back_needs_esas() {
    let device = Device::signed_in().await;
    device.pass(10 * MINUTE);
    device.sessions.verify().await.unwrap();
    device.set_wall(T0 - DAY);
    assert_eq!(device.refused(Need::Local), Some("CLOCK_ROLLBACK"));
    device.pass(MINUTE);
    assert_eq!(device.sessions.verify().await.unwrap().state, SessionState::Online, "ESAS membenarkan");
    device.unlock();
    assert_eq!(device.refused(Need::Fresh), None);
    assert_eq!(device.stored().verification.clock_high_water_ms, T0 - DAY + MINUTE);

    device.set_wall(T0 - 2 * DAY);
    device.esas.answers().userinfo_status = 503;
    device.pass(MINUTE);
    let status = device.sessions.verify().await.unwrap();
    assert_eq!((status.state, status.reason.as_deref()), (SessionState::Expired, Some("clock_rollback")));
    device.set_wall(T0 + 20 * MINUTE);
    assert_eq!(device.status().state, SessionState::Expired, "membetulkan jam tidak menghidupkan sesi lagi");
}

#[tokio::test]
async fn a_throttled_app_waits_as_long_as_esas_asks() {
    let device = Device::signed_in().await;
    device.esas.answers().userinfo_status = 429;
    device.esas.answers().retry_after = Some(120);
    device.pass(MINUTE);
    device.sessions.verify().await.unwrap();
    let before = device.esas.answers().userinfo_requests;
    device.pass(119_000);
    device.sessions.verify().await.unwrap();
    assert_eq!(device.esas.answers().userinfo_requests, before);
    device.esas.answers().userinfo_status = 200;
    device.pass(1_000);
    assert_eq!(device.sessions.verify().await.unwrap().state, SessionState::Online);
}

#[tokio::test]
async fn a_lost_refresh_answer_asks_for_login_and_never_resends_the_token() {
    let device = Device::signed_in().await;
    device.pass(MINUTE);
    device.esas.answers().access.clear();
    device.esas.answers().hang_up_on_token = true;
    let status = device.sessions.verify().await.unwrap();
    assert!(status.needs_sign_in);
    assert_eq!(device.stored().refresh, RefreshState::Lost);
    assert!(device.vault.tokens().is_empty(), "token yang mungkin terpakai harus dibuang");

    device.esas.answers().hang_up_on_token = false;
    for _ in 0..3 {
        device.pass(MINUTE);
        device.sessions.verify().await.unwrap();
    }
    assert_eq!(device.refreshes(), 1);
    assert!(!device.esas.answers().reuse_seen, "perangkat lain akan ikut keluar");
    assert_eq!(device.status().state, SessionState::OfflineGrace);
    assert_eq!(device.refused(Need::Local), None);
}

/// Proses dimatikan pada tiap langkah refresh, lalu dibuka lagi.
#[tokio::test]
async fn a_process_that_dies_during_refresh_never_sends_the_old_token_again() {
    #[derive(Debug, Clone, Copy)]
    enum Step {
        WaitingForAnswer,
        Vault(Death),
    }
    for step in [Step::WaitingForAnswer, Step::Vault(Death::BeforeWrite), Step::Vault(Death::AfterWrite)] {
        let mut device = Device::signed_in().await;
        device.pass(MINUTE);
        device.esas.answers().access.clear();
        match step {
            Step::WaitingForAnswer => {
                device.esas.answers().token_delay = std::time::Duration::from_secs(1);
            }
            Step::Vault(death) => *device.vault.death.lock().unwrap() = Some(death),
        }
        let sessions = device.sessions.clone();
        let running = tokio::spawn(async move { sessions.verify().await.map(|_| ()) });
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        running.abort();
        assert!(running.await.is_err(), "{step:?}: refresh harus terputus");

        device.esas.answers().token_delay = std::time::Duration::ZERO;
        assert_eq!(device.stored().refresh, RefreshState::InFlight, "{step:?}");
        device.restart();
        assert_eq!(device.stored().refresh, RefreshState::Lost, "{step:?}");
        assert!(device.vault.tokens().is_empty(), "{step:?}");
        device.sessions.verify().await.unwrap();
        // Menunggu server menyelesaikan permintaan yang ditinggalkan.
        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        assert!(device.refreshes() <= 1, "{step:?}");
        assert!(!device.esas.answers().reuse_seen, "{step:?}");
        assert!(device.status().needs_sign_in, "{step:?}");
    }
}

/// Pemanggil yang batal di tengah refresh tidak menghentikan proses, jadi sisanya dibereskan di verifikasi berikutnya.
#[tokio::test]
async fn a_cancelled_refresh_in_a_living_process_is_also_lost() {
    let device = Device::signed_in().await;
    device.pass(MINUTE);
    device.esas.answers().access.clear();
    device.esas.answers().token_delay = std::time::Duration::from_secs(1);
    let limit = std::time::Duration::from_millis(200);
    tokio::time::timeout(limit, device.sessions.verify()).await.unwrap_err();
    device.pass(MINUTE);
    assert!(device.sessions.verify().await.unwrap().needs_sign_in);
    assert_eq!(device.stored().refresh, RefreshState::Lost);
}

#[tokio::test]
async fn a_token_is_not_risked_while_esas_is_in_trouble() {
    let mut device = Device::signed_in().await;
    device.restart();
    device.esas.answers().userinfo_status = 502;
    device.sessions.verify().await.unwrap();
    assert_eq!(device.refreshes(), 0);
    assert_eq!(device.stored().refresh, RefreshState::Ready);

    device.esas.answers().userinfo_status = 200;
    device.pass(MINUTE);
    assert_eq!(device.sessions.verify().await.unwrap().state, SessionState::Online);
    assert_eq!(device.refreshes(), 1);
}

#[tokio::test]
async fn a_throttled_refresh_keeps_the_token() {
    let device = Device::signed_in().await;
    device.pass(MINUTE);
    device.esas.answers().access.clear();
    device.esas.answers().token_error = Some((429, "x"));
    device.sessions.verify().await.unwrap();
    assert_eq!(device.stored().refresh, RefreshState::Ready);
    device.esas.answers().token_error = None;
    device.pass(MINUTE);
    assert_eq!(device.sessions.verify().await.unwrap().state, SessionState::Online);
}

#[tokio::test]
async fn a_token_that_cannot_be_kept_is_revoked() {
    let device = Device::signed_in().await;
    device.pass(MINUTE);
    device.esas.answers().access.clear();
    device.esas.answers().token_delay = std::time::Duration::from_millis(200);
    let fail_later = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        device.vault.down.store(true, SeqCst);
    };
    let (_, status) = tokio::join!(fail_later, device.sessions.verify());
    assert!(status.unwrap().needs_sign_in);
    assert_eq!(device.esas.answers().refresh, None);
    assert_eq!(device.stored().refresh, RefreshState::Lost);
}

#[tokio::test]
async fn signing_out_revokes_the_token_and_locks_the_data() {
    let device = Device::signed_in().await;
    assert_eq!(device.sessions.sign_out().await.unwrap(), Revocation::Done);
    assert_eq!(device.status().state, SessionState::SignedOut);
    assert_eq!(device.refused(Need::Local), Some("UNAUTHENTICATED"));
    assert_eq!(device.esas.answers().revoked[0]["token"], "segar-rahasia");
    assert!(device.vault.tokens().is_empty());
    assert_eq!(device.sessions.sign_out().await.unwrap(), Revocation::Done, "boleh diulang");
}

#[tokio::test]
async fn an_offline_sign_out_is_immediate_and_the_revocation_follows() {
    let mut device = Device::signed_in().await;
    let port = device.esas.addr.port();
    device.esas.addr.set_port(1);
    device.restart();
    assert_eq!(device.sessions.sign_out().await.unwrap(), Revocation::Queued);
    assert_eq!(device.status().state, SessionState::SignedOut);
    assert_eq!(device.vault.tokens().len(), 1);

    device.esas.addr.set_port(port);
    device.restart();
    device.sessions.verify().await.unwrap();
    assert!(device.vault.tokens().is_empty());
}

#[tokio::test]
async fn signing_out_during_a_refresh_wins() {
    let device = Device::signed_in().await;
    device.pass(MINUTE);
    device.esas.answers().access.clear();
    device.esas.answers().token_delay = std::time::Duration::from_millis(200);
    let leave = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        device.sessions.sign_out().await.unwrap();
    };
    let (_, status) = tokio::join!(leave, device.sessions.verify());
    assert_eq!(status.unwrap().state, SessionState::SignedOut);
    assert!(device.vault.tokens().is_empty());
    assert_eq!(device.esas.answers().refresh, None, "token yang datang terlambat harus dicabut");
}

#[tokio::test]
async fn a_reopened_app_is_not_fresh_until_esas_answers() {
    let mut device = Device::signed_in().await;
    device.restart();
    device.unlock();
    assert_eq!(device.status().state, SessionState::OfflineGrace);
    assert_eq!(device.refused(Need::Fresh), Some("ONLINE_VERIFICATION_REQUIRED"));
    assert_eq!(device.refused(Need::Local), None);
    device.sessions.verify().await.unwrap();
    assert_eq!(device.refused(Need::Fresh), None);
}

#[tokio::test]
async fn time_spent_asleep_counts_against_freshness() {
    let device = Device::signed_in().await;
    device.sleep(2 * MINUTE);
    device.unlock();
    assert_eq!(device.refused(Need::Fresh), Some("ONLINE_VERIFICATION_REQUIRED"));
}

/// Jawaban yang baru sampai setelah perangkat bangun menerangkan keadaan sebelum tidur.
#[tokio::test]
async fn an_answer_is_as_old_as_its_question() {
    let device = Device::signed_in().await;
    device.pass(MINUTE);
    device.esas.answers().userinfo_delay = std::time::Duration::from_millis(200);
    let nap = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        device.sleep(60 * MINUTE);
    };
    let (_, status) = tokio::join!(nap, device.sessions.verify());
    assert_eq!(status.unwrap().state, SessionState::OfflineGrace);
    assert_eq!(device.stored().verification.last_verified_at_ms, T0 + MINUTE);
}

#[tokio::test(flavor = "multi_thread")]
async fn fifty_callers_ask_once_even_when_esas_is_in_trouble() {
    let device = Device::signed_in().await;
    device.pass(MINUTE);
    let before = device.esas.answers().userinfo_requests;
    device.esas.answers().userinfo_status = 503;
    device.esas.answers().userinfo_delay = std::time::Duration::from_millis(100);
    let callers: Vec<_> = (0..50)
        .map(|_| {
            let sessions = device.sessions.clone();
            tokio::spawn(async move { sessions.verify().await.map(drop) })
        })
        .collect();
    for caller in callers {
        caller.await.unwrap().unwrap();
    }
    assert_eq!(device.esas.answers().userinfo_requests, before + 1);
}

/// Disk penuh atau rusak tidak boleh membuat sesi yang dicabut tetap terbuka.
#[tokio::test]
async fn a_revoked_session_stays_closed_even_when_it_cannot_be_written() {
    let device = Device::signed_in().await;
    device.pass(MINUTE);
    device.registry().connection().execute_batch("PRAGMA query_only = ON").unwrap();
    device.esas.answers().userinfo["tenants"] = json!([]);
    device.sessions.verify().await.unwrap_err();
    assert_eq!(device.stored().state, SessionState::Online, "penulisan memang gagal");
    assert_eq!(device.refused(Need::Local), Some("SESSION_REVOKED"));
    assert_eq!(device.refused(Need::Away), Some("SESSION_REVOKED"));
    assert!(device.vault.tokens().is_empty(), "langkah berikutnya tetap dijalankan");
}

/// Verifikasi tiap 60 detik saat segar, tiap 15 detik saat tidak, dan langsung setelah bangun.
#[tokio::test]
async fn verification_is_due_on_schedule_and_right_after_waking() {
    let device = Device::signed_in().await;
    device.pass(59_000);
    assert!(!device.sessions.is_verification_due());
    device.pass(1_000);
    assert!(device.sessions.is_verification_due());
    device.sessions.verify().await.unwrap();
    assert!(!device.sessions.is_verification_due());

    device.sleep(10 * MINUTE);
    assert!(device.sessions.is_verification_due(), "setelah bangun");
    device.esas.answers().userinfo_status = 503;
    device.sessions.verify().await.unwrap();
    device.pass(14_000);
    assert!(!device.sessions.is_verification_due());
    device.pass(1_000);
    assert!(device.sessions.is_verification_due(), "lebih sering saat tidak segar");
}

#[tokio::test]
async fn a_reopened_app_verifies_immediately() {
    let mut device = Device::signed_in().await;
    device.restart();
    assert!(device.sessions.is_verification_due());
}
