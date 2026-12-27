//! Biaya panggilan model cloud. Satuannya sepersejuta dolar AS, supaya penjumlahannya tepat.

/// Provider menulis harganya per satu juta token.
const PER_TOKENS: u128 = 1_000_000;
const DOLLAR: i64 = 1_000_000;
/// US$10.000 per satu juta token.
const MAX_PRICE: i64 = 10_000 * DOLLAR;
/// US$1.000.000. Laporan yang lebih besar dari ini dicatat sebesar ini, sehingga jumlahnya tidak pernah meluap.
pub const MAX_COST: i64 = 1_000_000 * DOLLAR;

/// Harga per satu juta token, seperti yang tertulis di halaman harga provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Price {
    pub input: i64,
    pub output: i64,
}

impl Price {
    pub fn new(input: i64, output: i64) -> Option<Self> {
        let is_sensible = |price| (0..=MAX_PRICE).contains(price);
        [input, output].iter().all(is_sensible).then_some(Self { input, output })
    }

    /// Biaya untuk sekian token, dibulatkan ke atas.
    pub fn of(self, input_tokens: i64, output_tokens: i64) -> i64 {
        let part = |tokens: i64, price: i64| {
            u128::from(tokens.max(0).unsigned_abs()) * u128::from(price.max(0).unsigned_abs())
        };
        let cost = part(input_tokens, self.input) + part(output_tokens, self.output);
        i64::try_from(cost.div_ceil(PER_TOKENS)).unwrap_or(MAX_COST).min(MAX_COST)
    }

    pub const fn is_free(self) -> bool {
        self.input == 0 && self.output == 0
    }
}

/// Batas biaya satu ruang kerja. `None` berarti tidak dibatasi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CostLimits {
    pub daily: Option<i64>,
    pub monthly: Option<i64>,
}

impl CostLimits {
    /// Batas harian di atas batas bulanan tidak pernah tercapai, jadi hampir pasti salah tulis.
    pub fn is_sensible(self) -> bool {
        let is_known =
            [self.daily, self.monthly].iter().flatten().all(|limit| (1..=MAX_COST).contains(limit));
        is_known && self.daily.zip(self.monthly).is_none_or(|(daily, monthly)| daily <= monthly)
    }
}

/// Harga yang diketik orangnya. Koma dan titik sama-sama tanda desimal, dan pemisah ribuan ditolak.
pub fn parse_price(text: &str) -> Option<i64> {
    dollars(text, 6).filter(|price| *price <= MAX_PRICE)
}

/// Batas yang diketik orangnya, paling banyak dua angka di belakang koma.
pub fn parse_limit(text: &str) -> Option<i64> {
    dollars(text, 2).filter(|limit| (1..=MAX_COST).contains(limit))
}

fn dollars(text: &str, decimals: usize) -> Option<i64> {
    let text = text.trim();
    let text = text.strip_prefix("US").unwrap_or(text);
    let text = text.strip_prefix('$').unwrap_or(text).trim_start();
    let (whole, part) = text.split_once([',', '.']).map_or((text, None), |(whole, part)| (whole, Some(part)));
    let is_number = |digits: &str| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
    if !is_number(whole) || part.is_some_and(|part| !is_number(part) || part.len() > decimals) {
        return None;
    }
    let part = part.unwrap_or_default();
    let whole: i64 = whole.parse().ok()?;
    // `1.000` hampir pasti seribu, bukan satu.
    if whole > 0 && part == "000" {
        return None;
    }
    whole.checked_mul(DOLLAR)?.checked_add(format!("{part:0<6}").parse().ok()?)
}

/// Jumlah uang seperti dibaca orangnya, paling sedikit dua dan paling banyak enam angka di belakang koma.
pub fn exact(micros: i64) -> String {
    let (sign, micros) = (if micros < 0 { "-" } else { "" }, micros.unsigned_abs());
    let (whole, part) = (micros / DOLLAR.unsigned_abs(), micros % DOLLAR.unsigned_abs());
    let digits = whole.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(digit);
    }
    let part = format!("{part:06}");
    let kept = part.trim_end_matches('0').len().max(2);
    format!("{sign}US${grouped},{}", &part[..kept])
}

/// Biaya yang dibulatkan ke atas sampai empat angka di belakang koma.
pub fn about(micros: i64) -> String {
    const STEP: u64 = 100;
    let rounded = micros.max(0).unsigned_abs().div_ceil(STEP) * STEP;
    exact(i64::try_from(rounded).unwrap_or(MAX_COST))
}
