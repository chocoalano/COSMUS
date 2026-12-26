//! Disk yang benar-benar penuh, lewat volume kecil sekali pakai. AC-42.
#![cfg(target_os = "macos")]
#![expect(clippy::disallowed_types, reason = "volume ujinya dipasang dan dilepas dengan hdiutil")]

mod alat;

use std::{
    fs::{self, File},
    io::Write,
    path::Path,
    process::Command,
};

use alat::Device;
use cosmus_app_core::new_id;

/// Volume 48 MB yang dilepas dan dihapus bersama tesnya.
struct Volume {
    folder: tempfile::TempDir,
}

impl Volume {
    fn mounted() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let (image, mount) = (folder.path().join("uji.dmg"), folder.path().join("isi"));
        fs::create_dir(&mount).unwrap();
        run(Command::new("hdiutil")
            .args(["create", "-size", "48m", "-fs", "HFS+", "-volname", "cosmus-uji", "-quiet"])
            .arg(&image));
        run(Command::new("hdiutil")
            .args(["attach", "-nobrowse", "-quiet", "-mountpoint"])
            .arg(&mount)
            .arg(&image));
        Self { folder }
    }

    fn path(&self) -> std::path::PathBuf {
        self.folder.path().join("isi")
    }
}

impl Drop for Volume {
    fn drop(&mut self) {
        let _ = Command::new("hdiutil").args(["detach", "-force", "-quiet"]).arg(self.path()).status();
    }
}

fn run(command: &mut Command) {
    assert!(command.status().unwrap().success());
}

/// Mengisi volume sampai tidak ada satu blok pun yang tersisa.
fn fill(folder: &Path) -> std::path::PathBuf {
    let path = folder.join("pengisi");
    let mut file = File::create(&path).unwrap();
    for size in [1 << 20, 64 << 10, 4 << 10, 1] {
        while file.write_all(&vec![0; size]).is_ok() {}
    }
    let _ = file.sync_all();
    path
}

#[tokio::test]
async fn a_full_disk_opens_the_workspace_for_reading_and_recovers() {
    let volume = Volume::mounted();
    let mut device = Device::on_folder(volume.path().join("data")).await;
    device.sign_in("akun-1", &["t-1"]).await;
    let id = device.create("t-1", "Studio");
    device.app.open_workspace(&id).unwrap();
    device.app.create_project("Kampanye", &new_id()).unwrap();
    device.app.close_workspace();

    // Aplikasinya ditutup dulu, sehingga tidak ada file WAL yang tersisa.
    device.app = Device::beside(&device).app.clone();
    let filler = fill(&volume.path());
    device.restart();
    assert!(device.app.automation_stop().is_engaged, "penghentian berlaku walaupun belum tertulis");
    device.unlock();
    let opened = device.app.open_workspace(&id).unwrap();
    assert!(opened.is_frozen);
    assert_eq!(opened.board.projects.len(), 1, "isinya tetap bisa dibaca");
    let refused = alat::code(device.app.create_project("Baru", &new_id()));
    assert_eq!(refused, "DISK_FULL");
    assert!(!device.app.thaw());

    fs::remove_file(filler).unwrap();
    assert!(device.app.thaw());
    assert!(!device.app.opened().unwrap().unwrap().is_frozen);
    device.app.create_project("Baru", &new_id()).unwrap();
    drop(device);
}
