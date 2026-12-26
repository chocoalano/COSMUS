//! Denah asli: semua jalur dapat dilalui, dan denah yang cacat ditolak. AC-02.

use cosmus_office_sim::{Layout, LayoutError};
use serde_json::{Value, json};

const STUDIO: &str = include_str!("../../../assets/office/studio.json");

fn changed(change: impl FnOnce(&mut Value)) -> Result<Layout, LayoutError> {
    let mut plan: Value = serde_json::from_str(STUDIO).unwrap();
    change(&mut plan);
    Layout::parse(&plan.to_string())
}

#[test]
fn the_studio_has_room_for_everyone_and_every_spot_is_reachable() {
    let layout = Layout::parse(STUDIO).unwrap();
    let rooms: Vec<_> = layout.rooms().map(|room| (room.id.as_str(), room.spots.len())).collect();
    assert_eq!(rooms, [("planner", 3), ("coder", 6), ("qa", 4), ("meeting", 6), ("coffee", 6), ("hall", 5)]);
    assert_eq!(layout.size(), [1672., 941.]);
}

/// Rumah agen diambil dari urutan tempat di ruangnya. Pada denah terkecil, lebar 480 piksel, satu karakter selebar 70
/// piksel denah.
#[test]
fn colleagues_do_not_stand_on_top_of_each_other() {
    let layout = Layout::parse(STUDIO).unwrap();
    for room in layout.rooms() {
        let [first, second] = [room.spots[0].at, room.spots[1].at];
        let is_apart = (first[0] - second[0]).abs() >= 70. || (first[1] - second[1]).abs() >= 110.;
        assert!(is_apart, "{}: {first:?} dan {second:?}", room.id);
    }
}

/// Kursi yang digeser ke tengah jalan harus ketahuan, juga bila hanya menyentuh sebagian badan.
#[test]
fn furniture_in_the_way_is_refused() {
    for (what, at) in [
        ("di pintu", [250, 430, 280, 445]),
        ("di koridor", [640, 520, 660, 550]),
        ("menyentuh bahu", [283, 300, 300, 420]),
        ("di tempat berdiri", [300, 230, 330, 260]),
        ("menutupi badan dari depan", [820, 370, 850, 460]),
    ] {
        let found = changed(|plan| plan["obstacles"]["penghalang"] = json!(at));
        assert!(matches!(found, Err(LayoutError::Blocked { .. })), "{what}: {found:?}");
    }
}

#[test]
fn a_plan_that_strands_an_agent_is_refused() {
    let lost = changed(|plan| {
        plan["paths"].as_array_mut().unwrap().retain(|path| *path != json!(["qa pintu", "barat qa"]));
    });
    assert!(matches!(lost, Err(LayoutError::Unreachable { .. })), "{lost:?}");
    // Bisa keluar, tetapi tidak bisa kembali.
    let trapped = changed(|plan| {
        plan["paths"].as_array_mut().unwrap().retain(|path| *path != json!(["qa pintu", "barat qa"]));
        plan["one_way"].as_array_mut().unwrap().push(json!(["qa pintu", "barat qa"]));
    });
    assert!(matches!(trapped, Err(LayoutError::Unreachable { .. })), "{trapped:?}");
}

#[test]
fn a_plan_that_names_something_unknown_is_refused() {
    let door = changed(|plan| plan["doors"][0] = json!("tidak ada"));
    assert!(matches!(door, Err(LayoutError::Unknown(name)) if name == "tidak ada"));
    let path = changed(|plan| plan["paths"][0][1] = json!("tidak ada"));
    assert!(matches!(path, Err(LayoutError::Unknown(_))));
    let spot = changed(|plan| plan["rooms"][0]["spots"][0]["from"] = json!("tidak ada"));
    assert!(matches!(spot, Err(LayoutError::Unknown(_))));
    assert!(matches!(Layout::parse("{"), Err(LayoutError::Malformed(_))));
}

/// Agen yang memegang satu pintu sambil menunggu pintu lain bisa saling mengunci selamanya.
#[test]
fn two_doors_in_a_row_are_refused() {
    let found = changed(|plan| plan["doors"].as_array_mut().unwrap().push(json!("barat planner")));
    assert!(matches!(found, Err(LayoutError::AdjacentDoors { .. })), "{found:?}");
}
