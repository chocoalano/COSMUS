//! Agen kantor: susunan awalnya, dan pengelolaannya oleh pemilik atau admin ruang kerja.

use cosmus_domain::work::Ability;
use cosmus_sso_client::Need;
use cosmus_storage_sqlite::{AgentDraft, AgentLoad, HandOver, NewAgent, NewRole, RoleDraft, StoreError};

use crate::{AppError, AppService};

const fn agent(
    name: &'static str,
    sprite: &'static str,
    role_key: &'static str,
    home_room: &'static str,
) -> NewAgent {
    NewAgent { name, role_key, home_room, sprite }
}

/// Sepuluh agen yang menempati setiap kantor baru.
pub const CREW: [NewAgent; 10] = [
    agent("Raka", "raka", "planner", "planner"),
    agent("Mira", "mira", "analyst", "planner"),
    agent("Nara", "nara", "coder", "coder"),
    agent("Dito", "dito", "developer", "coder"),
    agent("Sari", "sari", "qa", "qa"),
    agent("Tessa", "tessa", "qa", "qa"),
    agent("Aruna", "aruna", "conductor", "meeting"),
    agent("Bayu", "bayu", "reviewer", "meeting"),
    agent("Piko", "piko", "operations", "hall"),
    agent("Luma", "luma", "logistics", "coffee"),
];

const fn role(
    key: &'static str,
    name: &'static str,
    description: &'static str,
    instructions: &'static str,
) -> NewRole {
    NewRole { key, name, description, instructions }
}

pub const ROLES: [NewRole; 9] = [
    role(
        "planner",
        "Planner",
        "Memecah tujuan menjadi rencana yang bisa dikerjakan.",
        "Tugas Anda merencanakan. Susun langkah yang berurutan. Untuk tiap langkah sebutkan hasil yang diharapkan dan \
         syarat selesainya. Tandai asumsi yang perlu dipastikan pengguna.",
    ),
    role(
        "analyst",
        "Analis",
        "Membaca bahan dan menarik kesimpulan yang bisa ditelusuri.",
        "Sebutkan bagian bahan yang mendasari tiap kesimpulan. Pisahkan fakta dari dugaan. Katakan bila bahannya \
         tidak cukup.",
    ),
    role(
        "coder",
        "Coder",
        "Menulis naskah, skrip, dan potongan kode.",
        "Tulis hasil yang siap dipakai dan ringkas. Jelaskan cara memeriksanya. Jangan mengarang nama fungsi atau \
         data yang tidak ada di bahan.",
    ),
    role(
        "developer",
        "Developer",
        "Merapikan dan memperluas hasil yang sudah ada.",
        "Pertahankan bagian yang sudah benar. Sebutkan setiap perubahan beserta alasannya.",
    ),
    role(
        "qa",
        "QA",
        "Mencari kekurangan sebelum hasil dipakai.",
        "Tugas Anda memeriksa. Bandingkan hasil dengan permintaannya, dan tiap pernyataan dengan bahannya. Tulis temuan \
         satu per satu, mulai dari yang paling berdampak, beserta buktinya. Sebutkan yang tidak bisa dibuktikan.",
    ),
    role(
        "conductor",
        "Conductor",
        "Menyatukan hasil beberapa agen menjadi satu keputusan.",
        "Rangkum keadaan, hal yang belum selesai, dan keputusan yang dibutuhkan dari pengguna.",
    ),
    role(
        "reviewer",
        "Reviewer",
        "Menilai apakah hasil layak disetujui.",
        "Beri satu kesimpulan: layak atau perlu revisi. Sertakan alasan dan perbaikan yang konkret.",
    ),
    role(
        "operations",
        "Agen operasional",
        "Menyiapkan draf pekerjaan harian.",
        "Susun draf yang siap ditinjau orang. Jangan menyatakan sebuah tindakan sudah dilakukan.",
    ),
    role(
        "logistics",
        "Agen logistik",
        "Mengatur daftar, jadwal, dan kebutuhan.",
        "Tulis daftar dengan jumlah, waktu, dan penanggung jawab. Tandai yang belum diketahui.",
    ),
];

impl AppService {
    pub fn create_agent(&self, draft: &AgentDraft<'_>, request_key: &str) -> Result<String, AppError> {
        self.change(Ability::ManageCrew, "agent.create", |workspace, by| {
            workspace.create_agent(by, draft, request_key)
        })
    }

    pub fn update_agent(
        &self,
        id: &str,
        expected_version: i64,
        draft: &AgentDraft<'_>,
    ) -> Result<(), AppError> {
        self.change(Ability::ManageCrew, "agent.update", |workspace, by| {
            workspace.update_agent(by, id, expected_version, draft)
        })
    }

    pub fn set_agent_active(&self, id: &str, expected_version: i64, is_active: bool) -> Result<(), AppError> {
        let action = if is_active { "agent.resume" } else { "agent.pause" };
        self.change(Ability::ManageCrew, action, |workspace, by| {
            workspace.set_agent_active(by, id, expected_version, is_active)
        })
    }

    pub fn dismiss_agent(
        &self,
        id: &str,
        expected_version: i64,
        tasks: HandOver<'_>,
    ) -> Result<(), AppError> {
        self.change(Ability::ManageCrew, "agent.dismiss", |workspace, by| {
            workspace.dismiss_agent(by, id, expected_version, tasks)
        })
    }

    /// Untuk menjelaskan dampaknya sebelum agen dinonaktifkan atau dikeluarkan.
    pub fn agent_load(&self, id: &str) -> Result<AgentLoad, AppError> {
        self.sessions.authorize(Need::Local)?;
        Ok(self.open().as_ref().ok_or(StoreError::Missing)?.workspace.agent_load(id)?)
    }

    pub fn create_role(&self, draft: &RoleDraft<'_>, request_key: &str) -> Result<String, AppError> {
        self.change(Ability::ManageCrew, "role.create", |workspace, by| {
            workspace.create_role(by, draft, request_key)
        })
    }

    pub fn update_role(
        &self,
        key: &str,
        expected_version: i64,
        draft: &RoleDraft<'_>,
    ) -> Result<(), AppError> {
        self.change(Ability::ManageCrew, "role.update", |workspace, by| {
            workspace.update_role(by, key, expected_version, draft)
        })
    }

    pub fn archive_role(&self, key: &str, expected_version: i64) -> Result<(), AppError> {
        self.change(Ability::ManageCrew, "role.archive", |workspace, by| {
            workspace.archive_role(by, key, expected_version)
        })
    }
}
