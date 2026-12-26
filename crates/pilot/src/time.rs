//! Tanggal dalam WIB (UTC+7), zona waktu yang dipakai semua dokumen uji coba.

const WIB_MS: i64 = 7 * 60 * 60 * 1000;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const MONTHS: [&str; 12] = [
    "Januari",
    "Februari",
    "Maret",
    "April",
    "Mei",
    "Juni",
    "Juli",
    "Agustus",
    "September",
    "Oktober",
    "November",
    "Desember",
];

/// Tahun, bulan, dan hari dari jumlah hari sejak 1 Januari 1970 (Howard Hinnant, `civil_from_days`).
fn civil(days: i64) -> (i64, usize, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, usize::try_from(month).unwrap_or(1), doy - (153 * mp + 2) / 5 + 1)
}

/// `9 Januari 2027`
pub fn date(at_ms: i64) -> String {
    let (year, month, day) = civil((at_ms + WIB_MS).div_euclid(DAY_MS));
    format!("{day} {} {year}", MONTHS[month - 1])
}

/// `9 Januari 2027 pukul 09.05 WIB`
pub fn moment(at_ms: i64) -> String {
    let of_day = (at_ms + WIB_MS).rem_euclid(DAY_MS) / 60_000;
    format!("{} pukul {:02}.{:02} WIB", date(at_ms), of_day / 60, of_day % 60)
}

/// Awal hari di WIB dari tulisan `2027-01-09`.
pub fn day_start(text: &str) -> Option<i64> {
    let mut parts = text.trim().splitn(3, '-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    if !(2000..=2100).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = year - i64::from(month <= 2);
    let (era, mp) = (y.div_euclid(400), (month + 9) % 12);
    let yoe = y.rem_euclid(400);
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * mp + 2) / 5 + day - 1 - 719_468;
    // 30 Februari dan sejenisnya bergeser ke bulan berikutnya, jadi hasilnya dibaca balik.
    let known = civil(days);
    (known == (year, usize::try_from(month).ok()?, day)).then_some(days * DAY_MS - WIB_MS)
}
