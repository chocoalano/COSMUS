//! Pembaruan dari berkas bertanda tangan, dari pemeriksaan sampai versi sebelumnya disimpan. AC-61.
#![cfg(target_os = "macos")]

mod alat;
#[path = "../../platform_bridge/tests/bundel/mod.rs"]
mod bundel;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use alat::{Desk, code};
use bundel::build;
use cosmus_ai_gateway::{NoModel, Simulator};
use cosmus_app_core::{UpdateState, rules::TaskStatus};
use cosmus_domain::work::Template;
use cosmus_platform_bridge::Bundle;
use cosmus_updater::{Release, SigningKey, pack};

const ID: &str = "id.cosmus.desktop";

struct Shop {
    desk: Desk,
    key: SigningKey,
}

impl Shop {
    /// COSMUS 0.1.0 terpasang di sebuah folder aplikasi.
    async fn open(desk: Desk) -> Self {
        let key = SigningKey::generate().unwrap();
        let mut shop = Self { desk, key };
        let apps = shop.desk.device.dir.path().join("Aplikasi");
        fs::create_dir(&apps).unwrap();
        let installed = build(&apps, "COSMUS.app", ID, "0.1.0");
        shop.desk.device.updates = Some((shop.key.public().to_string(), installed));
        shop.desk.restart();
        shop
    }

    fn installed(&self) -> Bundle {
        Bundle::at(&self.desk.device.dir.path().join("Aplikasi/COSMUS.app")).unwrap()
    }

    fn kept(&self) -> Option<Bundle> {
        Bundle::at(&self.desk.device.dir.path().join("pembaruan/bundel"))
    }

    /// Paket yang mengaku berisi `said`, sedangkan isinya `bundle`.
    fn package(&self, bundle: &Bundle, said: &str) -> PathBuf {
        let release = Release {
            id: ID.into(),
            version: format!("{said}+20270101.900").parse().unwrap(),
            target: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            system: "14.0".parse().unwrap(),
            schemas: cosmus_storage_sqlite::schemas(),
        };
        self.desk.file("baru.cosmusupdate", pack(&bundle.path, &release, &self.key).unwrap())
    }

    fn built(&self, version: &str) -> Bundle {
        build(self.desk.device.dir.path(), &format!("rakitan-{version}"), ID, version)
    }

    fn state(&self) -> Option<UpdateState> {
        self.desk.device.app.update_state()
    }

    fn check(&self, file: &Path) -> &'static str {
        code(self.desk.device.app.check_update(file))
    }
}

#[tokio::test]
async fn a_checked_version_is_installed_and_the_previous_one_is_kept() {
    let mut shop = Shop::open(Desk::with(Arc::new(NoModel)).await).await;
    let current = "0.1.0+20270101.900".to_owned();
    assert_eq!(shop.state(), Some(UpdateState { current: current.clone(), offered: None }));
    let file = shop.package(&shop.built("0.2.0"), "0.2.0");
    assert_eq!(shop.check(&file), "diizinkan");
    let offered = Some("0.2.0+20270101.900".to_owned());
    assert_eq!(shop.state(), Some(UpdateState { current, offered }));
    assert_eq!(shop.installed().version, "0.1.0", "memeriksa belum memasang");

    let place = shop.desk.device.app.install_update().unwrap();
    assert_eq!(place, shop.installed().path);
    assert_eq!(
        (shop.installed().version.as_str(), shop.kept().unwrap().version.as_str()),
        ("0.2.0", "0.1.0")
    );
    assert_eq!(code(shop.desk.device.app.install_update()), "UPDATE_NOT_REPLACEABLE", "hanya satu kali");

    // Versi baru yang dibuka tidak membuang versi sebelumnya, dan ruang kerjanya tetap terbuka.
    shop.desk.device.updates = Some((shop.key.public().to_string(), shop.installed()));
    shop.desk.restart();
    assert_eq!(shop.kept().unwrap().version, "0.1.0");
    assert_eq!(shop.state().unwrap().current, "0.2.0+20270101.900");
}

#[tokio::test]
async fn a_package_that_is_not_what_it_says_changes_nothing() {
    let shop = Shop::open(Desk::with(Arc::new(NoModel)).await).await;
    let built = shop.built("0.2.0");
    // Isinya versi lain daripada yang ditandatangani di keterangannya.
    assert_eq!(shop.check(&shop.package(&built, "0.3.0")), "UPDATE_DAMAGED");
    // Aplikasi di dalamnya diubah sesudah ditandatangani, lalu dipaketkan dengan kunci yang benar.
    let good = shop.package(&built, "0.2.0");
    fs::write(built.path.join("Contents/Resources/isi.txt"), "diubah").unwrap();
    assert_eq!(shop.check(&shop.package(&built, "0.2.0")), "UPDATE_OTHER_MAKER");
    assert!(good.exists());
    assert_eq!(shop.check(&shop.desk.file("catatan.txt", "bukan paket")), "UPDATE_NOT_A_PACKAGE");
    assert_eq!((shop.state().unwrap().offered, shop.kept()), (None, None));
    assert_eq!(code(shop.desk.device.app.install_update()), "UPDATE_NOT_REPLACEABLE");
    assert_eq!(shop.installed().version, "0.1.0");
}

#[tokio::test]
async fn a_locked_cosmus_or_a_build_without_a_key_installs_nothing() {
    let mut shop = Shop::open(Desk::with(Arc::new(NoModel)).await).await;
    let file = shop.package(&shop.built("0.2.0"), "0.2.0");
    assert_eq!(shop.check(&file), "diizinkan");
    shop.desk.device.app.lock();
    assert_eq!(shop.check(&file), "APP_LOCKED");
    assert_eq!(code(shop.desk.device.app.install_update()), "APP_LOCKED");
    assert_eq!(shop.installed().version, "0.1.0");

    shop.desk.device.updates = None;
    shop.desk.restart();
    assert_eq!(shop.state(), None);
    assert_eq!(shop.check(&file), "UPDATE_NOT_REPLACEABLE");
}

#[tokio::test]
async fn an_update_waits_for_running_work() {
    let desk = Desk::with(Arc::new(Simulator::new(Duration::from_secs(60)))).await;
    let shop = Shop::open(desk).await;
    assert_eq!(shop.check(&shop.package(&shop.built("0.2.0"), "0.2.0")), "diizinkan");
    shop.desk.project();
    let task = shop.desk.task(Template::Brief, "Tulis draf.", &[]);
    let run = shop.desk.start(&task, &[]).unwrap();
    shop.desk.until(|board| board.tasks.iter().any(|task| task.status == TaskStatus::Running)).await;
    assert_eq!(code(shop.desk.device.app.install_update()), "UPDATE_BUSY");
    assert_eq!(shop.installed().version, "0.1.0");
    shop.desk.device.app.cancel_run(&run).unwrap();
    shop.desk.until(|board| board.tasks.iter().all(|task| task.status != TaskStatus::Running)).await;
    shop.desk.device.app.install_update().unwrap();
    assert_eq!(shop.installed().version, "0.2.0");
}

/// COSMUS ditutup sesudah memeriksa dan sebelum memasang.
#[tokio::test]
async fn a_checked_version_that_was_never_installed_is_dropped_at_the_next_start() {
    let mut shop = Shop::open(Desk::with(Arc::new(NoModel)).await).await;
    assert_eq!(shop.check(&shop.package(&shop.built("0.2.0"), "0.2.0")), "diizinkan");
    assert!(shop.kept().is_some());
    shop.desk.restart();
    assert_eq!((shop.state().unwrap().offered, shop.kept()), (None, None));

    assert_eq!(shop.check(&shop.package(&shop.built("0.2.0"), "0.2.0")), "diizinkan");
    shop.desk.device.app.discard_update();
    assert_eq!((shop.state().unwrap().offered, shop.kept()), (None, None));
}

/// Dua paket yang dirakit `scripts/rilis-macos.sh`, bukan bundel tiruan. Yang lama diperbarui di folder sementara.
///
/// `COSMUS_UJI_TERPASANG` adalah aplikasi versi lama, `COSMUS_UJI_PEMBARUAN` berkas versi barunya, dan
/// `COSMUS_UPDATE_PUBLIC_KEY` kunci publik rilisnya.
#[tokio::test]
#[ignore = "perlu dua paket dari scripts/rilis-macos.sh"]
async fn a_released_package_updates_the_released_app_before_it() {
    let given = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("isi {name}"));
    let mut desk = Desk::with(Arc::new(NoModel)).await;
    let folder = desk.device.dir.path().join("Aplikasi");
    fs::create_dir(&folder).unwrap();
    let app = folder.join("COSMUS.app");
    copy(Path::new(&given("COSMUS_UJI_TERPASANG")), &app);
    let old = Bundle::at(&app).unwrap();
    desk.device.updates = Some((given("COSMUS_UPDATE_PUBLIC_KEY"), old.clone()));
    desk.restart();

    let file = PathBuf::from(given("COSMUS_UJI_PEMBARUAN"));
    let mut changed = fs::read(&file).unwrap();
    let middle = changed.len() / 2;
    changed[middle] ^= 1;
    let changed = desk.file("diubah.cosmusupdate", changed);
    assert_eq!(code(desk.device.app.check_update(&changed)), "UPDATE_DAMAGED");
    desk.device.app.check_update(&file).unwrap();
    let place = desk.device.app.install_update().unwrap();
    let new = Bundle::at(&place).unwrap();
    assert_eq!((&place, &new.id), (&app, &old.id));
    assert_ne!((&new.version, &new.build), (&old.version, &old.build));
    assert!(new.is_from_same_maker(&old), "tanda tangan kodenya tetap utuh sesudah dibuka dan ditukar");
    let kept = Bundle::at(&desk.device.dir.path().join("pembaruan/bundel")).unwrap();
    assert_eq!((kept.version, kept.build), (old.version, old.build));
    assert_eq!(code(desk.device.app.check_update(&changed)), "UPDATE_DAMAGED");
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let (from, name) = entry.map(|entry| (entry.path(), entry.file_name())).unwrap();
        if from.is_dir() {
            copy(&from, &to.join(name));
        } else {
            fs::copy(&from, to.join(name)).unwrap();
        }
    }
}
