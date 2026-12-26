//! Mencocokkan bukti yang diterima, menerbitkan lisensinya, dan mencatatnya. Prosedurnya ada di
//! `docs/panduan/pemilik-produk.md`.

use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use cosmus_pilot::{Claims, SCOPE, SigningKey, digest_reference, hex_digest, marks_of, new_code};
use serde::{Deserialize, Serialize};

const DAY_MS: i64 = 86_400_000;
/// Uji coba yang lebih panjang dari ini hampir pasti salah ketik.
const LONGEST_DAYS: i64 = 366;

#[derive(Debug, thiserror::Error)]
pub enum IssueError {
    #[error("berkas itu bukan bukti persetujuan yang dibuat COSMUS")]
    NotEvidence,
    #[error("ID di dalam PDF adalah {0}, bukan ID yang Anda ketik dari pesan WhatsApp")]
    OtherEvidence(String),
    #[error("bukti {0} sudah punya lisensi {1}. Pakai --ganti bila memang perlu lisensi baru")]
    AlreadyIssued(String, String),
    #[error("lama uji coba harus 1 sampai 366 hari")]
    Duration,
    #[error("masa aktif itu sudah lewat")]
    Past,
    #[error("sumber acak OS gagal")]
    NoRandomness,
    #[error("catatan penerbitan tidak bisa dibaca di baris {0}")]
    BrokenLedger(usize),
    #[error("berkas gagal dibaca atau ditulis: {0}")]
    Io(#[from] std::io::Error),
}

/// Permintaan penerbitan. `evidence_id` diketik ulang dari pesan WhatsApp, supaya PDF dan pesannya benar-benar
/// dicocokkan.
pub struct Request<'a> {
    pub pdf: &'a [u8],
    pub evidence_id: &'a str,
    pub starts_at_ms: i64,
    pub days: i64,
    pub installation_id: Option<&'a str>,
    /// `PILOT_LICENSE_REFERENCE`. Hanya sidik jarinya yang masuk ke lisensi.
    pub reference: Option<&'a str>,
    pub may_replace: bool,
    pub now_ms: i64,
}

/// Satu baris catatan. Kode lisensinya sengaja tidak ikut, karena kode itu sendiri sudah memberi akses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issued {
    pub license_id: String,
    pub participant_id: String,
    pub evidence_id: String,
    pub evidence_sha256: String,
    pub starts_at_ms: i64,
    pub expires_at_ms: i64,
    pub issued_at_ms: i64,
    pub reference: Option<String>,
}

/// Catatan penerbitan di komputer pemilik produk, satu JSON per baris.
pub struct Ledger(PathBuf);

impl Ledger {
    pub fn at(path: &Path) -> Self {
        Self(path.to_owned())
    }

    pub fn read(&self) -> Result<Vec<Issued>, IssueError> {
        let text = match fs::read_to_string(&self.0) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            text => text?,
        };
        let lines = text.lines().enumerate().filter(|(_, line)| !line.trim().is_empty());
        lines
            .map(|(index, line)| serde_json::from_str(line).map_err(|_| IssueError::BrokenLedger(index + 1)))
            .collect()
    }

    fn add(&self, issued: &Issued) -> Result<(), IssueError> {
        if let Some(folder) = self.0.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&self.0)?;
        let mut line = serde_json::to_string(issued).expect("catatan selalu bisa ditulis");
        line.push('\n');
        file.write_all(line.as_bytes())?;
        Ok(file.sync_all()?)
    }
}

/// Dicatat sebelum kodenya dikembalikan, sehingga tidak ada lisensi yang beredar tanpa catatan.
pub fn issue(
    key: &SigningKey,
    ledger: &Ledger,
    request: &Request<'_>,
) -> Result<(String, Issued), IssueError> {
    let marks = marks_of(request.pdf).ok_or(IssueError::NotEvidence)?;
    if marks.evidence_id != request.evidence_id.trim().to_uppercase() {
        return Err(IssueError::OtherEvidence(marks.evidence_id));
    }
    if !(1..=LONGEST_DAYS).contains(&request.days) {
        return Err(IssueError::Duration);
    }
    let expires_at_ms = request.starts_at_ms + request.days * DAY_MS;
    if expires_at_ms <= request.now_ms {
        return Err(IssueError::Past);
    }
    let known = ledger.read()?;
    let earlier = known.iter().rev().find(|issued| issued.evidence_id == marks.evidence_id);
    if let Some(earlier) = earlier.filter(|_| !request.may_replace) {
        return Err(IssueError::AlreadyIssued(marks.evidence_id, earlier.license_id.clone()));
    }
    let claims = Claims {
        id: new_code("LIC").map_err(|_| IssueError::NoRandomness)?,
        participant_id: marks.participant_id,
        evidence_id: marks.evidence_id,
        evidence_sha256: hex_digest(request.pdf),
        scope: SCOPE.to_owned(),
        starts_at_ms: request.starts_at_ms,
        expires_at_ms,
        issued_at_ms: request.now_ms,
        installation_id: request.installation_id.map(str::to_owned),
        reference: request.reference.map(digest_reference),
    };
    let issued = Issued {
        license_id: claims.id.clone(),
        participant_id: claims.participant_id.clone(),
        evidence_id: claims.evidence_id.clone(),
        evidence_sha256: claims.evidence_sha256.clone(),
        starts_at_ms: claims.starts_at_ms,
        expires_at_ms,
        issued_at_ms: claims.issued_at_ms,
        reference: request.reference.map(str::to_owned),
    };
    ledger.add(&issued)?;
    Ok((key.issue(&claims), issued))
}
