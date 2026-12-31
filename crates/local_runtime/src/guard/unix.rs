use std::{
    ffi::OsString,
    io::{self, Write},
    path::Path,
    process::{Child, ExitStatus, Stdio},
    thread,
};

use rustix::process::{Resource, Rlimit, Signal, nice, setrlimit};
use tokio::signal::unix::{SignalKind, signal};

use super::{Ending, Plan, Stop};
use crate::{Launch, manifest::SERVER, sandboxed};

const OPEN_FILES: u64 = 64;

pub fn key_file(_: &Path) -> OsString {
    "/dev/fd/0".into()
}

pub fn prepare(plan: &Plan, stop: &Stop) -> io::Result<()> {
    listen(stop)?;
    limit(plan)
}

/// Dikirim ke semua proses bernama `cosmus` oleh `killall`, dan ke semua proses pengguna saat ia keluar dari OS.
fn listen(stop: &Stop) -> io::Result<()> {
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

/// Berlaku untuk penjaga dan diwarisi runtime. Batas atasnya ikut turun, sehingga tidak bisa dinaikkan lagi.
fn limit(plan: &Plan) -> io::Result<()> {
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

/// Runtime yang sedang hidup. Melepasnya mematikannya dan menunggu sampai ia hilang.
pub struct Server(Child);

impl Server {
    pub fn start(plan: &Plan, key: &[u8], _: &Stop) -> Option<Self> {
        let (binary, arguments) = (plan.runtime.join(SERVER), plan.server_arguments());
        let launch =
            Launch { binary: &binary, model: &plan.model, socket: &plan.socket, arguments: &arguments };
        // Keluarannya bisa memuat isi pekerjaan, jadi tidak ditampung di mana pun.
        let mut command = sandboxed(&launch).ok()?;
        let child = command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        let mut server = Self(child.ok()?);
        let is_sent = server.0.stdin.take().is_some_and(|mut pipe| pipe.write_all(key).is_ok());
        is_sent.then_some(server)
    }

    pub fn id(&self) -> u32 {
        self.0.id()
    }

    /// `None` selama masih hidup.
    pub fn ending(&mut self) -> io::Result<Option<Ending>> {
        Ok(self.0.try_wait()?.map(exited))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn exited(status: ExitStatus) -> Ending {
    use std::os::unix::process::ExitStatusExt;
    let is_cpu = status.signal() == Some(Signal::XCPU.as_raw());
    if is_cpu { Ending::OverCpu } else { Ending::Exited }
}
