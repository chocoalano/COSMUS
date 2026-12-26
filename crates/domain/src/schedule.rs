//! Waktu sebuah jadwal. Aturannya ditulis dengan jam dinding di satu zona waktu, sehingga tetap benar saat perangkat
//! berpindah zona atau jamnya bergeser untuk musim panas.

use std::fmt;

use jiff::{
    Timestamp,
    civil::{Date, Time},
    tz::TimeZone,
};

/// Tahun kabisat terjauh plus satu tahun, supaya pencarian hari berikutnya selalu berakhir.
const DAYS_AHEAD: usize = 800;

keyed! {
    ScheduleState {
        Active = "active",
        Paused = "paused",
        /// Jadwal satu kali yang waktunya sudah lewat.
        Ended = "ended",
        Removed = "removed",
    }
    /// Yang terjadi saat waktunya tiba.
    FireOutcome {
        /// Sebuah run workflow menunggu persetujuan.
        Proposed = "proposed",
        /// Sebuah tugas dikerjakan di perangkat ini.
        Started = "started",
        /// Sebuah tugas dibuat dan menunggu dimulai orang.
        Drafted = "drafted",
        Missed = "missed",
        Skipped = "skipped",
        Failed = "failed",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Repeat {
    Once(Date),
    Daily,
    /// 1 untuk Senin sampai 7 untuk Minggu, berurutan.
    Weekly(Vec<i8>),
    /// Bulan yang lebih pendek memakai hari terakhirnya.
    Monthly(i8),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timing {
    repeat: Repeat,
    at: Time,
    zone: TimeZone,
    zone_name: String,
}

/// Saat yang harus dikerjakan sekarang.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Due {
    pub at_ms: i64,
    /// Yang terlewat sebelum ini, misalnya selama perangkatnya tidur. Tidak dikerjakan satu per satu.
    pub earlier: u32,
    pub next_ms: Option<i64>,
}

impl Timing {
    /// Bentuk tersimpan: `daily 09:00 Asia/Jakarta`, `weekly 1,3 …`, `monthly 31 …`, atau `once 2026-12-27 …`. Hanya
    /// tulisan yang persis sama dengan [`fmt::Display`]-nya yang diterima.
    pub fn parse(text: &str) -> Option<Self> {
        let words: Vec<&str> = text.split(' ').collect();
        let (repeat, rest) = match words[..] {
            ["once", date, ref rest @ ..] => (Repeat::Once(date.parse().ok()?), rest),
            ["daily", ref rest @ ..] => (Repeat::Daily, rest),
            ["weekly", days, ref rest @ ..] => {
                let days = days.split(',').map(|day| day.parse().ok()).collect::<Option<Vec<i8>>>()?;
                (Repeat::Weekly(days), rest)
            }
            ["monthly", day, ref rest @ ..] => (Repeat::Monthly(day.parse().ok()?), rest),
            _ => return None,
        };
        let [clock, zone] = rest[..] else { return None };
        let (hour, minute) = clock.split_once(':')?;
        let timing = Self::new(repeat, hour.parse().ok()?, minute.parse().ok()?, zone)?;
        (timing.to_string() == text).then_some(timing)
    }

    pub fn new(repeat: Repeat, hour: i8, minute: i8, zone: &str) -> Option<Self> {
        let is_sound = match &repeat {
            Repeat::Once(_) | Repeat::Daily => true,
            Repeat::Weekly(days) => {
                !days.is_empty()
                    && days.iter().all(|day| (1..=7).contains(day))
                    && days.windows(2).all(|pair| pair[0] < pair[1])
            }
            Repeat::Monthly(day) => (1..=31).contains(day),
        };
        let at = Time::new(hour, minute, 0, 0).ok().filter(|_| is_sound)?;
        let found = TimeZone::get(zone).ok()?;
        // Nama yang hanya berbeda huruf besarnya ditulis seperti di basis datanya.
        let zone_name = found.iana_name().unwrap_or(zone).to_owned();
        Some(Self { repeat, at, zone: found, zone_name })
    }

    pub const fn repeat(&self) -> &Repeat {
        &self.repeat
    }

    pub fn clock(&self) -> String {
        format!("{:02}:{:02}", self.at.hour(), self.at.minute())
    }

    pub fn zone(&self) -> &str {
        &self.zone_name
    }

    /// Saat pertama sesudah `after_ms`. Jam yang dilompati bergeser maju, dan jam yang berulang memakai yang pertama.
    pub fn next_after(&self, after_ms: i64) -> Option<i64> {
        let on = |date: Date| {
            let moment = date.to_datetime(self.at).to_zoned(self.zone.clone()).ok()?;
            Some(moment.timestamp().as_millisecond()).filter(|ms| *ms > after_ms)
        };
        if let Repeat::Once(date) = self.repeat {
            return on(date);
        }
        let today = Timestamp::from_millisecond(after_ms).ok()?.to_zoned(self.zone.clone()).date();
        // Pergeseran jam bisa memindahkan saat di sekitar tengah malam, jadi pencariannya mulai sehari lebih awal.
        let days = today.yesterday().ok()?.series(jiff::Span::new().days(1)).take(DAYS_AHEAD);
        days.filter(|date| self.falls_on(*date)).find_map(on)
    }

    fn falls_on(&self, date: Date) -> bool {
        match &self.repeat {
            Repeat::Once(only) => *only == date,
            Repeat::Daily => true,
            Repeat::Weekly(days) => days.contains(&date.weekday().to_monday_one_offset()),
            Repeat::Monthly(day) => date.day() == (*day).min(date.days_in_month()),
        }
    }

    /// `first_ms` adalah saat yang tersimpan dan sudah tiba.
    pub fn due(&self, first_ms: i64, now_ms: i64) -> Due {
        let mut due = Due { at_ms: first_ms, earlier: 0, next_ms: self.next_after(first_ms) };
        while let Some(next) = due.next_ms.filter(|next| *next <= now_ms) {
            due = Due { at_ms: next, earlier: due.earlier + 1, next_ms: self.next_after(next) };
        }
        due
    }
}

impl fmt::Display for Timing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.repeat {
            Repeat::Once(date) => write!(f, "once {date}")?,
            Repeat::Daily => f.write_str("daily")?,
            Repeat::Weekly(days) => {
                let days: Vec<_> = days.iter().map(i8::to_string).collect();
                write!(f, "weekly {}", days.join(","))?;
            }
            Repeat::Monthly(day) => write!(f, "monthly {day}")?,
        }
        write!(f, " {} {}", self.clock(), self.zone_name)
    }
}

/// Sebuah tanggal kalender yang ditulis `2026-12-27`, tanpa bentuk lain.
pub fn is_date(text: &str) -> bool {
    text.parse::<Date>().is_ok_and(|date| date.to_string() == text)
}

/// Zona waktu perangkat ini. `UTC` bila OS tidak menyebut namanya.
pub fn local_zone() -> String {
    TimeZone::system().iana_name().unwrap_or("UTC").to_owned()
}

/// Tanggal kalender hari ini di sebuah zona, untuk mengisi formulir.
pub fn today(now_ms: i64, zone: &str) -> Option<String> {
    let zone = TimeZone::get(zone).ok()?;
    Some(Timestamp::from_millisecond(now_ms).ok()?.to_zoned(zone).date().to_string())
}
