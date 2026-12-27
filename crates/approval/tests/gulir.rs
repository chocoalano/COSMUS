//! T107 dan T111: menggulir dan membuka percakapan selalu tertulis di langkah yang disetujui, dan lebih berat daripada hanya melihat. AC-18.

mod common;

use std::time::{Duration, Instant};

use common::{World, plan};
use cosmus_approval::{Action, Denied, Pane, Plan, PlanError, Spot, Way};
use cosmus_domain::automation::{ActionKey, Risk};

fn scroll(pane: Pane, way: Way, pages: u8) -> Action {
    Action::ScreenScroll { window: Some("Laporan".into()), pane, way, pages }
}

fn usual() -> Action {
    scroll(Pane::Middle, Way::Down, 4)
}

/// Aplikasinya menerima masukan, jadi izin melihat saja tidak cukup.
#[test]
fn scrolling_is_more_than_looking() {
    assert_eq!((usual().risk(), usual().key()), (Risk::UiWrite, ActionKey::ScreenScroll));
    assert!(!ActionKey::READING.contains(&ActionKey::ScreenScroll));
    assert!(ActionKey::PLANNABLE.contains(&ActionKey::ScreenScroll));

    let mut only_seen = World::of(usual());
    only_seen.case.grant.allowed = vec![ActionKey::Read, ActionKey::ScreenRead];
    assert!(only_seen.authorize().is_err(), "izin melihat bukan izin menggulir");
    let mut unasked = World::of(usual());
    unasked.case.step_approval = None;
    assert_eq!(unasked.authorize().unwrap_err(), Denied::ApprovalRequired);
    let mut uncontrolled = World::of(usual());
    uncontrolled.is_permitted = false;
    assert_eq!(uncontrolled.authorize().unwrap_err(), Denied::PermissionMissing);
    let mut unseen = World::of(usual());
    unseen.can_see_screen = false;
    assert_eq!(unseen.authorize().unwrap_err(), Denied::ScreenPermissionMissing);
    let mut secret = World::of(usual());
    secret.element.as_mut().unwrap().is_secret = true;
    assert_eq!(secret.authorize().unwrap_err(), Denied::SecretField);
}

#[test]
fn the_number_of_screens_is_limited() {
    let of = |pages| plan(&[scroll(Pane::Left, Way::Up, pages)]).check();
    for pages in [2, 10] {
        assert_eq!(of(pages), Ok(()), "{pages}");
    }
    for pages in [0, 1, 11, u8::MAX] {
        assert_eq!(of(pages), Err(PlanError::BadPages), "{pages}");
    }
    let vague =
        Action::ScreenScroll { window: Some("x".repeat(201)), pane: Pane::Left, way: Way::Up, pages: 2 };
    assert_eq!(plan(&[vague]).check(), Err(PlanError::VagueControl));
}

#[test]
fn every_part_of_a_scroll_changes_its_digest() {
    let anywhere = Action::ScreenScroll { window: None, pane: Pane::Middle, way: Way::Down, pages: 4 };
    let all = [
        plan(&[usual()]),
        plan(&[anywhere]),
        plan(&[scroll(Pane::Left, Way::Down, 4)]),
        plan(&[scroll(Pane::Right, Way::Down, 4)]),
        plan(&[scroll(Pane::Middle, Way::Up, 4)]),
        plan(&[scroll(Pane::Middle, Way::Down, 5)]),
        plan(&[Action::ScreenRead { window: Some("Laporan".into()) }]),
    ];
    for (index, one) in all.iter().enumerate() {
        assert_eq!(Plan::read(&one.to_json()), Ok(one.clone()));
        for other in &all[index + 1..] {
            assert_ne!(one.scope_digest(1), other.scope_digest(1), "{one:?} {other:?}");
        }
    }
}

/// Jendela yang berganti atau berubah ukuran sesudah ditanyakan butuh jawaban baru.
#[test]
fn a_window_that_changed_since_the_question_is_not_scrolled() {
    let asked = Spot { window: 7, size: (460, 380), at: (230, 190) };
    let with = |now: Option<Spot>| {
        let mut world = World::of(usual());
        world.asked_spot = Some(asked);
        world.element.as_mut().unwrap().spot = now;
        world.authorize().err()
    };
    assert_eq!(with(Some(asked)), None);
    assert_eq!(with(Some(Spot { window: 8, ..asked })), Some(Denied::TargetMoved));
    assert_eq!(with(Some(Spot { size: (460, 500), ..asked })), Some(Denied::TargetMoved));
    assert_eq!(with(None), Some(Denied::TargetMoved));
}

/// Tiap layar harus sempat dibaca, tetapi langkahnya tetap berakhir.
#[test]
fn more_screens_get_more_time_but_never_unlimited_time() {
    let lasts = |pages, seconds| {
        let now = Instant::now();
        let step = World::of(scroll(Pane::Middle, Way::Down, pages)).authorize().unwrap().start(now).unwrap();
        step.is_current_at(now + Duration::from_secs(seconds))
    };
    assert!(lasts(2, 15) && !lasts(2, 17));
    assert!(lasts(10, 39) && !lasts(10, 41));
}

fn tour(names: &[&str], pages: u8) -> Action {
    let names = names.iter().map(|name| (*name).to_owned()).collect();
    Action::ScreenTour { window: None, names, way: Way::Up, pages }
}

/// Tiap nama adalah satu klik, jadi kelasnya sama dengan klik lewat layar dan izinnya terpisah dari menggulir.
#[test]
fn opening_conversations_is_a_click() {
    let action = tour(&["Grup Keluarga", "Budi"], 5);
    assert_eq!((action.risk(), action.key()), (Risk::ExternalSend, ActionKey::ScreenTour));
    assert!(action.is_reading() && action.has_spot() && !ActionKey::READING.contains(&action.key()));
    assert!(World::of(action.clone()).authorize().is_ok());

    let mut may_scroll = World::of(action.clone());
    may_scroll.case.grant.allowed = vec![ActionKey::ScreenScroll, ActionKey::ScreenPress];
    assert!(may_scroll.authorize().is_err(), "izin menggulir bukan izin membuka percakapan");
    let mut unasked = World::of(action);
    unasked.case.step_approval = None;
    assert_eq!(unasked.authorize().unwrap_err(), Denied::ApprovalRequired);
}

#[test]
fn only_clear_and_distinct_names_can_be_opened() {
    let of = |names: &[&str], pages| plan(&[tour(names, pages)]).check();
    assert_eq!(of(&["Grup Keluarga", "Budi"], 1), Ok(()));
    let many: Vec<String> = (1..=11).map(|n| format!("Grup {n}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    assert_eq!(of(&many[..10], 5), Ok(()));
    for names in [&[][..], &many, &["Budi", "BUDI"], &["…"], &["Budi\u{200b}\u{200b}", "Budi"]] {
        assert_eq!(of(names, 5), Err(PlanError::BadNames), "{names:?}");
    }
    // Boleh tidaknya sebuah baris diklik baru diputuskan di layarnya, lewat `judge_row`.
    assert_eq!(of(&["Grup Order", "Transfer Gudang"], 5), Ok(()));
    for pages in [0, 6] {
        assert_eq!(of(&["Budi"], pages), Err(PlanError::BadPages), "{pages}");
    }
}

/// Menambah, mengganti, atau membalik nama membutuhkan persetujuan baru.
#[test]
fn every_name_is_part_of_what_was_approved() {
    let all = [
        plan(&[tour(&["Budi", "Citra"], 5)]),
        plan(&[tour(&["Budi"], 5)]),
        plan(&[tour(&["Budi", "Citra", "Dewi"], 5)]),
        plan(&[tour(&["Citra", "Budi"], 5)]),
        plan(&[tour(&["Budi", "Citra"], 4)]),
    ];
    for (index, one) in all.iter().enumerate() {
        assert_eq!(Plan::read(&one.to_json()), Ok(one.clone()));
        for other in &all[index + 1..] {
            assert_ne!(one.scope_digest(1), other.scope_digest(1), "{one:?} {other:?}");
        }
    }
}

#[test]
fn a_tour_ends_even_with_many_long_conversations() {
    let names: Vec<String> = (1..=10).map(|n| format!("Grup {n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let now = Instant::now();
    let step = World::of(tour(&names, 5)).authorize().unwrap().start(now).unwrap();
    assert!(step.is_current_at(now + Duration::from_secs(239)));
    assert!(!step.is_current_at(now + Duration::from_secs(241)));
    let two = World::of(tour(&names[..2], 1)).authorize().unwrap().start(now).unwrap();
    assert!(!two.is_current_at(now + Duration::from_secs(33)));
    // Yang disebut orangnya sendiri boleh dicari lebih jauh di daftarnya, dan tetap ada ujungnya.
    let one = World::of(tour(&names[..1], 1)).authorize().unwrap().start(now).unwrap();
    assert!(one.is_current_at(now + Duration::from_secs(55)));
    assert!(!one.is_current_at(now + Duration::from_secs(57)));
}
