//! Yang tidak boleh sampai ke penyimpanan. AC-19 dan AC-35.

use cosmus_domain::inbox::{Category, SourceKey};
use cosmus_notifications::{Captured, Dropped, Policy, SUMMARY_CHARS, admit};

fn event(text: &str) -> Captured {
    Captured::new(SourceKey::Calendar, Category::EventSoon, "acara-1", 1_000, text)
}

fn open() -> Policy {
    Policy { keeps_summary: true, ..Policy::of(SourceKey::Calendar) }
}

fn summary(text: &str) -> String {
    admit(&event(text), &open()).unwrap().summary.unwrap()
}

fn dropped(text: &str) -> Option<Dropped> {
    admit(&event(text), &open()).err()
}

#[test]
fn ordinary_text_is_kept_as_written() {
    for text in [
        "Rapat mingguan tim konten",
        "Kirim brief kopi pukul 10.00",
        "Tinjau kode modul gaji",
        "Verifikasi stok gudang 3",
        "Ulang tahun Sari ke-30",
        "Verifikasi 2500 unit barang masuk",
        "Kebijakan password baru",
        "Rapat 10.00-11.30 di lantai 3",
        "Q4: target 2.500 unit",
    ] {
        assert_eq!(summary(text), text);
    }
}

#[test]
fn login_codes_never_get_in() {
    for text in [
        "Kode verifikasi Anda 482913",
        "482913 adalah kode masuk WhatsApp Anda",
        "OTP: 4829",
        "Your verification code is 482-913",
        "Gunakan kode 482 913 untuk masuk",
        "G-482913 is your Google verification code",
        "JANGAN BERIKAN kode ini ke siapa pun: 7K4P9Q",
        "PIN transaksi 991204",
        "Kode OTP 48291307",
        "482913",
        "kode verifikasi: 48 29 13",
        "Your one-time passcode: AB12-CD34",
        "k\u{200B}ode verifikasi 48\u{200B}2913",
        "Kode verifikasi ４８２９１３",
        "Kode\u{A0}verifikasi\n\n482913",
        "KODE VERIFIKASI 482913",
        "kode verifikasi ٤٨٢٩١٣",
    ] {
        assert_eq!(dropped(text), Some(Dropped::Code), "{text}");
    }
}

#[test]
fn passwords_never_get_in() {
    for text in [
        "Kata sandi wifi: kopi-pagi",
        "password=hunter2",
        "Password akun baru adalah Kopi!Pagi",
        "PIN brankas = delapan",
        "Your password is hunter2",
        "passphrase: empat kata acak",
        "Kata\u{200B} sandi : rahasia",
    ] {
        assert_eq!(dropped(text), Some(Dropped::Password), "{text}");
    }
}

#[test]
fn sign_in_links_never_get_in() {
    for text in [
        "Atur ulang kata sandi: https://contoh.id/a/b",
        "Reset your password https://contoh.id/r?x=1",
        "Klik untuk masuk https://contoh.id/magic/abc",
        "https://contoh.id/verify?token=abc",
        "Konfirmasi email Anda www.contoh.id/k/1",
        "Undangan: contoh.id/auth/callback?code=9",
        "Aktifkan akun https://contoh.id/a",
    ] {
        assert_eq!(dropped(text), Some(Dropped::Link), "{text}");
    }
}

/// Aplikasinya saja sudah cukup untuk membuangnya, apa pun isinya.
#[test]
fn authenticator_apps_never_get_in() {
    for app in [
        "Google Authenticator",
        "com.microsoft.authenticator",
        "1Password",
        "com.1password.1password",
        "Bitwarden",
        "KeePassXC",
        "Authy",
        "Okta Verify",
        "Duo Mobile",
        "LastPass",
        "Dashlane",
        "Passwords",
        "com.apple.Passwords",
        "Proton Pass",
        "Aut\u{200B}hy",
    ] {
        let from = Captured { app: app.into(), ..event("Halo") };
        assert_eq!(admit(&from, &open()).err(), Some(Dropped::Authenticator), "{app}");
    }
    let from = Captured { app: "Compass Studio".into(), ..event("Halo") };
    assert!(admit(&from, &open()).is_ok());
}

#[test]
fn personal_numbers_and_addresses_are_masked() {
    for (text, masked) in [
        ("Rapat di https://meet.contoh.id/abc pukul 9", "Rapat di [tautan] pukul 9"),
        ("Lihat www.contoh.id", "Lihat [tautan]"),
        ("Tinjau https://docs.contoh.id/d/Zk3Q9vT1mP8sLw2RbY7c", "Tinjau [tautan]"),
        ("Lihat contoh.id/brief.", "Lihat [tautan]"),
        ("Hubungi sari@contoh.co.id segera", "Hubungi [email] segera"),
        ("Hubungi <sari@contoh.co.id>", "Hubungi [email]"),
        ("Telepon 0812-3456-7890", "Telepon [angka]"),
        ("Telepon +62 812 3456 7890 besok", "Telepon [angka] besok"),
        ("NIK 3174012345678901", "NIK [angka]"),
        ("Kartu 4111 1111 1111 1111 habis", "Kartu [angka] habis"),
        ("Kunci sk-abcdEFGH1234ijkl5678 dipakai", "Kunci [rahasia] dipakai"),
        ("Pakai ghp_16C7e42F292c6912E7710c838347Ae178B4a", "Pakai [rahasia]"),
    ] {
        assert_eq!(summary(text), masked);
    }
}

#[test]
fn hidden_characters_and_length_cannot_mislead() {
    assert_eq!(summary("Rapat\u{202E}gnay\u{202C}\r\n\tpagi\u{7}"), "Rapatgnay pagi");
    let long = summary(&"kata ".repeat(500));
    assert_eq!(long.chars().count(), SUMMARY_CHARS);
    assert!(long.ends_with('…'));
    // Huruf lebar terbaca sama oleh orang, jadi diperiksa sama.
    assert_eq!(dropped("ｋｏｄｅ 4829"), Some(Dropped::Code));
    assert_eq!(dropped("ｓａｎｄｉ： rahasia"), Some(Dropped::Password));
    // Yang tersembunyi di belakang batas panjang tetap diperiksa.
    let tail = format!("{} kode verifikasi 482913", "kata ".repeat(500));
    assert_eq!(dropped(&tail), Some(Dropped::Code));
}

/// Teks sepanjang apa pun tidak membuat pemeriksaannya macet.
#[test]
fn a_huge_text_is_cheap_to_check() {
    let start = std::time::Instant::now();
    for text in
        ["1 ".repeat(500_000), "a@".repeat(500_000), "https://".repeat(200_000), "-".repeat(1_000_000)]
    {
        let _ = admit(&event(&text), &open());
    }
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

/// Bawaannya hanya metadata. Yang berbahaya tetap dibuang walau teksnya tidak disimpan.
#[test]
fn the_text_is_kept_only_when_asked() {
    let policy = Policy::of(SourceKey::Calendar);
    assert!(!policy.keeps_summary);
    assert_eq!(admit(&event("Rapat"), &policy).unwrap().summary, None);
    assert_eq!(admit(&event("Kode verifikasi 482913"), &policy).err(), Some(Dropped::Code));
    assert_eq!(admit(&event(" \u{200B}\n"), &open()).unwrap().summary, None);
}

#[test]
fn only_chosen_categories_are_accepted() {
    let policy = Policy { categories: Vec::new(), ..open() };
    assert_eq!(admit(&event("Rapat"), &policy).err(), Some(Dropped::NotChosen));
    let other = Captured::new(SourceKey::Calendar, Category::ReviewReady, "x", 1, "Rapat");
    let policy = Policy { categories: vec![Category::ReviewReady], ..open() };
    assert_eq!(
        admit(&other, &policy).err(),
        Some(Dropped::NotChosen),
        "kalender tidak bisa mengaku sebagai tugas"
    );
}

#[test]
fn the_same_item_has_the_same_key() {
    let key = |captured: Captured| admit(&captured, &open()).unwrap().dedupe_key;
    let first = key(event("Rapat"));
    assert_eq!(first, key(event("Rapat, judulnya diganti")));
    assert_eq!(first.len(), 64);
    let others = [
        Captured { item: "acara-2".into(), ..event("Rapat") },
        Captured { at_ms: 2_000, ..event("Rapat") },
        Captured { source: SourceKey::Reminders, category: Category::ReminderDue, ..event("Rapat") },
    ];
    let reminders = Policy { keeps_summary: true, ..Policy::of(SourceKey::Reminders) };
    for other in others {
        let policy = if other.source == SourceKey::Reminders { &reminders } else { &open() };
        assert_ne!(first, admit(&other, policy).unwrap().dedupe_key);
    }
}

/// Isi mentah tidak bocor lewat `{:?}` di pesan error atau log.
#[test]
fn debug_output_hides_the_text() {
    let shown = format!("{:?}", event("Kode verifikasi 482913"));
    assert!(!shown.contains("482913") && !shown.contains("verifikasi"), "{shown}");
}
