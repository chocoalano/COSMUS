//! Pemeriksaan kesiapan perangkat ini. Hanya melihat: tidak ada izin yang diminta, jaringan yang dibuka, atau keadaan
//! yang diubah. Hasilnya tanpa nama, alamat, dan ID, karena orangnya bisa menyalinnya untuk orang lain.

use cosmus_sso_client::Need;
use cosmus_storage_sqlite::StoreError;
use cosmus_voice::Hearing;

use crate::{AppError, AppService, Part, Reader};

/// Ruang disk yang tersisa. Di bawahnya cadangan dan unduhan mulai ditolak.
const LOW_DISK: u64 = 2 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fitness {
    Ready,
    NeedsWork,
    /// Belum ada yang memakainya di sini, atau perangkat ini tidak punya.
    Unused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalModel {
    Unsupported,
    NotInstalled,
    /// Modelnya tercatat, tetapi berkasnya atau runtime-nya tidak ada.
    Broken,
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentDoor {
    /// Tidak ada agen coding yang terhubung.
    Unused,
    /// Program penghubungnya tidak ada di samping aplikasinya.
    NoProgram,
    Stuck,
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checked {
    /// Ruang kerja yang terbuka dan catatan auditnya.
    Data {
        is_intact: bool,
    },
    Disk {
        free: Option<u64>,
    },
    /// Izin membaca dan menekan kontrol aplikasi lain. `is_used` bila ada aplikasi yang diizinkan.
    Controls {
        is_granted: bool,
        is_used: bool,
    },
    Input {
        is_granted: bool,
        is_used: bool,
    },
    Screen {
        is_granted: bool,
        is_used: bool,
    },
    Reader(Reader),
    Model(LocalModel),
    Hearing(Hearing),
    ReadingAloud(bool),
    Agents(AgentDoor),
}

impl Checked {
    pub fn fitness(self) -> Fitness {
        match self {
            Self::Data { is_intact: true }
            | Self::Controls { is_granted: true, .. }
            | Self::Input { is_granted: true, .. }
            | Self::Screen { is_granted: true, .. }
            | Self::Reader(Reader::Works)
            | Self::Model(LocalModel::Ready)
            | Self::Hearing(Hearing::Ready)
            | Self::ReadingAloud(true)
            | Self::Agents(AgentDoor::Ready) => Fitness::Ready,
            Self::Disk { free } if free.is_some_and(|free| free >= LOW_DISK) => Fitness::Ready,
            Self::Data { .. }
            | Self::Disk { free: Some(_) }
            | Self::Controls { is_used: true, .. }
            | Self::Input { is_used: true, .. }
            | Self::Screen { is_used: true, .. }
            | Self::Reader(Reader::Broken | Reader::ReadsOnly)
            | Self::Model(LocalModel::Broken)
            | Self::Hearing(Hearing::Denied)
            | Self::Agents(AgentDoor::NoProgram | AgentDoor::Stuck) => Fitness::NeedsWork,
            Self::Disk { free: None }
            | Self::Controls { .. }
            | Self::Input { .. }
            | Self::Screen { .. }
            | Self::Reader(Reader::Unchecked | Reader::Checking)
            | Self::Model(LocalModel::Unsupported | LocalModel::NotInstalled)
            | Self::Hearing(Hearing::Unsupported | Hearing::Unprepared)
            | Self::ReadingAloud(false)
            | Self::Agents(AgentDoor::Unused) => Fitness::Unused,
        }
    }
}

impl AppService {
    /// Memeriksa semuanya sekarang. Membaca seluruh catatan audit dan bertanya kepada OS, jadi dipanggil di luar thread
    /// layar. Bagian yang ditahan profilnya tidak disebut.
    pub fn check_up(&self) -> Result<Vec<Checked>, AppError> {
        self.settle();
        self.sessions.authorize(Need::Local)?;
        let (is_intact, is_used) = {
            let open = self.open();
            let workspace = &open.as_ref().ok_or(StoreError::Missing)?.workspace;
            let targets = workspace.targets()?;
            (workspace.audit_intact().unwrap_or(false), targets.iter().any(|target| target.is_enabled))
        };
        let mut checks =
            vec![Checked::Data { is_intact }, Checked::Disk { free: self.local.device().disk_free }];
        if self.offers(Part::Apps) {
            let has = self.readiness();
            checks.extend([
                Checked::Controls { is_granted: has.controls, is_used },
                Checked::Input { is_granted: has.input, is_used },
                Checked::Screen { is_granted: has.screen, is_used },
                Checked::Reader(has.reader),
            ]);
        }
        checks.push(Checked::Model(self.local.condition()?));
        if self.offers(Part::Voice) {
            checks.extend([Checked::Hearing(self.hearing()), Checked::ReadingAloud(self.can_read_aloud())]);
        }
        if self.offers(Part::Guests) {
            let guests = self.guests()?;
            let agents = match guests.door {
                Some(_) | None if guests.known.is_empty() => AgentDoor::Unused,
                Some(door) if door.is_stuck => AgentDoor::Stuck,
                Some(door) if door.program.is_some() => AgentDoor::Ready,
                Some(_) | None => AgentDoor::NoProgram,
            };
            checks.push(Checked::Agents(agents));
        }
        Ok(checks)
    }
}
