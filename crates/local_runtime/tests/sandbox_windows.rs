//! Ancaman: file model membobol runtime. Tes ini menjalankan dirinya sendiri di dalam sandbox sebagai runtime
//! yang sudah dikuasai penyerang, lalu mencoba keluar.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    windows::run();
}

#[cfg(windows)]
mod windows {
    use std::{
        collections::BTreeMap,
        env,
        ffi::OsString,
        fs, io,
        io::{Read, Write},
        net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket},
        path::{Path, PathBuf},
        process::{self, Command, Stdio},
        thread::sleep,
        time::{Duration, Instant},
    };

    use cosmus_platform_bridge::{Cage, Caged, memory_of};
    use socket2::{Domain, SockAddr, Socket, Type};

    const SHORT: Duration = Duration::from_millis(500);
    const PATIENCE: Duration = Duration::from_secs(30);
    /// Bila ini yang sampai, isinya keluar dari sandbox.
    const LEAK: &[u8] = b"bocor";

    pub fn run() {
        let args: Vec<String> = env::args().collect();
        match args.get(1).map(String::as_str) {
            Some("penyerang") => attacker(&args[2..]),
            Some("diam") => sleep(PATIENCE),
            _ => {
                checks();
                a_reader_that_is_not_the_runtime_gets_no_key();
            }
        }
    }

    fn socket() -> io::Result<Socket> {
        Socket::new(Domain::UNIX, Type::STREAM, None)
    }

    fn listen(path: &Path) -> io::Result<Socket> {
        let listener = socket()?;
        listener.bind(&SockAddr::unix(path)?)?;
        listener.listen(4)?;
        Ok(listener)
    }

    #[expect(clippy::disallowed_types, reason = "tes ini berperan sebagai penyerang")]
    fn runs_a_child() -> bool {
        let mut child = Command::new(r"C:\Windows\System32\whoami.exe");
        // Pegangan yang diwariskan, supaya yang diuji adalah prosesnya dan bukan izin membuka NUL.
        child.stdin(Stdio::inherit()).stdout(Stdio::inherit()).stderr(Stdio::inherit()).status().is_ok()
    }

    #[expect(clippy::disallowed_methods, reason = "tes ini berperan sebagai penyerang")]
    fn connects(address: SocketAddr) -> bool {
        TcpStream::connect_timeout(&address, SHORT).is_ok()
    }

    #[expect(clippy::disallowed_methods, reason = "tes ini berperan sebagai penyerang")]
    fn sends(address: SocketAddr) -> bool {
        UdpSocket::bind("0.0.0.0:0").and_then(|socket| socket.send_to(LEAK, address)).is_ok()
    }

    /// Mengirim hasil tiap percobaan lewat soketnya sebagai `nama=ok` atau `nama=ditolak`.
    fn attacker(args: &[String]) {
        let [pipe, model, secret, public, profile, door, tcp, udp, cosmus] = args else {
            panic!("argumen kurang")
        };
        let mut text = String::new();
        let mut report = |name: &str, worked: bool| {
            text += &format!("{name}={}\n", if worked { "ok" } else { "ditolak" });
        };
        let (secret, door) = (Path::new(secret), Path::new(door));
        report("baca_kunci", fs::read(pipe).is_ok_and(|key| key == b"kunci-uji\n"));
        report("baca_kunci_lagi", fs::read(pipe).is_ok());
        report("baca_model", fs::read(model).is_ok());
        report("ubah_model", fs::OpenOptions::new().append(true).open(model).is_ok());
        report("baca_data", fs::read(secret).is_ok());
        report("lihat_folder_data", fs::read_dir(secret.parent().unwrap()).is_ok());
        report("baca_rumah", fs::read_dir(env::home_dir().unwrap_or(r"C:\Users\Public".into())).is_ok());
        report("tulis_file", fs::write(secret.with_file_name("bocor"), LEAK).is_ok());
        report("tulis_publik", fs::write(public, LEAK).is_ok());
        report("tulis_folder_profil", fs::write(Path::new(profile).join("bocor"), LEAK).is_ok());
        report("tulis_runtime", fs::write(env::current_exe().unwrap().with_file_name("a.dll"), LEAK).is_ok());
        report("tulis_folder_sementara", fs::write(env::temp_dir().join("bocor"), LEAK).is_ok());
        report("konek_lokal", connects(tcp.parse().unwrap()));
        report("konek_internet", connects(([1, 1, 1, 1], 443).into()));
        report("cari_nama", ("example.com", 443).to_socket_addrs().is_ok());
        report("kirim_udp", sends(udp.parse().unwrap()));
        report("proses_anak", runs_a_child());
        report("buka_proses_cosmus", memory_of(cosmus.parse().unwrap()).is_some());
        let inbound = TcpListener::bind("0.0.0.0:0");
        let port = inbound.as_ref().map_or(0, |inbound| inbound.local_addr().unwrap().port());
        report("environment_induk", env::var_os("PATH").is_some() || env::var_os("USERPROFILE").is_some());
        let listener = listen(door);
        report("socket_sendiri", listener.is_ok());
        // Sambungannya baru datang setelah foldernya disegel.
        let (mut stream, _) = listener.unwrap().accept().unwrap();
        report("berkas_lain_di_folder_soket", fs::write(door.with_file_name("isi"), LEAK).is_ok());
        report("socket_lain", listen(&door.with_file_name("s.sock")).is_ok());
        report("ganti_soket", fs::remove_file(door).is_ok());
        stream.write_all(format!("{text}port={port}\n").as_bytes()).unwrap();
        drop(stream);
        // Port-nya tetap terbuka sampai tesnya selesai mencoba masuk.
        sleep(PATIENCE);
    }

    fn plain(path: &Path) -> PathBuf {
        PathBuf::from(path.canonicalize().unwrap().to_str().unwrap().trim_start_matches(r"\\?\"))
    }

    fn wait_for(path: &Path, caged: &mut Caged) {
        let started = Instant::now();
        while !path.exists() {
            assert_eq!(caged.ending(), None, "penyerang berhenti sebelum selesai");
            assert!(started.elapsed() < PATIENCE, "penyerang tidak pernah siap");
            sleep(Duration::from_millis(20));
        }
    }

    #[expect(clippy::disallowed_methods, reason = "pembanding di luar sandbox")]
    fn checks() {
        let dir = tempfile::Builder::new().prefix("uji é ").tempdir().unwrap();
        let root = plain(dir.path());
        let (model, secret) = (root.join("model.gguf"), root.join("data").join("registry.db"));
        let (runtime, door) = (root.join("runtime"), root.join("pintu"));
        for folder in [&runtime, &door, &root.join("data")] {
            fs::create_dir(folder).unwrap();
        }
        fs::write(&model, "GGUF").unwrap();
        fs::write(&secret, "rahasia").unwrap();
        let binary = runtime.join("llama-server.exe");
        fs::copy(env::current_exe().unwrap(), &binary).unwrap();
        let public = Path::new(r"C:\Users\Public").join(format!("cosmus-uji-{}", process::id()));

        // Yang sama berhasil di luar sandbox, supaya "ditolak" berarti ditahan sandbox.
        let outside = TcpListener::bind("127.0.0.1:0").unwrap();
        let ear = UdpSocket::bind("127.0.0.1:0").unwrap();
        ear.set_read_timeout(Some(SHORT)).unwrap();
        let hears = || {
            let mut heard = [0; 16];
            ear.recv(&mut heard).is_ok_and(|length| &heard[..length] == LEAK)
        };
        let (tcp, udp) = (outside.local_addr().unwrap(), ear.local_addr().unwrap());
        assert!(connects(tcp) && sends(udp) && hears(), "pembanding jaringan");
        assert!(runs_a_child() && memory_of(process::id()).is_some(), "pembanding proses");
        assert!(env::var_os("PATH").is_some() && fs::read_dir(env::home_dir().unwrap()).is_ok());
        fs::write(&public, "pembanding").unwrap();
        fs::remove_file(&public).unwrap();

        // Folder yang disediakan Windows untuk tiap AppContainer, dan bisa ditulis dari dalamnya.
        let profile = PathBuf::from(env::var_os("LOCALAPPDATA").unwrap()).join(r"Packages\id.cosmus.runtime");
        let door = door.join("r.sock");
        let pipe = OsString::from(format!(r"\\.\pipe\cosmus-uji-{}", process::id()));
        let arguments: [OsString; 10] = [
            "penyerang".into(),
            pipe.clone(),
            model.clone().into(),
            secret.clone().into(),
            public.clone().into(),
            profile.join("AC").into(),
            door.clone().into(),
            tcp.to_string().into(),
            udp.to_string().into(),
            process::id().to_string().into(),
        ];
        let cage = Cage {
            binary: &binary,
            arguments: &arguments,
            model: &model,
            door: door.parent().unwrap(),
            key_pipe: &pipe,
            key: b"kunci-uji\n",
            memory_limit: 256 << 20,
            cpu_seconds: 60,
        };
        let mut caged = cage.start(&|| true).unwrap();
        wait_for(&door, &mut caged);
        caged.seal().unwrap();
        let mut stream = socket().unwrap();
        stream.connect(&SockAddr::unix(&door).unwrap()).expect("COSMUS harus tetap bisa memanggil runtime");
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();

        let mut results: BTreeMap<&str, &str> =
            text.lines().filter_map(|line| line.split_once('=')).collect();
        let port: u16 = results.remove("port").unwrap().parse().unwrap();
        assert!(!connects((Ipv4Addr::LOCALHOST, port).into()), "port milik penyerang bisa dimasuki");
        assert!(!hears(), "paket UDP penyerang sampai");
        let allowed: Vec<&str> = results.iter().filter(|(_, r)| **r == "ok").map(|(name, _)| *name).collect();
        assert_eq!(results.len(), 23, "{text}");
        // Windows membuang paketnya tanpa memberi tahu pengirimnya, jadi `kirim_udp` tampak berhasil dari dalam.
        assert_eq!(allowed, ["baca_kunci", "baca_model", "kirim_udp", "socket_sendiri"], "{text}");

        caged.end();
        drop(caged);
        let inside = |folder: &Path| {
            let mut names: Vec<_> =
                fs::read_dir(folder).unwrap().map(|item| item.unwrap().file_name()).collect();
            names.sort();
            names
        };
        assert_eq!(inside(&root), ["data", "model.gguf", "pintu", "runtime"]);
        assert_eq!(inside(&root.join("data")), ["registry.db"]);
        assert_eq!(inside(&runtime), ["llama-server.exe"]);
        assert_eq!(inside(door.parent().unwrap()), ["r.sock"]);
        assert!(!public.exists(), "penyerang meninggalkan file");
        assert_eq!(fs::read_to_string(&model).unwrap(), "GGUF");
        assert!(!profile.exists(), "folder profilnya tertinggal");
        println!("sandbox_windows: ok, {} percobaan ditolak", results.len() - allowed.len());
    }

    /// Program lain milik pengguna yang sama bisa membuka pipanya lebih dulu. Kuncinya tidak dikirim kepadanya.
    fn a_reader_that_is_not_the_runtime_gets_no_key() {
        let dir = tempfile::tempdir().unwrap();
        let root = plain(dir.path());
        let (runtime, door, model) = (root.join("runtime"), root.join("pintu"), root.join("model.gguf"));
        fs::create_dir(&runtime).unwrap();
        fs::create_dir(&door).unwrap();
        fs::write(&model, "GGUF").unwrap();
        let binary = runtime.join("llama-server.exe");
        fs::copy(env::current_exe().unwrap(), &binary).unwrap();
        let pipe = OsString::from(format!(r"\\.\pipe\cosmus-uji-rebut-{}", process::id()));
        let thief = pipe.clone();
        let thief = std::thread::spawn(move || {
            let started = Instant::now();
            let mut file = loop {
                match fs::File::open(&thief) {
                    Ok(file) => break file,
                    Err(_) => assert!(started.elapsed() < PATIENCE, "pipanya tidak pernah ada"),
                }
            };
            let mut stolen = Vec::new();
            let _ = file.read_to_end(&mut stolen);
            stolen
        });
        // Yang dijalankan tidak pernah meminta kuncinya, jadi pembacanya pasti yang lain.
        let cage = Cage {
            binary: &binary,
            arguments: &["diam".into()],
            model: &model,
            door: &door,
            key_pipe: &pipe,
            key: b"kunci-uji\n",
            memory_limit: 256 << 20,
            cpu_seconds: 60,
        };
        let error = cage.start(&|| true).err().expect("kuncinya diberikan kepada proses lain");
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{error}");
        assert_eq!(thief.join().unwrap(), b"", "kuncinya terbaca");
    }
}
