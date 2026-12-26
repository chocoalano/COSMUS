//! Kebijakan sumber dan aturan triase. AC-19.

use cosmus_domain::inbox::{COOLDOWN_MAX_MS, Category, EFFECTS_PER_DAY, Hours, MatchEnd, SourceKey};
use cosmus_notifications::{Filter, Policy, RuleError, pace};

#[test]
fn a_filter_sees_only_category_and_hour() {
    let filter = Filter { categories: vec![Category::EventSoon], hours: Hours::Day };
    assert!(filter.admits(Category::EventSoon, 8) && filter.admits(Category::EventSoon, 16));
    assert!(!filter.admits(Category::EventSoon, 7) && !filter.admits(Category::EventSoon, 17));
    assert!(!filter.admits(Category::ReminderDue, 9));
    let night = Filter { hours: Hours::Outside, ..filter.clone() };
    assert!(night.admits(Category::EventSoon, 17) && night.admits(Category::EventSoon, 0));
    assert!(!night.admits(Category::EventSoon, 12));
    let any = Filter { hours: Hours::Any, ..filter };
    assert!((0..24).all(|hour| any.admits(Category::EventSoon, hour)));
}

#[test]
fn a_filter_must_fit_its_source() {
    let of = |categories: &[Category]| Filter { categories: categories.to_vec(), hours: Hours::Any };
    assert_eq!(of(&[Category::EventSoon]).check(SourceKey::Calendar), Ok(()));
    assert_eq!(of(&[]).check(SourceKey::Calendar), Err(RuleError::NoCategory));
    assert_eq!(of(&[Category::ReviewReady]).check(SourceKey::Calendar), Err(RuleError::WrongCategory));
    assert_eq!(
        of(&[Category::EventSoon, Category::EventSoon]).check(SourceKey::Calendar),
        Err(RuleError::WrongCategory)
    );
}

#[test]
fn stored_words_come_back_the_same() {
    let filter =
        Filter { categories: vec![Category::ReviewReady, Category::TaskFailed], hours: Hours::Outside };
    assert_eq!(Filter::read(&filter.to_json()), Ok(filter));
    let policy = Policy { categories: vec![Category::EventSoon], retention_days: 7, keeps_summary: true };
    assert_eq!(Policy::read(&policy.to_json()), Ok(policy));
    for damaged in [
        "",
        "{}",
        "[]",
        r#"{"categories":["semua"],"hours":"any"}"#,
        r#"{"categories":[],"hours":"kapan pun"}"#,
        r#"{"categories":[],"hours":"any","contains":"bayar"}"#,
    ] {
        assert_eq!(Filter::read(damaged), Err(RuleError::Unreadable), "{damaged}");
    }
    for damaged in [
        "{}",
        r#"{"categories":[],"retention_days":0,"allowed_fields":[],"command":"x"}"#,
        r#"{"categories":[],"retention_days":7,"allowed_fields":["body"]}"#,
    ] {
        assert_eq!(Policy::read(damaged), Err(RuleError::Unreadable), "{damaged}");
    }
}

#[test]
fn a_policy_has_limits() {
    let policy = Policy::of(SourceKey::Cosmus);
    assert_eq!(policy.retention_days, 30);
    assert_eq!(policy.categories, SourceKey::Cosmus.categories());
    assert_eq!(policy.check(SourceKey::Cosmus), Ok(()));
    for days in [0, 91] {
        let policy = Policy { retention_days: days, ..policy.clone() };
        assert_eq!(policy.check(SourceKey::Cosmus), Err(RuleError::Retention));
    }
    assert_eq!(policy.check(SourceKey::Calendar), Err(RuleError::WrongCategory));
    let nothing = Policy { categories: Vec::new(), ..policy };
    assert_eq!(nothing.check(SourceKey::Cosmus), Err(RuleError::NoCategory));
}

#[test]
fn a_rule_rests_between_two_drafts() {
    assert_eq!(pace(10_000, None, 0, 5_000), None);
    assert_eq!(pace(10_000, Some(5_001), 1, 5_000), Some(MatchEnd::Cooling));
    assert_eq!(pace(10_000, Some(5_000), 1, 5_000), None);
    assert_eq!(pace(10_000, Some(10_000), 1, 0), None);
    // Jam yang mundur tidak memperpanjang jeda tanpa batas, dan tidak menghapusnya.
    assert_eq!(pace(10_000, Some(12_000), 1, 5_000), Some(MatchEnd::Cooling));
    assert_eq!(pace(10_000, Some(10_000 + COOLDOWN_MAX_MS), 1, 5_000), None);
    assert_eq!(pace(10_000, None, EFFECTS_PER_DAY - 1, 0), None);
    assert_eq!(pace(10_000, None, EFFECTS_PER_DAY, 0), Some(MatchEnd::OverQuota));
}
