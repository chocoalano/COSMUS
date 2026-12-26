//! Proses penjaga. COSMUS menjalankan dirinya sendiri sebagai penjaga, dan penjaga menjalankan runtime di dalam
//! sandbox. Penjaga memasang batas sumber daya, memeriksa manifest, mengawasi memori, lalu mematikan runtime begitu
//! pipa dari COSMUS tertutup. Pipa itu juga tertutup saat COSMUS dimatikan paksa. Bila penjaganya sendiri yang
//! dimatikan paksa, COSMUS mematikan runtime. Bila keduanya hilang, runtime melepas modelnya setelah menganggur.

use std::{
    ffi::{OsStr, OsString},
    fs,
    io::{self, BufRead, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, Thread},
    time::Duration,
};

use crate::{
    Launch,
    manifest::{Manifest, SERVER},
    sandboxed,
};

/// Argumen pertama yang membuat COSMUS berjalan sebagai penjaga.
pub const ARGUMENT: &str = "--penjaga-runtime";
const WATCH_EVERY: Duration = Duration::from_millis(100);
/// Pengawas yang tidak bisa membaca memori selama ini mematikan runtime-nya.
const BLIND_CHECKS: u32 = 20;
const KEY_BYTES: u64 = 256;
#[cfg(unix)]
const OPEN_FILES: u64 = 64;
/// Lebih lama dari waktu menganggur terpanjang yang bisa dipilih, jadi COSMUS selalu lebih dulu.
const SLEEP_SECONDS: &str = "3900";

/// Satu kali start. Semuanya ikut di argumen penjaga dan tidak satu pun rahasia.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Folder berisi runtime sesuai manifest.
    pub runtime: PathBuf,
    pub model: PathBuf,
    /// Di dalam folder milik start ini saja. Foldernya dihapus penjaga setelah selesai.
    pub socket: PathBuf,
    pub context: u32,
    pub threads: usize,
    /// Memori fisik dalam byte.
    pub memory_limit: u64,
    /// Waktu CPU seluruh utas selama proses hidup.
    pub cpu_seconds: u64,
}

impl Plan {
    pub fn arguments(&self) -> Vec<OsString> {
        let numbers = [u64::from(self.context), self.threads as u64, self.memory_limit, self.cpu_seconds]
            .map(|n| n.to_string());
        let paths = [&self.runtime, &self.model, &self.socket].map(|path| path.clone().into_os_string());
        [ARGUMENT.into()].into_iter().chain(paths).chain(numbers.map(OsString::from)).collect()
    }

    fn parse(arguments: &[OsString]) -> Option<Self> {
        let [runtime, model, socket, context, threads, memory_limit, cpu_seconds] = arguments else {
            return None;
        };
        let number = |text: &OsStr| text.to_str()?.parse::<u64>().ok();
        Some(Self {
            runtime: runtime.into(),
            model: model.into(),
            socket: socket.into(),
            context: number(context)?.try_into().ok()?,
            threads: number(threads)?.try_into().ok()?,
            memory_limit: number(memory_limit)?,
            cpu_seconds: number(cpu_seconds)?,
        })
    }

    /// Argumen `llama-server`. Tanpa UI web, tanpa jaringan, tanpa penyimpanan prompt, dan tanpa GPU.
    fn server_arguments(&self) -> Vec<OsString> {
        let mut arguments: Vec<OsString> = vec!["-m".into(), self.model.clone().into()];
        arguments.extend(["--host".into(), self.socket.clone().into()]);
        // Kuncinya datang lewat pipa, sehingga tidak ada di daftar proses maupun di disk.
        arguments.extend(["--api-key-file", "/dev/fd/0"].map(OsString::from));
        let (context, threads) = (self.context.to_string(), self.threads.to_string());
        arguments.extend(["-c", &context, "--threads", &threads].map(OsString::from));
        arguments.extend(
            [
                "--threads-http",
                "2",
                "--parallel",
                "1",
                "--device",
                "none",
                "--cache-ram",
                "0",
                "--reasoning",
                "off",
            ]
            .map(OsString::from),
        );
        arguments.extend(["--no-ui", "--no-slots", "--no-cache-prompt", "--offline"].map(OsString::from));
        arguments.extend(["--sleep-idle-seconds", SLEEP_SECONDS].map(OsString::from));
        arguments
    }
}

/// Bagaimana sebuah start berakhir. Nilainya menjadi kode keluar penjaga.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// Diminta berhenti, atau COSMUS sudah tidak ada.
    Stopped,
    /// Isi folder runtime berbeda dari manifest.
    Damaged,
    NotStarted,
    OverMemory,
    OverCpu,
    /// Runtime berhenti sendiri, misalnya karena menolak modelnya.
    Exited,
}

impl Ending {
    const ALL: [Self; 6] =
        [Self::Stopped, Self::Damaged, Self::NotStarted, Self::OverMemory, Self::OverCpu, Self::Exited];

    const fn code(self) -> u8 {
        match self {
            Self::Stopped => 0,
            Self::Damaged => 70,
            Self::NotStarted => 71,
            Self::OverMemory => 72,
            Self::OverCpu => 73,
            Self::Exited => 74,
        }
    }

    pub(crate) fn of(status: ExitStatus) -> Self {
        let known =
            status.code().and_then(|code| Self::ALL.into_iter().find(|it| i32::from(it.code()) == code));
        known.unwrap_or(Self::NotStarted)
    }
}

/// Dipanggil paling awal di `main`, sebelum konfigurasi, data, atau jendela disentuh. `None` berarti proses ini bukan
/// penjaga. `memory_of` membaca memori fisik satu proses.
pub fn run_if_asked(manifest: Option<Manifest>, memory_of: fn(u32) -> Option<u64>) -> Option<u8> {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let (first, rest) = arguments.split_first()?;
    (first == ARGUMENT).then(|| {
        let plan = Plan::parse(rest);
        plan.zip(manifest)
            .map_or(Ending::NotStarted, |(plan, manifest)| guard(&plan, &manifest, memory_of))
            .code()
    })
}

fn guard(plan: &Plan, manifest: &Manifest, memory_of: fn(u32) -> Option<u64>) -> Ending {
    let ending = attempt(plan, manifest, memory_of);
    remove_socket(&plan.socket);
    ending
}

fn attempt(plan: &Plan, manifest: &Manifest, memory_of: fn(u32) -> Option<u64>) -> Ending {
    let mut key = Vec::new();
    let mut pipe = io::stdin().lock().take(KEY_BYTES);
    if pipe.read_until(b'\n', &mut key).is_err() || key.last() != Some(&b'\n') {
        return Ending::NotStarted;
    }
    drop(pipe);
    let stop = Stop::default();
    if listen(&stop).is_err() || limit(plan).is_err() {
        return Ending::NotStarted;
    }
    if !manifest.matches(&plan.runtime) {
        return Ending::Damaged;
    }
    start(plan, &key).map_or(Ending::NotStarted, |child| watch(child, plan.memory_limit, memory_of, &stop))
}

/// Folder socket dibuat untuk satu start, jadi ikut dihapus.
pub(crate) fn remove_socket(socket: &Path) {
    let _ = fs::remove_file(socket);
    if let Some(folder) = socket.parent() {
        let _ = fs::remove_dir(folder);
    }
}

/// Permintaan berhenti, dari COSMUS atau dari OS. Yang membuatnya adalah utas yang mengawasi runtime.
#[derive(Clone)]
struct Stop {
    is_asked: Arc<AtomicBool>,
    watcher: Thread,
}

impl Default for Stop {
    fn default() -> Self {
        Self { is_asked: Arc::default(), watcher: thread::current() }
    }
}

impl Stop {
    fn ask(&self) {
        self.is_asked.store(true, Ordering::Release);
        self.watcher.unpark();
    }
}

/// Dikirim ke semua proses bernama `cosmus` oleh `killall`, dan ke semua proses pengguna saat ia keluar dari OS.
#[cfg(unix)]
fn listen(stop: &Stop) -> io::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    let runtime = tokio::runtime::Builder::new_current_thread().enable_io().build()?;
    let inside = runtime.enter();
    let (mut ended, mut interrupted, mut hung_up) =
        (signal(SignalKind::terminate())?, signal(SignalKind::interrupt())?, signal(SignalKind::hangup())?);
    drop(inside);
    let stop = stop.clone();
    thread::spawn(move || {
        runtime.block_on(async {
            tokio::select! {
                _ = ended.recv() => {}
                _ = interrupted.recv() => {}
                _ = hung_up.recv() => {}
            }
        });
        stop.ask();
    });
    Ok(())
}

#[cfg(not(unix))]
fn listen(_: &Stop) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Berlaku untuk penjaga dan diwarisi runtime. Batas atasnya ikut turun, sehingga tidak bisa dinaikkan lagi.
#[cfg(unix)]
fn limit(plan: &Plan) -> io::Result<()> {
    use rustix::process::{Resource, Rlimit, nice, setrlimit};
    let limits = [
        (Resource::Cpu, plan.cpu_seconds),
        (Resource::Fsize, 0),
        (Resource::Core, 0),
        (Resource::Nofile, OPEN_FILES),
    ];
    for (resource, most) in limits {
        setrlimit(resource, Rlimit { current: Some(most), maximum: Some(most) })?;
    }
    // Antarmuka tetap lebih dulu dari model.
    nice(5)?;
    Ok(())
}

#[cfg(not(unix))]
fn limit(_: &Plan) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

fn start(plan: &Plan, key: &[u8]) -> Option<Child> {
    let (binary, arguments) = (plan.runtime.join(SERVER), plan.server_arguments());
    let launch = Launch { binary: &binary, model: &plan.model, socket: &plan.socket, arguments: &arguments };
    // Keluarannya bisa memuat isi pekerjaan, jadi tidak ditampung di mana pun.
    let mut command = sandboxed(&launch).ok()?;
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()?;
    let is_sent = child.stdin.take().is_some_and(|mut pipe| pipe.write_all(key).is_ok());
    if !is_sent {
        end(&mut child);
        return None;
    }
    Some(child)
}

fn watch(mut child: Child, memory_limit: u64, memory_of: fn(u32) -> Option<u64>, stop: &Stop) -> Ending {
    let closed = stop.clone();
    thread::spawn(move || {
        // Tidak ada yang dikirim lagi. Pembacaan ini selesai saat pipanya tertutup.
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        closed.ask();
    });
    let mut blind = 0;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return exited(status),
            Ok(None) => {}
            Err(_) => blind = BLIND_CHECKS,
        }
        let ending = match memory_of(child.id()) {
            _ if stop.is_asked.load(Ordering::Acquire) => Some(Ending::Stopped),
            Some(memory) if memory > memory_limit => Some(Ending::OverMemory),
            Some(_) => {
                blind = 0;
                None
            }
            None => {
                blind += 1;
                (blind > BLIND_CHECKS).then_some(Ending::NotStarted)
            }
        };
        if let Some(ending) = ending {
            end(&mut child);
            return ending;
        }
        thread::park_timeout(WATCH_EVERY);
    }
}

fn end(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(unix)]
fn exited(status: ExitStatus) -> Ending {
    use std::os::unix::process::ExitStatusExt;
    let is_cpu = status.signal() == Some(rustix::process::Signal::XCPU.as_raw());
    if is_cpu { Ending::OverCpu } else { Ending::Exited }
}

#[cfg(not(unix))]
fn exited(_: ExitStatus) -> Ending {
    Ending::Exited
}
