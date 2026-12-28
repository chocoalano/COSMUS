//! Mengenali tugas yang bahannya ada di aplikasi lain, supaya aplikasinya dibaca lebih dulu, dan tugas yang meminta
//! sebuah percakapan dibalas. Hanya mencocokkan kata, dan akibatnya selalu sebuah pertanyaan kepada orangnya.

/// Bagian kata yang ada di semua bentuk kerjanya: "baca", "membaca", "bacakan".
const READING: [&str; 13] = [
    "baca", "riksa", "rangkum", "ringkas", "lapor", "lihat", "analis", "antau", "injau", "rekap", "simpul",
    "cek", "buka",
];
const TALKING: [&str; 10] =
    ["chat", "pesan", "grup", "group", "percakapan", "obrolan", "diskusi", "unread", "inbox", "wa"];
/// Aplikasi percakapan yang dikenali walaupun sedang tertutup dan belum didaftarkan.
const TALK_APPS: [&str; 4] = ["WhatsApp", "Telegram", "Slack", "Discord"];
/// Nama yang biasa ditulis orang untuk sebuah aplikasi.
const NICKNAMES: [(&str, &str); 1] = [("whatsapp", "wa")];
/// Kata sebelum nama aplikasi yang menjadi tujuan, bukan sumber: "kirim ke WhatsApp".
const TOWARD: [&str; 6] = ["ke", "untuk", "lewat", "via", "melalui", "to"];

/// Sebab sebuah percakapan tidak terbaca, seperti yang ditulis COSMUS di tempat isinya. Kosong bila teksnya memang isi
/// percakapan.
pub fn unread_reason(text: &str) -> Option<&str> {
    let inside = text.trim().strip_prefix('[')?.strip_suffix(']').filter(|inside| !inside.contains('\n'))?;
    ["Tidak dibuka: ", "Tidak terbaca: "].iter().find_map(|start| inside.strip_prefix(start))
}

/// Awal kata-kata yang ditambahkan orangnya ke tugas yang belum dikerjakan.
pub const ADDED: &str = "Keterangan: ";
/// Meminta sebuah percakapan dibalas. Kata utuh, supaya "dibalas" dan "jawaban" di sebuah laporan tidak ikut.
const ANSWERING: [&str; 13] = [
    "balas", "balaskan", "balasin", "balesin", "bales", "membalas", "jawab", "jawabkan", "jawabin",
    "menjawab", "reply", "respon", "respons",
];
const SENDING: [&str; 6] = ["kirim", "kirimkan", "kirimi", "kirimin", "mengirim", "send"];
/// Hanya berarti mengirim bila aplikasinya juga disebut: "tulis pesan ke Budi di WhatsApp".
const WRITING: [&str; 6] = ["tulis", "tuliskan", "menulis", "buat", "buatkan", "write"];
/// Yang dibalas atau dikirim.
const MESSAGES: [&str; 13] = [
    "pesan",
    "pesannya",
    "chat",
    "chatnya",
    "wa",
    "whatsapp",
    "balasan",
    "jawaban",
    "dm",
    "message",
    "percakapan",
    "obrolan",
    "grup",
];
/// Yang diminta adalah laporannya, bukan balasannya, bila kata ini lebih dulu.
const REPORTING: [&str; 9] =
    ["rangkum", "ringkas", "lapor", "analis", "rekap", "simpul", "riksa", "antau", "daftar"];
/// Sesudah kata ini sebuah kata kerja tidak sedang diminta: "jangan balas", "yang harus saya jawab".
const NOT_ASKED: [&str; 12] =
    ["jangan", "tanpa", "tidak", "belum", "sudah", "perlu", "harus", "yang", "saya", "mana", "dan", "atau"];
/// Sebelum nama percakapannya: "untuk koala biru", "dari Budi".
const BEFORE_NAME: [&str; 8] = ["untuk", "ke", "kepada", "dari", "si", "sama", "to", "from"];
/// Bisa juga sebelum hal lain: "dengan sopan". Hanya dipakai bila sesudahnya nama yang terlihat di daftarnya.
const MAYBE_BEFORE_NAME: [&str; 3] = ["buat", "dengan", "di"];
/// Boleh ada di antara kata itu dan namanya.
const FILLERS: [&str; 18] = [
    "pesan",
    "pesannya",
    "chat",
    "chatnya",
    "wa",
    "whatsapp",
    "telegram",
    "slack",
    "discord",
    "balasan",
    "percakapan",
    "obrolan",
    "kontak",
    "nomor",
    "si",
    "dm",
    "grup",
    "group",
];
/// Akhir namanya, dan awal isi atau keterangannya.
const AFTER_NAME: [&str; 30] = [
    "lewat",
    "via",
    "melalui",
    "bahwa",
    "kalau",
    "kalo",
    "klo",
    "bilang",
    "bilangin",
    "katakan",
    "sampaikan",
    "isi",
    "isinya",
    "yang",
    "tolong",
    "ya",
    "dong",
    "supaya",
    "agar",
    "karena",
    "nanti",
    "besok",
    "sekarang",
    "lalu",
    "dan",
    "pakai",
    "whatsapp",
    "telegram",
    "slack",
    "discord",
];
/// Bukan nama percakapan.
const NOBODY: [&str; 12] = [
    "saya", "aku", "dia", "mereka", "beliau", "semua", "semuanya", "itu", "ini", "tersebut", "tadi",
    "terakhir",
];
const NAME_WORDS: usize = 5;

/// Tugasnya meminta sesuatu dibaca.
pub fn wants_reading(text: &str) -> bool {
    words(text).iter().any(|word| READING.iter().any(|part| word.contains(part)))
}

/// Yang dibaca adalah percakapan.
pub fn is_about_talks(text: &str) -> bool {
    words(text).iter().any(|word| TALKING.contains(&word.as_str()))
}

/// Aplikasi percakapan yang disebut tugasnya sebagai sumber.
pub fn talk_app(text: &str) -> Option<&'static str> {
    TALK_APPS.into_iter().find(|app| mentions(text, app))
}

/// Nama itu disebut sebagai sumbernya. Besar kecil huruf dan tanda baca tidak dibedakan.
pub fn mentions(text: &str, name: &str) -> bool {
    let (text, name) = (words(text), words(name));
    let is_named = |name: &[String]| {
        !name.is_empty()
            && text.windows(name.len()).enumerate().any(|(at, found)| {
                found == name && !at.checked_sub(1).is_some_and(|at| TOWARD.contains(&text[at].as_str()))
            })
    };
    let nickname = NICKNAMES.iter().find(|(full, _)| name == [*full]);
    is_named(&name) || nickname.is_some_and(|(_, short)| is_named(&[(*short).to_owned()]))
}

/// Nama itu disebut di mana saja, juga sebagai tujuan.
fn names_it(text: &[String], name: &str) -> bool {
    let name = words(name);
    let nickname = NICKNAMES.iter().find(|(full, _)| name == [*full]).map(|(_, short)| *short);
    !name.is_empty() && text.windows(name.len()).any(|found| found == name)
        || nickname.is_some_and(|short| text.iter().any(|word| word == short))
}

/// Tugasnya meminta sebuah percakapan dibalas atau dikirimi pesan. Laporan tentang percakapan tidak termasuk.
pub fn wants_reply(text: &str) -> bool {
    let words = words(text);
    let has_app = TALK_APPS.iter().any(|app| names_it(&words, app));
    let has_message = words.iter().any(|word| MESSAGES.contains(&word.as_str()));
    let is_asked = |at: usize| {
        let word = words[at].as_str();
        let sends = |verbs: &[&str]| {
            verbs.contains(&word) && words.get(at + 1).is_some_and(|next| MESSAGES.contains(&next.as_str()))
        };
        let is_verb = ANSWERING.contains(&word) && (has_app || has_message)
            || sends(&SENDING)
            || has_app && sends(&WRITING);
        is_verb && !at.checked_sub(1).is_some_and(|at| NOT_ASKED.contains(&words[at].as_str()))
    };
    let Some(at) = (0..words.len()).find(|at| is_asked(*at)) else { return false };
    !words[..at].iter().any(|word| REPORTING.iter().any(|part| word.contains(part)))
}

/// Aplikasi percakapan yang disebut tugasnya, juga sebagai tujuan.
pub fn reply_app(text: &str) -> Option<&'static str> {
    let words = words(text);
    TALK_APPS.into_iter().find(|app| names_it(&words, app))
}

/// Nama itu disebut tugas yang meminta balasan, juga sebagai tujuan.
pub fn is_reply_app(text: &str, name: &str) -> bool {
    names_it(&words(text), name)
}

/// Aplikasi percakapan yang dikenal COSMUS.
pub fn is_talk_app(name: &str) -> bool {
    let name = words(name);
    TALK_APPS.iter().any(|app| name == words(app))
}

/// Percakapan yang dimaksud sebuah perintah membalas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Addressee {
    /// Nama persis dari daftarnya, atau yang ditulis orangnya bila belum terlihat di daftar itu.
    One(String),
    /// Beberapa percakapan cocok.
    Several,
    Nobody,
}

/// Mencari penerima dari kata-kata orangnya saja. `seen` adalah nama percakapan yang terlihat di daftarnya. Yang disebut
/// lebih dulu yang dipakai, karena nama di belakangnya bisa bagian dari isi pesannya. Kata yang ditambahkan belakangan
/// hanya dipakai bila perintahnya sendiri belum jelas.
pub fn addressee(text: &str, seen: &[String]) -> Addressee {
    let mut parts = whole(text).split(ADDED);
    let order = named_in(parts.next().unwrap_or_default(), seen, false);
    let is_clear = |found: &Addressee| matches!(found, Addressee::One(name) if seen.contains(name));
    if is_clear(&order) {
        return order;
    }
    let added: Vec<_> = parts.map(|part| named_in(part, seen, true)).collect();
    let later = added.iter().rev();
    let clear = later.clone().find(|found| is_clear(found));
    let known = later.clone().find(|found| **found != Addressee::Nobody);
    clear.or(known.filter(|_| !matches!(order, Addressee::One(_)))).cloned().unwrap_or(order)
}

/// Satu bagian teks yang mungkin menyebut penerimanya.
struct Mention {
    start: usize,
    end: usize,
    found: Found,
}

enum Found {
    /// Nama percakapan yang ditulis lengkap.
    Full(String),
    /// Percakapan yang namanya memuat kata-kata itu.
    Near(Vec<String>),
    /// Kata-kata yang tampak seperti nama, tetapi tidak ada di daftar yang terlihat.
    Unseen(String),
}

/// `is_only_a_name` untuk teks yang seluruhnya jawaban atas pertanyaan "percakapan mana".
fn named_in(text: &str, seen: &[String], is_only_a_name: bool) -> Addressee {
    let tokens = tokens(text);
    let mut mentions = full_names(&tokens, seen);
    let starts = if is_only_a_name { vec![Start { at: 0, is_sure: true }] } else { starts(&tokens) };
    for Start { at, is_sure } in starts {
        let phrase = phrase_at(&tokens, at);
        if phrase.first().is_none_or(|first| NOBODY.contains(&first.as_str())) {
            continue;
        }
        let has_it =
            |name: &&String| words(name).windows(phrase.len()).any(|found| found == phrase.as_slice());
        let near: Vec<String> = seen.iter().filter(has_it).cloned().collect();
        let found = match (near.is_empty(), is_sure) {
            (false, _) => Found::Near(near),
            (true, true) => Found::Unseen(phrase.join(" ")),
            (true, false) => continue,
        };
        mentions.push(Mention { start: at, end: at + phrase.len(), found });
    }
    // Nama lengkap menang atas potongannya di tempat yang sama, dan yang lebih panjang menang atas yang lebih pendek.
    mentions.sort_by_key(|mention| {
        (mention.start, !matches!(mention.found, Found::Full(_)), usize::MAX - mention.end)
    });
    let Some(first) = mentions.first() else { return Addressee::Nobody };
    // Kata lain bisa mendahului namanya: "balas pesan penting Budi".
    let inside = |other: &&Mention| {
        !matches!(other.found, Found::Unseen(_)) && (first.start..first.end).contains(&other.start)
    };
    let chosen = if matches!(first.found, Found::Unseen(_)) {
        mentions.iter().find(inside).unwrap_or(first)
    } else {
        first
    };
    // "Budi dan Ani" adalah dua percakapan.
    let is_joined = tokens.get(chosen.end).is_some_and(|token| token.word == "dan")
        && mentions
            .iter()
            .any(|other| other.start == chosen.end + 1 && !matches!(other.found, Found::Unseen(_)));
    let has_twin = mentions.iter().any(|other| {
        (other.start, other.end) == (chosen.start, chosen.end)
            && matches!((&other.found, &chosen.found), (Found::Full(one), Found::Full(two)) if one != two)
    });
    match &chosen.found {
        _ if is_joined || has_twin => Addressee::Several,
        Found::Full(name) | Found::Unseen(name) => Addressee::One(name.clone()),
        Found::Near(names) if names.len() == 1 => Addressee::One(names[0].clone()),
        Found::Near(_) => Addressee::Several,
    }
}

fn full_names(tokens: &[Token], seen: &[String]) -> Vec<Mention> {
    let mut mentions = Vec::new();
    for name in seen {
        let wanted = words(name);
        // Percakapan yang bernama "Pesan" tidak bisa dibedakan dari kata biasanya.
        if wanted.iter().all(|word| is_filler(word)) {
            continue;
        }
        let is_at = |at: &usize| tokens[*at..].iter().map(|token| &token.word).take(wanted.len()).eq(&wanted);
        mentions.extend((0..tokens.len()).filter(is_at).map(|start| Mention {
            start,
            end: start + wanted.len(),
            found: Found::Full(name.clone()),
        }));
    }
    mentions
}

struct Start {
    at: usize,
    /// Kata sebelumnya hampir selalu mendahului nama, sehingga nama yang belum terlihat pun dipercaya.
    is_sure: bool,
}

/// Letak kata yang mungkin mengawali sebuah nama.
fn starts(tokens: &[Token]) -> Vec<Start> {
    let mut starts = Vec::new();
    for (at, token) in tokens.iter().enumerate().filter(|(_, token)| !token.ends) {
        let word = token.word.as_str();
        let is_verb = ANSWERING.contains(&word) || SENDING.contains(&word);
        if !is_verb && !BEFORE_NAME.contains(&word) && !MAYBE_BEFORE_NAME.contains(&word) {
            continue;
        }
        let skipped =
            tokens[at + 1..].iter().take_while(|token| is_filler(&token.word) && !token.ends).count();
        let is_sure = BEFORE_NAME.contains(&word) || is_verb && skipped > 0;
        starts.push(Start { at: at + 1 + skipped, is_sure });
    }
    starts
}

fn phrase_at(tokens: &[Token], at: usize) -> Vec<String> {
    let mut phrase = Vec::new();
    for Token { word, ends } in tokens.iter().skip(at).take(NAME_WORDS) {
        let is_end = [&AFTER_NAME[..], &BEFORE_NAME, &MAYBE_BEFORE_NAME]
            .iter()
            .any(|all| all.contains(&word.as_str()));
        if is_end {
            break;
        }
        phrase.push(word.clone());
        if *ends {
            break;
        }
    }
    phrase
}

fn is_filler(word: &str) -> bool {
    FILLERS.contains(&word)
}

struct Token {
    word: String,
    /// Diikuti tanda baca atau baris baru.
    ends: bool,
}

fn tokens(text: &str) -> Vec<Token> {
    let mut tokens: Vec<Token> = Vec::new();
    let mut word = String::new();
    for c in text.chars().chain(['\n']) {
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
            continue;
        }
        if !word.is_empty() {
            tokens.push(Token { word: std::mem::take(&mut word), ends: false });
        }
        if matches!(c, '\n' | ',' | '.' | ':' | ';' | '!' | '?' | '"' | '“' | '”' | '(' | ')')
            && let Some(last) = tokens.last_mut()
        {
            last.ends = true;
        }
    }
    tokens
}

/// Tanpa judulnya, yang bisa terpotong di tengah nama dan selalu mengulang baris pertama isinya.
fn whole(text: &str) -> &str {
    let text = text.trim();
    match text.split_once('\n') {
        Some((title, rest)) if !title.trim().is_empty() && rest.trim_start().starts_with(title.trim()) => {
            rest.trim_start()
        }
        _ => text,
    }
}

pub(crate) fn words(text: &str) -> Vec<String> {
    let words = text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    words.map(str::to_lowercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_to_read_are_recognised_in_their_usual_forms() {
        for text in [
            "periksa semua group whatsapp, baca semua pesan yang belum dibaca dan laporkan",
            "rangkum semua isi chat disemua group dan laporkan",
            "Tolong analisa grup WA",
            "Memantau percakapan tim",
        ] {
            assert!(wants_reading(text) && is_about_talks(text), "{text}");
        }
        for text in ["Tulis caption promosi kopi", "Susun jadwal shift", ""] {
            assert!(!wants_reading(text), "{text}");
        }
    }

    #[test]
    fn a_request_to_answer_a_chat_is_not_a_request_for_a_report() {
        for text in [
            "coba balas pesan whatsapp untuk koala biru",
            "Tolong balesin chat Mama",
            "jawab pesan Budi di WA, bilang besok saya datang",
            "kirim pesan ke Budi: rapatnya jam 9",
            "kirim wa ke mama",
            "tulis pesan ke Budi lewat WhatsApp",
            "baca chat koala biru di whatsapp lalu balas",
        ] {
            assert!(wants_reply(text), "{text}");
        }
        for text in [
            "Rangkum semua grup WhatsApp dan sebutkan yang harus saya balas",
            "periksa chat whatsapp, mana yang belum dibalas",
            "laporkan chat wa lalu balas yang penting",
            "baca WhatsApp tapi jangan balas",
            "jawab pertanyaan ini: berapa 2 + 2",
            "tulis pesan promosi untuk pelanggan",
            "kirim laporan stok ke WhatsApp",
            "Rangkum penjualan",
            "",
        ] {
            assert!(!wants_reply(text), "{text}");
        }
        assert_eq!(reply_app("kirim pesan ke Budi lewat wa"), Some("WhatsApp"));
        assert!(is_talk_app("\u{200e}WhatsApp") && !is_talk_app("Kalender"));
    }

    #[test]
    fn the_recipient_comes_from_the_words_of_the_order() {
        let seen =
            ["Koala Biru 🐨", "Budi", "Budi Santoso", "Mama Rumah", "Pesan", "Keluarga Besar", "Ani", "Toko"]
                .map(String::from);
        let one = |name: &str| Addressee::One(name.into());
        for (text, wanted) in [
            ("coba balas pesan whatsapp untuk koala biru", one("Koala Biru 🐨")),
            ("balas pesan koala", one("Koala Biru 🐨")),
            ("balas chat Budi Santoso di wa", one("Budi Santoso")),
            ("balas chat Budi di wa", one("Budi")),
            ("balas pesan mama, bilang ke Ani saya pulang", one("Mama Rumah")),
            ("balas pesan pak joko, bilang Ani sudah pulang", one("pak joko")),
            ("balas dengan sopan pesan Budi", one("Budi")),
            ("balas dengan sopan, untuk Budi", one("Budi")),
            ("balas cepat pesan penting dari Budi", one("Budi")),
            ("balas koala biru di wa", one("Koala Biru 🐨")),
            ("balas pesan di grup keluarga besar", one("Keluarga Besar")),
            ("balas pesan mama rumah, bilang Ani sudah pulang", one("Mama Rumah")),
            ("kirim pesan ke Budi kalau Ani tidak datang", one("Budi")),
            ("balas pesan Budi dan Ani", Addressee::Several),
            ("balas pesan whatsapp", Addressee::Nobody),
            ("balas pesan dia di whatsapp", Addressee::Nobody),
            ("tolong jawab pesan dari Pak Joko di WhatsApp", one("pak joko")),
            ("balas pesan whatsapp\n\nKeterangan: Koala Biru", one("Koala Biru 🐨")),
        ] {
            assert_eq!(addressee(text, &seen), wanted, "{text}");
        }
        // Judul tugas yang terpotong tidak dipakai.
        assert_eq!(addressee("balas pesan untuk Pak Jo\nbalas pesan untuk Pak Joko", &[]), one("pak joko"));
        let twins = ["Koala Kantor", "Koala Biru"].map(String::from);
        assert_eq!(addressee("balas pesan untuk koala", &twins), Addressee::Several);
        assert_eq!(addressee("balas pesan untuk koala\n\nKeterangan: koala biru", &twins), one("Koala Biru"));
        // Yang sudah jelas tidak diganti oleh tambahan yang menyebut orang lain.
        assert_eq!(
            addressee("balas pesan Koala Biru\n\nKeterangan: bilang Koala Kantor libur", &twins),
            one("Koala Biru")
        );
        assert_eq!(addressee("balas pesan whatsapp\n\nKeterangan: Pak Joko", &twins), one("pak joko"));
    }

    #[test]
    fn a_talk_app_is_known_before_it_is_allowed() {
        assert_eq!(talk_app("Laporkan chat wa"), Some("WhatsApp"));
        assert_eq!(talk_app("Rangkum grup SLACK"), Some("Slack"));
        for text in ["Rangkum penjualan lalu kirim ke WhatsApp", "Rangkum laporan stok"] {
            assert_eq!(talk_app(text), None, "{text}");
        }
    }

    #[test]
    fn an_app_counts_only_as_a_source() {
        // Nama WhatsApp di macOS diawali tanda arah tulisan yang tidak terlihat.
        let app = "\u{200e}WhatsApp";
        for text in ["Rangkum chat WhatsApp.", "laporan chat wa hari ini", "baca grup di whatsapp"] {
            assert!(mentions(text, app), "{text}");
        }
        for text in [
            "rangkum penjualan lalu kirim ke WhatsApp",
            "laporkan lewat wa",
            "wawancara pelamar",
            "whatsappweb",
        ] {
            assert!(!mentions(text, app), "{text}");
        }
        assert!(mentions("baca buku besar minggu ini", "Buku besar") && !mentions("baca buku", "Buku besar"));
        assert!(!mentions("baca semuanya", "\u{200e}"));
        assert!(mentions("Kirim ke WhatsApp ringkasan grup WhatsApp", app));
    }
}
