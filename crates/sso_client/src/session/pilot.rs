//! Sesi uji coba tanpa SSO. Hanya ada di build dengan fitur `pilot`, lihat `docs/12-pilot-macos.md`.
//!
//! Lisensi menggantikan jawaban ESAS, bukan pemeriksaan sesinya. Semua pekerjaan tetap lewat
//! [`Sessions::authorize`], dan lisensi yang tidak sah menolaknya seketika.

use std::sync::Arc;

use cosmus_domain::{RefreshState, SessionState, Tenant, new_id, principal_id};
use cosmus_storage_sqlite::SignIn;

use super::{Decision, Refusal, SessionError, Sessions};
use crate::{clock::Moment, lock::LockReason};

/// Bukan alamat yang bisa dihubungi. `.invalid` tidak pernah punya server.
pub const PILOT_ISSUER: &str = "https://pilot.cosmus.invalid";

/// Lisensi yang sedang berlaku di perangkat ini.
pub trait Entitlement: Send + Sync {
    /// Dipanggil setiap kali izin diperiksa, jadi hanya membaca memori. `wall_ms` bisa mundur, `now_ms` tidak.
    fn check(&self, wall_ms: i64, now_ms: i64) -> Result<(), Refusal>;
}

pub struct PilotAccount<'a> {
    /// ID peserta, yang tidak berubah selama uji coba.
    pub participant_id: &'a str,
    pub name: &'a str,
    /// Satu-satunya organisasi dalam uji coba.
    pub tenant: Tenant,
}

impl Sessions {
    pub fn entitle(&mut self, entitlement: Arc<dyn Entitlement>) {
        self.entitlement = Some(entitlement);
    }

    /// Jam dinding apa adanya, yang bisa mundur.
    pub fn wall_ms(&self) -> i64 {
        self.now().wall_ms
    }

    /// Memakai jam dinding sekarang sebagai acuan baru, setelah lisensi baru membenarkannya.
    pub fn restart_clock(&self) {
        self.live().timeline.restart();
    }

    /// Menutup sesi yang lisensinya berakhir. Otomasi ikut berhenti dan semua persetujuan lama hangus.
    pub fn end_entitled(&self, reason: &'static str) -> Result<(), SessionError> {
        match self.stored()?.filter(|session| session.state.is_live()) {
            Some(session) => self.close(&session.id, SessionState::Expired, reason),
            None => Ok(()),
        }
    }

    /// Memulai sesi dari lisensi yang berlaku. Data peserta yang sudah pernah dipakai di sini tetap terkunci sampai
    /// orangnya membuktikan diri, seperti pada login SSO.
    pub fn enter(&self, account: &PilotAccount<'_>) -> Result<(), SessionError> {
        let at = self.now();
        let entitlement = self.entitlement.as_ref().ok_or(Refusal::SignedOut)?;
        entitlement.check(at.wall_ms, at.now_ms)?;
        let session_id = new_id();
        let is_known = {
            let registry = self.registry();
            let is_known = registry.knows_account(&principal_id(PILOT_ISSUER, account.participant_id));
            registry.sign_in(&SignIn {
                session_id: &session_id,
                refresh_ref: "pilot",
                issuer: PILOT_ISSUER,
                subject: account.participant_id,
                name: Some(account.name),
                email: None,
                tenants: std::slice::from_ref(&account.tenant),
                auth_time_s: at.now_ms / 1000,
                now_ms: at.now_ms,
            })?;
            // Tidak ada token yang perlu disimpan atau dicabut.
            registry.set_refresh(&session_id, RefreshState::None)?;
            registry.stop_automation("session_replaced", at.now_ms)?;
            is_known
        };
        let mut live = self.live();
        live.session_id = session_id;
        live.access_token = None;
        live.confirmed_at_ms = Some(at.now_ms);
        live.last_asked_ms = Some(at.now_ms);
        if is_known {
            live.lock.lock(LockReason::Started);
        } else {
            live.lock.open();
        }
        Ok(())
    }

    /// Alasan lisensinya menolak sekarang. `None` bila lisensinya berlaku, atau sesi ini bukan sesi uji coba.
    pub(super) fn unentitled(&self, at: Moment) -> Option<(Refusal, &'static str)> {
        let refusal = self.entitlement.as_ref()?.check(at.wall_ms, at.now_ms).err()?;
        let reason = if refusal == Refusal::ClockRollback { "clock_rollback" } else { "license_ended" };
        Some((refusal, reason))
    }

    /// Lisensi yang berlaku sudah diperiksa sebelum ini, jadi yang tersisa hanya membenarkan organisasinya.
    pub(super) fn entitled(&self, principal_id: &str) -> Result<Option<Decision>, SessionError> {
        if self.entitlement.is_none() {
            return Ok(None);
        }
        Ok(Some(Decision::Granted(self.registry().tenants_of(principal_id)?)))
    }
}
