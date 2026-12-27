//! Huruf yang bentuknya mirip huruf Latin. Dipakai untuk menilai nama tombol dan untuk menandai teks yang ditinjau orang.

/// Wakil Latin sebuah huruf kecil, atau hurufnya sendiri. `None` untuk yang tidak terlihat sebagai huruf sendiri.
pub fn latin_look(c: char) -> Option<char> {
    let c = narrow(c);
    Some(match c {
        '\u{AD}'
        | '\u{200B}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{2069}'
        | '\u{FEFF}'
        | '\u{300}'..='\u{36F}' => return None,
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'а' | 'α' => 'a',
        'в' | 'ь' | 'β' => 'b',
        'ç' | 'ć' | 'č' | 'с' | 'ϲ' => 'c',
        'ԁ' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'е' | 'ё' | 'ε' => 'e',
        'ğ' | 'ɡ' => 'g',
        'һ' | 'н' | 'η' => 'h',
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ı' | 'і' | 'ї' | 'ӏ' | 'ι' | 'l' | '1' | '|' => 'i',
        'ј' => 'j',
        'к' | 'κ' => 'k',
        'м' | 'μ' => 'm',
        'ñ' | 'ν' | 'ո' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'о' | 'ο' | '0' => 'o',
        'р' | 'ρ' => 'p',
        'ԛ' => 'q',
        'ş' | 'š' | 'ѕ' | '5' => 's',
        'т' | 'τ' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'υ' => 'u',
        'ԝ' => 'w',
        'х' | 'χ' => 'x',
        'ý' | 'ÿ' | 'у' | 'γ' => 'y',
        'ž' | 'ζ' => 'z',
        '’' | '‘' | '`' => '\'',
        _ => c,
    })
}

/// Huruf selebar aksara Tionghoa dan huruf matematika kembali ke bentuk biasanya.
fn narrow(c: char) -> char {
    /// Huruf matematika tersusun berurutan: 26 besar lalu 26 kecil, berulang untuk tiap gaya.
    const MATH: u32 = 0x1D400;
    const MATH_END: u32 = 0x1D6A3;
    let code = u32::from(c);
    let plain = match code {
        0xFF01..=0xFF5E => code - 0xFEE0,
        MATH..=MATH_END => u32::from(b'a') + (code - MATH) % 26,
        _ => code,
    };
    char::from_u32(plain).unwrap_or(c)
}

/// Huruf dari aksara lain.
fn is_foreign(c: char) -> bool {
    matches!(u32::from(c), 0x370..=0x58F | 0x13A0..=0x13FF | 0x261)
}

/// Bukan huruf biasa di aksara mana pun, tetapi tampak seperti huruf Latin.
fn is_styled(c: char) -> bool {
    narrow(c) != c && c.is_alphabetic()
}

fn looks_latin(c: char) -> bool {
    // Tanda mikro lazim di satuan, seperti µm.
    c != 'μ' && c.to_lowercase().all(|c| latin_look(c).is_some_and(|look| look.is_ascii_alphabetic()))
}

/// Untuk tulisan yang dikenali dari gambar berbahasa Latin. Pengenalnya kadang memilih huruf Kiril yang bentuknya sama,
/// misalnya pada "A4", dan sejak itu kata itu tidak bisa dicari.
pub fn in_latin(text: &str) -> String {
    let latin = |c: char| {
        let small =
            c.to_lowercase().next().filter(|_| is_foreign(c) && looks_latin(c)).and_then(latin_look)?;
        Some(if c.is_uppercase() { small.to_ascii_uppercase() } else { small })
    };
    text.chars().map(|c| latin(c).unwrap_or(c)).collect()
}

/// Letak huruf yang menyamar sebagai huruf Latin. Teks yang memang ditulis dengan aksara lain tidak ikut.
pub(crate) fn disguised(text: &str) -> Vec<usize> {
    /// Kata satu atau dua huruf dari aksara lain terlalu biasa.
    const SHORT: usize = 3;
    if text.is_ascii() {
        return Vec::new();
    }
    let has_latin = text.chars().any(|c| c.is_ascii_alphabetic());
    let is_really_foreign = text.chars().any(|c| is_foreign(c) && c.is_alphabetic() && !looks_latin(c));
    let mut found = Vec::new();
    let mut word: Vec<(usize, char)> = Vec::new();
    let mut close = |word: &mut Vec<(usize, char)>| {
        let is_mixed = word.iter().any(|(_, c)| c.is_ascii_alphabetic());
        let is_whole = word.iter().all(|(_, c)| is_foreign(*c) && looks_latin(*c));
        let is_posing = is_mixed || (is_whole && word.len() >= SHORT && has_latin && !is_really_foreign);
        let letters = word.drain(..).filter(|(_, c)| is_styled(*c) || (is_posing && is_foreign(*c)));
        found.extend(letters.filter(|(_, c)| looks_latin(*c)).map(|(at, _)| at));
    };
    for (at, c) in text.char_indices() {
        if c.is_alphanumeric() {
            word.push((at, c));
        } else {
            close(&mut word);
        }
    }
    close(&mut word);
    found
}
