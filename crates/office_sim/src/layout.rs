//! Denah: penghalang, jalur, pintu, dan tempat berdiri. Satuannya piksel gambar denah, dan setiap titik adalah
//! letak kaki.

use std::collections::{BTreeMap, BinaryHeap, HashMap};

use serde::Deserialize;

/// Tebal pijakan kaki. Penghalang yang dasarnya di atas garis ini berada di belakang agen.
const FEET: f32 = 8.;
/// Jarak antar titik yang diperiksa di sepanjang jalur.
const SAMPLE: f32 = 2.;

pub type Point = [f32; 2];

#[derive(Debug, thiserror::Error)]
pub enum LayoutError {
    #[error("denah tidak terbaca: {0}")]
    Malformed(#[from] serde_json::Error),
    #[error("{0} tidak ada di denah")]
    Unknown(String),
    #[error("{obstacle} menghalangi {path}")]
    Blocked { obstacle: String, path: String },
    #[error("tidak ada jalan dari {from} ke {to}")]
    Unreachable { from: String, to: String },
    #[error("pintu {first} dan {second} bersebelahan")]
    AdjacentDoors { first: String, second: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Facing {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug)]
pub struct Room {
    pub id: String,
    pub name: String,
    pub spots: Vec<Spot>,
}

/// Tempat satu agen berdiri.
#[derive(Debug)]
pub struct Spot {
    pub at: Point,
    pub faces: Facing,
    /// Titik jalur terdekat.
    from: usize,
}

/// Satu titik di perjalanan, dan pintu yang ditempatinya.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stop {
    pub at: Point,
    pub door: Option<usize>,
}

#[derive(Debug)]
struct Obstacle {
    name: String,
    /// Kiri, atas, kanan, bawah.
    edges: [f32; 4],
}

#[derive(Debug)]
struct Node {
    name: String,
    at: Point,
    is_door: bool,
    to: Vec<usize>,
}

#[derive(Debug)]
pub struct Layout {
    size: Point,
    body: Point,
    obstacles: Vec<Obstacle>,
    nodes: Vec<Node>,
    rooms: Vec<Room>,
}

/// Bentuk berkasnya.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    size: Point,
    body: Point,
    obstacles: BTreeMap<String, [f32; 4]>,
    nodes: BTreeMap<String, Point>,
    doors: Vec<String>,
    paths: Vec<[String; 2]>,
    one_way: Vec<[String; 2]>,
    rooms: Vec<PlannedRoom>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlannedRoom {
    id: String,
    name: String,
    spots: Vec<PlannedSpot>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlannedSpot {
    at: Point,
    from: String,
    faces: Facing,
}

impl Layout {
    /// Membaca denah dan menolaknya bila ada jalur yang tidak bisa dilalui.
    pub fn parse(json: &str) -> Result<Self, LayoutError> {
        let plan: Plan = serde_json::from_str(json)?;
        let mut nodes: Vec<Node> = plan
            .nodes
            .into_iter()
            .map(|(name, at)| Node { name, at, is_door: false, to: Vec::new() })
            .collect();
        let index: HashMap<String, usize> =
            nodes.iter().enumerate().map(|(index, node)| (node.name.clone(), index)).collect();
        let find = |name: &String| index.get(name).copied().ok_or_else(|| LayoutError::Unknown(name.clone()));
        for door in &plan.doors {
            nodes[find(door)?].is_door = true;
        }
        for [a, b] in &plan.paths {
            let (a, b) = (find(a)?, find(b)?);
            nodes[a].to.push(b);
            nodes[b].to.push(a);
        }
        for [a, b] in &plan.one_way {
            nodes[find(a)?].to.push(find(b)?);
        }
        let mut rooms = Vec::new();
        for room in plan.rooms {
            let spots = room
                .spots
                .into_iter()
                .map(|spot| Ok(Spot { at: spot.at, faces: spot.faces, from: find(&spot.from)? }));
            let spots = spots.collect::<Result<_, LayoutError>>()?;
            rooms.push(Room { id: room.id, name: room.name, spots });
        }
        let obstacles = plan.obstacles.into_iter().map(|(name, edges)| Obstacle { name, edges }).collect();
        let layout = Self { size: plan.size, body: plan.body, obstacles, nodes, rooms };
        layout.check()?;
        Ok(layout)
    }

    pub fn size(&self) -> Point {
        self.size
    }

    /// Lebar dan tinggi badan agen.
    pub fn body(&self) -> Point {
        self.body
    }

    pub fn rooms(&self) -> impl Iterator<Item = &Room> {
        self.rooms.iter()
    }

    pub fn room(&self, index: usize) -> &Room {
        &self.rooms[index]
    }

    pub(crate) fn room_named(&self, id: &str) -> Option<usize> {
        self.rooms.iter().position(|room| room.id == id)
    }

    /// Penghalang yang ditembus agen, atau yang seharusnya menutupi agen, bila kakinya di titik ini.
    pub fn blocker(&self, [x, y]: Point) -> Option<&str> {
        let half = self.body[0] / 2.;
        self.obstacles
            .iter()
            .find(|obstacle| {
                let [left, top, right, bottom] = obstacle.edges;
                x + half > left && x - half < right && y > top && y - FEET < bottom
            })
            .map(|obstacle| obstacle.name.as_str())
    }

    /// Perjalanan terpendek antara dua tempat, tanpa tempat asalnya.
    pub(crate) fn route(&self, from: &Spot, to: &Spot) -> Option<Vec<Stop>> {
        let through = self.shortest(from.from, to.from)?.into_iter().map(|index| {
            let node = &self.nodes[index];
            Stop { at: node.at, door: node.is_door.then_some(index) }
        });
        Some(through.chain([Stop { at: to.at, door: None }]).collect())
    }

    fn shortest(&self, from: usize, to: usize) -> Option<Vec<usize>> {
        let mut best = vec![(u32::MAX, from); self.nodes.len()];
        let mut open = BinaryHeap::new();
        best[from] = (0, from);
        open.push((std::cmp::Reverse(0), from));
        while let Some((std::cmp::Reverse(cost), node)) = open.pop() {
            if node == to {
                let mut path = vec![to];
                while path[path.len() - 1] != from {
                    path.push(best[path[path.len() - 1]].1);
                }
                path.reverse();
                return Some(path);
            }
            for &next in &self.nodes[node].to {
                let total = cost + distance(self.nodes[node].at, self.nodes[next].at).ceil() as u32;
                if total < best[next].0 {
                    best[next] = (total, node);
                    open.push((std::cmp::Reverse(total), next));
                }
            }
        }
        None
    }

    fn check(&self) -> Result<(), LayoutError> {
        for node in &self.nodes {
            for &next in &node.to {
                let next = &self.nodes[next];
                if node.is_door && next.is_door {
                    return Err(LayoutError::AdjacentDoors {
                        first: node.name.clone(),
                        second: next.name.clone(),
                    });
                }
                self.check_line(node.at, next.at, || format!("{} – {}", node.name, next.name))?;
            }
        }
        let spots = || self.rooms.iter().flat_map(|room| room.spots.iter().map(move |spot| (room, spot)));
        for (room, spot) in spots() {
            let from = self.nodes[spot.from].at;
            self.check_line(from, spot.at, || format!("tempat {:?} di {}", spot.at, room.name))?;
        }
        for (from_room, from) in spots() {
            for (to_room, to) in spots() {
                if self.shortest(from.from, to.from).is_none() {
                    return Err(LayoutError::Unreachable {
                        from: from_room.name.clone(),
                        to: to_room.name.clone(),
                    });
                }
            }
        }
        Ok(())
    }

    fn check_line(&self, from: Point, to: Point, path: impl Fn() -> String) -> Result<(), LayoutError> {
        let samples = (distance(from, to) / SAMPLE).ceil().max(1.) as u32;
        for sample in 0..=samples {
            let at = between(from, to, sample as f32 / samples as f32);
            if let Some(obstacle) = self.blocker(at) {
                return Err(LayoutError::Blocked { obstacle: obstacle.into(), path: path() });
            }
        }
        Ok(())
    }
}

pub(crate) fn distance(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

pub(crate) fn between(a: Point, b: Point, part: f32) -> Point {
    [a[0] + (b[0] - a[0]) * part, a[1] + (b[1] - a[1]) * part]
}
