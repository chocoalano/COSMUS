//! Sepuluh agen yang bekerja, berkumpul, dan beristirahat menurut aturan. Posisi adalah fungsi waktu, jadi kantor
//! hanya perlu dibangunkan saat ada yang tiba, berangkat, atau ganti arah.

use std::{collections::VecDeque, sync::Arc, time::Duration};

use crate::layout::{Facing, Layout, Point, Stop, between, distance};

/// Piksel denah per detik.
const SPEED: f32 = 150.;
const STEP_MS: u64 = 150;
const AT_HOME_MS: [u64; 2] = [8_000, 22_000];
const VISITING_MS: [u64; 2] = [6_000, 14_000];
/// Semua tempat tujuan penuh.
const TRY_AGAIN_MS: [u64; 2] = [2_000, 4_000];
const REMEMBERED: usize = 14;
/// Ruang yang dikunjungi di sela pekerjaan.
const STOPS: [&str; 3] = ["coffee", "meeting", "hall"];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OfficeError {
    #[error("ruang {0} tidak ada di denah")]
    UnknownRoom(String),
    #[error("tempat di ruang {0} tidak cukup")]
    Full(String),
}

/// Kegiatan seorang agen. Angkanya indeks ruang di [`Layout::room`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Activity {
    At(usize),
    To(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Full,
    /// Agen tampak di tempat asalnya sampai ia tiba.
    Reduced,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AgentView {
    /// Letak kaki di denah.
    pub at: Point,
    pub facing: Facing,
    /// Pose melangkah, 0 sampai 3. `None` saat berdiri.
    pub step: Option<u8>,
    pub activity: Activity,
    /// Lama kegiatan ini berlangsung.
    pub since: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrival {
    pub agent: usize,
    pub room: usize,
    pub at: Duration,
}

/// Ruang dan nomor tempat di dalamnya.
type Place = (usize, usize);

#[derive(Debug)]
struct Trip {
    to: Place,
    route: VecDeque<Stop>,
    from: Point,
    left_ms: u64,
    facing: Facing,
}

#[derive(Debug)]
struct Agent {
    home: Place,
    place: Place,
    trip: Option<Trip>,
    /// `None` selama menunggu pintu.
    due_ms: Option<u64>,
    since_ms: u64,
    door: Option<usize>,
}

pub struct Office {
    layout: Arc<Layout>,
    agents: Vec<Agent>,
    now_ms: u64,
    random: Random,
    recent: VecDeque<Arrival>,
}

impl Office {
    /// `homes` adalah ID ruang tiap agen. Urutannya menjadi nomor agen.
    pub fn new(layout: Arc<Layout>, homes: &[&str], seed: u64) -> Result<Self, OfficeError> {
        let mut random = Random(seed);
        let mut agents: Vec<Agent> = Vec::new();
        for id in homes {
            let room = layout.room_named(id).ok_or_else(|| OfficeError::UnknownRoom((*id).into()))?;
            let place = (room, agents.iter().filter(|agent| agent.home.0 == room).count());
            if place.1 >= layout.room(room).spots.len() {
                return Err(OfficeError::Full((*id).into()));
            }
            // Berangkatnya disebar, sehingga kantor tidak bergerak serentak saat dibuka.
            let due_ms = Some(random.within([1_500, AT_HOME_MS[1]]));
            agents.push(Agent { home: place, place, trip: None, due_ms, since_ms: 0, door: None });
        }
        Ok(Self { layout, agents, now_ms: 0, random, recent: VecDeque::new() })
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    pub fn advance(&mut self, elapsed: Duration) {
        let until = self.now_ms + elapsed.as_millis() as u64;
        while let Some((due, agent)) = self.next_due().filter(|(due, _)| *due <= until) {
            self.now_ms = due;
            self.act(agent);
        }
        self.now_ms = until;
    }

    /// Lama sampai ada agen yang berangkat, tiba, atau ganti arah.
    pub fn next_change(&self) -> Duration {
        self.next_due().map_or(Duration::from_secs(60), |(due, _)| Duration::from_millis(due - self.now_ms))
    }

    pub fn is_anyone_walking(&self) -> bool {
        self.agents.iter().any(|agent| agent.trip.is_some() && agent.due_ms.is_some())
    }

    pub fn view(&self, agent: usize, motion: Motion) -> AgentView {
        let agent = &self.agents[agent];
        let since = Duration::from_millis(self.now_ms - agent.since_ms);
        let spot = &self.layout.room(agent.place.0).spots[agent.place.1];
        let Some(trip) = &agent.trip else {
            let activity = Activity::At(agent.place.0);
            return AgentView { at: spot.at, facing: spot.faces, step: None, activity, since };
        };
        let activity = Activity::To(trip.to.0);
        if motion == Motion::Reduced {
            return AgentView { at: spot.at, facing: spot.faces, step: None, activity, since };
        }
        let walked_ms = self.now_ms - trip.left_ms;
        let (at, step) = match (agent.due_ms, trip.route.front()) {
            (Some(due), Some(next)) => {
                let part = walked_ms as f32 / (due - trip.left_ms).max(1) as f32;
                (between(trip.from, next.at, part), Some((walked_ms / STEP_MS % 4) as u8))
            }
            _ => (trip.from, None),
        };
        AgentView { at, facing: trip.facing, step, activity, since }
    }

    /// Kedatangan terakhir, yang terbaru lebih dulu.
    pub fn recent(&self) -> impl Iterator<Item = &Arrival> {
        self.recent.iter()
    }

    pub fn is_waiting(&self, agent: usize) -> bool {
        self.agents[agent].due_ms.is_none()
    }

    /// Nomor pintu yang sedang dilewati agen.
    pub fn door_held_by(&self, agent: usize) -> Option<usize> {
        self.agents[agent].door
    }

    fn next_due(&self) -> Option<(u64, usize)> {
        self.agents.iter().enumerate().filter_map(|(index, agent)| Some((agent.due_ms?, index))).min()
    }

    fn act(&mut self, index: usize) {
        if self.agents[index].trip.is_none() {
            self.depart(index);
        } else {
            self.reach_next_stop(index);
        }
    }

    fn depart(&mut self, index: usize) {
        let agent = &self.agents[index];
        let to = if agent.place == agent.home { self.choose_stop(index) } else { Some(agent.home) };
        let layout = self.layout.clone();
        let spot = |(room, spot): Place| &layout.room(room).spots[spot];
        let from = spot(self.agents[index].place);
        let Some((to, route)) = to.and_then(|to| Some((to, layout.route(from, spot(to))?))) else {
            self.agents[index].due_ms = Some(self.now_ms + self.random.within(TRY_AGAIN_MS));
            return;
        };
        let agent = &mut self.agents[index];
        agent.trip =
            Some(Trip { to, route: route.into(), from: from.at, left_ms: self.now_ms, facing: from.faces });
        agent.since_ms = self.now_ms;
        self.head_on(index);
    }

    /// Tempat kosong di ruang lain. Rumah agen lain selalu dianggap terisi, sehingga setiap agen bisa pulang.
    fn choose_stop(&mut self, index: usize) -> Option<Place> {
        let home = self.agents[index].home.0;
        let rooms: Vec<usize> =
            STOPS.iter().filter_map(|id| self.layout.room_named(id)).filter(|room| *room != home).collect();
        let first = self.random.below(rooms.len().max(1));
        let is_taken = |place: Place| {
            self.agents.iter().any(|agent| {
                agent.home == place
                    || agent.place == place
                    || agent.trip.as_ref().is_some_and(|trip| trip.to == place)
            })
        };
        let in_turn = (0..rooms.len()).map(|step| rooms[(first + step) % rooms.len()]);
        let free = in_turn
            .map(|room| -> Vec<Place> {
                (0..self.layout.room(room).spots.len())
                    .map(|spot| (room, spot))
                    .filter(|place| !is_taken(*place))
                    .collect()
            })
            .find(|free| !free.is_empty())?;
        Some(free[self.random.below(free.len())])
    }

    fn reach_next_stop(&mut self, index: usize) {
        let agent = &mut self.agents[index];
        let trip = agent.trip.as_mut().expect("hanya agen yang berjalan sampai di titik berikutnya");
        let reached = trip.route.pop_front().expect("perjalanan berakhir di tempat tujuan");
        trip.from = reached.at;
        // Pintu dilepas setelah agen berada di titik sesudahnya.
        let released = if agent.door == reached.door { None } else { agent.door.take() };
        if trip.route.is_empty() {
            agent.place = trip.to;
            agent.trip = None;
            agent.since_ms = self.now_ms;
            let stay = if agent.place == agent.home { AT_HOME_MS } else { VISITING_MS };
            agent.due_ms = Some(self.now_ms + self.random.within(stay));
            let at = Duration::from_millis(self.now_ms);
            self.recent.push_front(Arrival { agent: index, room: self.agents[index].place.0, at });
            self.recent.truncate(REMEMBERED);
        } else {
            self.head_on(index);
        }
        if let Some(door) = released {
            self.open(door);
        }
    }

    /// Menuju titik berikutnya, atau menunggu bila titik itu pintu yang sedang dilewati agen lain.
    fn head_on(&mut self, index: usize) {
        let next = self.agents[index].trip.as_ref().and_then(|trip| trip.route.front().copied());
        let next = next.expect("perjalanan yang belum selesai punya titik berikutnya");
        let is_busy = next.door.is_some()
            && self.agents.iter().enumerate().any(|(other, agent)| other != index && agent.door == next.door);
        let now_ms = self.now_ms;
        let agent = &mut self.agents[index];
        let trip = agent.trip.as_mut().expect("baru saja diperiksa");
        trip.left_ms = now_ms;
        if is_busy {
            agent.due_ms = None;
            return;
        }
        agent.door = next.door.or(agent.door);
        let [dx, dy] = [next.at[0] - trip.from[0], next.at[1] - trip.from[1]];
        trip.facing = match (dx.abs() > dy.abs(), dx > 0., dy > 0.) {
            (true, true, _) => Facing::Right,
            (true, false, _) => Facing::Left,
            (false, _, true) => Facing::Down,
            (false, _, false) => Facing::Up,
        };
        let walk_ms = (distance(trip.from, next.at) / SPEED * 1_000.).ceil() as u64;
        agent.due_ms = Some(now_ms + walk_ms.max(1));
    }

    /// Mempersilakan yang paling lama menunggu di pintu ini.
    fn open(&mut self, door: usize) {
        let waits_here = |agent: &Agent| {
            agent.due_ms.is_none()
                && agent
                    .trip
                    .as_ref()
                    .is_some_and(|trip| trip.route.front().is_some_and(|next| next.door == Some(door)))
        };
        let first = self
            .agents
            .iter()
            .enumerate()
            .filter(|(_, agent)| waits_here(agent))
            .min_by_key(|(_, agent)| agent.trip.as_ref().map(|trip| trip.left_ms));
        if let Some((index, _)) = first {
            self.head_on(index);
        }
    }
}

/// SplitMix64. Cukup untuk memilih rutinitas, dan hasilnya sama di semua OS.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, count: usize) -> usize {
        (self.next() % count as u64) as usize
    }

    fn within(&mut self, [least, most]: [u64; 2]) -> u64 {
        least + self.next() % (most - least)
    }
}
