//! Kunci aplikasi, PIN, dan login ulang. AC-28, AC-34.

mod common;

use std::{sync::atomic::Ordering::SeqCst, time::Duration};

use common::perangkat::{Device, MINUTE};
use cosmus_domain::{SessionState, Theme};
use cosmus_presence::{Act, Proof, Purpose as Presence};
use cosmus_sso_client::{Confirmation, LockReason, LoginError, Need, PinError, Refusal, SessionError};
use cosmus_storage_sqlite::{DeviceSettings, StoreError};
use secrecy::SecretString;
use serde_json::json;

fn proof(purpose: Presence) -> Proof {
    Proof::for_test(purpose, Duration::ZERO)
}

fn pin(digits: &str) -> SecretString {
    digits.into()
}

fn set_pin(device: &Device, digits: &str) -> Result<(), PinError> {
    device.sessions.set_pin(&pin(digits), proof(Presence::SetLockPin))
}

#[tokio::test]
async fn the_app_starts_locked_and_a_new_login_opens_it() {
    let mut device = Device::signed_in().await;
    assert_eq!(device.status().lock, None);
    device.restart();
    assert_eq!(device.status().lock, Some(LockReason::Started));
    assert_eq!(device.refused(Need::Local), Some("APP_LOCKED"));
    device.sign_in().await.unwrap();
    assert_eq!(device.status().lock, None);
}

/// Login yang diambil diam-diam dari browser tidak membuktikan siapa yang ada di depan laptop.
#[tokio::test]
async fn switching_accounts_without_a_new_login_keeps_the_app_locked() {
    let device = Device::signed_in().await;
    let before = device.stored().id;
    device.sessions.lock();
    let long_ago = |a: &mut common::Answers| a.claims["auth_time"] = json!(common::now() - 3600);

    let refused = device.switch_after(long_ago).await;
    assert!(matches!(refused, Err(SessionError::Login(LoginError::NotReauthenticated))), "{refused:?}");
    assert_eq!(device.status().lock, Some(LockReason::Manual));
    assert_eq!(device.refused(Need::Local), Some("APP_LOCKED"));
    assert_eq!(device.stored().id, before, "sesi lama tidak boleh berganti");

    device.switch_after(|a| a.claims["auth_time"] = json!(common::now())).await.unwrap();
    assert_eq!(device.status().lock, None);
    assert_ne!(device.stored().id, before);
}

/// Setelah keluar atau masa offline habis, layar kunci sudah tidak ada. Data akun itu masih ada di perangkat.
#[tokio::test]
async fn a_silent_login_to_a_known_account_still_needs_the_person() {
    let long_ago = |a: &mut common::Answers| a.claims["auth_time"] = json!(common::now() - 3600);

    // Akun yang baru pertama kali masuk belum punya apa pun untuk dilindungi.
    let device = Device::new().await;
    device.sign_in_after(long_ago).await.unwrap();
    assert_eq!(device.status().lock, None);

    set_pin(&device, "135790").unwrap();
    for _ in 0..5 {
        device.sessions.lock();
        device.sessions.unlock_with_pin(&pin("000000")).unwrap_err();
    }
    device.unlock();
    device.sessions.sign_out().await.unwrap();
    device.sign_in_after(long_ago).await.unwrap();
    assert_eq!(device.status().state, SessionState::Online);
    assert_eq!(device.status().lock, Some(LockReason::SilentSignIn), "terbuka tanpa bukti siapa yang masuk");
    assert_eq!(device.refused(Need::Local), Some("APP_LOCKED"));
    assert_eq!(device.sessions.pin_attempts_left(), Some(0), "percobaan PIN tidak boleh kembali");
    device.unlock();
    assert_eq!(device.refused(Need::Local), None);

    device.sessions.sign_out().await.unwrap();
    device.sign_in_after(|a| a.claims["auth_time"] = json!(common::now())).await.unwrap();
    assert_eq!(device.status().lock, None);
    assert_eq!(device.sessions.pin_attempts_left(), Some(5));
}

#[tokio::test]
async fn fifteen_minutes_without_input_lock_the_app() {
    let device = Device::signed_in().await;
    device.pass(14 * MINUTE);
    device.sessions.input();
    device.pass(14 * MINUTE);
    assert_eq!(device.status().lock, None);
    device.pass(MINUTE);
    assert_eq!(device.status().lock, Some(LockReason::Idle));
    device.sessions.input();
    assert_eq!(device.status().lock, Some(LockReason::Idle), "input tidak membuka kunci");
}

/// Orang yang bekerja di aplikasi lain masih ada di depan perangkatnya.
#[tokio::test]
async fn work_in_another_app_keeps_the_app_open() {
    let device = Device::signed_in().await;
    for _ in 0..4 {
        device.pass(10 * MINUTE);
        device.sessions.used_elsewhere(Duration::from_secs(2));
    }
    device.pass(14 * MINUTE);
    assert_eq!(device.status().lock, None);
    device.pass(MINUTE);
    assert_eq!(device.status().lock, Some(LockReason::Idle));
    device.sessions.used_elsewhere(Duration::ZERO);
    device.sessions.tick(false);
    assert_eq!(device.status().lock, Some(LockReason::Idle), "input di aplikasi lain tidak membuka kunci");
}

/// Laporan OS hanya bisa memajukan saat input terakhir, sejauh yang benar-benar terjadi.
#[tokio::test]
async fn an_old_input_elsewhere_adds_no_time() {
    let device = Device::signed_in().await;
    device.pass(10 * MINUTE);
    device.sessions.used_elsewhere(Duration::from_secs(5 * 60));
    device.sessions.used_elsewhere(Duration::from_secs(3600));
    device.pass(9 * MINUTE);
    assert_eq!(device.status().lock, None);
    device.pass(MINUTE);
    assert_eq!(device.status().lock, Some(LockReason::Idle));
}

#[tokio::test]
async fn sleep_locks_even_when_the_system_reports_recent_input() {
    let device = Device::signed_in().await;
    device.sleep(MINUTE);
    device.sessions.used_elsewhere(Duration::ZERO);
    device.sessions.tick(false);
    assert_eq!(device.status().lock, Some(LockReason::Slept));
}

#[tokio::test]
async fn the_chosen_lock_time_applies_at_once_and_after_a_restart() {
    let mut device = Device::signed_in().await;
    device
        .sessions
        .change_settings(&DeviceSettings {
            lock_after_minutes: 2,
            theme: Theme::Dark,
            ..DeviceSettings::default()
        })
        .unwrap();
    device.pass(MINUTE);
    assert_eq!(device.status().lock, None);
    device.pass(MINUTE);
    assert_eq!(device.status().lock, Some(LockReason::Idle));

    let refused = device.sessions.change_settings(&DeviceSettings::default());
    assert!(matches!(refused, Err(SessionError::Refused(Refusal::Locked))), "{refused:?}");
    device.restart();
    device.sessions.unlock(proof(Presence::UnlockApp)).unwrap();
    device.pass(2 * MINUTE);
    assert_eq!(device.status().lock, Some(LockReason::Idle));
}

/// Nilai yang ditolak tidak boleh sempat berlaku di memori.
#[tokio::test]
async fn a_refused_lock_time_changes_nothing() {
    let device = Device::signed_in().await;
    for minutes in [0, 61] {
        let wanted =
            DeviceSettings { lock_after_minutes: minutes, theme: Theme::System, ..DeviceSettings::default() };
        let refused = device.sessions.change_settings(&wanted);
        assert!(matches!(refused, Err(SessionError::Store(StoreError::InvalidSetting))), "{refused:?}");
    }
    device.pass(14 * MINUTE);
    assert_eq!(device.status().lock, None);
    device.pass(MINUTE);
    assert_eq!(device.status().lock, Some(LockReason::Idle));
}

#[tokio::test]
async fn sleep_a_locked_os_and_the_user_lock_it_at_once() {
    let device = Device::signed_in().await;
    device.sleep(MINUTE);
    assert_eq!(device.refused(Need::Local), Some("APP_LOCKED"), "sebelum tick berikutnya");
    assert_eq!(device.status().lock, Some(LockReason::Slept));

    device.unlock();
    device.sessions.tick(true);
    assert_eq!(device.status().lock, Some(LockReason::OsLocked));

    device.unlock();
    device.sessions.lock();
    assert_eq!(device.status().lock, Some(LockReason::Manual));
    let (stopped, epoch) = device.registry().automation_stop().unwrap();
    assert!(stopped && epoch > 1, "mengunci juga menghentikan otomasi");
}

#[tokio::test]
async fn only_a_recent_proof_for_unlocking_opens_the_lock() {
    let mut device = Device::signed_in().await;
    device.restart();
    let old = Proof::for_test(Presence::UnlockApp, Duration::from_secs(301));
    assert!(matches!(device.sessions.unlock(old), Err(SessionError::ProofRefused)));
    let other = proof(Presence::SetLockPin);
    assert!(matches!(device.sessions.unlock(other), Err(SessionError::ProofRefused)));
    assert_eq!(device.refused(Need::Local), Some("APP_LOCKED"));
    device.sessions.unlock(proof(Presence::UnlockApp)).unwrap();
    assert_eq!(device.refused(Need::Local), None);
}

#[tokio::test]
async fn a_closed_session_cannot_be_unlocked() {
    let device = Device::signed_in().await;
    device.sessions.sign_out().await.unwrap();
    assert!(device.sessions.unlock(proof(Presence::UnlockApp)).is_err());
    assert_eq!(device.refused(Need::Local), Some("UNAUTHENTICATED"));
}

#[tokio::test]
async fn login_again_unlocks_for_the_same_person_only() {
    let mut device = Device::signed_in().await;
    device.restart();
    let stranger = |a: &mut common::Answers| {
        a.claims["sub"] = json!("akun-2");
        a.userinfo["sub"] = json!("akun-2");
    };
    let refused = device.unlock_with_login(stranger).await;
    assert!(matches!(refused, Err(SessionError::Login(LoginError::AccountMismatch))), "{refused:?}");
    assert_eq!(device.status().lock, Some(LockReason::Started));

    let same = |a: &mut common::Answers| {
        a.claims["sub"] = json!("akun-1");
        a.userinfo["sub"] = json!("akun-1");
    };
    let session = device.stored().id;
    device.unlock_with_login(same).await.unwrap();
    assert_eq!(device.status().lock, None);
    assert_eq!(device.stored().id, session, "sesi utama tidak berubah");
    assert_eq!(device.vault.tokens(), ["segar-rahasia"]);
    let revoked: Vec<_> = device.esas.answers().revoked.iter().map(|form| form["token"].clone()).collect();
    assert_eq!(revoked, ["segar-rahasia-2", "segar-rahasia-3"], "token login ulang tidak boleh tersisa");
}

#[tokio::test]
async fn a_pin_opens_the_lock_offline() {
    let mut device = Device::signed_in().await;
    set_pin(&device, "482913").unwrap();
    let stored = device.vault.entries.lock().unwrap().values().any(|v| v.windows(6).any(|w| w == b"482913"));
    assert!(!stored, "PIN tidak boleh tersimpan apa adanya");

    device.esas.addr.set_port(1);
    device.restart();
    assert_eq!(device.sessions.pin_attempts_left(), Some(5));
    assert!(matches!(device.sessions.unlock_with_pin(&pin("000000")), Err(PinError::Wrong { left: 4 })));
    assert_eq!(device.refused(Need::Local), Some("APP_LOCKED"));
    device.sessions.unlock_with_pin(&pin("482913")).unwrap();
    assert_eq!(device.refused(Need::Local), None);
    assert_eq!(device.refused(Need::Fresh), Some("ONLINE_VERIFICATION_REQUIRED"));
    assert_eq!(device.sessions.pin_attempts_left(), Some(5), "hitungan mulai lagi setelah berhasil");
}

#[tokio::test]
async fn five_wrong_pins_disable_it_until_the_next_login() {
    let mut device = Device::signed_in().await;
    set_pin(&device, "482913").unwrap();
    device.restart();
    for left in [4, 3, 2] {
        let wrong = device.sessions.unlock_with_pin(&pin("111111"));
        assert!(matches!(wrong, Err(PinError::Wrong { left: l }) if l == left), "{left}");
    }
    device.restart();
    assert_eq!(device.sessions.pin_attempts_left(), Some(2), "menutup aplikasi tidak menambah percobaan");
    for left in [1, 0] {
        let wrong = device.sessions.unlock_with_pin(&pin("111111"));
        assert!(matches!(wrong, Err(PinError::Wrong { left: l }) if l == left), "{left}");
    }
    assert!(matches!(device.sessions.unlock_with_pin(&pin("482913")), Err(PinError::Disabled)));
    assert_eq!(device.refused(Need::Local), Some("APP_LOCKED"));

    device.sign_in().await.unwrap();
    device.sessions.lock();
    device.sessions.unlock_with_pin(&pin("482913")).unwrap();
}

#[tokio::test]
async fn a_guess_that_cannot_be_counted_is_not_checked() {
    let mut device = Device::signed_in().await;
    set_pin(&device, "482913").unwrap();
    device.restart();
    device.vault.down.store(true, SeqCst);
    assert!(matches!(device.sessions.unlock_with_pin(&pin("482913")), Err(PinError::VaultUnavailable)));
    assert_eq!(device.refused(Need::Local), Some("APP_LOCKED"));
}

#[tokio::test]
async fn a_pin_needs_six_digits_a_fresh_session_and_presence() {
    let device = Device::signed_in().await;
    for weak in ["12345", "abcdef", "12 456", "", "１２３４５６", &"1".repeat(65)] {
        assert!(matches!(set_pin(&device, weak), Err(PinError::Invalid)), "{weak}");
    }
    let wrong_purpose = device.sessions.set_pin(&pin("482913"), proof(Presence::UnlockApp));
    assert!(matches!(wrong_purpose, Err(PinError::ProofRefused)));
    device.pass(2 * MINUTE);
    assert!(matches!(set_pin(&device, "482913"), Err(PinError::Session(_))));
    assert_eq!(device.sessions.pin_attempts_left(), None);
    assert!(matches!(device.sessions.unlock_with_pin(&pin("482913")), Err(PinError::NotSet)));
}

#[tokio::test]
async fn a_pin_belongs_to_one_account() {
    let device = Device::signed_in().await;
    set_pin(&device, "482913").unwrap();
    device.sign_in_as("akun-2").await.unwrap();
    device.sessions.lock();
    assert!(matches!(device.sessions.unlock_with_pin(&pin("482913")), Err(PinError::NotSet)));
}

#[tokio::test]
async fn a_pin_does_not_revive_an_expired_session() {
    let device = Device::signed_in().await;
    set_pin(&device, "482913").unwrap();
    device.sleep(8 * 24 * 60 * MINUTE);
    assert!(device.sessions.unlock_with_pin(&pin("482913")).is_err());
    assert_eq!(device.status().state, SessionState::Expired);
}

/// Login biasa memakai sesi browser yang mungkin masih terbuka, jadi tidak membuktikan siapa yang hadir.
#[tokio::test]
async fn an_ordinary_login_attempt_does_not_unlock() {
    let mut device = Device::signed_in().await;
    device.restart();
    let attempt = device.sessions.sso().begin(cosmus_sso_client::Purpose::SignIn).await.unwrap();
    let refused = device.sessions.unlock_with_login(attempt).await;
    assert!(matches!(refused, Err(SessionError::ProofRefused)));
    assert_eq!(device.refused(Need::Local), Some("APP_LOCKED"));
}

/// AC-34: login ulang untuk satu run tidak menyetujui run lain.
#[tokio::test]
async fn login_again_for_one_run_proves_nothing_for_another() {
    let device = Device::signed_in().await;
    let run = |id| Act::on(Presence::AutomationRun, id);
    let confirm = |act| async |attempt| device.sessions.confirm_with_login(attempt, act).await;
    let refused = device.relogin(run("run-1"), |_| {}, confirm(run("run-2"))).await;
    assert!(matches!(refused, Err(SessionError::ProofRefused)), "{refused:?}");
    let proof = device.relogin(run("run-1"), |_| {}, confirm(run("run-1"))).await.unwrap();
    assert!(proof.is_for(run("run-1")));
    assert!(!proof.is_for(run("run-2")));
}

/// Tanpa verifikasi OS, login ulang adalah satu-satunya cara membuat PIN.
#[tokio::test]
async fn login_again_can_set_the_pin_but_only_when_that_was_its_purpose() {
    let device = Device::signed_in().await;
    let digits = pin("482913");
    let set = async |attempt| device.sessions.set_pin_with_login(&digits, attempt).await;
    let refused = device.relogin(Presence::UnlockApp, |_| {}, set).await;
    assert!(matches!(refused, Err(PinError::ProofRefused)), "{refused:?}");
    assert_eq!(device.sessions.pin_attempts_left(), None);

    device.relogin(Presence::SetLockPin, |_| {}, set).await.unwrap();
    device.sessions.lock();
    let unlock = async |attempt| device.sessions.unlock_with_login(attempt).await;
    let refused = device.relogin(Presence::SetLockPin, |_| {}, unlock).await;
    assert!(matches!(refused, Err(SessionError::ProofRefused)), "{refused:?}");
    device.sessions.unlock_with_pin(&digits).unwrap();
}

/// AC-38: penghentian hanya dilepas orang yang hadir, dengan sesi yang baru dibenarkan ESAS.
#[tokio::test]
async fn the_stop_is_released_only_by_a_present_person_with_a_fresh_session() {
    let mut device = Device::signed_in().await;
    let release =
        |device: &Device, purpose| device.sessions.release_automation(&Confirmation::Os(proof(purpose)));
    assert!(matches!(release(&device, Presence::UnlockApp), Err(SessionError::ProofRefused)));
    let is_stopped = |device: &Device| device.registry().automation_stop().unwrap().0;
    assert!(is_stopped(&device));
    release(&device, Presence::ReleaseStop).unwrap();
    assert!(!is_stopped(&device));

    device.sessions.lock();
    assert!(is_stopped(&device), "kunci menghentikannya lagi");
    let locked = release(&device, Presence::ReleaseStop);
    assert!(matches!(locked, Err(SessionError::Refused(Refusal::Locked))), "{locked:?}");
    device.unlock();
    release(&device, Presence::ReleaseStop).unwrap();

    let before = device.registry().automation_stop().unwrap();
    device.restart();
    let after = device.registry().automation_stop().unwrap();
    assert!(after.0 && after.1 > before.1, "dimulai ulang berarti berhenti: {before:?} {after:?}");
    device.unlock();
    let offline = release(&device, Presence::ReleaseStop);
    assert!(matches!(offline, Err(SessionError::Refused(Refusal::NotFresh))), "{offline:?}");
}
