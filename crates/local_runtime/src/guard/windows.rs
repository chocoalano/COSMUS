use std::{ffi::OsString, fs, io, path::Path, thread, time::Duration};

use cosmus_platform_bridge::{Cage, CageEnd, Caged};

use super::{Ending, Plan, Stop};
use crate::{manifest::SERVER, real};

/// Selang antara dua pemeriksaan apakah soketnya sudah ada.
const LOOK_EVERY: Duration = Duration::from_millis(2);

/// Pipa bernama. Namanya memuat nama folder soket, yang acak untuk tiap start.
pub fn key_file(socket: &Path) -> OsString {
    let mut name = OsString::from(r"\\.\pipe\");
    name.push(socket.parent().and_then(Path::file_name).unwrap_or_default());
    name
}

/// Batasnya dipasang job object. Windows tidak mengirim sinyal: ia mematikan penjaganya, dan job object-nya mematikan
/// runtime.
pub fn prepare(_: &Plan, _: &Stop) -> io::Result<()> {
    Ok(())
}

/// Runtime yang sedang hidup. Melepasnya mematikannya dan menunggu sampai ia hilang.
pub struct Server(Caged);

impl Server {
    /// Kembali setelah soketnya ada dan runtime tidak bisa lagi membuat berkas, atau setelah runtime berhenti.
    pub fn start(plan: &Plan, key: &[u8], stop: &Stop) -> Option<Self> {
        let door = real(plan.socket.parent()?).ok()?;
        let plan = Plan {
            runtime: real(&plan.runtime).ok()?,
            model: real(&plan.model).ok()?,
            socket: door.join(plan.socket.file_name()?),
            ..plan.clone()
        };
        // Isinya nanti diperiksa, jadi awalnya harus kosong.
        if fs::read_dir(&door).ok()?.next().is_some() {
            return None;
        }
        let cage = Cage {
            binary: &plan.runtime.join(SERVER),
            arguments: &plan.server_arguments(),
            model: &plan.model,
            door: &door,
            key_pipe: &key_file(&plan.socket),
            key,
            memory_limit: plan.memory_limit,
            cpu_seconds: plan.cpu_seconds,
        };
        let mut server = Self(cage.start(&|| !stop.is_asked()).ok()?);
        while !plan.socket.try_exists().ok()? {
            if stop.is_asked() || server.0.ending().is_some() {
                return Some(server);
            }
            thread::sleep(LOOK_EVERY);
        }
        let is_closed = server.0.seal().is_ok();
        if is_closed && holds_only(&door, &plan.socket).unwrap_or(false) {
            return Some(server);
        }
        drop(server);
        // Runtime meninggalkan berkas selain soketnya. Foldernya dibuat untuk start ini saja.
        let _ = fs::remove_dir_all(&door);
        None
    }

    pub fn id(&self) -> u32 {
        self.0.id()
    }

    /// `None` selama masih hidup dan di dalam batasnya.
    pub fn ending(&mut self) -> io::Result<Option<Ending>> {
        Ok(self.0.ending().map(|end| match end {
            CageEnd::Exited => Ending::Exited,
            CageEnd::OverMemory => Ending::OverMemory,
            CageEnd::OverCpu => Ending::OverCpu,
        }))
    }
}

/// Benar bila foldernya hanya berisi soketnya, yang di disk berupa berkas kosong.
fn holds_only(door: &Path, socket: &Path) -> io::Result<bool> {
    let mut count = 0;
    for item in fs::read_dir(door)? {
        if item?.path() != socket {
            return Ok(false);
        }
        count += 1;
    }
    let file = fs::symlink_metadata(socket)?;
    Ok(count == 1 && file.is_file() && file.len() == 0)
}
