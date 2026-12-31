//! Server palsu di loopback atau Unix socket. Menjawab menurut naskah dan mencatat setiap permintaan yang datang.
#![allow(dead_code, reason = "tiap berkas tes memakai sebagian")]

use std::{
    collections::{HashMap, VecDeque},
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

#[derive(Debug, Clone)]
pub struct Seen {
    pub method: String,
    /// Path dan query, persis seperti yang diterima.
    pub target: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Seen {
    pub fn text(&self) -> String {
        String::from_utf8(self.body.clone()).unwrap()
    }
}

/// Satu jawaban. `parts` dikirim satu per satu dengan `pause` di antaranya.
#[derive(Debug, Clone)]
pub struct Script {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub parts: Vec<String>,
    pub pause: Duration,
    /// Koneksi diputus tanpa penutup, seperti jaringan yang hilang di tengah jawaban.
    pub is_cut: bool,
}

impl Script {
    pub fn stream(parts: &[&str]) -> Self {
        Self {
            status: 200,
            headers: vec![("content-type", "text/event-stream".into())],
            parts: parts.iter().map(|part| (*part).to_owned()).collect(),
            pause: Duration::ZERO,
            is_cut: false,
        }
    }

    pub fn json(status: u16, body: &str) -> Self {
        Self { status, headers: vec![("content-type", "application/json".into())], ..Self::stream(&[body]) }
    }

    pub fn header(mut self, name: &'static str, value: &str) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    pub fn slow(self, pause: Duration) -> Self {
        Self { pause, ..self }
    }

    pub fn cut(self) -> Self {
        Self { is_cut: true, ..self }
    }
}

#[derive(Clone)]
pub struct Provider {
    pub addr: SocketAddr,
    seen: Arc<Mutex<Vec<Seen>>>,
    scripts: Arc<Mutex<VecDeque<Script>>>,
    /// Jawaban tetap untuk path tertentu, didahulukan dari `scripts`.
    routes: Arc<Mutex<HashMap<String, Script>>>,
    connections: Arc<Mutex<usize>>,
}

impl Provider {
    /// Jawaban dipakai berurutan, dan yang terakhir dipakai terus.
    pub fn answering(scripts: impl IntoIterator<Item = Script>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let provider = Self::silent(listener.local_addr().unwrap());
        provider.scripts.lock().unwrap().extend(scripts);
        let own = provider.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let (own, stream) = (own.clone(), stream.unwrap());
                thread::spawn(move || own.answer(stream.try_clone().ok()?, stream));
            }
        });
        provider
    }

    fn silent(addr: SocketAddr) -> Self {
        Self {
            addr,
            seen: Arc::default(),
            scripts: Arc::default(),
            routes: Arc::default(),
            connections: Arc::default(),
        }
    }

    /// Runtime palsu di sebuah Unix socket. `is_open` yang menjadi `false` menutupnya, seperti proses yang mati.
    pub fn on_socket(path: &std::path::Path, is_open: Arc<std::sync::atomic::AtomicBool>) -> Self {
        use std::sync::atomic::Ordering;
        #[cfg(unix)]
        let listener = std::os::unix::net::UnixListener::bind(path).unwrap();
        #[cfg(windows)]
        let listener = {
            use socket2::{Domain, SockAddr, Socket, Type};
            let listener = Socket::new(Domain::UNIX, Type::STREAM, None).unwrap();
            listener.bind(&SockAddr::unix(path).unwrap()).unwrap();
            listener.listen(16).unwrap();
            listener
        };
        listener.set_nonblocking(true).unwrap();
        let provider = Self::silent(([0, 0, 0, 0], 0).into());
        let own = provider.clone();
        thread::spawn(move || {
            while is_open.load(Ordering::Acquire) {
                let Ok((stream, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(2));
                    continue;
                };
                let own = own.clone();
                stream.set_nonblocking(false).unwrap();
                thread::spawn(move || own.answer(&stream, &stream));
            }
        });
        provider
    }

    pub fn route(&self, path: &str, script: Script) {
        self.routes.lock().unwrap().insert(path.into(), script);
    }

    pub fn then(&self, script: Script) {
        let mut scripts = self.scripts.lock().unwrap();
        scripts.clear();
        scripts.push_back(script);
    }

    pub fn base(&self) -> url::Url {
        url::Url::parse(&format!("http://{}", self.addr)).unwrap()
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    /// Koneksi yang pernah dibuka, juga yang tidak mengirim apa pun.
    pub fn connections(&self) -> usize {
        *self.connections.lock().unwrap()
    }

    fn answer(&self, reader: impl Read, mut stream: impl Write) -> Option<()> {
        *self.connections.lock().unwrap() += 1;
        let mut reader = BufReader::new(reader);
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let mut words = line.split_whitespace();
        let (method, target) = (words.next()?.to_owned(), words.next()?.to_owned());
        let mut headers = HashMap::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).ok()?;
            let Some((name, value)) = line.trim_end().split_once(':') else { break };
            headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
        }
        let length = headers.get("content-length").and_then(|length| length.parse().ok()).unwrap_or(0);
        let mut body = vec![0; length];
        reader.read_exact(&mut body).ok()?;
        let route = self.routes.lock().unwrap().get(&target).cloned();
        self.seen.lock().unwrap().push(Seen { method, target, headers, body });

        let script = route.or_else(|| {
            let mut scripts = self.scripts.lock().unwrap();
            if scripts.len() > 1 { scripts.pop_front() } else { scripts.front().cloned() }
        })?;
        write!(stream, "HTTP/1.1 {} X\r\nconnection: close\r\n", script.status).ok()?;
        // Panjang yang ditentukan tes dikirim apa adanya.
        let is_chunked = !script.headers.iter().any(|(name, _)| *name == "content-length");
        if is_chunked {
            write!(stream, "transfer-encoding: chunked\r\n").ok()?;
        }
        for (name, value) in &script.headers {
            write!(stream, "{name}: {value}\r\n").ok()?;
        }
        write!(stream, "\r\n").ok()?;
        for part in &script.parts {
            if is_chunked {
                write!(stream, "{:x}\r\n{part}\r\n", part.len()).ok()?;
            } else {
                write!(stream, "{part}").ok()?;
            }
            stream.flush().ok()?;
            thread::sleep(script.pause);
        }
        if is_chunked && !script.is_cut {
            write!(stream, "0\r\n\r\n").ok()?;
        }
        Some(())
    }
}
