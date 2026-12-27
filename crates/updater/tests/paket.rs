//! Paket pembaruan: hanya yang ditandatangani kunci rilis dan lebih baru yang sampai ke aplikasi, dan aplikasi yang
//! terpasang selalu utuh.
#![cfg(unix)]

use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
};

use cosmus_updater::{
    Installed, Release, SigningKey, Staged, UpdateError, Version, pack, payload_start, seal, stage,
};
use tempfile::TempDir;

struct Place {
    dir: TempDir,
    key: SigningKey,
}

const ID: &str = "id.cosmus.desktop";

fn schemas(registry: usize, workspace: usize) -> BTreeMap<String, usize> {
    BTreeMap::from([("registry".into(), registry), ("workspace".into(), workspace)])
}

fn release(version: &str) -> Release {
    Release {
        id: ID.into(),
        version: version.parse().unwrap(),
        target: "macos-aarch64".into(),
        system: "14.0".parse().unwrap(),
        schemas: schemas(9, 29),
    }
}

fn installed(version: &str) -> Installed<'static> {
    Installed {
        id: ID,
        version: version.parse().unwrap(),
        target: "macos-aarch64",
        system: "27.2.1".parse().unwrap(),
        schemas: schemas(9, 29),
    }
}

impl Place {
    fn new() -> Self {
        let place = Self { dir: tempfile::tempdir().unwrap(), key: SigningKey::generate().unwrap() };
        place.bundle("COSMUS.app", "lama");
        place
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Bundel tiruan. Isinya cukup besar supaya penyalinannya makan waktu.
    fn bundle(&self, name: &str, content: &str) -> PathBuf {
        let root = self.at(name);
        fs::create_dir_all(root.join("Contents/MacOS")).unwrap();
        fs::create_dir_all(root.join("Contents/Resources/runtime")).unwrap();
        fs::write(root.join("Contents/Info.plist"), content).unwrap();
        fs::write(root.join("Contents/MacOS/cosmus"), content.repeat(200_000)).unwrap();
        fs::set_permissions(root.join("Contents/MacOS/cosmus"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(root.join("Contents/Resources/runtime/kosong"), "").unwrap();
        root
    }

    fn package(&self, release: &Release, content: &str) -> PathBuf {
        let bundle = self.bundle(&format!("rakitan-{content}"), content);
        let file = self.at(&format!("{content}.cosmusupdate"));
        fs::write(&file, pack(&bundle, release, &self.key).unwrap()).unwrap();
        file
    }

    fn stage(&self, file: &Path, installed: &Installed<'_>) -> Result<Staged, UpdateError> {
        stage(file, &self.key.public(), installed, &self.at("pembaruan"))
    }

    fn refuse(&self, file: &Path, installed: &Installed<'_>, expected: UpdateError) {
        let refused = self.stage(file, installed).unwrap_err();
        assert_eq!(refused, expected);
        assert!(!self.at("pembaruan").exists(), "sisa pemeriksaan yang gagal: {expected}");
        assert_eq!(tree(&self.at("COSMUS.app")), tree(&self.bundle("acuan", "lama")));
    }
}

/// Seluruh isi sebuah folder beserta izin jalannya.
fn tree(root: &Path) -> BTreeMap<PathBuf, Option<(bool, Vec<u8>)>> {
    let mut found = BTreeMap::new();
    let mut waiting = vec![root.to_owned()];
    while let Some(folder) = waiting.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().to_owned();
            if path.is_dir() {
                found.insert(name, None);
                waiting.push(path);
            } else {
                let runs = path.metadata().unwrap().permissions().mode() & 0o111 != 0;
                found.insert(name, Some((runs, fs::read(&path).unwrap())));
            }
        }
    }
    found
}

#[test]
fn a_signed_newer_package_replaces_the_app_and_keeps_the_previous_one() {
    let place = Place::new();
    let (old, new) = (tree(&place.at("COSMUS.app")), place.package(&release("0.2.0+20270101.900"), "baru"));
    let staged = place.stage(&new, &installed("0.1.0+20261227.1200")).unwrap();
    assert_eq!(staged.release(), &release("0.2.0+20270101.900"));
    assert_eq!(tree(&staged.bundle()), tree(&place.at("rakitan-baru")));
    assert_eq!(tree(&place.at("COSMUS.app")), old, "memeriksa belum mengubah apa pun");
    let kept = staged.swap(&place.at("COSMUS.app")).unwrap();
    assert_eq!(tree(&place.at("COSMUS.app")), tree(&place.at("rakitan-baru")));
    assert_eq!(tree(&kept), old);
    let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&place.at("pembaruan")), 0o700);
}

#[test]
fn a_package_signed_by_anyone_else_is_refused() {
    let place = Place::new();
    let new = place.package(&release("0.2.0"), "baru");
    let other = SigningKey::generate().unwrap();
    let forged = pack(&place.at("rakitan-baru"), &release("0.2.0"), &other).unwrap();
    fs::write(place.at("palsu"), &forged).unwrap();
    place.refuse(&place.at("palsu"), &installed("0.1.0"), UpdateError::Forged);

    // Keterangan yang diubah sesudah ditandatangani, dengan panjang yang sama.
    let mut changed = fs::read(&new).unwrap();
    let at = changed.windows(5).position(|part| part == b"0.2.0").unwrap();
    changed[at] = b'9';
    fs::write(place.at("diubah"), &changed).unwrap();
    place.refuse(&place.at("diubah"), &installed("0.1.0"), UpdateError::Forged);
}

#[test]
fn a_damaged_or_cut_package_is_refused() {
    let place = Place::new();
    let whole = fs::read(place.package(&release("0.2.0"), "baru")).unwrap();
    let try_with = |bytes: &[u8], expected: UpdateError| {
        fs::write(place.at("rusak"), bytes).unwrap();
        place.refuse(&place.at("rusak"), &installed("0.1.0"), expected);
    };
    let mut flipped = whole.clone();
    *flipped.last_mut().unwrap() ^= 1;
    try_with(&flipped, UpdateError::Damaged);
    try_with(&whole[..whole.len() - 1], UpdateError::Damaged);
    try_with(&[&whole[..], b"x"].concat(), UpdateError::Damaged);
    try_with(&whole[..40], UpdateError::NotAPackage);
    try_with(b"", UpdateError::NotAPackage);
    try_with(&b"PK\x03\x04 bukan paket COSMUS sama sekali".repeat(20), UpdateError::NotAPackage);
    // Panjang keterangan yang dibuat sangat besar tidak dibaca ke memori.
    let mut endless = whole;
    let length = endless.windows(4).position(|part| part == b"{\"id").unwrap() - 4;
    endless[length..length + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    try_with(&endless, UpdateError::NotAPackage);
}

/// Isi yang masih bisa dibuka dengan rapi, tetapi bukan yang ditandatangani penerbitnya.
#[test]
fn a_tidy_payload_that_was_not_signed_is_refused() {
    let place = Place::new();
    let mut other = fs::read(place.package(&release("0.2.0"), "baru")).unwrap();
    let name = b"Contents/MacOS/cosmus";
    let at = other.windows(name.len()).position(|part| part == name).unwrap();
    // Program yang sama, dipasang dengan nama lain.
    other[at + name.len() - 1] = b'z';
    fs::write(place.at("tertukar"), &other).unwrap();
    place.refuse(&place.at("tertukar"), &installed("0.1.0"), UpdateError::Damaged);
}

#[test]
fn only_a_newer_version_for_this_app_and_this_machine_is_accepted() {
    let place = Place::new();
    let check = |change: &dyn Fn(&mut Release), current: &str, expected: UpdateError| {
        let mut release = release("0.2.0+5");
        change(&mut release);
        let file = place.package(&release, "baru");
        place.refuse(&file, &installed(current), expected);
    };
    check(&|_| (), "0.2.0+5", UpdateError::NotNewer);
    check(&|_| (), "0.2.0+6", UpdateError::NotNewer);
    check(&|_| (), "0.10.0", UpdateError::NotNewer);
    check(&|release| release.id = "id.cosmus.pilot".into(), "0.1.0", UpdateError::OtherApp);
    check(&|release| release.target = "macos-x86_64".into(), "0.1.0", UpdateError::OtherMachine);
    check(&|release| release.system = "28.0".parse().unwrap(), "0.1.0", UpdateError::OldSystem);
    // Versi baru yang tidak mengenal data di perangkat ini akan menolak membukanya.
    check(&|release| release.schemas = schemas(9, 28), "0.1.0", UpdateError::OlderData);
    check(&|release| release.schemas = schemas(8, 30), "0.1.0", UpdateError::OlderData);
    check(&|release| release.schemas.retain(|name, _| name != "registry"), "0.1.0", UpdateError::OlderData);
    let same_version = place.package(&release("0.2.0+6"), "baru");
    assert!(place.stage(&same_version, &installed("0.2.0+5")).is_ok(), "build yang lebih baru");
}

#[test]
fn versions_compare_as_numbers() {
    let version = |text: &str| text.parse::<Version>();
    assert!(version("0.10.0").unwrap() > version("0.9.9+99999999.2359").unwrap());
    assert!(version("1.0.0+20270101.900").unwrap() < version("1.0.0+20270101.1000").unwrap());
    assert_eq!(version("14.0").unwrap(), version("14.0.0").unwrap());
    assert_eq!(version("0.2.0+20270101.900").unwrap().to_string(), "0.2.0+20270101.900");
    for wrong in [
        "",
        "1",
        "1.2.3.4",
        "1.2.x",
        "1.2.3+",
        "1.2.3+1.2.3.4",
        "-1.2.3",
        "+1.2.3",
        "1. 2.3",
        "1.2.99999999999",
    ] {
        assert!(version(wrong).is_err(), "{wrong}");
    }
}

/// Isi paket sudah ditandatangani, tetapi nama di dalamnya tetap tidak boleh keluar dari foldernya.
#[test]
fn a_name_that_leaves_the_folder_is_refused() {
    let place = Place::new();
    let file = place.package(&release("0.2.0"), "baru");
    let whole = fs::read(&file).unwrap();
    let start = payload_start(&whole).unwrap();
    // Satu folder bernama `name`, lalu tanda selesai.
    let with_name = |name: &str| {
        let length = u16::try_from(name.len()).unwrap().to_le_bytes();
        let payload = [&[1], &length[..], name.as_bytes(), &[0]].concat();
        fs::write(place.at("nakal"), seal(&release("0.2.0"), &payload, 0, &place.key).unwrap()).unwrap();
        place.at("nakal")
    };
    for name in
        ["../keluar", "/tmp/keluar-cosmus", "Contents/../../x", "a//x", "a/", "./a", ".", "..", "", "a\\b"]
    {
        place.refuse(&with_name(name), &installed("0.1.0"), UpdateError::Damaged);
    }
    place.stage(&with_name("Contents"), &installed("0.1.0")).unwrap().discard();
    // Nama yang sama dua kali, dan isi yang mengembang melebihi yang dijanjikan keterangannya.
    let payload = &whole[start..];
    let twice = [&payload[..payload.len() - 1], payload].concat();
    let bytes = seal(&release("0.2.0"), &twice, u64::MAX, &place.key).unwrap();
    fs::write(place.at("nakal"), &bytes).unwrap();
    place.refuse(&place.at("nakal"), &installed("0.1.0"), UpdateError::Damaged);
    let bytes = seal(&release("0.2.0"), payload, 100, &place.key).unwrap();
    fs::write(place.at("nakal"), &bytes).unwrap();
    place.refuse(&place.at("nakal"), &installed("0.1.0"), UpdateError::Damaged);
}

#[test]
fn a_bundle_with_a_link_is_not_packed() {
    let place = Place::new();
    let bundle = place.bundle("rakitan", "baru");
    symlink("/etc/passwd", bundle.join("Contents/Resources/tautan")).unwrap();
    assert_eq!(pack(&bundle, &release("0.2.0"), &place.key).unwrap_err(), UpdateError::Damaged);
}

#[test]
fn an_app_that_cannot_be_replaced_stays_as_it_was() {
    let place = Place::new();
    let file = place.package(&release("0.2.0"), "baru");
    let old = tree(&place.at("COSMUS.app"));

    // Folder yang tidak boleh ditulis, seperti /Applications untuk akun tanpa hak admin.
    let shelf = place.at("terkunci");
    fs::create_dir(&shelf).unwrap();
    fs::rename(place.at("COSMUS.app"), shelf.join("COSMUS.app")).unwrap();
    fs::set_permissions(&shelf, fs::Permissions::from_mode(0o555)).unwrap();
    let staged = place.stage(&file, &installed("0.1.0")).unwrap();
    let refused = staged.swap(&shelf.join("COSMUS.app")).unwrap_err();
    fs::set_permissions(&shelf, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(refused, UpdateError::NotReplaceable);
    assert_eq!(tree(&shelf.join("COSMUS.app")), old);

    // Aplikasi yang sudah dipindahkan sejak diperiksa.
    let staged = place.stage(&file, &installed("0.1.0")).unwrap();
    assert!(staged.swap(&place.at("COSMUS.app")).is_err());
    assert!(!place.at("COSMUS.app").exists());
}

#[test]
fn the_picked_file_may_change_after_it_is_checked() {
    let place = Place::new();
    let file = place.package(&release("0.2.0"), "baru");
    let staged = place.stage(&file, &installed("0.1.0")).unwrap();
    fs::write(&file, "diganti sesudah diperiksa").unwrap();
    staged.swap(&place.at("COSMUS.app")).unwrap();
    assert_eq!(tree(&place.at("COSMUS.app")), tree(&place.at("rakitan-baru")));
}

/// Versi sebelumnya disimpan di folder yang sama, dan baru dilepas sesudah ada paket yang sah.
#[test]
fn a_refused_file_does_not_cost_the_previous_version() {
    let place = Place::new();
    let file = place.package(&release("0.2.0"), "baru");
    let kept = place.stage(&file, &installed("0.1.0")).unwrap().swap(&place.at("COSMUS.app")).unwrap();
    assert!(place.stage(&file, &installed("0.2.0")).is_err());
    fs::write(place.at("lain"), "bukan paket").unwrap();
    assert!(place.stage(&place.at("lain"), &installed("0.2.0")).is_err());
    assert_eq!(tree(&kept), tree(&place.bundle("acuan", "lama")));
}

#[test]
fn leftovers_of_an_interrupted_check_do_not_matter() {
    let place = Place::new();
    let file = place.package(&release("0.2.0"), "baru");
    fs::create_dir_all(place.at("pembaruan/bundel/Contents")).unwrap();
    fs::write(place.at("pembaruan/bundel/Contents/sisa"), "sisa").unwrap();
    fs::write(place.at("pembaruan/isi"), "terpotong").unwrap();
    let staged = place.stage(&file, &installed("0.1.0")).unwrap();
    assert_eq!(tree(&staged.bundle()), tree(&place.at("rakitan-baru")));
    staged.discard();
    assert!(!place.at("pembaruan").exists());
}
