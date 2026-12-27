//! Prosesnya dimatikan paksa di sembarang waktu. Aplikasi yang terpasang selalu salah satu versi secara utuh.
#![cfg(unix)]
#![expect(clippy::disallowed_types, reason = "tes mematikan proses pembaruannya sendiri")]

use std::{
    env, fs,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use cosmus_updater::{Installed, Release, SigningKey, pack, stage};

const FOLDER: &str = "COSMUS_UJI_TERPUTUS";
const FILES: usize = 6;

fn release(version: &str) -> Release {
    Release {
        id: "id.cosmus.desktop".into(),
        version: version.parse().unwrap(),
        target: "macos-aarch64".into(),
        system: "14.0".parse().unwrap(),
        schemas: Default::default(),
    }
}

fn bundle(root: &Path, content: &str) {
    fs::create_dir_all(root.join("Contents")).unwrap();
    for index in 0..FILES {
        fs::write(root.join(format!("Contents/{index}")), content.repeat(2_000)).unwrap();
    }
}

/// Versi yang terpasang. Gagal bila berkasnya berasal dari dua versi atau kurang.
fn whole(root: &Path) -> String {
    let read = |index| fs::read_to_string(root.join(format!("Contents/{index}"))).unwrap();
    let first = read(0);
    assert!((1..FILES).all(|index| read(index) == first), "dua versi bercampur");
    let kind = &first[..4];
    assert_eq!(first, kind.repeat(2_000), "isinya terpotong");
    kind.to_owned()
}

/// Memasang dua versi bergantian sampai dimatikan. Hanya berjalan di dalam proses anak.
#[test]
fn keep_updating() {
    let Some(folder) = env::var_os(FOLDER) else { return };
    let folder = Path::new(&folder);
    let seed: [u8; 32] = fs::read(folder.join("kunci")).unwrap().try_into().unwrap();
    let key = SigningKey::from_seed(&seed).public();
    let installed = Installed {
        id: "id.cosmus.desktop",
        version: "0.1.0".parse().unwrap(),
        target: "macos-aarch64",
        system: "14.0".parse().unwrap(),
        schemas: Default::default(),
    };
    loop {
        for file in ["dua", "satu"] {
            let staged = stage(&folder.join(file), &key, &installed, &folder.join("pembaruan")).unwrap();
            staged.swap(&folder.join("COSMUS.app")).unwrap();
            fs::write(folder.join("pernah"), "ya").unwrap();
        }
    }
}

#[test]
fn an_update_killed_at_any_moment_leaves_one_whole_version() {
    let dir = tempfile::tempdir().unwrap();
    let key = SigningKey::generate().unwrap();
    fs::write(dir.path().join("kunci"), *key.seed()).unwrap();
    for (name, content) in [("satu", "satu"), ("dua", "dua!")] {
        let built = dir.path().join(format!("rakitan-{name}"));
        bundle(&built, content);
        fs::write(dir.path().join(name), pack(&built, &release("0.2.0"), &key).unwrap()).unwrap();
    }
    bundle(&dir.path().join("COSMUS.app"), "satu");
    let mut seen = std::collections::BTreeSet::new();
    let started = Instant::now();
    let app = dir.path().join("COSMUS.app");
    let must_exist = || assert!(app.exists(), "ada saat ketika aplikasinya tidak ada");
    for round in 0_u64.. {
        if round >= 40 && seen.len() == 2 {
            break;
        }
        let mut updating = Command::new(env::current_exe().unwrap())
            .args(["keep_updating", "--exact"])
            .env(FOLDER, dir.path())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        while !dir.path().join("pernah").exists() {
            assert!(started.elapsed() < Duration::from_secs(60), "tidak pernah menukar");
            must_exist();
        }
        // Dimatikan pada jeda yang bergeser, supaya mengenai setiap tahapnya. Jedanya memanjang di mesin yang lambat.
        // Selama itu aplikasinya terus dilihat.
        let end = Instant::now() + Duration::from_micros(round * 7_919 % (80_000 * (1 + round / 40)));
        while Instant::now() < end {
            must_exist();
        }
        updating.kill().unwrap();
        updating.wait().unwrap();
        fs::remove_file(dir.path().join("pernah")).unwrap();
        seen.insert(whole(&app));
    }
}
