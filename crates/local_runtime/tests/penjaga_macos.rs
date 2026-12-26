//! Penjaga runtime dengan proses sungguhan. Berkas ini memainkan empat peran: tesnya, COSMUS yang dimatikan paksa,
//! penjaga, dan runtime yang nakal di dalam sandbox.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    macos::run()
}

#[cfg(target_os = "macos")]
mod macos {
    use std::{
        env, fs,
        hint::black_box,
        io::{BufRead, BufReader, Read, Write},
        os::unix::{
            fs::{PermissionsExt, symlink},
            net::{UnixListener, UnixStream},
        },
        path::{Path, PathBuf},
        process::{Command, ExitCode, Stdio, exit},
        thread::sleep,
        time::{Duration, Instant},
    };

    use cosmus_local_runtime::{
        guard::{self, Ending, Plan},
        launch::{Guarded, Launcher, Process, fresh_key, fresh_socket},
        manifest::{Manifest, SERVER, digest_of},
    };
    use cosmus_platform_bridge::memory_of;
    use rustix::process::{Pid, Resource, Signal, getrlimit, kill_process};
    use secrecy::ExposeSecret;

    const MIB: u64 = 1 << 20;
    /// Cukup untuk proses yang harus mati, dan tidak pernah tercapai bila semuanya benar.
    const PATIENCE: Duration = Duration::from_secs(15);

    pub fn run() -> ExitCode {
        let me = env::current_exe().unwrap();
        let args: Vec<String> = env::args().collect();
        if me.file_name().unwrap() == SERVER {
            runtime(&args);
            return ExitCode::SUCCESS;
        }
        if args.get(1).is_some_and(|first| first == guard::ARGUMENT) {
            // Manifest tertanam memuat runtime asli. Yang ini memuat runtime tiruan.
            let list = Path::new(&args[2]).with_file_name("manifest");
            let manifest = fs::read_to_string(list).ok().and_then(|list| Manifest::parse(&list));
            let is_blind = args.get(3).is_some_and(|model| fs::read(model).is_ok_and(|mood| mood == b"buta"));
            let memory_of = if is_blind { |_| None } else { memory_of };
            return guard::run_if_asked(manifest, memory_of).unwrap().into();
        }
        if args.get(1).is_some_and(|first| first == "induk") {
            parent(Path::new(&args[2]));
        }
        let tests: [(&str, fn()); 13] = [
            (
                "the_runtime_answers_and_its_key_is_not_visible",
                the_runtime_answers_and_its_key_is_not_visible,
            ),
            ("the_limits_reach_the_runtime", the_limits_reach_the_runtime),
            ("a_changed_runtime_folder_is_never_started", a_changed_runtime_folder_is_never_started),
            ("a_greedy_model_is_stopped", a_greedy_model_is_stopped),
            ("a_model_that_cannot_be_watched_is_stopped", a_model_that_cannot_be_watched_is_stopped),
            ("a_runaway_model_is_stopped", a_runaway_model_is_stopped),
            ("a_runtime_that_gives_up_is_reported", a_runtime_that_gives_up_is_reported),
            ("stopping_leaves_no_process_and_no_socket", stopping_leaves_no_process_and_no_socket),
            ("killing_the_app_also_ends_the_runtime", killing_the_app_also_ends_the_runtime),
            ("a_guard_asked_to_stop_ends_the_runtime", a_guard_asked_to_stop_ends_the_runtime),
            ("a_killed_guard_does_not_leave_the_runtime", a_killed_guard_does_not_leave_the_runtime),
            ("a_cut_key_starts_nothing", a_cut_key_starts_nothing),
            ("a_broken_request_starts_nothing", a_broken_request_starts_nothing),
        ];
        for (name, test) in tests {
            test();
            println!("{name} ... ok");
        }
        ExitCode::SUCCESS
    }

    // Peran

    /// Runtime tiruan. Isi file modelnya menentukan kelakuannya.
    fn runtime(args: &[String]) {
        let after = |name: &str| args.iter().skip_while(|arg| *arg != name).nth(1).unwrap();
        let mood = fs::read_to_string(after("-m")).unwrap();
        let key = fs::read_to_string(after("--api-key-file")).unwrap();
        match mood.as_str() {
            "rakus" => {
                let mut kept = Vec::new();
                loop {
                    kept.push(black_box(vec![1_u8; 32 << 20]));
                    sleep(Duration::from_millis(20));
                }
            }
            "boros" => loop {
                black_box(0);
            },
            "menyerah" => exit(1),
            _ => {}
        }
        let limit = |resource| getrlimit(resource).maximum.map_or("bebas".into(), |most| most.to_string());
        let limits = [Resource::Cpu, Resource::Fsize, Resource::Core, Resource::Nofile].map(limit).join(" ");
        let environment = env::vars_os().count();
        let listener = UnixListener::bind(after("--host")).unwrap();
        for stream in listener.incoming() {
            let report = format!("{}\n{}\n{limits}\n{environment}", key.trim(), std::process::id());
            stream.unwrap().write_all(report.as_bytes()).unwrap();
        }
    }

    /// COSMUS yang akan dimatikan paksa.
    fn parent(root: &Path) -> ! {
        let stage = Stage { root: root.to_owned() };
        let running = stage.start("hidup", 256 * MIB, 60);
        println!("{}", running.report().pid);
        sleep(PATIENCE);
        exit(1)
    }

    // Alat

    struct Stage {
        root: PathBuf,
    }

    struct Running {
        process: Box<dyn Process>,
        socket: PathBuf,
        key: String,
    }

    struct Report {
        key: String,
        pid: u32,
        limits: String,
        environment: String,
    }

    /// Folder runtime berisi salinan tes ini sebagai `llama-server`, dan manifestnya.
    fn stage() -> (tempfile::TempDir, Stage) {
        let dir = tempfile::tempdir().unwrap();
        let stage = Stage { root: dir.path().canonicalize().unwrap() };
        fs::create_dir(stage.runtime()).unwrap();
        fs::copy(env::current_exe().unwrap(), stage.runtime().join(SERVER)).unwrap();
        fs::write(stage.runtime().join("LICENSE"), "MIT").unwrap();
        let line = |name: &str| {
            let digest = digest_of(fs::File::open(stage.runtime().join(name)).unwrap()).unwrap();
            format!("{digest}  {name}\n")
        };
        fs::write(stage.root.join("manifest"), line(SERVER) + &line("LICENSE")).unwrap();
        (dir, stage)
    }

    impl Stage {
        fn runtime(&self) -> PathBuf {
            self.root.join("runtime")
        }

        fn plan(&self, mood: &str, memory_limit: u64, cpu_seconds: u64) -> Plan {
            let model = self.root.join("model");
            fs::write(&model, mood).unwrap();
            let socket = fresh_socket(&env::temp_dir()).unwrap();
            let runtime = self.runtime();
            Plan { runtime, model, socket, context: 2_048, threads: 2, memory_limit, cpu_seconds }
        }

        fn start(&self, mood: &str, memory_limit: u64, cpu_seconds: u64) -> Running {
            let plan = self.plan(mood, memory_limit, cpu_seconds);
            let (socket, key) = (plan.socket.clone(), fresh_key().unwrap());
            let process = Guarded::new(env::current_exe().unwrap()).launch(&plan, &key).unwrap();
            Running { process, socket, key: key.expose_secret().to_owned() }
        }
    }

    impl Running {
        /// Menunggu runtime tiruan menjawab.
        fn report(&self) -> Report {
            let started = Instant::now();
            loop {
                if let Ok(mut stream) = UnixStream::connect(&self.socket) {
                    let mut text = String::new();
                    stream.read_to_string(&mut text).unwrap();
                    let parts: Vec<&str> = text.lines().collect();
                    let [key, pid, limits, environment] = parts[..] else { panic!("{text}") };
                    return Report {
                        key: key.into(),
                        pid: pid.parse().unwrap(),
                        limits: limits.into(),
                        environment: environment.into(),
                    };
                }
                assert!(started.elapsed() < PATIENCE, "runtime tiruan tidak pernah siap");
                sleep(Duration::from_millis(20));
            }
        }

        fn ending(&mut self) -> Ending {
            let started = Instant::now();
            loop {
                if let Some(ending) = self.process.ending() {
                    return ending;
                }
                assert!(started.elapsed() < PATIENCE, "penjaga tidak menghentikannya");
                sleep(Duration::from_millis(20));
            }
        }
    }

    #[expect(
        clippy::disallowed_types,
        reason = "membaca daftar proses seperti yang bisa dilakukan proses lain"
    )]
    fn ps(arguments: &[&str]) -> String {
        let output = Command::new("/bin/ps").args(arguments).output().unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn is_alive(pid: u32) -> bool {
        !ps(&["-o", "pid=", "-p", &pid.to_string()]).trim().is_empty()
    }

    /// `sandbox-exec` berganti menjadi runtime, jadi induk runtime adalah penjaganya.
    fn guard_of(runtime: u32) -> Pid {
        let parent = ps(&["-o", "ppid=", "-p", &runtime.to_string()]);
        Pid::from_raw(parent.trim().parse().unwrap()).unwrap()
    }

    fn assert_gone(pid: u32) {
        let started = Instant::now();
        while is_alive(pid) {
            assert!(started.elapsed() < PATIENCE, "runtime {pid} masih hidup");
            sleep(Duration::from_millis(20));
        }
    }

    // Tes

    fn the_runtime_answers_and_its_key_is_not_visible() {
        let (_dir, stage) = stage();
        let running = stage.start("hidup", 256 * MIB, 60);
        let report = running.report();
        assert_eq!(report.key, running.key, "kunci harus sampai lewat pipa");
        assert_eq!(report.environment, "0", "environment induk tidak boleh diwariskan");

        let list = ps(&["-axwwE", "-o", "command"]);
        assert!(list.contains(guard::ARGUMENT) && list.contains(SERVER), "pembanding: keduanya terlihat");
        assert!(!list.contains(&running.key), "kunci terlihat di daftar proses");
        let own = ps(&["-ww", "-o", "command=", "-p", &report.pid.to_string()]);
        for argument in ["--device none", "--offline", "--no-ui", "--no-slots", "--sleep-idle-seconds 3900"] {
            assert!(own.contains(argument), "{argument}: {own}");
        }
        let folder = running.socket.parent().unwrap();
        assert_eq!(fs::metadata(folder).unwrap().permissions().mode() & 0o777, 0o700);
    }

    fn the_limits_reach_the_runtime() {
        let (_dir, stage) = stage();
        let running = stage.start("hidup", 256 * MIB, 77);
        assert_eq!(running.report().limits, "77 0 0 64");
    }

    /// Library tambahan ikut diperiksa, karena runtime memuat apa pun yang bernama `libggml-*` di foldernya.
    fn a_changed_runtime_folder_is_never_started() {
        type Change = fn(&Path);
        let changes: [(&str, Change); 5] = [
            ("satu byte berubah", |folder| {
                let path = folder.join("LICENSE");
                fs::write(path, "MIt").unwrap();
            }),
            ("file tambahan", |folder| fs::write(folder.join("libggml-lain.so"), "x").unwrap()),
            ("file hilang", |folder| fs::remove_file(folder.join("LICENSE")).unwrap()),
            ("folder tambahan", |folder| fs::create_dir(folder.join("sub")).unwrap()),
            ("symlink dengan isi yang sama", |folder| {
                let (path, elsewhere) = (folder.join("LICENSE"), folder.with_file_name("asli"));
                fs::rename(&path, &elsewhere).unwrap();
                symlink(elsewhere, path).unwrap();
            }),
        ];
        for (what, change) in changes {
            let (_dir, stage) = stage();
            change(&stage.runtime());
            let mut running = stage.start("hidup", 256 * MIB, 60);
            assert_eq!(running.ending(), Ending::Damaged, "{what}");
        }
    }

    fn a_greedy_model_is_stopped() {
        let (_dir, stage) = stage();
        assert_eq!(stage.start("rakus", 200 * MIB, 60).ending(), Ending::OverMemory);
    }

    fn a_model_that_cannot_be_watched_is_stopped() {
        let (_dir, stage) = stage();
        assert_eq!(stage.start("buta", 256 * MIB, 60).ending(), Ending::NotStarted);
    }

    fn a_runaway_model_is_stopped() {
        let (_dir, stage) = stage();
        assert_eq!(stage.start("boros", 256 * MIB, 1).ending(), Ending::OverCpu);
    }

    fn a_runtime_that_gives_up_is_reported() {
        let (_dir, stage) = stage();
        assert_eq!(stage.start("menyerah", 256 * MIB, 60).ending(), Ending::Exited);
    }

    fn stopping_leaves_no_process_and_no_socket() {
        let (_dir, stage) = stage();
        let mut running = stage.start("hidup", 256 * MIB, 60);
        let pid = running.report().pid;
        assert_eq!(running.process.ending(), None);
        running.process.stop();
        assert!(!is_alive(pid), "stop menunggu sampai prosesnya hilang");
        assert!(!running.socket.parent().unwrap().exists());

        let dropped = stage.start("hidup", 256 * MIB, 60);
        let pid = dropped.report().pid;
        drop(dropped);
        assert_gone(pid);
    }

    #[expect(clippy::disallowed_types, reason = "COSMUS tiruan yang akan dimatikan paksa")]
    fn killing_the_app_also_ends_the_runtime() {
        let (_dir, stage) = stage();
        let mut app = Command::new(env::current_exe().unwrap())
            .arg("induk")
            .arg(&stage.root)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(app.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let pid = line.trim().parse().unwrap();
        assert!(is_alive(pid));
        app.kill().unwrap();
        app.wait().unwrap();
        assert_gone(pid);
    }

    /// `killall cosmus` dan keluar dari OS mengirim sinyal ini ke COSMUS dan penjaganya sekaligus.
    fn a_guard_asked_to_stop_ends_the_runtime() {
        let (_dir, stage) = stage();
        for signal in [Signal::TERM, Signal::INT, Signal::HUP] {
            let mut running = stage.start("hidup", 256 * MIB, 60);
            let pid = running.report().pid;
            kill_process(guard_of(pid), signal).unwrap();
            assert_gone(pid);
            assert_eq!(running.ending(), Ending::Stopped);
            assert!(!running.socket.parent().unwrap().exists());
        }
    }

    /// Penjaga yang dimatikan paksa tidak sempat mematikan runtime. COSMUS yang melakukannya.
    fn a_killed_guard_does_not_leave_the_runtime() {
        let (_dir, stage) = stage();
        let mut running = stage.start("hidup", 256 * MIB, 60);
        let pid = running.report().pid;
        kill_process(guard_of(pid), Signal::KILL).unwrap();
        assert_eq!(running.ending(), Ending::NotStarted);
        assert_gone(pid);
        assert!(!running.socket.parent().unwrap().exists());

        let running = stage.start("hidup", 256 * MIB, 60);
        let pid = running.report().pid;
        kill_process(guard_of(pid), Signal::KILL).unwrap();
        running.process.stop();
        assert!(!is_alive(pid));
    }

    /// COSMUS yang mati di tengah pengiriman kunci tidak meninggalkan runtime dengan kunci yang terpotong.
    #[expect(clippy::disallowed_types, reason = "memanggil penjaga dengan kunci yang terpotong")]
    fn a_cut_key_starts_nothing() {
        let (_dir, stage) = stage();
        let plan = stage.plan("diam", 256 * MIB, 60);
        let mut guard = Command::new(env::current_exe().unwrap())
            .args(plan.arguments())
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        guard.stdin.take().unwrap().write_all(b"kun").unwrap();
        assert_eq!(guard.wait().unwrap().code(), Some(71));
    }

    #[expect(clippy::disallowed_types, reason = "memanggil penjaga dengan argumen yang keliru")]
    fn a_broken_request_starts_nothing() {
        let (_dir, stage) = stage();
        let runtime = stage.runtime();
        let runtime = runtime.to_str().unwrap();
        for arguments in [
            vec![runtime],
            vec![runtime, "/m", "/s/r.sock", "2048", "2", "banyak", "60"],
            vec![runtime, "/tidak/ada", "/s/r.sock", "2048", "2", "1000000", "60"],
        ] {
            let mut guard = Command::new(env::current_exe().unwrap())
                .arg(guard::ARGUMENT)
                .args(&arguments)
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            let _ = guard.stdin.as_mut().unwrap().write_all(b"kunci\n");
            assert_eq!(guard.wait().unwrap().code(), Some(71), "{arguments:?}");
        }
    }
}
