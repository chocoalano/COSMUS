//! Proses penjaga. COSMUS menjalankan dirinya sendiri sebagai penjaga, dan penjaga menjalankan runtime di dalam
//! sandbox. Penjaga memasang batas sumber daya, memeriksa manifest, mengawasi memori, lalu mematikan runtime begitu
//! pipa dari COSMUS tertutup. Pipa itu juga tertutup saat COSMUS dimatikan paksa. Bila penjaganya sendiri yang
//! dimatikan paksa, COSMUS mematikan runtime di macOS, dan Windows mematikannya sendiri di Windows. Bila di macOS
//! keduanya hilang, runtime melepas modelnya setelah menganggur.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::{
    ffi::{OsStr, OsString},
    fs,
    io::{self, BufRead, Read},
    path::{Path, PathBuf},
    process::ExitStatus,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, Thread},
    time::Duration,
};

#[cfg(unix)]
use self::unix::{Server, key_file, prepare};
#[cfg(windows)]
use self::windows::{Server, key_file, prepare};
use crate::manifest::Manifest;

/// Argumen pertama yang membuat COSMUS berjalan sebagai penjaga.
pub const ARGUMENT: &str = "--penjaga-runtime";
const WATCH_EVERY: Duration = Duration::from_millis(100);
/// Pengawas yang tidak bisa membaca memori selama ini mematikan runtime-nya.
const BLIND_CHECKS: u32 = 20;
const KEY_BYTES: u64 = 256;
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
    /// Memori proses dalam byte.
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
        arguments.extend(["--api-key-file".into(), key_file(&self.socket)]);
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

    /// `None` bila penjaganya dimatikan paksa.
    pub(crate) fn known(status: ExitStatus) -> Option<Self> {
        status.code().and_then(|code| Self::ALL.into_iter().find(|it| i32::from(it.code()) == code))
    }

    pub(crate) fn of(status: ExitStatus) -> Self {
        Self::known(status).unwrap_or(Self::NotStarted)
    }
}

/// Dipanggil paling awal di `main`, sebelum konfigurasi, data, atau jendela disentuh. `None` berarti proses ini bukan
/// penjaga. `memory_of` membaca memori satu proses.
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
    if prepare(plan, &stop).is_err() {
        return Ending::NotStarted;
    }
    if !manifest.matches(&plan.runtime) {
        return Ending::Damaged;
    }
    let closed = stop.clone();
    thread::spawn(move || {
        // Tidak ada yang dikirim lagi. Pembacaan ini selesai saat pipanya tertutup.
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        closed.ask();
    });
    Server::start(plan, &key, &stop)
        .map_or(Ending::NotStarted, |server| watch(server, plan.memory_limit, memory_of, &stop))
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

    fn is_asked(&self) -> bool {
        self.is_asked.load(Ordering::Acquire)
    }
}

fn watch(mut server: Server, memory_limit: u64, memory_of: fn(u32) -> Option<u64>, stop: &Stop) -> Ending {
    let mut blind = 0;
    loop {
        match server.ending() {
            Ok(Some(ending)) => return ending,
            Ok(None) => {}
            Err(_) => blind = BLIND_CHECKS,
        }
        let ending = match memory_of(server.id()) {
            _ if stop.is_asked() => Some(Ending::Stopped),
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
            return ending;
        }
        thread::park_timeout(WATCH_EVERY);
    }
}
