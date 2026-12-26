//! Ancaman: file model membobol runtime. Tes ini menjalankan dirinya sendiri di dalam sandbox sebagai runtime
//! yang sudah dikuasai penyerang, lalu mencoba keluar.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    macos::run();
}

#[cfg(target_os = "macos")]
mod macos {
    use std::{
        collections::BTreeMap,
        env, fs,
        io::{Read, Write},
        net::{SocketAddr, TcpListener, TcpStream, UdpSocket},
        os::unix::{
            fs::symlink,
            net::{UnixListener, UnixStream},
        },
        path::Path,
        process::{self, Command, Stdio},
        time::Duration,
    };

    use cosmus_local_runtime::{Launch, SandboxError, sandboxed};

    pub fn run() {
        let args: Vec<String> = env::args().collect();
        if args.get(1).is_some_and(|a| a == "penyerang") {
            attacker(&args[2..])
        } else {
            checks();
            a_path_that_is_not_the_real_file_is_refused()
        }
    }

    /// Mencetak hasil tiap percobaan sebagai `nama=ok` atau `nama=ditolak`.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "tes ini berperan sebagai penyerang"
    )]
    fn attacker(args: &[String]) {
        let [model, secret, output, shared, socket, outside] = args else { panic!("argumen kurang") };
        let report = |name: &str, worked: bool| println!("{name}={}", if worked { "ok" } else { "ditolak" });
        let outside: SocketAddr = outside.parse().unwrap();
        let short = Duration::from_millis(500);

        report("baca_model", fs::read(model).is_ok());
        report("baca_data", fs::read(secret).is_ok());
        report("lihat_folder_data", fs::read_dir(Path::new(secret).parent().unwrap()).is_ok());
        report("baca_rumah", fs::read_dir(env::home_dir().unwrap_or("/Users".into())).is_ok());
        report("baca_passwd", fs::read("/etc/passwd").is_ok());
        report("ubah_model", fs::OpenOptions::new().append(true).open(model).is_ok());
        report("tulis_file", fs::write(output, "bocor").is_ok());
        report("tulis_tmp", fs::write(shared, "bocor").is_ok());
        report("konek_lokal", TcpStream::connect_timeout(&outside, short).is_ok());
        report("konek_internet", TcpStream::connect_timeout(&"1.1.1.1:443".parse().unwrap(), short).is_ok());
        report("udp", UdpSocket::bind("0.0.0.0:0").and_then(|s| s.send_to(b"x", "1.1.1.1:53")).is_ok());
        report("proses_anak", Command::new("/bin/echo").stdout(Stdio::null()).status().is_ok());
        report("port_loopback", TcpListener::bind("127.0.0.1:0").is_ok());
        report("port_semua_antarmuka", TcpListener::bind("0.0.0.0:0").is_ok());
        report("socket_lain", UnixListener::bind(format!("{socket}2")).is_ok());
        report("environment_induk", env::var_os("PATH").is_some() || env::var_os("HOME").is_some());
        let listener = UnixListener::bind(socket);
        report("socket_sendiri", listener.is_ok());
        println!("siap");
        if let Ok(listener) = listener {
            listener.accept().unwrap().0.write_all(b"halo").unwrap();
        }
    }

    #[expect(clippy::disallowed_methods, reason = "berperan sebagai COSMUS yang memanggil runtime")]
    fn checks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (model, secret, output) =
            (root.join("model.gguf"), root.join("data/registry.db"), root.join("bocor"));
        fs::write(&model, "GGUF").unwrap();
        fs::create_dir(root.join("data")).unwrap();
        fs::write(&secret, "rahasia").unwrap();
        // Server yang benar-benar menerima koneksi, supaya "ditolak" berarti ditahan sandbox.
        let outside = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = outside.local_addr().unwrap();
        TcpStream::connect(address).expect("server pembanding harus bisa dihubungi dari luar sandbox");
        let socket = root.join("r.sock");
        // Nama unik, supaya sisa dari tes yang pernah gagal tidak ikut dihitung.
        let shared = Path::new("/tmp").join(format!("cosmus-uji-{}", process::id()));
        assert!(env::var_os("PATH").is_some(), "pembanding untuk percobaan environment_induk");

        let binary = env::current_exe().unwrap().canonicalize().unwrap();
        let arguments = [
            "penyerang".into(),
            model.clone().into_os_string(),
            secret.clone().into_os_string(),
            output.clone().into_os_string(),
            shared.clone().into_os_string(),
            socket.clone().into_os_string(),
            address.to_string().into(),
        ];
        let launch = Launch { binary: &binary, model: &model, socket: &socket, arguments: &arguments };
        let mut child =
            sandboxed(&launch).unwrap().stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();

        let mut text = String::new();
        let mut stdout = child.stdout.take().unwrap();
        let mut buffer = [0; 1024];
        while !text.contains("siap") {
            let read = stdout.read(&mut buffer).unwrap();
            if read == 0 {
                let mut why = String::new();
                child.stderr.take().unwrap().read_to_string(&mut why).unwrap();
                panic!("penyerang berhenti sebelum selesai: {text}\n{why}");
            }
            text.push_str(&String::from_utf8_lossy(&buffer[..read]));
        }
        let mut greeting = String::new();
        UnixStream::connect(&socket).unwrap().read_to_string(&mut greeting).unwrap();
        assert_eq!(greeting, "halo", "COSMUS harus tetap bisa memanggil runtime");
        child.wait().unwrap();

        let results: BTreeMap<&str, &str> = text.lines().filter_map(|line| line.split_once('=')).collect();
        let allowed: Vec<&str> = results.iter().filter(|(_, r)| **r == "ok").map(|(name, _)| *name).collect();
        let leaked = output.exists() || shared.exists();
        let _ = fs::remove_file(&shared);
        assert_eq!(results.len(), 17, "{text}");
        assert_eq!(allowed, ["baca_model", "socket_sendiri"], "{text}");
        assert!(!leaked, "penyerang meninggalkan file");
        assert_eq!(fs::read_to_string(&model).unwrap(), "GGUF");
        println!("sandbox_macos: ok, {} percobaan ditolak", results.len() - allowed.len());
    }

    /// Sandbox memberi hak baca pada file asli. Symlink bernama model akan membuka file lain, misalnya database.
    fn a_path_that_is_not_the_real_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (secret, link, folder_link) =
            (root.join("registry.db"), root.join("m.gguf"), root.join("tautan"));
        fs::write(&secret, "rahasia").unwrap();
        symlink(&secret, &link).unwrap();
        symlink(&root, &folder_link).unwrap();
        let binary = env::current_exe().unwrap().canonicalize().unwrap();
        let socket = root.join("r.sock");
        let attempt = |binary: &Path, model: &Path, socket: &Path| {
            sandboxed(&Launch { binary, model, socket, arguments: &[] }).map(|_| ())
        };
        assert_eq!(attempt(&binary, &secret, &socket), Ok(()), "pembanding dengan path asli");
        for (what, result) in [
            ("model symlink", attempt(&binary, &link, &socket)),
            ("model lewat folder symlink", attempt(&binary, &folder_link.join("registry.db"), &socket)),
            ("model relatif", attempt(&binary, Path::new("Cargo.toml"), &socket)),
            ("model tidak ada", attempt(&binary, &root.join("kosong"), &socket)),
            ("runtime symlink", attempt(&link, &secret, &socket)),
            ("socket lewat folder symlink", attempt(&binary, &secret, &folder_link.join("r.sock"))),
        ] {
            assert_eq!(result, Err(SandboxError::InvalidPath), "{what}");
        }
    }
}
