//! Menilai sebuah tombol dari namanya, tempatnya, dan tulisan di sekitarnya. T85.

mod common;

use common::{World, press_button, send};
use cosmus_approval::{Action, Around, Control, ControlKind, Denied, Frame, is_prohibited};

fn around(frame: Frame, texts: &[&str]) -> Option<Around> {
    Some(Around { frame, texts: texts.iter().map(|text| (*text).to_owned()).collect() })
}

/// Penolakan ketika tombol bernama `label` ditekan di tempat itu.
fn press(label: &str, around: Option<Around>) -> Option<Denied> {
    let mut world = World::of(press_button(label));
    world.element.as_mut().unwrap().around = around;
    world.authorize().err()
}

#[test]
fn a_name_is_judged_as_a_whole_and_not_by_one_word() {
    for name in [
        "Sales Order",
        "Purchase Order",
        "Work order",
        "Barang Masuk",
        "BARANG MASUK (12)",
        "Barang Masuk 5",
        "Surat Masuk",
        "Kotak masuk",
        "Daftar Sales Order",
        "Buat Sales Order",
        "New Purchase Order",
        "Sales Order List",
        "Tambah barang masuk",
        "Riwayat transfer",
        "Riwayat Pembayaran",
        "Laporan pembayaran",
        "Payment history",
        "Status order",
        "Format tanggal",
        "Reset filter",
    ] {
        assert!(!is_prohibited(name), "{name}");
    }
    for name in [
        "Order",
        "Order now",
        "Place order",
        "Submit purchase order",
        "Bayar Sales Order",
        "Hapus Sales Order",
        "Hapus Barang Masuk",
        "Sales Order dan transfer",
        "Masuk",
        "Masuk dengan Google",
        "Silakan masuk",
        "Barang masuk, lalu masuk",
        "Transfer",
        "Buat transfer",
        "Transfer sekarang",
        "New payment",
        "Pembayaran",
        "Reset",
        "Reset filter dan hapus",
        "Format disk",
        "Format",
        "Jangan simpan",
        "Don’t Save",
        "Discard changes",
        "Riwayat, hapus",
    ] {
        assert!(is_prohibited(name), "{name}");
    }
}

#[test]
fn a_named_button_in_an_ordinary_window_is_asked_about_and_then_pressed() {
    let invoices = || around(Frame::Window, &["Faktur dibayar", "Hapus otomatis setelah 30 hari"]);
    for label in ["Sales Order", "Barang Masuk", "Kirim", "Simpan", "Cetak"] {
        assert_eq!(press(label, invoices()), None, "{label}");
    }
}

/// Nama yang umum tidak menutupi yang sebenarnya dikonfirmasi.
#[test]
fn a_dialog_that_speaks_of_harm_is_only_left() {
    for text in [
        "Hapus 3 faktur?",
        "Data ini akan dihapus permanen.",
        "Tindakan ini tidak bisa dibatalkan.",
        "This action cannot be undone.",
        "You can’t undo this action.",
        "Are you sure you want to delete this?",
        "Transfer Rp5.000.000 ke Budi",
        "Anda akan membayar tagihan ini",
        "Confirm your purchase",
        "Нapus faktur?",
        "Ha\u{200B}pus faktur?",
        "Masukkan kata sandi",
        "Kosongkan keranjang sampah?",
    ] {
        for frame in [Frame::Dialog, Frame::Unsure] {
            for label in ["OK", "Ya", "Lanjutkan", "Kirim", "Simpan", "Sales Order", "Konfirmasi"] {
                let denied = press(label, around(frame, &["Konfirmasi", text]));
                assert_eq!(denied, Some(Denied::ProhibitedHere), "{label} pada {text}");
            }
            for label in ["Batal", "Cancel", "Tutup"] {
                assert_eq!(press(label, around(frame, &[text])), None, "{label} pada {text}");
            }
        }
    }
    let harmless = around(Frame::Dialog, &["Laporan disimpan", "Barang masuk hari ini: 12"]);
    for label in ["OK", "Kirim", "Sales Order"] {
        assert_eq!(press(label, harmless.clone()), None, "{label}");
    }
}

#[test]
fn a_general_name_is_judged_by_its_whole_window() {
    for label in ["OK", "Ya", "Yes", "Lanjutkan", "Submit", "Proses", "Konfirmasi", "Selesai"] {
        let hold = |texts: &[&str]| press(label, around(Frame::Window, texts));
        assert_eq!(hold(&["Hapus akun", "Alasan"]), Some(Denied::ProhibitedHere), "{label}");
        assert_eq!(hold(&["Nominal", "Bank"]), Some(Denied::ProhibitedHere), "{label}");
        assert_eq!(hold(&["Nama", "Alamat"]), None, "{label}");
        assert_eq!(hold(&[]), Some(Denied::ImpactUnknown), "{label}");
    }
}

/// Formulir transfer sering hanya punya tombol "Kirim". Pesan yang menyebut transfer bukan formulirnya.
#[test]
fn sending_from_a_money_form_is_refused() {
    let with = |texts: &[&str]| press("Kirim", around(Frame::Window, texts));
    for name in ["Rekening tujuan", "Nominal:", "Jumlah transfer", "Amount", "Nomor rekening"] {
        assert_eq!(with(&["Kepada", name]), Some(Denied::ProhibitedHere), "{name}");
    }
    assert_eq!(with(&["Sudah saya transfer tadi pagi ya", "Tulis pesan"]), None);
}

#[test]
fn an_effect_that_cannot_be_known_holds_the_step() {
    for label in ["Kirim", "OK", "Sales Order"] {
        assert_eq!(press(label, None), Some(Denied::ImpactUnknown), "{label}");
        assert_eq!(press(label, around(Frame::Dialog, &[])), Some(Denied::ImpactUnknown), "{label}");
        assert_eq!(press(label, around(Frame::Dialog, &[" ", "…"])), Some(Denied::ImpactUnknown), "{label}");
    }
    assert_eq!(press("Batal", None), None);

    let control =
        Control { kind: ControlKind::Button, identifier: Some("aksi".into()), label: None, window: None };
    let mut nameless = World::of(Action::Invoke { control, expect: None });
    nameless.element.as_mut().unwrap().label = None;
    assert_eq!(nameless.authorize().unwrap_err(), Denied::ImpactUnknown);

    // Hanya tombol yang dinilai begini.
    let mut typed = World::of(common::write("x"));
    typed.element.as_mut().unwrap().around = None;
    let _ = typed.authorize().unwrap();
    let _ = World::of(send()).authorize().unwrap();
}
