//! Aturan waktu sesi dari docs/08-sso-integration.md. AC-28.

use cosmus_domain::{Lapse, SessionState, Verification, new_id, principal_id, slug};

const DAY: i64 = 86_400_000;
const T0: i64 = 1_800_000_000_000;

#[test]
fn the_grace_period_ends_after_exactly_seven_days() {
    let v = Verification::at(T0);
    assert_eq!(v.lapse(T0, T0), None);
    assert_eq!(v.lapse(T0 + 7 * DAY - 1, T0 + 7 * DAY - 1), None);
    assert_eq!(v.lapse(T0 + 7 * DAY, T0 + 7 * DAY), Some(Lapse::Grace));
}

/// Jam mundur tidak memperpanjang masa tenggang. Koreksi kecil sampai 5 menit masih wajar.
#[test]
fn a_clock_turned_back_more_than_five_minutes_ends_the_grace_period() {
    let v = Verification::at(T0).seen(T0 + 3 * DAY);
    let high = T0 + 3 * DAY;
    assert_eq!(v.lapse(high - 300_000, high), None);
    assert_eq!(v.lapse(high - 300_001, high), Some(Lapse::ClockRollback));
    assert_eq!(v.lapse(T0, T0), Some(Lapse::ClockRollback));
}

/// Jam yang dimundurkan sedikit demi sedikit selama proses hidup tetap dihitung dari jam monotonik.
#[test]
fn the_elapsed_time_counts_even_when_the_wall_clock_stands_still() {
    let v = Verification::at(T0);
    assert_eq!(v.lapse(T0, T0 + 7 * DAY), Some(Lapse::Grace));
}

#[test]
fn the_highest_clock_ever_seen_never_goes_down() {
    let v = Verification::at(T0).seen(T0 + DAY).seen(T0 + 1);
    assert_eq!(v.clock_high_water_ms, T0 + DAY);
    assert_eq!(v.last_verified_at_ms, T0);
}

#[test]
fn an_account_has_the_same_id_on_every_device() {
    let id = principal_id("https://esas.contoh", "akun-1");
    assert_eq!(id, principal_id("https://esas.contoh", "akun-1"));
    // Nilai tetap: mengubah namespace akan memisahkan semua akun dari datanya.
    assert_eq!(id, "1a07e131-0609-5ff1-b1ac-e787e3e7c05a");
    assert_ne!(id, principal_id("https://esas.contoh", "akun-2"));
    assert_ne!(id, principal_id("https://lain.contoh", "akun-1"));
}

#[test]
fn new_ids_are_unique_and_ordered_by_time() {
    let ids: Vec<String> = (0..100).map(|_| new_id()).collect();
    assert!(ids.is_sorted() && ids.windows(2).all(|w| w[0] != w[1]));
    assert!(ids.iter().all(|id| id.len() == 36 && id.as_bytes()[14] == b'7'));
}

#[test]
fn a_state_survives_storage() {
    for state in [
        SessionState::Online,
        SessionState::OfflineGrace,
        SessionState::Expired,
        SessionState::Revoked,
        SessionState::SignedOut,
    ] {
        assert_eq!(SessionState::parse(state.as_str()), Some(state));
        assert_eq!(state.is_live(), matches!(state, SessionState::Online | SessionState::OfflineGrace));
    }
    assert_eq!(SessionState::parse("ONLINE"), None);
}

#[test]
fn a_slug_uses_only_safe_characters() {
    for (title, expected) in [
        ("PT Sinergi Abadi", "pt-sinergi-abadi"),
        ("  Ruang -- Kerja!! ", "ruang-kerja"),
        ("../../etc", "etc"),
        ("日本", "ruang-kerja"),
        ("", "ruang-kerja"),
    ] {
        assert_eq!(slug(title), expected, "{title:?}");
    }
    assert!(slug(&"a b ".repeat(100)).len() <= 48);
}
