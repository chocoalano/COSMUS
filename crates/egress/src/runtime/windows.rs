//! `reqwest` hanya mengenal Unix socket di sistem Unix, sedangkan Windows juga punya. Sambungannya dibuka di sini dan
//! tidak pernah ke alamat lain. Satu sambungan membawa satu permintaan, tanpa redirect dan tanpa percobaan ulang.

use std::{
    io,
    path::{Path, PathBuf},
};

use http::{Request, Uri};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use reqwest::{Body, Response};
use socket2::{Domain, SockAddr, Socket, Type};
use tokio::{net::TcpStream, task::spawn_blocking, time::timeout};

use super::CONNECT_TIME;
use crate::EgressError;

pub struct Line(PathBuf);

impl Line {
    pub fn to(socket: &Path) -> Result<Self, EgressError> {
        // Path yang terlalu panjang ditolak sekarang, bukan saat permintaan pertama.
        SockAddr::unix(socket).map_err(|_| EgressError::Setup)?;
        Ok(Self(socket.to_owned()))
    }

    /// Selesai saat kepala jawabannya sampai. Melepas isinya menutup sambungannya.
    pub async fn send(&self, mut request: Request<Body>) -> Result<Response, EgressError> {
        let socket = self.0.clone();
        let opened = timeout(CONNECT_TIME, spawn_blocking(move || open(&socket))).await;
        let Ok(Ok(Ok(stream))) = opened else { return Err(EgressError::NotSent) };
        let stream = TcpStream::from_std(stream).map_err(|_| EgressError::NotSent)?;
        let (mut line, talk) =
            http1::handshake(TokioIo::new(stream)).await.map_err(|_| EgressError::NotSent)?;
        tokio::spawn(talk);
        // Yang dikirim di baris pertama hanya path-nya, seperti klien HTTP lain.
        let path = request.uri().path_and_query().cloned().ok_or(EgressError::NotAllowed)?;
        *request.uri_mut() = Uri::from(path);
        let answer = line.send_request(request).await.map_err(|_| EgressError::Uncertain)?;
        Ok(answer.map(Body::wrap).into())
    }
}

/// Soketnya dibungkus tipe milik TCP karena hanya itu yang disediakan pustaka standar di Windows. Tidak ada TCP di
/// bawahnya.
fn open(path: &Path) -> io::Result<std::net::TcpStream> {
    let socket = Socket::new(Domain::UNIX, Type::STREAM, None)?;
    socket.connect(&SockAddr::unix(path)?)?;
    socket.set_nonblocking(true)?;
    Ok(socket.into())
}
