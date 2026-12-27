#![cfg(unix)]
//! Penerusnya diuji lewat soket sungguhan di folder sementara.

use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

use cosmus_guest_door::{Answer, Ask, Call, Door, Ear, Hello, Mouth, relay};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{
    io::{DuplexStream, duplex},
    net::unix::{OwnedReadHalf, OwnedWriteHalf},
    task::JoinHandle,
    time::timeout,
};

const MOST: usize = 64 * 1024;
const GUEST: &str = "0190f000-0000-7000-8000-000000000001";

struct Agent {
    says: Mouth<DuplexStream>,
    hears: Ear<DuplexStream>,
    relay: JoinHandle<std::io::Result<()>>,
}

impl Agent {
    /// Agen versi lama, supaya permintaannya pendek.
    async fn start(socket: &Path) -> Self {
        let ((says, from), (to, hears)) = (duplex(MOST), duplex(MOST));
        let socket = socket.to_owned();
        let relay = tokio::spawn(async move { relay(from, to, &socket, GUEST).await });
        let mut agent = Self { says: Mouth::new(says), hears: Ear::new(hears, 16 * MOST), relay };
        agent.ask(0, "initialize", json!({ "protocolVersion": "2025-06-18" })).await;
        agent.hear().await;
        agent
    }

    async fn ask(&mut self, id: u64, method: &str, params: Value) {
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.says.say(&message).await.unwrap();
    }

    async fn call(&mut self, id: u64, tool: &str) {
        self.ask(id, "tools/call", json!({ "name": tool, "arguments": {} })).await;
    }

    async fn hear(&mut self) -> Value {
        soon(self.hears.hear()).await.unwrap().unwrap()
    }
}

async fn soon<T>(what: impl Future<Output = T>) -> T {
    timeout(Duration::from_secs(5), what).await.expect("tidak ada jawaban")
}

fn place() -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("agen.sock");
    (folder, socket)
}

async fn guest(door: &Door) -> (Ear<OwnedReadHalf>, Mouth<OwnedWriteHalf>) {
    let (mut ear, mouth) = soon(door.next(MOST)).await.unwrap();
    assert_eq!(soon(ear.hear::<Hello>()).await.unwrap(), Some(Hello { guest: GUEST.into() }));
    (ear, mouth)
}

fn text(message: &Value) -> &str {
    message["result"]["content"][0]["text"].as_str().unwrap()
}

#[tokio::test]
async fn only_the_owner_can_open_the_socket_and_it_leaves_with_the_door() {
    let (_folder, socket) = place();
    let door = Door::open(&socket).unwrap();
    assert_eq!(std::fs::metadata(&socket).unwrap().permissions().mode() & 0o777, 0o600);
    drop(door);
    assert!(!socket.exists());
}

#[tokio::test]
async fn a_socket_left_behind_is_replaced_but_a_file_is_not() {
    let (_folder, socket) = place();
    std::mem::forget(Door::open(&socket).unwrap());
    drop(Door::open(&socket).unwrap());
    std::fs::write(&socket, "milik orang").unwrap();
    assert!(Door::open(&socket).is_err());
    assert_eq!(std::fs::read_to_string(&socket).unwrap(), "milik orang");
}

#[tokio::test]
async fn a_call_travels_to_the_app_and_its_answer_back() {
    let (_folder, socket) = place();
    let mut agent = Agent::start(&socket).await;
    // COSMUS boleh dibuka sesudah agennya.
    agent.call(1, "list_apps").await;
    let closed = agent.hear().await;
    assert_eq!((closed["id"].as_u64(), closed["result"]["isError"].as_bool()), (Some(1), Some(true)));
    assert!(text(&closed).contains("belum terbuka"));

    let door = Door::open(&socket).unwrap();
    agent.call(2, "list_apps").await;
    let (mut ear, mut mouth) = guest(&door).await;
    let Call { id, what } = soon(ear.hear()).await.unwrap().unwrap();
    assert_eq!(what, Ask::ListApps {});
    mouth.say(&Answer { id, text: "Catatan".into(), is_error: false }).await.unwrap();
    let answer = agent.hear().await;
    assert_eq!((answer["id"].as_u64(), text(&answer)), (Some(2), "Catatan"));
}

#[tokio::test]
async fn answers_find_their_own_question() {
    let (_folder, socket) = place();
    let door = Door::open(&socket).unwrap();
    let mut agent = Agent::start(&socket).await;
    agent.call(11, "session_status").await;
    agent.call(12, "list_apps").await;
    let (mut ear, mut mouth) = guest(&door).await;
    let first: Call = soon(ear.hear()).await.unwrap().unwrap();
    let second: Call = soon(ear.hear()).await.unwrap().unwrap();
    // Jawaban untuk nomor yang tidak pernah ditanyakan diabaikan.
    for (id, said) in [(900, "salah"), (second.id, "kedua"), (first.id, "pertama")] {
        mouth.say(&Answer { id, text: said.into(), is_error: false }).await.unwrap();
    }
    let (one, two) = (agent.hear().await, agent.hear().await);
    assert_eq!((one["id"].as_u64(), text(&one)), (Some(12), "kedua"));
    assert_eq!((two["id"].as_u64(), text(&two)), (Some(11), "pertama"));
}

#[tokio::test]
async fn a_cancelled_call_stops_the_session_and_is_never_answered() {
    let (_folder, socket) = place();
    let door = Door::open(&socket).unwrap();
    let mut agent = Agent::start(&socket).await;
    agent.call(3, "take_steps").await;
    let (mut ear, mut mouth) = guest(&door).await;
    let steps: Call = soon(ear.hear()).await.unwrap().unwrap();
    let cancelled =
        json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 3 } });
    agent.says.say(&cancelled).await.unwrap();
    let stop: Call = soon(ear.hear()).await.unwrap().unwrap();
    assert_eq!(stop.what, Ask::StopSession {});
    for id in [steps.id, stop.id] {
        mouth.say(&Answer { id, text: "berhenti".into(), is_error: false }).await.unwrap();
    }
    agent.ask(4, "ping", json!({})).await;
    assert_eq!(agent.hear().await["id"], 4);
}

#[tokio::test]
async fn when_cosmus_leaves_every_waiting_call_is_told() {
    let (_folder, socket) = place();
    let door = Door::open(&socket).unwrap();
    let mut agent = Agent::start(&socket).await;
    agent.call(5, "session_status").await;
    let halves = guest(&door).await;
    drop(halves);
    let left = agent.hear().await;
    assert_eq!((left["id"].as_u64(), left["result"]["isError"].as_bool()), (Some(5), Some(true)));
    assert!(text(&left).contains("terputus"));
    // Sambungan berikutnya memperkenalkan diri lagi.
    agent.call(6, "list_apps").await;
    guest(&door).await;
}

#[tokio::test]
async fn when_the_agent_leaves_the_app_notices() {
    let (_folder, socket) = place();
    let door = Door::open(&socket).unwrap();
    let mut agent = Agent::start(&socket).await;
    agent.call(5, "session_status").await;
    let (mut ear, _mouth) = guest(&door).await;
    let _: Call = soon(ear.hear()).await.unwrap().unwrap();
    drop(agent.says);
    soon(agent.relay).await.unwrap().unwrap();
    assert_eq!(soon(ear.hear::<Call>()).await.unwrap(), None);
}

#[tokio::test]
async fn a_message_that_is_too_long_ends_the_connection() {
    let (_folder, socket) = place();
    let door = Door::open(&socket).unwrap();
    let mut far = Mouth::new(tokio::net::UnixStream::connect(&socket).await.unwrap());
    let (mut ear, _mouth) = soon(door.next(1_000)).await.unwrap();
    far.say(&"x".repeat(2_000)).await.unwrap();
    assert!(soon(ear.line()).await.is_err());
}

#[tokio::test]
async fn half_a_message_survives_a_cancelled_read() {
    let (mut far, near) = duplex(MOST);
    let mut ear = Ear::new(near, MOST);
    tokio::io::AsyncWriteExt::write_all(&mut far, b"sepa").await.unwrap();
    assert!(timeout(Duration::from_millis(20), ear.line()).await.is_err());
    tokio::io::AsyncWriteExt::write_all(&mut far, b"ruh\n").await.unwrap();
    assert_eq!(soon(ear.line()).await.unwrap().unwrap(), "separuh\n");
}

#[test]
fn an_answer_never_prints_its_text() {
    let answer = Answer { id: 1, text: "gaji 9 juta".into(), is_error: false };
    assert!(!format!("{answer:?}").contains("gaji"));
}
