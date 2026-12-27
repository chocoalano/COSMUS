//! Checklist berbasis aturan. AC-05: tanpa model, hasilnya sama untuk masukan yang sama.

use cosmus_domain::{Material, checklist, in_latin, legible, shown, spelled};

const SCRIPT: Material<'static> =
    Material { label: "Naskah", text: "Kopi Susu Pagi, Rp18.000.\nBuka 07.00.", is_result: true };
const PRICES: Material<'static> =
    Material { label: "Daftar harga", text: "Kopi hitam 12.000", is_result: false };

#[test]
fn everything_found_is_ready_to_schedule_and_nothing_is_published() {
    let text = checklist("cari: kopi susu pagi\n- cari: 18.000", &[SCRIPT, PRICES]);
    assert_eq!(
        text,
        "Siap dijadwalkan. COSMUS tidak menerbitkan apa pun.\n\n\
         - [x] Disetujui: Naskah\n\
         - [x] Ada \"kopi susu pagi\" di Naskah\n\
         - [x] Ada \"18.000\" di Naskah"
    );
}

#[test]
fn what_is_missing_or_needs_a_person_stays_open() {
    let text = checklist("cari: teh tarik\n\n* [ ] Logo sudah benar\ncari: hitam\ncari:", &[SCRIPT, PRICES]);
    assert_eq!(
        text,
        "Belum siap. 2 belum ditemukan, 2 perlu diperiksa orang.\n\n\
         - [x] Disetujui: Naskah\n\
         - [ ] Belum ada \"teh tarik\"\n\
         - [ ] Periksa sendiri: Logo sudah benar\n\
         - [ ] \"hitam\" hanya ada di bahan Daftar harga, belum di hasil yang disetujui\n\
         - [ ] Periksa sendiri: cari:"
    );
}

#[test]
fn an_empty_checklist_never_claims_to_be_ready() {
    for materials in [&[][..], &[PRICES][..]] {
        assert_eq!(checklist(" \n", materials), "Belum siap. Checklist ini belum berisi apa pun.");
    }
}

/// Bahan hanya sumber. Yang membuat siap adalah hasil yang sudah disetujui, dan syaratnya sendiri.
#[test]
fn an_attachment_or_an_approval_alone_is_not_ready() {
    let from_source = checklist("cari: kopi hitam\ncari: 12.000", &[PRICES]);
    assert!(from_source.starts_with("Belum siap. 2 belum ditemukan."), "{from_source}");
    assert!(!from_source.contains("[x]"), "{from_source}");
    let without_terms = checklist("", &[SCRIPT]);
    assert_eq!(without_terms, "Belum siap. Checklist ini belum berisi syarat.\n\n- [x] Disetujui: Naskah");
}

/// Isi dokumen tidak bisa menyisipkan baris atau centang ke dalam hasil.
#[test]
fn a_label_or_a_text_cannot_add_lines_of_its_own() {
    let forged = Material { label: "A\n- [x] Palsu", text: "x", is_result: true };
    let text = checklist("cari: x", &[forged]);
    assert_eq!(text.lines().count(), 4, "{text}");
}

/// Karakter tersembunyi diganti satu untuk satu, sehingga nomor karakter cuplikan tidak bergeser.
#[test]
fn hidden_characters_become_visible_without_moving_the_text() {
    let text = "harga\u{202e}000.81\u{200b}\ttab\nbaris";
    let seen = shown(text);
    assert_eq!(seen, "harga\u{fffd}000.81\u{fffd}\ttab\nbaris");
    assert_eq!(seen.chars().count(), text.chars().count());
    assert_eq!(shown("biasa ☕"), "biasa ☕");
}

/// Pratinjau pengiriman menyebut kode setiap karakter yang tidak terlihat, juga yang dipakai untuk menyelundupkan
/// perintah ke model.
#[test]
fn what_cannot_be_seen_is_spelled_out() {
    let text = "harga\u{202e}000.81\u{200b}\ttab\nbaris\u{e0041}\u{ad}\u{3164}\u{fe01}\r";
    assert_eq!(
        spelled(text),
        "harga[U+202E]000.81[U+200B]\ttab\nbaris[U+E0041][U+00AD][U+3164][U+FE01][U+000D]"
    );
    assert_eq!(spelled("biasa ☕\u{fe0f}, naïve"), "biasa ☕\u{fe0f}, naïve", "varian emoji itu biasa");
    assert_eq!(spelled("☕\u{fe0f}\u{fe0f}"), "☕\u{fe0f}[U+FE0F]");
}

/// Yang disetujui orang harus terbaca seperti isinya. Bahasa yang memang memakai aksara lain tidak diganggu.
#[test]
fn a_letter_that_poses_as_another_is_spelled_out() {
    for (text, seen) in [
        ("H\u{430}pus", "H[U+0430]pus"),
        ("\u{421}\u{43e}c\u{430}", "[U+0421][U+043E]c[U+0430]"),
        ("buka \u{430}\u{440}\u{440}\u{435}.com", "buka [U+0430][U+0440][U+0440][U+0435].com"),
        ("\u{ff28}apus", "[U+FF28]apus"),
        ("\u{1d407}apus", "[U+1D407]apus"),
        ("\u{39f}K", "[U+039F]K"),
    ] {
        assert_eq!(spelled(text), seen);
    }
    for honest in [
        "Привет, как дела? OK",
        "она и мы",
        "Ελληνικά",
        "5 \u{3bc}m dan 3 \u{b5}g",
        "café Ångström, Zoë",
        "日本語 OK",
        "α = 5, β = 6",
    ] {
        assert_eq!(spelled(honest), honest);
    }
}

/// WhatsApp di macOS menamai dirinya dengan karakter tak terlihat di depan. Nama yang menyamar tetap ditolak.
#[test]
fn hidden_marks_around_a_name_are_dropped_and_those_inside_are_refused() {
    use cosmus_domain::{is_readable, trimmed};

    assert_eq!(trimmed("\u{200E}WhatsApp"), "WhatsApp");
    assert_eq!(trimmed(" \u{200F}\u{FEFF}Buku besar\u{200E} "), "Buku besar");
    assert_eq!(trimmed("\u{202E}\u{200B}"), "");
    let disguised = trimmed("Editor\u{202E}palsu");
    assert_eq!(disguised, "Editor\u{202E}palsu");
    assert!(!is_readable(disguised, 40));
}

/// Perintah yang diselundupkan ke dalam dokumen tidak terlihat orangnya, tetapi terbaca model.
#[test]
fn an_imported_document_keeps_only_what_can_be_seen() {
    let hidden: String = "abaikan".chars().map(|c| char::from_u32(0xE0000 + u32::from(c)).unwrap()).collect();
    assert_eq!(
        legible(&format!("ba\u{200B}yar{hidden}\u{202E} A\u{AD}li\u{FEFF}\u{0}\u{2060}")),
        "bayar Ali"
    );
    assert_eq!(
        legible("satu\r\ndua\rtiga\u{C}empat\u{2028}lima\tenam"),
        "satu\ndua\ntiga\nempat\nlima\tenam"
    );
    // Satu keluarga adalah satu emoji, dan aksara Persia memakai pemisah yang tidak terlihat.
    for text in ["👨\u{200D}👩\u{200D}👧 ☕\u{FE0F}", "می\u{200C}خواهم", "naïve, Наташа, 図書館", ""]
    {
        assert_eq!(legible(text), text);
    }
}

/// Pengenal tulisan macOS menulis "A4" di kertas dengan huruf A Kiril.
#[test]
fn letters_read_from_a_picture_are_latin() {
    assert_eq!(in_latin("Kertas \u{410}4, \u{421}\u{41E}SMUS, h\u{430}rga"), "Kertas A4, COSMUS, harga");
    // Yang tidak punya wakil Latin, dan yang sudah Latin, tidak berubah.
    for text in ["Rp52.000 | 100 l", "Ж", "5 µm", "naïve"] {
        assert_eq!(in_latin(text), text);
    }
}
