//! Waktu jadwal: zona waktu, pergantian jam, dan yang terlewat.

use cosmus_domain::schedule::{Due, Repeat, Timing};

/// Milidetik dari waktu UTC, misalnya `2026-12-27T02:00:00Z`.
fn utc(text: &str) -> i64 {
    text.parse::<jiff::Timestamp>().unwrap().as_millisecond()
}

fn timing(text: &str) -> Timing {
    Timing::parse(text).unwrap_or_else(|| panic!("{text}"))
}

fn next(text: &str, after: &str) -> Option<i64> {
    timing(text).next_after(utc(after))
}

#[test]
fn each_kind_finds_its_next_moment_in_its_own_zone() {
    for (rule, after, expected) in [
        ("once 2026-12-27 09:00 Asia/Jakarta", "2026-12-26T10:00:00Z", Some("2026-12-27T02:00:00Z")),
        ("once 2026-12-27 09:00 Asia/Jakarta", "2026-12-27T02:00:00Z", None),
        ("daily 09:00 Asia/Jakarta", "2026-12-27T01:59:59Z", Some("2026-12-27T02:00:00Z")),
        ("daily 09:00 Asia/Jakarta", "2026-12-27T02:00:00Z", Some("2026-12-28T02:00:00Z")),
        // Pukul 06.00 di Jakarta masih hari sebelumnya menurut UTC.
        ("daily 06:00 Asia/Jakarta", "2026-12-26T22:30:00Z", Some("2026-12-26T23:00:00Z")),
        // 2026-12-28 hari Senin.
        ("weekly 1,3 09:00 Asia/Jakarta", "2026-12-26T00:00:00Z", Some("2026-12-28T02:00:00Z")),
        ("weekly 1,3 09:00 Asia/Jakarta", "2026-12-28T02:00:00Z", Some("2026-12-30T02:00:00Z")),
        ("weekly 7 23:30 Asia/Tokyo", "2026-12-26T00:00:00Z", Some("2026-12-27T14:30:00Z")),
        ("monthly 15 09:00 Asia/Jakarta", "2026-12-26T00:00:00Z", Some("2027-01-15T02:00:00Z")),
        // Bulan yang lebih pendek memakai hari terakhirnya.
        ("monthly 31 09:00 Asia/Jakarta", "2027-02-01T00:00:00Z", Some("2027-02-28T02:00:00Z")),
        ("monthly 31 09:00 Asia/Jakarta", "2028-02-01T00:00:00Z", Some("2028-02-29T02:00:00Z")),
    ] {
        assert_eq!(next(rule, after), expected.map(utc), "{rule} sesudah {after}");
    }
}

/// Jam yang dilompati tetap terjadi satu kali, dan jam yang berulang tidak terjadi dua kali.
#[test]
fn a_clock_change_neither_drops_nor_doubles_a_moment() {
    // New York melompati 02.00 sampai 03.00 pada 14 Maret 2027, dan mengulang 01.00 sampai 02.00 pada 7 November 2027.
    let skipped = timing("daily 02:30 America/New_York");
    let on_the_day = skipped.next_after(utc("2027-03-14T05:00:00Z")).unwrap();
    assert_eq!(on_the_day, utc("2027-03-14T07:30:00Z"));
    assert_eq!(skipped.next_after(on_the_day), Some(utc("2027-03-15T06:30:00Z")));
    let repeated = timing("daily 01:30 America/New_York");
    let first = repeated.next_after(utc("2027-11-07T04:00:00Z")).unwrap();
    assert_eq!(first, utc("2027-11-07T05:30:00Z"));
    assert_eq!(repeated.next_after(first), Some(utc("2027-11-08T06:30:00Z")));
}

/// Perangkat yang tidur atau mati lama hanya mengejar yang terakhir.
#[test]
fn what_was_slept_through_collapses_into_the_last_one() {
    let daily = timing("daily 09:00 Asia/Jakarta");
    let first = utc("2026-12-20T02:00:00Z");
    assert_eq!(
        daily.due(first, utc("2026-12-26T10:00:00Z")),
        Due { at_ms: utc("2026-12-26T02:00:00Z"), earlier: 6, next_ms: Some(utc("2026-12-27T02:00:00Z")) }
    );
    assert_eq!(
        daily.due(first, first),
        Due { at_ms: first, earlier: 0, next_ms: Some(utc("2026-12-21T02:00:00Z")) }
    );
    let once = timing("once 2026-12-20 09:00 Asia/Jakarta");
    assert_eq!(once.due(first, utc("2027-01-01T00:00:00Z")), Due { at_ms: first, earlier: 0, next_ms: None });
}

#[test]
fn a_rule_reads_back_as_written_and_nothing_else_is_accepted() {
    for rule in [
        "once 2026-12-27 09:00 Asia/Jakarta",
        "daily 00:00 UTC",
        "weekly 1,2,3,4,5 23:59 Asia/Jakarta",
        "monthly 31 07:05 Asia/Makassar",
    ] {
        assert_eq!(timing(rule).to_string(), rule);
    }
    for bad in [
        "",
        "daily",
        "daily 9:00 Asia/Jakarta",
        "daily 24:00 Asia/Jakarta",
        "daily 09:60 Asia/Jakarta",
        "daily 09:00",
        "daily 09:00 Asia/Atlantis",
        "daily 09:00 asia/jakarta",
        "daily 09:00 Asia/Jakarta ",
        "daily  09:00 Asia/Jakarta",
        "hourly 09:00 Asia/Jakarta",
        "once 2026-02-30 09:00 Asia/Jakarta",
        "once 27-12-2026 09:00 Asia/Jakarta",
        "weekly  09:00 Asia/Jakarta",
        "weekly 0 09:00 Asia/Jakarta",
        "weekly 8 09:00 Asia/Jakarta",
        "weekly 3,1 09:00 Asia/Jakarta",
        "weekly 1,1 09:00 Asia/Jakarta",
        "monthly 0 09:00 Asia/Jakarta",
        "monthly 32 09:00 Asia/Jakarta",
        "daily 09:00 ../../etc/passwd",
    ] {
        assert!(Timing::parse(bad).is_none(), "{bad:?}");
    }
    assert_eq!(timing("weekly 1,3 09:00 UTC").repeat(), &Repeat::Weekly(vec![1, 3]));
    assert_eq!(timing("weekly 1,3 09:05 UTC").clock(), "09:05");
}

#[test]
fn the_zone_of_this_device_is_usable() {
    let zone = cosmus_domain::schedule::local_zone();
    assert!(Timing::parse(&format!("daily 09:00 {zone}")).is_some(), "{zone}");
}
