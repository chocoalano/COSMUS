//! Pekerjaan `cosmus-mcp`: menerjemahkan MCP dari agennya, dan meneruskan panggilan alatnya ke COSMUS.

use std::{collections::HashMap, io, path::Path};

use cosmus_domain::guest::MESSAGE_BYTES;
use serde_json::Value;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{
        UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
};

use crate::{Answer, Ask, Call, Ear, Hello, Mouth, Server, door::halves, mcp::Heard};

/// Jawaban COSMUS memuat isi satu jendela, jadi batasnya lebih longgar daripada permintaannya.
const ANSWER_BYTES: usize = 16 * MESSAGE_BYTES;
const CLOSED: &str = "COSMUS belum terbuka di komputer ini, atau agen coding belum dinyalakan di sana. Minta orangnya \
                      membuka COSMUS dan ruang kerjanya, lalu coba lagi.";
const LEFT: &str = "Sambungan ke COSMUS terputus. Sesinya sudah berakhir. Periksa di COSMUS apa yang sudah terjadi sebelum \
                    memulai lagi.";

type Link = (Ear<OwnedReadHalf>, Mouth<OwnedWriteHalf>);

/// Berjalan sampai agennya menutup masukannya. Sambungan ke COSMUS dibuka saat pertama dibutuhkan, sehingga agennya boleh
/// dimulai lebih dulu.
pub async fn relay(
    from: impl AsyncRead + Unpin,
    to: impl AsyncWrite + Unpin,
    socket: &Path,
    guest: &str,
) -> io::Result<()> {
    let (mut agent, mut reply) = (Ear::new(from, MESSAGE_BYTES), Mouth::new(to));
    let (mut server, mut link) = (Server::default(), None::<Link>);
    let (mut last, mut waiting) = (0_u64, HashMap::<u64, Value>::new());
    loop {
        tokio::select! {
            line = agent.line() => {
                let Some(line) = line? else { return Ok(()) };
                if line.trim().is_empty() {
                    continue;
                }
                match server.hear(&line) {
                    Heard::Nothing => {}
                    Heard::Reply(message) => reply.say(&message).await?,
                    // Agen yang membatalkan panggilannya biasanya dihentikan orangnya, jadi sesinya ikut berakhir.
                    Heard::Dropped { id } => {
                        let known = waiting.len();
                        waiting.retain(|_, waited| *waited != id);
                        if waiting.len() < known
                            && let Some((_, mouth)) = &mut link
                        {
                            last += 1;
                            let _ = mouth.say(&Call { id: last, what: Ask::StopSession {} }).await;
                        }
                    }
                    Heard::Call { id, ask } => {
                        last += 1;
                        if send(&mut link, socket, guest, Call { id: last, what: ask }).await.is_ok() {
                            waiting.insert(last, id);
                        } else {
                            link = None;
                            let answer = Answer { id: last, text: CLOSED.into(), is_error: true };
                            reply.say(&server.said(&id, &answer)).await?;
                        }
                    }
                }
            }
            answer = hear(&mut link) => match answer {
                Some(answer) => {
                    if let Some(id) = waiting.remove(&answer.id) {
                        reply.say(&server.said(&id, &answer)).await?;
                    }
                }
                None => {
                    link = None;
                    for (id, known) in waiting.drain() {
                        let answer = Answer { id, text: LEFT.into(), is_error: true };
                        reply.say(&server.said(&known, &answer)).await?;
                    }
                }
            },
        }
    }
}

/// Permintaan ke COSMUS. Sambungan yang ternyata sudah tertutup dibuka lagi satu kali, karena COSMUS bisa saja baru dibuka
/// ulang. Yang belum sempat terkirim tidak pernah menjalankan apa pun.
async fn send(link: &mut Option<Link>, socket: &Path, guest: &str, call: Call) -> io::Result<()> {
    if let Some((_, mouth)) = link
        && mouth.say(&call).await.is_ok()
    {
        return Ok(());
    }
    // Sesi lama berakhir bersama sambungannya, jadi langkah untuk layar lama tidak dikirim ke sambungan yang baru.
    if link.is_some() && matches!(call.what, Ask::TakeSteps { .. }) {
        return Err(io::ErrorKind::BrokenPipe.into());
    }
    let (ear, mut mouth) = halves(UnixStream::connect(socket).await?, ANSWER_BYTES);
    mouth.say(&Hello { guest: guest.into() }).await?;
    mouth.say(&call).await?;
    *link = Some((ear, mouth));
    Ok(())
}

/// Menunggu selamanya selama belum ada sambungan. `None` bila sambungannya berakhir atau rusak.
async fn hear(link: &mut Option<Link>) -> Option<Answer> {
    match link {
        Some((ear, _)) => ear.hear().await.ok().flatten(),
        None => std::future::pending().await,
    }
}
