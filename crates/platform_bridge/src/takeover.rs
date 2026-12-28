//! Membedakan masukan orangnya dari masukan COSMUS sendiri. OS hanya memberi jumlah kejadian perangkat, tanpa tombol
//! atau posisinya, dan jumlah itu bisa ikut memuat yang dikirim COSMUS.

use std::time::{Duration, Instant};

/// OS mencatat masukan sedikit sesudah dikirim. Sesudah ini, yang dikirim COSMUS sudah tercatat atau memang tidak dihitung.
const ECHO: Duration = Duration::from_millis(500);
/// Meja yang bergetar juga menggeser penunjuk. Lebih dari ini berarti ada tangan di sana.
const JITTER: u32 = 4;
/// Geseran kecil yang berjauhan waktunya tidak dijumlahkan.
const APART: Duration = Duration::from_secs(1);

/// Jumlah kejadian perangkat menurut jenisnya.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Count {
    pub presses: u32,
    pub keys: u32,
    pub turns: u32,
    pub moves: u32,
}

impl Count {
    pub const CLICK: Self = Self { presses: 1, keys: 0, turns: 0, moves: 1 };
    pub const TURN: Self = Self { presses: 0, keys: 0, turns: 1, moves: 0 };
    pub const MOVE: Self = Self { presses: 0, keys: 0, turns: 0, moves: 1 };

    fn each(self, other: Self, of: impl Fn(u32, u32) -> u32) -> Self {
        Self {
            presses: of(self.presses, other.presses),
            keys: of(self.keys, other.keys),
            turns: of(self.turns, other.turns),
            moves: of(self.moves, other.moves),
        }
    }
}

/// Satu langkah yang memakai mouse atau papan ketik.
#[derive(Debug)]
pub struct Watch {
    seen: Count,
    /// Yang dikirim COSMUS dan mungkin belum tercatat.
    owed: Count,
    sent: Option<Instant>,
    /// Geseran kecil yang belum cukup untuk disebut tangan.
    stray: (u32, Option<Instant>),
    is_touched: bool,
}

impl Watch {
    pub const fn since(seen: Count) -> Self {
        let owed = Count { presses: 0, keys: 0, turns: 0, moves: 0 };
        Self { seen, owed, sent: None, stray: (0, None), is_touched: false }
    }

    /// Dipanggil tepat sebelum COSMUS mengirim kejadian yang ikut dihitung OS. Yang tidak dihitung tidak boleh dicatat di
    /// sini, karena jatahnya lalu menutupi masukan orangnya.
    pub fn owe(&mut self, own: Count, now: Instant) {
        self.owed = self.owed.each(own, u32::saturating_add);
        self.sent = Some(now);
    }

    /// Orangnya memakai perangkat sejak pengawasan ini dimulai. Sekali benar, tetap benar.
    pub fn is_touched(&mut self, count: Count, now: Instant) -> bool {
        let fresh = count.each(self.seen, u32::wrapping_sub);
        let theirs = fresh.each(self.owed, u32::saturating_sub);
        self.owed = self.owed.each(fresh, u32::saturating_sub);
        if self.sent.is_none_or(|sent| now.duration_since(sent) > ECHO) {
            self.owed = Count::default();
        }
        self.seen = count;
        if theirs.moves > 0 {
            let (before, last) = self.stray;
            let is_near = last.is_some_and(|last| now.duration_since(last) < APART);
            self.stray = (theirs.moves.saturating_add(if is_near { before } else { 0 }), Some(now));
            self.is_touched |= self.stray.0 > JITTER;
        }
        self.is_touched |= (theirs.presses, theirs.keys, theirs.turns) != (0, 0, 0);
        self.is_touched
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn count(presses: u32, keys: u32, turns: u32, moves: u32) -> Count {
        Count { presses, keys, turns, moves }
    }

    /// Kejadian COSMUS tercatat, terlambat tercatat, atau tidak dihitung sama sekali. Ketiganya bukan orangnya.
    #[test]
    fn what_cosmus_sends_is_not_a_person() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut watch = Watch::since(count(7, 7, 7, 7));
        watch.owe(Count::CLICK, at(0));
        assert!(!watch.is_touched(count(7, 7, 7, 7), at(10)), "belum tercatat");
        assert!(!watch.is_touched(count(8, 7, 7, 8), at(40)), "baru tercatat");
        for turn in 1..=20 {
            watch.owe(Count::MOVE, at(turn * 60));
            watch.owe(Count::TURN, at(turn * 60 + 30));
            let turned = u32::try_from(turn).unwrap();
            assert!(!watch.is_touched(count(8, 7, 7 + turned, 8 + turned), at(turn * 60 + 59)));
        }
    }

    #[test]
    fn one_key_click_or_turn_of_the_wheel_is_a_person() {
        let now = Instant::now();
        for touched in [count(1, 0, 0, 0), count(0, 1, 0, 0), count(0, 0, 1, 0)] {
            let mut watch = Watch::since(Count::default());
            assert!(!watch.is_touched(Count::default(), now));
            assert!(watch.is_touched(touched, now), "{touched:?}");
            assert!(watch.is_touched(touched, now), "tetap berlaku sampai langkahnya berakhir");
        }
        // Satu klik lebih dari yang dikirim COSMUS.
        let mut watch = Watch::since(Count::default());
        watch.owe(Count::CLICK, now);
        assert!(watch.is_touched(count(2, 0, 0, 1), now));
    }

    /// Klik yang tidak pernah dihitung OS tidak menjadi jatah untuk klik orangnya nanti.
    #[test]
    fn an_uncounted_event_does_not_hide_a_person_later() {
        let start = Instant::now();
        let later = start + ECHO + Duration::from_millis(1);
        let mut watch = Watch::since(Count::default());
        watch.owe(Count::CLICK, start);
        assert!(!watch.is_touched(Count::default(), later));
        assert!(watch.is_touched(count(1, 0, 0, 0), later));
    }

    #[test]
    fn a_shaken_desk_is_not_a_hand_on_the_mouse() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut watch = Watch::since(Count::default());
        for shake in 1..=30 {
            assert!(!watch.is_touched(count(0, 0, 0, shake * 2), at(u64::from(shake) * 2_000)));
        }
        let mut watch = Watch::since(Count::default());
        let moved = (1..=5).map(|step| watch.is_touched(count(0, 0, 0, step * 2), at(u64::from(step) * 30)));
        assert_eq!(moved.collect::<Vec<_>>(), [false, false, true, true, true]);
    }

    #[test]
    fn a_counter_that_starts_over_is_not_a_person() {
        let now = Instant::now();
        let mut watch = Watch::since(count(u32::MAX, 0, 0, 0));
        assert!(!watch.is_touched(count(u32::MAX, 0, 0, 0), now));
        assert!(watch.is_touched(count(0, 0, 0, 0), now), "satu klik lagi sesudah angka terbesarnya");
    }
}
