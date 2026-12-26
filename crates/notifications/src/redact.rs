//! Membuang yang rahasia dan menyamarkan yang pribadi. Yang meragukan dibuang, karena notifikasi aslinya tetap ada di
//! aplikasinya.

use cosmus_domain::plain;

use crate::Dropped;

/// Panjang ringkasan yang disimpan, termasuk tanda potongnya.
pub const SUMMARY_CHARS: usize = 200;
/// Nomor telepon, kartu, dan identitas punya paling sedikit angka sebanyak ini.
const NUMBER_DIGITS: usize = 7;

const AUTHENTICATORS: &[&str] = &[
    "authenticator",
    "authy",
    "1password",
    "bitwarden",
    "keepass",
    "lastpass",
    "dashlane",
    "nordpass",
    "enpass",
    "proton pass",
    "protonpass",
    "okta verify",
    "duo mobile",
    "duosecurity",
];
/// Cukup dekat dengan angka pendek untuk dianggap kode.
const CODE_WORDS: &[&str] =
    &["kode", "code", "codes", "otp", "pin", "passcode", "2fa", "mfa", "token", "totp", "tan"];
/// Kata biasa, jadi baru dianggap kode bila angkanya enam atau lebih.
const VERIFY_WORDS: &[&str] =
    &["verifikasi", "verification", "verify", "autentikasi", "authentication", "login", "sandi", "password"];
const PASSWORD_WORDS: &[&str] = &["sandi", "password", "passwords", "passphrase", "passcode", "pwd", "pin"];
const LINK_WORDS: &[&str] = &[
    "reset",
    "verify",
    "verification",
    "confirm",
    "activate",
    "activation",
    "magic",
    "token",
    "otp",
    "auth",
    "oauth",
    "login",
    "signin",
    "password",
    "passwordless",
];
const SIGN_IN_PHRASES: &[&str] = &[
    "sandi",
    "password",
    "untuk masuk",
    "tautan masuk",
    "link masuk",
    "login",
    "log in",
    "sign in",
    "sign-in",
];
const PROVE_WORDS: &[&str] =
    &["konfirmasi", "confirm", "verifikasi", "verify", "aktifkan", "aktivasi", "activate"];
const ACCOUNT_WORDS: &[&str] = &["email", "akun", "account"];
const KEY_PREFIXES: &[&str] =
    &["sk-", "sk_", "pk_", "ghp_", "gho_", "github_pat_", "xox", "akia", "aiza", "eyj", "hf_"];

/// Ringkasan satu baris yang aman disimpan.
pub fn summary(app: &str, text: &str) -> Result<String, Dropped> {
    if is_authenticator(app) {
        return Err(Dropped::Authenticator);
    }
    let text: String = plain(text).chars().map(narrow).collect();
    let lower = text.to_lowercase();
    let words: Vec<&str> =
        lower.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect();
    if is_sign_in_link(&lower, &words) {
        return Err(Dropped::Link);
    }
    if has_code(&text, &words) {
        return Err(Dropped::Code);
    }
    if tells_password(&lower) {
        return Err(Dropped::Password);
    }
    Ok(cut(&mask_numbers(&mask_tokens(&text))))
}

fn is_authenticator(app: &str) -> bool {
    let app = plain(app).to_lowercase();
    AUTHENTICATORS.iter().any(|name| app.contains(name))
        || app.split(|c: char| !c.is_alphanumeric()).any(|word| matches!(word, "passwords" | "keeper"))
}

/// Huruf dan angka lebar ditulis ulang dengan bentuk biasanya.
fn narrow(c: char) -> char {
    match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(u32::from(c) - 0xFEE0).unwrap_or(c),
        _ => c,
    }
}

fn has_any(words: &[&str], wanted: &[&str]) -> bool {
    words.iter().any(|word| wanted.contains(word))
}

// Tautan

fn is_link(token: &str) -> bool {
    if token.contains("://") || token.starts_with("www.") {
        return true;
    }
    let Some((host, _)) = token.split_once(['/', '?']) else { return false };
    let host = host.trim_start_matches(|c: char| !c.is_alphanumeric());
    let Some((name, end)) = host.rsplit_once('.') else { return false };
    !name.is_empty() && !host.contains('@') && end.len() >= 2 && end.chars().all(|c| c.is_ascii_alphabetic())
}

fn is_sign_in_link(lower: &str, words: &[&str]) -> bool {
    let mut has_link = false;
    for link in lower.split(' ').filter(|token| is_link(token)) {
        has_link = true;
        let mut parts = link.split(|c: char| !c.is_alphanumeric());
        if link.contains("code=") || parts.any(|part| LINK_WORDS.contains(&part)) {
            return true;
        }
    }
    has_link
        && (SIGN_IN_PHRASES.iter().any(|phrase| lower.contains(phrase))
            || (has_any(words, PROVE_WORDS) && has_any(words, ACCOUNT_WORDS)))
}

// Kode dan kata sandi

/// Bentuk sebuah kode: banyaknya karakter, dan apakah semuanya angka.
fn code_shape(token: &str) -> Option<(usize, bool)> {
    let (mut digits, mut letters) = (0, 0);
    for c in token.chars() {
        if c.is_numeric() {
            digits += 1;
        } else if c.is_uppercase() {
            letters += 1;
        } else if c.is_alphabetic() {
            return None;
        }
        if digits + letters > 10 {
            return None;
        }
    }
    let is_long = if letters == 0 { digits >= 4 } else { digits >= 1 && digits + letters >= 5 };
    is_long.then_some((digits + letters, letters == 0))
}

fn has_code(text: &str, words: &[&str]) -> bool {
    let (is_code, is_verify) = (has_any(words, CODE_WORDS), has_any(words, VERIFY_WORDS));
    let least = if is_code { 4 } else { 6 };
    let tokens: Vec<&str> = text.split(' ').collect();
    if let [only] = tokens[..]
        && code_shape(only).is_some_and(|(size, is_number)| is_number && size <= 8)
    {
        return true;
    }
    if !is_code && !is_verify {
        return false;
    }
    let is_long = |token: &str| code_shape(token).is_some_and(|(size, _)| size >= least);
    tokens.iter().any(|token| is_long(token)) || has_spaced_code(&tokens)
}

/// `482 913`, `4829 1307`, atau `48 29 13`.
fn has_spaced_code(tokens: &[&str]) -> bool {
    let digits = |token: &&str| -> usize {
        let core = token.trim_matches(|c: char| !c.is_alphanumeric());
        if core.chars().all(char::is_numeric) { core.chars().count() } else { 0 }
    };
    let sizes: Vec<usize> = tokens.iter().map(digits).collect();
    sizes.windows(2).any(|pair| matches!(pair, [3, 3] | [4, 4]))
        || sizes.windows(3).any(|three| three == [2, 2, 2])
}

/// "kata sandi: …", "password = …", atau "PIN-nya adalah …".
fn tells_password(lower: &str) -> bool {
    let mut has_word = false;
    let mut has_sign = false;
    for token in lower.split(' ') {
        // Yang datang sesudah tandanya itulah kata sandinya.
        if has_word && has_sign && token.contains(|c: char| c.is_alphanumeric()) {
            return true;
        }
        let mut rest = token;
        loop {
            let end = rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len());
            let (word, tail) = rest.split_at(end);
            if has_word && has_sign && !word.is_empty() {
                return true;
            }
            has_word |= PASSWORD_WORDS.contains(&word);
            has_sign |= has_word && matches!(word, "adalah" | "is" | "ialah" | "yaitu");
            let Some(sign) = tail.chars().next() else { break };
            has_sign |= has_word && matches!(sign, ':' | '=');
            rest = &tail[sign.len_utf8()..];
        }
    }
    false
}

// Penyamaran

fn mask_tokens(text: &str) -> String {
    let masked = text.split(' ').map(|token| {
        if is_link(&token.to_lowercase()) {
            "[tautan]"
        } else if is_email(token) {
            "[email]"
        } else if is_key(token) {
            "[rahasia]"
        } else {
            token
        }
    });
    masked.collect::<Vec<_>>().join(" ")
}

fn is_email(token: &str) -> bool {
    token.rsplit_once('@').is_some_and(|(name, host)| !name.is_empty() && host.contains('.'))
}

fn is_key(token: &str) -> bool {
    let core = token.trim_matches(|c: char| !c.is_alphanumeric());
    let size = core.chars().count();
    let start = core.to_lowercase();
    let is_mixed = core.contains(|c: char| c.is_ascii_digit()) && core.contains(|c: char| c.is_alphabetic());
    let is_opaque =
        core.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | '/'));
    is_opaque
        && is_mixed
        && (size >= 20 || (size >= 12 && KEY_PREFIXES.iter().any(|key| start.starts_with(key))))
}

/// Menyamarkan deretan angka panjang, juga yang dipisah spasi atau tanda hubung.
fn mask_numbers(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut masked = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        let starts = chars[at].is_numeric()
            || (matches!(chars[at], '+' | '(') && chars.get(at + 1).is_some_and(|c| c.is_numeric()));
        if !starts {
            masked.push(chars[at]);
            at += 1;
            continue;
        }
        let (end, digits, longest) = number_at(&chars, at);
        // `10.00-11.30` juga delapan angka, tetapi kelompoknya pendek semua.
        if digits > 8 || (digits >= NUMBER_DIGITS && longest > 2) {
            masked.push_str("[angka]");
        } else {
            masked.extend(&chars[at..end]);
        }
        at = end;
    }
    masked
}

/// Akhir deretan angka yang dimulai di `start`, banyaknya angka di dalamnya, dan kelompok terpanjangnya.
fn number_at(chars: &[char], start: usize) -> (usize, usize, usize) {
    let is_phone = chars[start] == '+';
    let (mut at, mut end) = (start, start);
    let (mut digits, mut group, mut longest) = (0, 0, 0);
    let mut is_joined = true;
    while let Some(&c) = chars.get(at) {
        if c.is_numeric() {
            group += 1;
            digits += 1;
            longest = longest.max(group);
            end = at + 1;
        } else if c == ' ' {
            // Spasi hanya menyambung kelompok angka yang sama-sama panjang, supaya jam dan tanggal tetap terbaca.
            let next = chars[at + 1..].iter().take_while(|c| c.is_numeric()).take(3).count();
            is_joined = next == 3 && (group >= 3 || is_phone);
            group = 0;
        } else if matches!(c, '-' | '.' | '(' | ')' | '/' | '+') {
            group = 0;
        } else {
            break;
        }
        if !is_joined {
            break;
        }
        at += 1;
    }
    (end.max(start + 1), digits, longest)
}

fn cut(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= SUMMARY_CHARS {
        return text.to_owned();
    }
    let mut short: String = text.chars().take(SUMMARY_CHARS - 1).collect();
    short.push('…');
    short
}
