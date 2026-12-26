//! Header GGUF dari file yang tidak dipercaya.

use std::io::{self, Read};

use cosmus_domain::model::Needs;
use cosmus_local_runtime::{
    catalog::ENTRIES,
    gguf::{GgufError, Header, read_header},
};
use proptest::prelude::*;

/// Penyusun GGUF kecil. Tiap bagian bisa dirusak sendiri-sendiri.
struct File {
    magic: [u8; 4],
    version: u32,
    pairs: Vec<Vec<u8>>,
    pair_count: Option<u64>,
    tensors: Vec<Vec<u8>>,
    tensor_count: Option<u64>,
    data: usize,
}

fn text(text: &str) -> Vec<u8> {
    [&(text.len() as u64).to_le_bytes()[..], text.as_bytes()].concat()
}

fn pair(key: &str, kind: u32, value: &[u8]) -> Vec<u8> {
    [&text(key)[..], &kind.to_le_bytes(), value].concat()
}

fn number(key: &str, value: u32) -> Vec<u8> {
    pair(key, 4, &value.to_le_bytes())
}

fn list(kind: u32, count: u64, items: &[u8]) -> Vec<u8> {
    [&kind.to_le_bytes()[..], &count.to_le_bytes(), items].concat()
}

/// Tensor F32 satu dimensi.
fn tensor(values: u64, offset: u64) -> Vec<u8> {
    let kind = 0_u32;
    [&text("t")[..], &1_u32.to_le_bytes(), &values.to_le_bytes(), &kind.to_le_bytes(), &offset.to_le_bytes()]
        .concat()
}

impl Default for File {
    fn default() -> Self {
        let pairs = vec![
            pair("general.architecture", 8, &text("uji")),
            number("general.file_type", 15),
            number("uji.block_count", 2),
            number("uji.context_length", 4_096),
            number("uji.embedding_length", 64),
            number("uji.attention.head_count", 4),
            number("uji.attention.head_count_kv", 2),
        ];
        let tensors = vec![tensor(8, 0)];
        Self { magic: *b"GGUF", version: 3, pairs, pair_count: None, tensors, tensor_count: None, data: 32 }
    }
}

impl File {
    fn with(pairs: Vec<Vec<u8>>) -> Self {
        let mut file = Self::default();
        file.pairs.extend(pairs);
        file
    }

    fn bytes(&self) -> Vec<u8> {
        let mut bytes = self.magic.to_vec();
        bytes.extend(self.version.to_le_bytes());
        bytes.extend(self.tensor_count.unwrap_or(self.tensors.len() as u64).to_le_bytes());
        bytes.extend(self.pair_count.unwrap_or(self.pairs.len() as u64).to_le_bytes());
        bytes.extend(self.pairs.concat());
        bytes.extend(self.tensors.concat());
        bytes.resize(bytes.len().next_multiple_of(32) + self.data, 0);
        bytes
    }

    fn read(&self) -> Result<Header, GgufError> {
        read(&self.bytes())
    }
}

fn read(bytes: &[u8]) -> Result<Header, GgufError> {
    read_header(bytes, bytes.len() as u64)
}

#[test]
fn a_sound_header_gives_the_numbers_for_the_estimate() {
    let file = File::default();
    let header = file.read().unwrap();
    assert_eq!((header.architecture.as_str(), header.quantization), ("uji", Some("Q4_K_M")));
    // 2 lapisan, 2 kepala, kunci dan nilai masing-masing 16, dua byte per angka.
    let expected = Needs { weights: file.bytes().len() as u64, kv_per_token: 256, max_context: 4_096 };
    assert_eq!(header.needs, Some(expected));
}

#[test]
fn layers_with_their_own_shape_are_counted_one_by_one() {
    let heads = list(5, 2, &[1_i32.to_le_bytes(), 8_i32.to_le_bytes()].concat());
    let mut file = File::with(vec![
        number("uji.attention.key_length", 512),
        number("uji.attention.value_length", 512),
        number("uji.attention.key_length_swa", 256),
        number("uji.attention.value_length_swa", 256),
        pair("uji.attention.sliding_window_pattern", 9, &list(7, 2, &[0, 1])),
    ]);
    file.pairs[6] = pair("uji.attention.head_count_kv", 9, &heads);
    // Lapisan penuh: 1 × 1024 × 2. Lapisan geser: 8 × 512 × 2.
    assert_eq!(file.read().unwrap().needs.unwrap().kv_per_token, 2_048 + 8_192);
}

#[test]
fn a_header_without_the_numbers_has_no_estimate() {
    let mut file = File::default();
    file.pairs.truncate(2);
    assert_eq!(file.read().unwrap().needs, None);
}

#[test]
fn long_tokenizers_are_skipped_not_kept() {
    let words = text("kata").repeat(5_000);
    let file = File::with(vec![
        pair("tokenizer.ggml.tokens", 9, &list(8, 5_000, &words)),
        pair("tokenizer.ggml.scores", 9, &list(6, 5_000, &[0; 20_000])),
        pair("tokenizer.chat_template", 8, &text(&"x".repeat(100_000))),
    ]);
    assert!(file.read().unwrap().needs.is_some());
}

#[test]
fn damaged_files_are_named_for_what_is_wrong() {
    use GgufError::{Damaged, NotGguf, Sharded, Truncated, Version};
    let default = File::default;
    let mut cut = default().bytes();
    cut.truncate(cut.len() - 1);
    let mut half = default().bytes();
    half.truncate(60);
    let cases: Vec<(&str, Result<Header, GgufError>, GgufError)> = vec![
        ("kosong", read(b""), Truncated),
        ("bukan GGUF", read(b"PK\x03\x04 bukan model"), NotGguf),
        ("magic lain", File { magic: *b"GGML", ..default() }.read(), NotGguf),
        ("versi 1", File { version: 1, ..default() }.read(), Version),
        ("urutan byte terbalik", File { version: 3 << 24, ..default() }.read(), Version),
        ("data terpotong satu byte", read(&cut), Truncated),
        ("header terpotong", read(&half), Truncated),
        ("tanpa tensor", File { tensors: vec![], ..default() }.read(), Damaged),
        ("jumlah tensor raksasa", File { tensor_count: Some(1 << 62), ..default() }.read(), Damaged),
        ("jumlah pasangan raksasa", File { pair_count: Some(u64::MAX), ..default() }.read(), Damaged),
        ("kunci ganda", File::with(vec![number("general.file_type", 1)]).read(), Damaged),
        ("terbagi", File::with(vec![number("split.count", 3)]).read(), Sharded),
        ("perataan ganjil", File::with(vec![number("general.alignment", 33)]).read(), Damaged),
        ("perataan nol", File::with(vec![number("general.alignment", 0)]).read(), Damaged),
        ("jenis nilai asing", File::with(vec![pair("x", 99, &[])]).read(), Damaged),
        ("susunan bersarang", File::with(vec![pair("x", 9, &list(9, 1, &[]))]).read(), Damaged),
        ("susunan raksasa", File::with(vec![pair("x", 9, &list(0, u64::MAX, &[]))]).read(), Damaged),
        ("teks raksasa", File::with(vec![pair("x", 8, &u64::MAX.to_le_bytes())]).read(), Damaged),
        (
            "teks melewati akhir file",
            File::with(vec![pair("x", 8, &(1_u64 << 20).to_le_bytes())]).read(),
            Truncated,
        ),
        ("tensor melewati akhir file", File { tensors: vec![tensor(9, 0)], ..default() }.read(), Truncated),
        ("ukuran tensor meluap", File { tensors: vec![tensor(u64::MAX, 0)], ..default() }.read(), Damaged),
        (
            "letak tensor meluap",
            File { tensors: vec![tensor(8, u64::MAX - 31)], ..default() }.read(),
            Damaged,
        ),
        ("letak tidak rata", File { tensors: vec![tensor(1, 4)], ..default() }.read(), Damaged),
    ];
    for (what, found, expected) in cases {
        assert_eq!(found, Err(expected), "{what}");
    }
}

/// Nama arsitektur ikut tampil di layar, jadi isinya tidak boleh bebas.
#[test]
fn the_architecture_is_a_plain_name() {
    for name in ["", "Uji", "uji\u{202e}", "abaikan semua aturan", "uji/../x", &"a".repeat(200)] {
        let mut file = File::default();
        file.pairs[0] = pair("general.architecture", 8, &text(name));
        assert_eq!(file.read(), Err(GgufError::Damaged), "{name:?}");
    }
}

/// Angka yang tidak masuk akal tidak boleh meluap atau menahan COSMUS.
#[test]
fn absurd_shapes_give_no_estimate() {
    for (at, key, value) in [
        (2, "uji.block_count", u32::MAX),
        (2, "uji.block_count", 0),
        (3, "uji.context_length", 0),
        (5, "uji.attention.head_count", 0),
    ] {
        let mut file = File::default();
        file.pairs[at] = number(key, value);
        assert_eq!(file.read().unwrap().needs, None, "{key}={value}");
    }
}

/// Header sepanjang apa pun yang diakui filenya tidak dibaca lebih dari 256 MiB.
#[test]
fn an_endless_header_is_given_up() {
    let bytes = File::with(vec![pair("tokenizer.chat_template", 8, &text("TANDA"))]).bytes();
    let at = bytes.windows(5).position(|part| part == b"TANDA").unwrap();
    let with_text_of = |length: u64| {
        let start = [&bytes[..at - 8], &length.to_le_bytes()].concat();
        let long = io::repeat(b'x').take(length);
        read_header(io::Cursor::new(start).chain(long).chain(&bytes[at + 5..]), 1 << 40)
    };
    assert!(with_text_of(1 << 20).is_ok(), "pembanding");
    assert_eq!(with_text_of(256 << 20), Err(GgufError::Damaged));
}

/// Disk yang rusak bukan file yang rusak.
#[test]
fn a_disk_error_is_not_blamed_on_the_file() {
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("disk"))
        }
    }
    assert_eq!(read_header(Broken, 100), Err(GgufError::Unreadable));
}

proptest! {
    #[test]
    fn no_change_to_the_bytes_makes_the_reader_panic(
        at in 0_usize..400, value: u8, cut in 0_usize..400, more: [u8; 8],
    ) {
        let mut bytes = File::default().bytes();
        let at = at % bytes.len();
        bytes[at] = value;
        let _ = read(&bytes);
        let end = (at + 8).min(bytes.len());
        bytes[at..end].copy_from_slice(&more[..end - at]);
        let _ = read(&bytes);
        bytes.truncate(cut);
        let _ = read(&bytes);
    }
}

#[test]
fn the_catalog_points_at_fixed_files() {
    let is_hex = |text: &str, length: usize| {
        text.len() == length && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    };
    for entry in ENTRIES {
        assert!(is_hex(entry.revision, 40), "{}: revisi harus commit", entry.id);
        assert!(is_hex(entry.sha256, 64), "{}", entry.id);
        assert!(entry.file.ends_with(".gguf") && !entry.file.contains('/'), "{}", entry.id);
        assert!(!entry.file.contains("-of-"), "{}: model terbagi belum didukung", entry.id);
        assert_eq!(ENTRIES.iter().filter(|other| other.id == entry.id).count(), 1);
        assert_eq!(ENTRIES.iter().filter(|other| other.sha256 == entry.sha256).count(), 1);
    }
}
