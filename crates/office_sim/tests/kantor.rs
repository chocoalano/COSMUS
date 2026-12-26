//! Rutinitas sepuluh agen. AC-02, AC-03.

use std::{collections::HashSet, sync::Arc, time::Duration};

use cosmus_office_sim::{Activity, Facing, Layout, Motion, Office, OfficeError};
use proptest::prelude::*;

const STUDIO: &str = include_str!("../../../assets/office/studio.json");
const HOMES: [&str; 10] =
    ["planner", "planner", "coder", "coder", "qa", "qa", "meeting", "meeting", "hall", "coffee"];
const FRAME: Duration = Duration::from_millis(33);

fn office(seed: u64) -> Office {
    Office::new(Arc::new(Layout::parse(STUDIO).unwrap()), &HOMES, seed).unwrap()
}

fn everyone(office: &Office) -> Vec<cosmus_office_sim::AgentView> {
    (0..HOMES.len()).map(|agent| office.view(agent, Motion::Full)).collect()
}

/// Kotak badan yang menyentuh penghalang yang dasarnya lebih rendah berarti agen menembus atau tertutup.
fn assert_clear(office: &Office, agent: usize, at: [f32; 2]) {
    if let Some(name) = office.layout().blocker(at) {
        panic!("agen {agent} menembus {name} di {at:?}");
    }
}

#[test]
fn ten_agents_live_their_day_without_crossing_furniture() {
    let mut office = office(7);
    let mut rooms = vec![HashSet::new(); HOMES.len()];
    let mut walked = [0_f32; 10];
    let mut last = everyone(&office);
    for _ in 0..(600_000 / 33) {
        office.advance(FRAME);
        let now = everyone(&office);
        for (agent, view) in now.iter().enumerate() {
            assert_clear(&office, agent, view.at);
            let step = (view.at[0] - last[agent].at[0]).hypot(view.at[1] - last[agent].at[1]);
            assert!(step < 8., "agen {agent} melompat {step} piksel dalam satu frame");
            walked[agent] += step;
            if let Activity::At(room) = view.activity {
                rooms[agent].insert(room);
            }
        }
        last = now;
    }
    for agent in 0..HOMES.len() {
        assert!(walked[agent] > 2_000., "agen {agent} hampir tidak bergerak: {}", walked[agent]);
        assert!(rooms[agent].len() >= 3, "agen {agent} hanya di {:?}", rooms[agent]);
    }
}

/// Satu jam: tidak ada dua agen di tempat yang sama, satu pintu dilewati satu agen, dan tidak ada yang macet.
#[test]
fn nobody_shares_a_spot_or_a_door_or_gets_stuck() {
    for seed in [1, 2, 3] {
        let mut office = office(seed);
        let mut since = [0_u32; 10];
        let mut last = everyone(&office);
        for second in 0..3_600 {
            for _ in 0..4 {
                office.advance(Duration::from_millis(250));
                let resting: Vec<_> = everyone(&office)
                    .into_iter()
                    .filter(|view| matches!(view.activity, Activity::At(_)))
                    .map(|view| view.at.map(f32::to_bits))
                    .collect();
                assert_eq!(resting.len(), resting.iter().collect::<HashSet<_>>().len(), "detik {second}");
                let doors: Vec<_> = (0..10).filter_map(|agent| office.door_held_by(agent)).collect();
                assert_eq!(doors.len(), doors.iter().collect::<HashSet<_>>().len(), "detik {second}");
            }
            let now = everyone(&office);
            for agent in 0..10 {
                since[agent] = if now[agent].activity == last[agent].activity { since[agent] + 1 } else { 0 };
                assert!(since[agent] < 90, "agen {agent} macet pada detik {second}: {:?}", now[agent]);
            }
            last = now;
        }
    }
}

#[test]
fn an_agent_waits_its_turn_at_a_door() {
    let mut office = office(3);
    let mut waits = 0;
    for _ in 0..(3_600_000 / 100) {
        office.advance(Duration::from_millis(100));
        waits += (0..10).filter(|agent| office.is_waiting(*agent)).count();
    }
    assert!(waits > 0, "dalam satu jam tidak ada pintu yang diperebutkan, jadi aturannya tidak teruji");
}

/// Yang tampil ditentukan oleh waktu, bukan oleh seberapa sering layar digambar.
#[test]
fn the_same_seed_gives_the_same_day_at_any_frame_rate() {
    let (mut smooth, mut coarse, mut other) = (office(42), office(42), office(43));
    for _ in 0..1_200 {
        for _ in 0..10 {
            smooth.advance(Duration::from_millis(50));
        }
        coarse.advance(Duration::from_millis(500));
        other.advance(Duration::from_millis(500));
        assert_eq!(everyone(&smooth), everyone(&coarse));
    }
    assert_ne!(everyone(&coarse), everyone(&other));
}

#[test]
fn time_that_does_not_pass_changes_nothing() {
    let mut office = office(5);
    office.advance(Duration::from_secs(40));
    let before = everyone(&office);
    office.advance(Duration::ZERO);
    assert_eq!(everyone(&office), before);
}

/// `next_change` dipakai untuk tidur. Tidak boleh ada kegiatan yang berubah sebelum waktunya.
#[test]
fn nothing_happens_before_the_announced_moment() {
    let mut office = office(11);
    for _ in 0..2_000 {
        let wait = office.next_change();
        assert!(wait > Duration::ZERO);
        let before: Vec<_> = everyone(&office).into_iter().map(|view| view.activity).collect();
        office.advance(wait - Duration::from_millis(1));
        let after: Vec<_> = everyone(&office).into_iter().map(|view| view.activity).collect();
        assert_eq!(before, after);
        office.advance(Duration::from_millis(1));
    }
}

/// Tanpa animasi, agen tetap di tempatnya sampai tiba. Kegiatannya tetap terbaca.
#[test]
fn reduced_motion_never_shows_an_agent_between_spots() {
    let mut office = office(9);
    let spots: HashSet<_> = office
        .layout()
        .rooms()
        .flat_map(|room| room.spots.iter().map(|spot| spot.at.map(f32::to_bits)))
        .collect();
    let mut travelled = 0;
    for _ in 0..3_000 {
        office.advance(Duration::from_millis(200));
        for agent in 0..10 {
            let view = office.view(agent, Motion::Reduced);
            assert!(spots.contains(&view.at.map(f32::to_bits)));
            assert_eq!(view.step, None);
            assert_eq!(view.activity, office.view(agent, Motion::Full).activity);
            travelled += usize::from(matches!(view.activity, Activity::To(_)));
        }
    }
    assert!(travelled > 0);
}

#[test]
fn a_walking_agent_faces_where_it_goes() {
    let mut office = office(1);
    let mut seen = HashSet::new();
    let mut last = everyone(&office);
    for _ in 0..10_000 {
        office.advance(FRAME);
        let now = everyone(&office);
        for (before, view) in last.iter().zip(&now) {
            let (dx, dy) = (view.at[0] - before.at[0], view.at[1] - before.at[1]);
            // Hanya langkah lurus yang seluruhnya berada di satu ruas.
            if before.facing != view.facing || view.step.is_none() || before.step.is_none() || dx * dy != 0. {
                continue;
            }
            let expected = match (dx, dy) {
                (dx, _) if dx > 0. => Facing::Right,
                (dx, _) if dx < 0. => Facing::Left,
                (_, dy) if dy > 0. => Facing::Down,
                (_, dy) if dy < 0. => Facing::Up,
                _ => continue,
            };
            assert_eq!(view.facing, expected);
            seen.insert(view.facing);
        }
        last = now;
    }
    assert_eq!(seen.len(), 4);
}

#[test]
fn arrivals_are_told_newest_first_and_forgotten_in_time() {
    let mut office = office(2);
    office.advance(Duration::from_secs(1_200));
    let events: Vec<_> = office.recent().collect();
    assert_eq!(events.len(), 14);
    assert!(events.windows(2).all(|pair| pair[0].at >= pair[1].at));
}

#[test]
fn a_crew_that_does_not_fit_is_refused() {
    let layout = Arc::new(Layout::parse(STUDIO).unwrap());
    let unknown = Office::new(layout.clone(), &["gudang"], 1);
    assert!(matches!(unknown, Err(OfficeError::UnknownRoom(room)) if room == "gudang"));
    let crowded = Office::new(layout.clone(), &["qa"; 5], 1);
    assert!(matches!(crowded, Err(OfficeError::Full(room)) if room == "qa"));
    assert!(Office::new(layout, &[], 1).unwrap().next_change() > Duration::ZERO);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, failure_persistence: None, ..ProptestConfig::default() })]

    /// Benih dan jeda apa pun tidak membawa agen keluar dari jalur.
    #[test]
    fn any_seed_and_any_pace_stays_on_the_paths(seed: u64, steps in prop::collection::vec(0_u64..40_000, 1..60)) {
        let mut office = office(seed);
        for step in steps {
            office.advance(Duration::from_millis(step));
            for agent in 0..10 {
                assert_clear(&office, agent, office.view(agent, Motion::Full).at);
            }
        }
    }
}
