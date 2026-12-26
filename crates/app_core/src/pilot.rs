//! Uji coba tanpa SSO: persetujuan, bukti, lisensi, dan akhir masanya. Hanya ada di build dengan fitur `pilot`.
//! Aturannya ada di `docs/12-pilot-macos.md`.
//!
//! Semua pekerjaan tetap diperiksa [`cosmus_sso_client::Sessions::authorize`]. Yang berbeda hanya siapa yang
//! membenarkan sesinya: lisensi bertanda tangan, bukan ESAS.

mod config;
mod export;

use std::{
    io::Write,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError},
};

use cosmus_domain::{SessionState, Tenant, new_id};
use cosmus_pilot::{License, NoRandomness, chat_url, new_code};
use cosmus_platform_bridge::Nothing;
use cosmus_secure_store::Vault;
use cosmus_sso_client::{Entitlement, PilotAccount, Refusal, SessionError};
use cosmus_storage_sqlite::{Outcome, PilotStore, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub use config::{Legal, Owner, PilotConfig};
pub use cosmus_pilot::{
    Consent, Decision as Consented, Document as LegalDocument, FieldError, LegalError, LicenseError,
    Organization, Part as LegalPart, Participant, Phone, chat_message, date, moment,
};
pub use cosmus_sso_client::PILOT_ISSUER;
pub use cosmus_storage_sqlite::{ConsentEntry, DeliveryStep, LicenseEntry};

use crate::{AppError, AppService, scope::Part};

const LICENSE: &str = "pilot/lisensi";
const MARKER: &str = "pilot/penanda";
/// Koreksi jam yang masih dianggap wajar.
const CLOCK_TOLERANCE_MS: i64 = 5 * 60 * 1000;
/// Penanda waktu di vault tidak ditulis lebih sering dari ini.
const MARK_EVERY_MS: i64 = 10 * 60 * 1000;
/// Jarak antara dua percobaan setelah vault menolak.
const RETRY_MS: i64 = 15_000;

#[derive(Debug, thiserror::Error)]
pub enum PilotError {
    #[error(transparent)]
    Field(#[from] FieldError),
    #[error(transparent)]
    Legal(#[from] LegalError),
    #[error(transparent)]
    License(#[from] LicenseError),
    #[error("lisensi ini sudah pernah berakhir di perangkat ini")]
    AlreadyEnded,
    #[error("kunci penerbit lisensi belum dikonfigurasi di build ini")]
    NoIssuer,
    #[error("nomor tujuan bukti belum dikonfigurasi di build ini")]
    NoOwner,
    #[error("langkah ini belum bisa dilakukan")]
    NotYet,
    #[error("file bukti gagal ditulis")]
    NotWritten(#[source] std::io::Error),
    #[error("sumber acak OS gagal")]
    NoRandomness,
    #[error(transparent)]
    App(#[from] AppError),
}

impl From<StoreError> for PilotError {
    fn from(error: StoreError) -> Self {
        Self::App(error.into())
    }
}

impl From<SessionError> for PilotError {
    fn from(error: SessionError) -> Self {
        Self::App(error.into())
    }
}

impl From<NoRandomness> for PilotError {
    fn from(_: NoRandomness) -> Self {
        Self::NoRandomness
    }
}

/// Tahap terakhir yang sudah terbukti selesai, dibaca dari penyimpanan dan bukan dari layar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Belum ada identitas peserta.
    Welcome,
    /// Identitas tersimpan, syarat belum disetujui.
    Terms,
    /// Keputusan terakhir adalah menolak.
    Declined,
    /// Bukti tersimpan, menunggu lisensi.
    Evidence,
    Active,
    Ended,
}

/// Sampai mana buktinya terkirim. COSMUS tidak bisa melihat isi WhatsApp, jadi hanya lisensi dari pemilik produk yang
/// membuktikan buktinya diterima.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    NotSent,
    Saved,
    AwaitingConfirmation,
    Received,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PilotStatus {
    pub stage: Stage,
    pub participant: Option<Participant>,
    pub installation_id: String,
    /// Persetujuan yang terakhir diterima.
    pub consent: Option<ConsentEntry>,
    /// Naskah di build ini lebih baru dari yang disetujui. Yang lama tetap berlaku sampai masa aktifnya habis.
    pub has_new_terms: bool,
    pub delivery: Delivery,
    /// Langkah pengiriman terakhir gagal.
    pub delivery_failed: Option<DeliveryStep>,
    /// Lisensi yang terakhir dipakai, aktif atau sudah berakhir.
    pub license: Option<LicenseEntry>,
    /// Vault sedang tidak bisa dibaca atau ditulis. Aksesnya tetap tertutup selama lisensinya belum terbukti sah.
    pub vault_failed: bool,
}

/// Isi vault yang bertahan walaupun `pilot.db` diganti salinan lama. Tidak memuat kode lisensi.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Marker {
    /// Waktu terjauh yang pernah dilihat.
    seen_ms: i64,
    /// Lisensi yang sudah berakhir dan tidak boleh dipakai lagi.
    ended: Vec<String>,
}

#[derive(Default)]
struct Current {
    license: Option<License>,
    marker: Marker,
    /// Isi terakhir yang benar-benar tertulis di vault.
    written: Option<Marker>,
    /// Vault masih mungkin memuat lisensi yang sudah berakhir.
    must_erase: bool,
    is_loaded: bool,
    vault_failed: bool,
    retry_at_ms: i64,
}

pub(crate) struct Pilot {
    config: PilotConfig,
    vault: Arc<dyn Vault + Send + Sync>,
    store: Mutex<PilotStore>,
    current: Mutex<Current>,
    /// Memeriksa, memasang, dan mengakhiri lisensi selalu satu per satu. Tanpa ini penghapusan yang tertunda bisa
    /// mengenai lisensi yang baru saja dipasang.
    tending: Mutex<()>,
}

/// Dipakai [`cosmus_sso_client::Sessions`] pada setiap pemeriksaan izin.
impl Entitlement for Pilot {
    fn check(&self, wall_ms: i64, now_ms: i64) -> Result<(), Refusal> {
        let current = self.current();
        let seen_ms = current.marker.seen_ms;
        match &current.license {
            None if current.marker.ended.is_empty() => Err(Refusal::SignedOut),
            None => Err(Refusal::Expired),
            Some(_) if wall_ms < seen_ms - CLOCK_TOLERANCE_MS => Err(Refusal::ClockRollback),
            Some(license) => license.check(now_ms.max(seen_ms)).map_err(|_| Refusal::Expired),
        }
    }
}

impl Pilot {
    pub(crate) fn offers(&self, part: Part) -> bool {
        self.config.open.contains(&part)
    }

    fn new(
        config: PilotConfig,
        vault: Arc<dyn Vault + Send + Sync>,
        data_dir: &Path,
        now_ms: i64,
    ) -> Result<Self, StoreError> {
        let store = PilotStore::open(data_dir, &*vault, now_ms)?;
        Ok(Self {
            config,
            vault,
            store: Mutex::new(store),
            current: Mutex::default(),
            tending: Mutex::default(),
        })
    }

    /// Membaca lisensi dan penandanya dari vault. Yang tidak bisa dibaca dicoba lagi, dan selama itu aksesnya
    /// tertutup.
    fn load(&self, now_ms: i64) {
        let read = |name| self.vault.read(name);
        let (Ok(code), Ok(marker)) = (read(LICENSE), read(MARKER)) else {
            let mut current = self.current();
            (current.vault_failed, current.retry_at_ms) = (true, now_ms + RETRY_MS);
            return;
        };
        let written: Option<Marker> = marker.and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let mut marker = written.clone().unwrap_or_default();
        let has_code = code.is_some();
        // Riwayat di `pilot.db` ikut dihitung, untuk penanda yang hilang. Sebaliknya, aplikasi yang mati di tengah
        // penghapusan meninggalkan riwayat yang belum mencatat akhirnya.
        {
            let store = self.store();
            for entry in store.licenses().unwrap_or_default() {
                match (entry.ended.is_some(), marker.ended.contains(&entry.id)) {
                    (true, false) => marker.ended.push(entry.id),
                    (false, true) => drop(store.end_license(&entry.id, "expired", now_ms)),
                    _ => {}
                }
            }
            if !has_code {
                let _ = store.license_erased(now_ms);
            }
        }
        let license = code.and_then(|bytes| self.read_license(str::from_utf8(&bytes).ok()?).ok());
        let license = license.filter(|license| !marker.ended.contains(&license.claims().id));
        let mut current = self.current();
        *current = Current {
            // Isi vault yang tidak dikenal, dipalsukan, atau sudah berakhir dihapus.
            must_erase: has_code && license.is_none(),
            license,
            marker,
            written,
            is_loaded: true,
            ..Current::default()
        };
    }

    /// Memeriksa tanda tangan dan untuk siapa lisensinya. Masa aktifnya diperiksa terpisah.
    fn read_license(&self, code: &str) -> Result<License, PilotError> {
        let issuer = self.config.issuer.as_ref().ok_or(PilotError::NoIssuer)?;
        let license = License::read(code, issuer)?;
        let store = self.store();
        let accepted = accepted(&store)?.ok_or(PilotError::NotYet)?;
        // Bukti yang lebih lama tetap sah untuk lisensi yang diterbitkan atasnya.
        let id = &license.claims().evidence_id;
        let evidence = match store.evidence(id) {
            Err(StoreError::Missing) => store.evidence(&accepted.id)?,
            evidence => evidence?,
        };
        let consent = &evidence.consent;
        if consent.decision != Consented::Accepted {
            return Err(PilotError::NotYet);
        }
        license.is_for(
            &consent.participant.id,
            &consent.id,
            &evidence.pdf_sha256,
            &store.installation_id()?,
        )?;
        Ok(license)
    }

    /// ID lisensi yang masanya baru saja habis.
    fn lapsed(&self, now_ms: i64) -> Option<String> {
        let current = self.current();
        let license = current.license.as_ref()?;
        let is_over = license.check(now_ms.max(current.marker.seen_ms)) == Err(LicenseError::Expired);
        is_over.then(|| license.claims().id.clone())
    }

    /// Mulai dari sini setiap pemeriksaan izin menolak, bahkan sebelum vault dan disk sempat ditulis.
    fn drop_license(&self, id: &str) {
        let mut current = self.current();
        current.license = None;
        current.must_erase = true;
        if !current.marker.ended.iter().any(|ended| ended == id) {
            current.marker.ended.push(id.to_owned());
        }
    }

    /// Menulis penanda dan menghapus lisensi yang berakhir, lalu membacanya lagi untuk memastikan. Yang gagal dicoba
    /// lagi, dan selama itu aksesnya tetap tertutup.
    fn settle(&self, now_ms: i64) {
        let (marker, must_erase, must_mark) = {
            let mut current = self.current();
            if !current.is_loaded || now_ms < current.retry_at_ms {
                return;
            }
            let written = current.written.as_ref();
            let has_new_end = written.map_or(0, |marker| marker.ended.len()) != current.marker.ended.len();
            let is_late = now_ms - written.map_or(0, |marker| marker.seen_ms) >= MARK_EVERY_MS;
            let is_used = current.license.is_some();
            if is_used {
                current.marker.seen_ms = current.marker.seen_ms.max(now_ms);
            }
            (current.marker.clone(), current.must_erase, has_new_end || (is_used && is_late))
        };
        if !must_mark && !must_erase {
            return;
        }
        let mark = || {
            let bytes = serde_json::to_vec(&marker).ok()?;
            self.vault.write(MARKER, &bytes).ok()
        };
        let erase = || {
            self.vault.delete(LICENSE).ok()?;
            self.vault.read(LICENSE).ok()?.is_none().then_some(())
        };
        let is_marked = !must_mark || mark().is_some();
        // Penandanya lebih dulu, supaya lisensi yang sama tidak bisa dipasang lagi sesudah dihapus.
        let is_erased = !must_erase || (is_marked && erase().is_some());
        let mut current = self.current();
        if is_marked && must_mark {
            current.written = Some(marker);
        }
        if is_erased {
            current.must_erase = false;
        }
        current.vault_failed = !(is_marked && is_erased);
        current.retry_at_ms = if current.vault_failed { now_ms + RETRY_MS } else { 0 };
        drop(current);
        if must_erase && is_erased {
            let _ = self.store().license_erased(now_ms);
        }
    }

    fn status(&self) -> Result<PilotStatus, StoreError> {
        let store = self.store();
        let (participant, consents) = (store.participant()?, store.consents()?);
        let license = store.licenses()?.into_iter().next();
        let consent = accepted(&store)?;
        let steps = match &consent {
            Some(consent) => store.deliveries(&consent.id)?,
            None => Vec::new(),
        };
        let has = |wanted| steps.iter().any(|(step, _)| *step == wanted);
        let delivery = match &consent {
            Some(consent) if license.as_ref().is_some_and(|license| license.consent_id == consent.id) => {
                Delivery::Received
            }
            _ if has(DeliveryStep::ChatOpened) => Delivery::AwaitingConfirmation,
            _ if has(DeliveryStep::Saved) => Delivery::Saved,
            _ => Delivery::NotSent,
        };
        let last = steps.first().map(|(step, _)| *step);
        let has_new_terms =
            consent.as_ref().is_some_and(|consent| consent.terms_version != self.config.legal_version());
        let current = self.current();
        let stage = match (&participant, consents.first()) {
            _ if current.license.is_some() => Stage::Active,
            _ if license.as_ref().is_some_and(|license| license.ended.is_some()) => Stage::Ended,
            (None, _) => Stage::Welcome,
            (_, Some(last)) if last.decision == Consented::Declined => Stage::Declined,
            _ if consent.is_some() => Stage::Evidence,
            _ => Stage::Terms,
        };
        Ok(PilotStatus {
            stage,
            participant,
            installation_id: store.installation_id()?,
            consent,
            has_new_terms,
            delivery,
            delivery_failed: last
                .filter(|step| matches!(step, DeliveryStep::SaveFailed | DeliveryStep::ChatFailed)),
            license,
            vault_failed: current.vault_failed,
        })
    }

    fn store(&self) -> MutexGuard<'_, PilotStore> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn alone(&self) -> MutexGuard<'_, ()> {
        self.tending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn current(&self) -> MutexGuard<'_, Current> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Persetujuan yang terakhir diterima.
fn accepted(store: &PilotStore) -> Result<Option<ConsentEntry>, StoreError> {
    Ok(store.consents()?.into_iter().find(|entry| entry.decision == Consented::Accepted))
}

impl AppService {
    /// Mengganti ESAS dengan lisensi uji coba. Lisensi yang tersimpan diperiksa di sini, sebelum fitur apa pun terbuka.
    pub fn with_pilot(mut self, config: PilotConfig) -> Result<Self, AppError> {
        let pilot = Arc::new(Pilot::new(config, self.vault.clone(), &self.data_dir, self.now_ms())?);
        self.sessions.entitle(pilot.clone());
        if !pilot.offers(Part::Apps) {
            self.desktop = Arc::new(Nothing);
        }
        if !pilot.offers(Part::Agenda) {
            self.agenda = Arc::new(Nothing);
        }
        self.pilot = Some(pilot);
        self.tend_license();
        Ok(self)
    }

    fn pilot(&self) -> Result<&Pilot, PilotError> {
        self.pilot.as_deref().ok_or(PilotError::NotYet)
    }

    pub fn pilot_config(&self) -> Option<&PilotConfig> {
        self.pilot.as_deref().map(|pilot| &pilot.config)
    }

    pub fn pilot_status(&self) -> Result<PilotStatus, PilotError> {
        Ok(self.pilot()?.status()?)
    }

    // Onboarding

    pub fn save_participant(
        &self,
        invitation: &str,
        name: &str,
        organization: &str,
        capacity: &str,
    ) -> Result<Participant, PilotError> {
        let pilot = self.pilot()?;
        let store = pilot.store();
        let known = store.participant()?.map(|known| known.id);
        // ID yang dibuat di sini dipertahankan selama peserta tidak memasukkan ID undangan.
        let invitation =
            if invitation.trim().is_empty() { known.unwrap_or_default() } else { invitation.into() };
        let participant = Participant::new(&invitation, name, organization, capacity)?;
        if accepted(&store)?.is_some() {
            return Err(PilotError::NotYet);
        }
        store.save_participant(&participant, self.now_ms())?;
        Ok(participant)
    }

    /// Merekam keputusan atas dokumen yang benar-benar ditampilkan. Naskah yang berganti sejak ditampilkan ditolak.
    pub fn decide_terms(
        &self,
        decision: Consented,
        shown: &(LegalDocument, LegalDocument),
    ) -> Result<String, PilotError> {
        let pilot = self.pilot()?;
        if pilot.config.documents()? != *shown {
            return Err(PilotError::NotYet);
        }
        let store = pilot.store();
        let participant = store.participant()?.ok_or(PilotError::NotYet)?;
        // Naskah yang sama tidak diputuskan dua kali, dan menolak naskah baru tidak membatalkan yang masih berlaku.
        let last = store.consents()?.into_iter().next().filter(|last| last.decision == Consented::Accepted);
        if last.is_some_and(|last| last.terms_version == shown.0.version || decision == Consented::Declined) {
            return Err(PilotError::NotYet);
        }
        let now_ms = self.now_ms();
        let consent = Consent {
            id: new_code("CSM")?,
            participant,
            decision,
            decided_at_ms: now_ms,
            terms: shown.0.clone(),
            privacy: shown.1.clone(),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
        };
        let id = consent.id.clone();
        store.keep(&consent.into_evidence())?;
        drop(store);
        let details = json!({ "evidence": id, "decision": decision.as_str(), "terms": shown.0.version });
        self.registry().record_pilot("pilot.consent", Outcome::Allowed, details, now_ms)?;
        Ok(id)
    }

    // Bukti

    /// Keputusan beserta naskah yang diputuskan saat itu, bukan naskah terbaru.
    pub fn consent(&self, consent_id: &str) -> Result<Consent, PilotError> {
        Ok(self.pilot()?.store().evidence(consent_id)?.consent)
    }

    /// PDF yang sama persis dengan yang dibuat saat keputusan direkam.
    pub fn evidence_pdf(&self, consent_id: &str) -> Result<Vec<u8>, PilotError> {
        Ok(self.pilot()?.store().evidence(consent_id)?.pdf)
    }

    /// Menulis PDF ke file pilihan peserta. File yang lama baru diganti setelah yang baru utuh.
    pub fn save_evidence(&self, consent_id: &str, destination: &Path) -> Result<(), PilotError> {
        let pdf = self.evidence_pdf(consent_id)?;
        let written = write_whole(destination, &pdf);
        let step = if written.is_ok() { DeliveryStep::Saved } else { DeliveryStep::SaveFailed };
        self.pilot()?.store().delivered(consent_id, step, self.now_ms())?;
        written.map_err(PilotError::NotWritten)
    }

    /// Alamat chat pemilik produk. Pesannya hanya memuat ID bukti, dan PDF-nya dilampirkan peserta sendiri.
    pub fn owner_chat(&self, consent_id: &str) -> Result<String, PilotError> {
        let owner = self.pilot()?.config.owner.as_ref().ok_or(PilotError::NoOwner)?;
        Ok(chat_url(&owner.phone, consent_id))
    }

    /// Chat-nya dibuka, atau gagal dibuka. Terkirimnya pesan tidak pernah disimpulkan dari sini.
    pub fn chat_was_opened(&self, consent_id: &str, has_opened: bool) -> Result<(), PilotError> {
        let step = if has_opened { DeliveryStep::ChatOpened } else { DeliveryStep::ChatFailed };
        Ok(self.pilot()?.store().delivered(consent_id, step, self.now_ms())?)
    }

    // Lisensi

    /// Memeriksa lisensi, menyimpannya di vault, lalu membuka sesi dan ruang kerjanya.
    pub fn activate_license(&self, code: &str) -> Result<(), PilotError> {
        let pilot = self.pilot()?;
        let alone = pilot.alone();
        let license = pilot.read_license(code)?;
        let claims = license.claims();
        let wall_ms = self.sessions.wall_ms();
        if wall_ms < claims.issued_at_ms - CLOCK_TOLERANCE_MS {
            return Err(SessionError::from(Refusal::ClockRollback).into());
        }
        let ended = {
            let mut current = pilot.current();
            if !current.is_loaded {
                drop(current);
                pilot.load(self.now_ms());
                current = pilot.current();
            }
            if !current.is_loaded {
                return Err(AppError::from(StoreError::VaultUnavailable).into());
            }
            current.marker.ended.contains(&claims.id)
        };
        if ended {
            return Err(PilotError::AlreadyEnded);
        }
        license.check(wall_ms)?;

        let stored = pilot.vault.write(LICENSE, license.code().as_bytes()).is_ok()
            && pilot
                .vault
                .read(LICENSE)
                .is_ok_and(|read| read.is_some_and(|bytes| bytes.as_slice() == license.code().as_bytes()));
        let kept =
            if stored { pilot.store().activate(claims, wall_ms) } else { Err(StoreError::VaultUnavailable) };
        if let Err(error) = kept {
            pilot.current().must_erase = true;
            return Err(error.into());
        }
        let details = json!({ "license": claims.id, "evidence": claims.evidence_id });
        self.registry().record_pilot("pilot.license_activated", Outcome::Allowed, details, wall_ms)?;
        {
            let mut current = pilot.current();
            // Waktu terbit yang ditandatangani pemilik produk menggantikan jam yang dulu sempat salah.
            current.marker.seen_ms = wall_ms.max(claims.issued_at_ms);
            current.written = None;
            current.must_erase = false;
            current.license = Some(license.clone());
        }
        self.sessions.restart_clock();
        self.tend_alone(pilot);
        drop(alone);
        self.enter_office()?;
        Ok(())
    }

    /// Membuka ruang kerja uji coba, atau membuatnya bila belum ada. Menunggu selama aplikasinya terkunci.
    pub fn enter_office(&self) -> Result<Option<crate::OpenedWorkspace>, AppError> {
        if let Some(opened) = self.opened_if_unlocked()? {
            return Ok(Some(opened));
        }
        if self.sessions.authorize(cosmus_sso_client::Need::Local).is_err() {
            return Ok(None);
        }
        let known = self.workspaces()?.into_iter().find(|entry| entry.has_access);
        let id = match known {
            Some(entry) => entry.id,
            None => {
                let tenant = self.tenants()?.into_iter().next().ok_or(StoreError::TenantAccessLost)?;
                self.create_workspace(&tenant.id, "Kantor", &new_id())?
            }
        };
        Ok(Some(self.open_workspace(&id)?))
    }

    fn opened_if_unlocked(&self) -> Result<Option<crate::OpenedWorkspace>, AppError> {
        if self.sessions.authorize(cosmus_sso_client::Need::Local).is_ok() { self.opened() } else { Ok(None) }
    }

    /// Dipanggil tiap detik, termasuk setelah perangkat bangun dari tidur. Pemeriksaan yang masih berjalan di thread
    /// lain tidak ditunggu, supaya kunci otomatis tidak ikut tertahan.
    pub(crate) fn tend_license(&self) {
        let Some(pilot) = self.pilot.as_deref() else { return };
        let _alone = match pilot.tending.try_lock() {
            Ok(alone) => alone,
            Err(TryLockError::Poisoned(alone)) => alone.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        self.tend_alone(pilot);
    }

    fn tend_alone(&self, pilot: &Pilot) {
        let now_ms = self.now_ms();
        let must_load = {
            let current = pilot.current();
            !current.is_loaded && now_ms >= current.retry_at_ms
        };
        if must_load {
            pilot.load(now_ms);
        }
        if let Some(id) = pilot.lapsed(now_ms) {
            self.end_license(pilot, &id, "expired", now_ms);
        }
        pilot.settle(now_ms);
        // Sesinya bisa berakhir lebih dulu dari lisensinya, misalnya karena jam yang sempat mundur.
        let is_live = self.sessions.status().is_ok_and(|status| status.state.is_live());
        if !is_live && pilot.check(self.sessions.wall_ms(), now_ms).is_ok() {
            let entered = self.enter_with(pilot);
            if entered.is_err() {
                self.journal.failure(now_ms, "pilot.not_entered", "STORAGE_UNAVAILABLE");
            }
        }
    }

    fn enter_with(&self, pilot: &Pilot) -> Result<(), PilotError> {
        let id = pilot.current().license.as_ref().map(|license| license.claims().evidence_id.clone());
        let consent = pilot.store().evidence(&id.ok_or(PilotError::NotYet)?)?.consent;
        let Participant { id, name, organization } = &consent.participant;
        let place = organization.as_ref().map_or("Uji coba COSMUS", |organization| &organization.name);
        let tenant = Tenant {
            id: "pilot".into(),
            slug: "pilot".into(),
            name: place.to_owned(),
            is_admin: false,
            permissions: Vec::new(),
        };
        Ok(self.sessions.enter(&PilotAccount { participant_id: id, name, tenant })?)
    }

    /// Menutup akses lebih dulu, lalu membawa pekerjaan yang berjalan ke keadaan aman, dan terakhir menghapus
    /// lisensinya.
    fn end_license(&self, pilot: &Pilot, id: &str, reason: &str, now_ms: i64) {
        pilot.drop_license(id);
        {
            let mut open = self.open();
            if let Some(current) = open.as_mut() {
                // Melepas `Running` menghentikan pekerjanya, dan hasil yang datang terlambat tidak lagi punya tujuan.
                current.running.clear();
                if current.workspace.wind_down(current.epoch, now_ms).is_err() {
                    // Yang tertinggal ditandai terputus saat ruang kerjanya dibuka lagi.
                    self.journal.failure(now_ms, "pilot.wind_down", "STORAGE_UNAVAILABLE");
                }
            }
            *open = None;
        }
        let closed = self.sessions.end_entitled("license_ended").is_ok();
        let noted = pilot.store().end_license(id, reason, now_ms).is_ok();
        let details = json!({ "license": id, "reason": reason });
        let recorded =
            self.registry().record_pilot("pilot.license_ended", Outcome::Denied, details, now_ms).is_ok();
        if closed && noted && recorded {
            self.journal.note(now_ms, "pilot.license_ended");
        } else {
            self.journal.failure(now_ms, "pilot.license_ended", "STORAGE_UNAVAILABLE");
        }
    }

    /// Mencoba lagi vault yang tadi menolak, tanpa menunggu jadwalnya.
    pub fn retry_license(&self) {
        if let Some(pilot) = self.pilot.as_deref() {
            let _alone = pilot.alone();
            pilot.current().retry_at_ms = 0;
            self.tend_alone(pilot);
        }
    }

    /// Lisensinya berlaku, jadi yang mungkin masih menahan hanya kunci aplikasi.
    pub fn is_licensed(&self) -> bool {
        self.sessions
            .status()
            .is_ok_and(|status| matches!(status.state, SessionState::Online | SessionState::OfflineGrace))
    }
}

fn write_whole(destination: &Path, content: &[u8]) -> std::io::Result<()> {
    let part = destination.with_added_extension("sebagian");
    let write = || {
        let mut file = std::fs::File::create(&part)?;
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&part, destination)?;
        if std::fs::read(destination)? == content {
            Ok(())
        } else {
            Err(std::io::ErrorKind::InvalidData.into())
        }
    };
    let written = write();
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}
