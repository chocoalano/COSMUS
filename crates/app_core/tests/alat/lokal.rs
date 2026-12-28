//! Perangkat, runtime, dan Hugging Face palsu untuk model lokal. Tidak ada proses atau unduhan sungguhan.
#![allow(dead_code, reason = "tiap berkas tes memakai sebagian")]

#[path = "../../../egress/tests/common/penyedia.rs"]
pub mod penyedia;

use std::{
    fs,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

use cosmus_app_core::LocalParts;
use cosmus_domain::model::{Device, Needs};
use cosmus_egress::HubEgress;
use cosmus_local_runtime::{
    catalog::{Entry, Skill},
    guard::{Ending, Plan},
    launch::{LaunchError, Launcher, Process},
    manifest::digest_of,
};
use penyedia::{Provider, Script};
use secrecy::SecretString;

const GIB: u64 = 1 << 30;
const REVISION: &str = "0123456789abcdef0123456789abcdef01234567";

/// GGUF kecil yang sah. Semua byte-nya ASCII, supaya bisa dikirim server palsu sebagai teks.
pub fn gguf(architecture: &str, filler: usize) -> String {
    fn text(text: &str) -> Vec<u8> {
        [&(text.len() as u64).to_le_bytes()[..], text.as_bytes()].concat()
    }
    let number = |key: &str, value: u32| {
        [text(&format!("{architecture}.{key}")), 4_u32.to_le_bytes().into(), value.to_le_bytes().into()]
            .concat()
    };
    let pairs = [
        [text("general.architecture"), 8_u32.to_le_bytes().into(), text(architecture)].concat(),
        number("block_count", 2),
        number("context_length", 4_096),
        number("embedding_length", 64),
        number("attention.head_count", 4),
        number("attention.head_count_kv", 2),
    ];
    let mut bytes = b"GGUF".to_vec();
    bytes.extend(3_u32.to_le_bytes());
    bytes.extend(1_u64.to_le_bytes());
    bytes.extend((pairs.len() as u64).to_le_bytes());
    bytes.extend(pairs.concat());
    // Satu tensor F32 berisi delapan angka.
    bytes.extend(text("t"));
    bytes.extend(1_u32.to_le_bytes());
    bytes.extend(8_u64.to_le_bytes());
    bytes.extend(0_u32.to_le_bytes());
    bytes.extend(0_u64.to_le_bytes());
    bytes.resize(bytes.len().next_multiple_of(32) + 32 + filler, b'x');
    String::from_utf8(bytes).unwrap()
}

pub fn sha256(content: &str) -> String {
    digest_of(content.as_bytes()).unwrap()
}

fn entry(id: &'static str, title: &'static str, content: &str) -> Entry {
    Entry {
        id,
        title,
        quantization: "Q8_0",
        license: "Apache-2.0",
        architecture: "uji",
        repo: "Uji/Model-GGUF",
        revision: REVISION,
        file: Box::leak(format!("{id}.gguf").into_boxed_str()),
        sha256: Box::leak(sha256(content).into_boxed_str()),
        needs: Needs { weights: content.len() as u64, kv_per_token: 1_024, max_context: 4_096 },
        skills: &[Skill::Reasoning],
    }
}

/// Runtime yang menjawab seperti `llama-server`, tanpa proses.
#[derive(Default)]
pub struct FakeRuntime {
    pub is_missing: AtomicBool,
    pub is_never_ready: AtomicBool,
    /// Start berikutnya langsung berakhir dengan alasan ini.
    pub ends_with: Mutex<Option<Ending>>,
    /// Pengganti jawaban model.
    pub answer: Mutex<Option<Script>>,
    pub plans: Mutex<Vec<Plan>>,
    pub servers: Mutex<Vec<Provider>>,
    pub alive: Arc<AtomicUsize>,
    pub most_alive: AtomicUsize,
    last: Mutex<Option<Alive>>,
}

type Alive = (Arc<AtomicBool>, Arc<Mutex<Option<Ending>>>);

impl FakeRuntime {
    pub fn alive(&self) -> usize {
        self.alive.load(SeqCst)
    }

    pub fn starts(&self) -> usize {
        self.plans.lock().unwrap().len()
    }

    /// Permintaan yang diterima semua runtime, menurut path-nya.
    pub fn asked(&self, target: &str) -> usize {
        let servers = self.servers.lock().unwrap();
        servers.iter().flat_map(Provider::seen).filter(|seen| seen.target == target).count()
    }

    /// Runtime yang hidup mati sendiri.
    pub fn die(&self, ending: Ending) {
        let last = self.last.lock().unwrap();
        let (is_open, reason) = last.as_ref().unwrap();
        *reason.lock().unwrap() = Some(ending);
        is_open.store(false, SeqCst);
    }
}

pub const ANSWER: &str = "/v1/chat/completions";
const COUNT: &str = "/v1/chat/completions/input_tokens";

pub fn answered() -> Script {
    Script::stream(&[include_str!("../../../ai_gateway/tests/fixture/llama_server.sse")])
}

/// Platform tesnya punya runtime model.
pub fn has_runtime() -> bool {
    cfg!(unix) && std::env::var_os("TANPA_RUNTIME").is_none()
}

impl Launcher for FakeRuntime {
    fn is_supported(&self) -> bool {
        // `TANPA_RUNTIME=1` meniru Windows di komputer lain, supaya tes layarnya bisa diperiksa sebelum dikirim.
        has_runtime() && !self.is_missing.load(SeqCst)
    }

    fn launch(&self, plan: &Plan, _: &SecretString) -> Result<Box<dyn Process>, LaunchError> {
        self.plans.lock().unwrap().push(plan.clone());
        let is_open = Arc::new(AtomicBool::new(true));
        let server = Provider::on_socket(&plan.socket, is_open.clone());
        let health = if self.is_never_ready.load(SeqCst) { 503 } else { 200 };
        server.route("/health", Script::json(health, "{}"));
        let props = format!(r#"{{"default_generation_settings":{{"n_ctx":{}}}}}"#, plan.context);
        server.route("/props", Script::json(200, &props));
        server.route(COUNT, Script::json(200, r#"{"input_tokens":41}"#));
        server.route(ANSWER, self.answer.lock().unwrap().clone().unwrap_or_else(answered));
        self.servers.lock().unwrap().push(server);
        let ending = Arc::new(Mutex::new(self.ends_with.lock().unwrap().take()));
        *self.last.lock().unwrap() = Some((is_open.clone(), ending.clone()));
        let now = self.alive.fetch_add(1, SeqCst) + 1;
        self.most_alive.fetch_max(now, SeqCst);
        let folder = plan.socket.parent().unwrap().to_owned();
        Ok(Box::new(FakeProcess { is_open, ending, folder, alive: self.alive.clone() }))
    }
}

struct FakeProcess {
    is_open: Arc<AtomicBool>,
    ending: Arc<Mutex<Option<Ending>>>,
    folder: std::path::PathBuf,
    alive: Arc<AtomicUsize>,
}

impl Process for FakeProcess {
    fn ending(&mut self) -> Option<Ending> {
        *self.ending.lock().unwrap()
    }

    fn stop(self: Box<Self>) {}
}

impl Drop for FakeProcess {
    fn drop(&mut self) {
        self.is_open.store(false, SeqCst);
        let _ = fs::remove_dir_all(&self.folder);
        self.alive.fetch_sub(1, SeqCst);
    }
}

pub struct Rig {
    pub runtime: Arc<FakeRuntime>,
    pub device: Arc<Mutex<Device>>,
    pub hub: Provider,
    pub is_offline: bool,
    pub load_time: Duration,
    pub catalog: &'static [Entry],
    /// Isi model pertama di katalog.
    pub content: String,
}

impl Default for Rig {
    fn default() -> Self {
        let content = gguf("uji", 3_000);
        let mut large = entry("besar", "Model Besar", "besar");
        large.needs.weights = 40 * GIB;
        let catalog =
            [entry("kecil", "Model Kecil", &content), entry("kedua", "Model Kedua", "kedua"), large];
        Self {
            runtime: Arc::default(),
            device: Arc::new(Mutex::new(Device {
                ram_total: Some(16 * GIB),
                ram_available: Some(10 * GIB),
                disk_free: Some(100 * GIB),
                chip: Some("Chip Uji".into()),
                is_memory_shared: true,
            })),
            hub: Provider::answering([]),
            is_offline: false,
            load_time: Duration::from_secs(5),
            catalog: Box::leak(Box::new(catalog)),
            content,
        }
    }
}

impl Rig {
    pub fn parts(&self, data_dir: &Path) -> LocalParts {
        let device = self.device.clone();
        LocalParts {
            launcher: self.runtime.clone(),
            runtime: data_dir.join("runtime"),
            cache: data_dir.join("cache"),
            device: Arc::new(move |_| device.lock().unwrap().clone()),
            hub: HubEgress::reaching(self.hub.base(), self.is_offline, Duration::from_secs(2)).unwrap(),
            catalog: self.catalog,
            max_context: 8_192,
            load_time: self.load_time,
        }
    }

    /// Jawaban Hugging Face untuk model pertama, dikirim dalam dua bagian.
    pub fn serves(&self, from: usize) -> Script {
        let left = &self.content[from..];
        let (first, rest) = left.split_at(left.len() / 2);
        let script = Script {
            status: if from == 0 { 200 } else { 206 },
            headers: vec![],
            ..Script::stream(&[first, rest])
        };
        let size = self.content.len();
        let script = script
            .header("x-linked-etag", &format!("\"{}\"", self.catalog[0].sha256))
            .header("x-linked-size", &size.to_string());
        if from == 0 {
            script
        } else {
            script.header("content-range", &format!("bytes {from}-{}/{size}", size - 1))
        }
    }
}
