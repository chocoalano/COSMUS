//! Keadaan sesi: verifikasi, refresh tunggal, masa tenggang, dan penutupan. Aturannya ada di
//! `docs/08-sso-integration.md`.

#[cfg(feature = "pilot")]
mod pilot;

use std::{
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use cosmus_domain::{FRESH_MS, Lapse, RefreshState, SessionState, Tenant, new_id};
use cosmus_presence::{Act, PROOF_LIFE, Proof, Purpose as Presence};
use cosmus_secure_store::Vault;
use cosmus_storage_sqlite::{DeviceSettings, Principal, Registry, SignIn, StoreError, StoredSession};
use secrecy::{ExposeSecret, SecretString};

use crate::{
    Access, Denial, LoginAttempt, LoginError, Purpose, Renewal, SsoClient,
    clock::{Clock, Moment, Timeline},
    lock::{AppLock, LockReason, Pin, PinError, is_valid_pin},
};

#[cfg(feature = "pilot")]
pub use pilot::{Entitlement, PILOT_ISSUER, PilotAccount};

/// Jarak terdekat antara dua verifikasi yang berhasil.
const VERIFY_GAP_MS: i64 = 10_000;
const VERIFY_EVERY_MS: i64 = 60_000;
/// Saat ESAS belum menjawab. Jaringan yang kembali diketahui paling lama selama ini.
const VERIFY_AGAIN_MS: i64 = 15_000;

/// Alasan sebuah command ditolak karena sesinya. Kodenya ada di `docs/04-api-contract.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("belum masuk")]
    SignedOut,
    #[error("masa offline habis, masuk ulang diperlukan")]
    Expired,
    #[error("ESAS mencabut sesi ini")]
    Revoked,
    #[error("jam perangkat mundur, verifikasi online diperlukan")]
    ClockRollback,
    #[error("aplikasi terkunci")]
    Locked,
    #[error("tindakan ini memerlukan verifikasi online terbaru")]
    NotFresh,
    #[error("keadaan sesi tidak bisa dibaca")]
    Unreadable,
}

impl Refusal {
    pub const fn code(self) -> &'static str {
        match self {
            Self::SignedOut => "UNAUTHENTICATED",
            Self::Expired => "SESSION_EXPIRED",
            Self::Revoked => "SESSION_REVOKED",
            Self::ClockRollback => "CLOCK_ROLLBACK",
            Self::Locked => "APP_LOCKED",
            Self::NotFresh => "ONLINE_VERIFICATION_REQUIRED",
            Self::Unreadable => "STORAGE_UNAVAILABLE",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error(transparent)]
    Login(#[from] LoginError),
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error("vault OS tidak tersedia atau terkunci")]
    VaultUnavailable,
    #[error("bukti kehadiran tidak berlaku untuk tindakan ini")]
    ProofRefused,
    #[error(transparent)]
    Store(StoreError),
}

impl From<StoreError> for SessionError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::VaultUnavailable => Self::VaultUnavailable,
            error => Self::Store(error),
        }
    }
}

/// Syarat keadaan sesi menurut tabel "Yang boleh dilakukan per keadaan".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// Pekerjaan di perangkat ini yang sudah diminta sebelumnya. Seperti [`Self::Local`], dan berlaku juga di balik
    /// layar yang terkunci. Tidak pernah dipakai untuk permintaan baru, cloud, atau aplikasi lain, kecuali membaca
    /// aplikasi yang boleh langsung dibaca atas perintah dari chat yang mengelola tim.
    Away,
    /// Pekerjaan lokal. Berlaku juga selama masa tenggang offline.
    Local,
    /// ESAS membenarkan sesi ini paling lama 90 detik lalu.
    Fresh,
    /// Seperti [`Self::Fresh`], dan berlaku juga di balik layar yang terkunci. Hanya untuk pengiriman ke cloud yang
    /// dijawab orangnya lewat tombol di chat yang mengelola tim, selama komputernya sendiri terbuka.
    FreshAway,
}

/// Bukti bahwa sesi baru saja diperiksa. Hanya dibuat oleh [`Sessions::authorize`], dan dipakai untuk satu command.
#[derive(Debug)]
pub struct VerifiedSession {
    session_id: String,
    principal: Principal,
    now_ms: i64,
}

impl VerifiedSession {
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn principal(&self) -> &Principal {
        &self.principal
    }

    pub fn now_ms(&self) -> i64 {
        self.now_ms
    }
}

/// Orang yang sama baru saja login ulang di ESAS untuk satu tujuan. Hanya dibuat
/// [`Sessions::confirm_with_login`].
#[derive(Debug)]
pub struct Reauthenticated {
    act: Act,
    since: Instant,
}

/// Bukti kehadiran untuk satu tindakan, dari OS atau dari login ulang. Penerimanya mengambil kepemilikan, sehingga
/// satu bukti hanya dipakai satu kali.
#[derive(Debug)]
pub enum Confirmation {
    Os(Proof),
    Login(Reauthenticated),
}

impl Confirmation {
    pub fn is_for(&self, act: impl Into<Act>) -> bool {
        match self {
            Self::Os(proof) => proof.is_for(act),
            Self::Login(login) => login.act.covers(&act.into()) && login.since.elapsed() <= PROOF_LIFE,
        }
    }

    /// Lamanya sejak orang itu membuktikan diri.
    pub fn age(&self) -> Duration {
        match self {
            Self::Os(proof) => proof.age(),
            Self::Login(login) => login.since.elapsed(),
        }
    }

    /// Nilai kolom `method` di audit.
    pub const fn method(&self) -> &'static str {
        match self {
            Self::Os(_) => "os_local_auth",
            Self::Login(_) => "sso_reauth",
        }
    }
}

/// Keadaan untuk ditampilkan. Bukan izin untuk apa pun.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub state: SessionState,
    pub reason: Option<String>,
    pub session_id: Option<String>,
    pub account: Option<Principal>,
    /// Sisa masa tenggang, selama sesi masih hidup.
    pub grace_left_ms: Option<i64>,
    /// Refresh token sudah tidak ada. Sesi masih bisa dipakai offline, tetapi tidak bisa diverifikasi lagi.
    pub needs_sign_in: bool,
    pub lock: Option<LockReason>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Revocation {
    Done,
    /// Token dicabut di ESAS saat perangkat online lagi.
    Queued,
}

/// Bagian sesi yang hanya ada di memori.
struct Live {
    timeline: Timeline,
    lock: AppLock,
    session_id: String,
    access_token: Option<SecretString>,
    /// Kapan proses ini bertanya kepada ESAS untuk jawaban sah yang terakhir.
    confirmed_at_ms: Option<i64>,
    last_asked_ms: Option<i64>,
    /// Jam monotonik. Sebelum ini ESAS meminta tidak dihubungi.
    not_before_ms: i64,
    /// Sesi yang ditutup di proses ini. Tetap berlaku walaupun penulisan ke disk gagal.
    barred: Option<(String, SessionState, &'static str)>,
}

struct Standing {
    session: Option<StoredSession>,
    state: SessionState,
    reason: Option<String>,
    refusal: Option<Refusal>,
    lock: Option<LockReason>,
    at: Moment,
}

enum Decision {
    Granted(Vec<Tenant>),
    Closed(&'static str),
    None { retry_after_ms: i64 },
}

pub struct Sessions {
    sso: SsoClient,
    registry: Arc<Mutex<Registry>>,
    vault: Arc<dyn Vault + Send + Sync>,
    live: Mutex<Live>,
    /// Satu verifikasi pada satu waktu. ESAS menganggap refresh token yang dikirim dua kali sebagai kebocoran.
    flight: tokio::sync::Mutex<()>,
    rounds: AtomicU64,
    pin: Mutex<()>,
    #[cfg(feature = "pilot")]
    entitlement: Option<Arc<dyn Entitlement>>,
}

impl Sessions {
    /// Melanjutkan sesi tersimpan, dalam keadaan terkunci dan belum segar.
    pub fn start(
        sso: SsoClient,
        registry: Arc<Mutex<Registry>>,
        vault: Arc<dyn Vault + Send + Sync>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, SessionError> {
        let mut timeline = Timeline::new(clock);
        let settings = registry.lock().unwrap_or_else(PoisonError::into_inner).device_settings()?;
        let lock = AppLock::new(timeline.now(), settings.lock_after_minutes);
        let live = Live {
            timeline,
            lock,
            session_id: String::new(),
            access_token: None,
            confirmed_at_ms: None,
            last_asked_ms: None,
            not_before_ms: i64::MIN,
            barred: None,
        };
        let sessions = Self {
            sso,
            registry,
            vault,
            live: Mutex::new(live),
            flight: tokio::sync::Mutex::default(),
            rounds: AtomicU64::new(0),
            pin: Mutex::new(()),
            #[cfg(feature = "pilot")]
            entitlement: None,
        };
        let now_ms = sessions.now_ms();
        {
            // Registry yang lebih lama bisa menyebut sesi yang sudah ditutup, jadi tidak pernah dilanjutkan.
            let registry = sessions.registry();
            if !registry.is_continuous() {
                registry.accept_older(now_ms)?;
            }
        }
        let current = sessions.registry().current_session()?;
        if let Some(session) = current.filter(|session| session.refresh == RefreshState::InFlight) {
            let lost = sessions.lose_token(&session.id);
            unless_out_of_room(lost)?;
        }
        // Persetujuan dari sebelum aplikasi dimulai ulang tidak berlaku lagi. Penghentian yang belum tertulis karena
        // disk penuh tetap berlaku di memori, jadi aplikasinya boleh dibuka untuk dibaca.
        unless_out_of_room(sessions.stop_automation("app_started"))?;
        let anchored = sessions.registry().anchor(&*sessions.vault, now_ms);
        unless_out_of_room(anchored.map_err(SessionError::from))?;
        Ok(sessions)
    }

    pub fn sso(&self) -> &SsoClient {
        &self.sso
    }

    // Masuk dan keluar

    /// Menunggu browser, lalu menyimpan sesi baru. Token masuk vault sebelum registry menyebutnya.
    pub async fn finish_sign_in(&self, attempt: LoginAttempt) -> Result<(), SessionError> {
        let login = self.sso.complete(attempt).await?;
        let session_id = new_id();
        let name = token_name(&session_id);
        let now_ms = self.now().now_ms;
        let account = cosmus_domain::principal_id(&login.issuer, &login.subject);
        let is_known = self.registry().knows_account(&account);

        let stored = match self.vault.write(&name, login.refresh_token.expose_secret().as_bytes()) {
            Err(_) => Err(SessionError::VaultUnavailable),
            Ok(()) => self.store_sign_in(&login, &session_id, &name, now_ms),
        };
        if let Err(error) = stored {
            let _ = self.vault.delete(&name);
            let _ = self.sso.revoke(&login.refresh_token).await;
            return Err(error);
        }
        {
            let mut live = self.live();
            live.session_id = session_id;
            live.access_token = Some(login.access_token);
            live.confirmed_at_ms = Some(now_ms);
            live.last_asked_ms = Some(now_ms);
            live.not_before_ms = i64::MIN;
            // Browser yang masih masuk ke ESAS tidak membuktikan siapa yang ada di depan perangkat. Data akun yang
            // sudah pernah dipakai di sini tetap terkunci sampai orangnya membuktikan diri.
            if login.is_new_login || !is_known {
                live.lock.open();
            } else {
                live.lock.lock(LockReason::SilentSignIn);
            }
        }
        if login.is_new_login {
            let _ = Pin::of(&*self.vault, &account).reset_attempts();
        }
        self.flush_revocations().await;
        Ok(())
    }

    fn store_sign_in(
        &self,
        login: &crate::SignedIn,
        session_id: &str,
        refresh_ref: &str,
        now_ms: i64,
    ) -> Result<(), SessionError> {
        let registry = self.registry();
        let old = registry.current_session()?.filter(|old| old.state.is_live());
        registry.sign_in(&SignIn {
            session_id,
            refresh_ref,
            issuer: &login.issuer,
            subject: &login.subject,
            name: login.name.as_deref(),
            email: login.email.as_deref(),
            tenants: &login.tenants,
            auth_time_s: login.auth_time_s.unwrap_or(now_ms / 1000),
            now_ms,
        })?;
        if let Some(old) = old {
            registry.stop_automation("session_replaced", now_ms)?;
            if old.refresh != RefreshState::Ready {
                let _ = self.vault.delete(&token_name(&old.id));
            }
        }
        Ok(())
    }

    /// Menutup sesi di perangkat ini sekarang juga, lalu mencabut tokennya bila ESAS bisa dihubungi.
    pub async fn sign_out(&self) -> Result<Revocation, SessionError> {
        if let Some(session) = self.stored()?.filter(|session| session.state.is_live()) {
            self.close(&session.id, SessionState::SignedOut, "user")?;
        }
        self.flush_revocations().await;
        let left = self.registry().pending_revocations()?;
        Ok(if left.is_empty() { Revocation::Done } else { Revocation::Queued })
    }

    // Verifikasi

    /// Menanyakan ESAS apakah sesi ini masih sah. Pemanggil yang datang bersamaan menunggu jawaban yang sama.
    pub async fn verify(&self) -> Result<Status, SessionError> {
        let round = self.rounds.load(Ordering::Acquire);
        let _flight = self.flight.lock().await;
        if self.rounds.load(Ordering::Acquire) == round {
            let checked = self.check().await;
            self.rounds.fetch_add(1, Ordering::Release);
            checked?;
            self.flush_revocations().await;
        }
        self.status()
    }

    /// Apakah jadwal verifikasi berikutnya sudah tiba. Waktu tidur ikut dihitung, jadi perangkat yang baru bangun
    /// langsung memeriksa.
    pub fn is_verification_due(&self) -> bool {
        let now_ms = self.now().now_ms;
        let live = self.live();
        let is_fresh = live.confirmed_at_ms.is_some_and(|asked| now_ms - asked <= FRESH_MS);
        let every = if is_fresh { VERIFY_EVERY_MS } else { VERIFY_AGAIN_MS };
        live.last_asked_ms.is_none_or(|asked| now_ms - asked >= every)
    }

    async fn check(&self) -> Result<(), SessionError> {
        // Masa berlaku jawaban dihitung sejak bertanya, bukan sejak dijawab.
        let asked = self.now();
        self.live().last_asked_ms = Some(asked.now_ms);
        let Some(mut session) = self.stored()?.filter(|session| session.state.is_live()) else {
            return Ok(());
        };
        #[cfg(feature = "pilot")]
        if let Some((_, reason)) = self.unentitled(asked) {
            return self.close(&session.id, SessionState::Expired, reason);
        }
        let lapse = session.verification.lapse(asked.wall_ms, asked.now_ms);
        if lapse == Some(Lapse::Grace) {
            return self.close(&session.id, SessionState::Expired, "grace_ended");
        }
        if session.refresh == RefreshState::InFlight {
            self.lose_token(&session.id)?;
            session.refresh = RefreshState::Lost;
        }
        let (recent, throttled) = {
            let live = self.live();
            let confirmed = live.confirmed_at_ms.filter(|_| live.session_id == session.id);
            (
                confirmed.is_some_and(|at| asked.now_ms - at < VERIFY_GAP_MS),
                asked.monotonic_ms < live.not_before_ms,
            )
        };
        if recent && lapse.is_none() {
            return Ok(());
        }
        let decision =
            if throttled { Decision::None { retry_after_ms: 0 } } else { self.ask(&session).await? };
        match decision {
            Decision::Granted(tenants) => {
                let confirmed_at_ms = {
                    let mut live = self.live();
                    if lapse.is_some() {
                        live.timeline.restart();
                        let now_ms = live.timeline.now().now_ms;
                        live.last_asked_ms = Some(now_ms);
                        now_ms
                    } else {
                        asked.now_ms
                    }
                };
                match self.registry().verified(&session.id, &tenants, confirmed_at_ms) {
                    // Pengguna keluar atau berganti akun saat jawaban ini dalam perjalanan.
                    Err(StoreError::SessionClosed) => return Ok(()),
                    result => result?,
                }
                let mut live = self.live();
                live.session_id = session.id;
                live.confirmed_at_ms = Some(confirmed_at_ms);
                Ok(())
            }
            Decision::Closed(reason) => self.close(&session.id, SessionState::Revoked, reason),
            Decision::None { retry_after_ms } => {
                if retry_after_ms > 0 {
                    self.live().not_before_ms = asked.monotonic_ms + retry_after_ms;
                }
                if lapse.is_some() {
                    return self.close(&session.id, SessionState::Expired, "clock_rollback");
                }
                match self.registry().unverified(&session.id, asked.now_ms) {
                    Err(StoreError::SessionClosed) => Ok(()),
                    result => Ok(result?),
                }
            }
        }
    }

    async fn ask(&self, session: &StoredSession) -> Result<Decision, SessionError> {
        #[cfg(feature = "pilot")]
        if let Some(decision) = self.entitled(&session.principal.id)? {
            return Ok(decision);
        }
        let subject = &session.principal.subject;
        // Permintaan ini juga membuktikan ESAS hidup, sebelum token sekali pakai dipertaruhkan.
        let access = {
            let live = self.live();
            live.access_token.clone().filter(|_| live.session_id == session.id)
        };
        match self.sso.check_access(access.as_ref(), subject).await {
            Access::Rejected => {}
            answer => return Ok(decide(answer)),
        }
        match self.renew(session).await? {
            Ok(access) => Ok(decide(self.sso.check_access(Some(&access), subject).await)),
            Err(decision) => Ok(decision),
        }
    }

    /// Menukar refresh token. `in_flight` tertulis sebelum token dikirim, dan token baru tersimpan sebelum dipakai.
    async fn renew(&self, session: &StoredSession) -> Result<Result<SecretString, Decision>, SessionError> {
        let undecided = Decision::None { retry_after_ms: 0 };
        if session.refresh != RefreshState::Ready {
            return Ok(Err(undecided));
        }
        let name = token_name(&session.id);
        let Ok(stored) = self.vault.read(&name) else { return Ok(Err(undecided)) };
        let token = stored.and_then(|bytes| Some(SecretString::from(str::from_utf8(&bytes).ok()?)));
        let Some(token) = token else {
            self.lose_token(&session.id)?;
            return Ok(Err(undecided));
        };
        match self.registry().set_refresh(&session.id, RefreshState::InFlight) {
            Err(StoreError::SessionClosed) => return Ok(Err(undecided)),
            result => result?,
        }
        match self.sso.renew(&token).await {
            Renewal::Renewed { access_token, refresh_token } => {
                let kept = self.vault.write(&name, refresh_token.expose_secret().as_bytes()).is_ok()
                    && self.registry().set_refresh(&session.id, RefreshState::Ready).is_ok();
                if !kept {
                    // Vault menolak, atau sesi ditutup selagi menunggu. Token baru tidak boleh tertinggal.
                    let _ = self.sso.revoke(&refresh_token).await;
                    self.lose_token(&session.id)?;
                    return Ok(Err(undecided));
                }
                let mut live = self.live();
                live.session_id.clone_from(&session.id);
                live.access_token = Some(access_token.clone());
                Ok(Ok(access_token))
            }
            Renewal::NotUsed { retry_after } => {
                match self.registry().set_refresh(&session.id, RefreshState::Ready) {
                    Err(StoreError::SessionClosed) => {}
                    result => result?,
                }
                Ok(Err(Decision::None { retry_after_ms: millis(retry_after) }))
            }
            Renewal::Denied(Denial::Grant) => Ok(Err(Decision::Closed("grant_refused"))),
            Renewal::Denied(Denial::Client) => Ok(Err(Decision::Closed("client_disabled"))),
            Renewal::Unknown => {
                self.lose_token(&session.id)?;
                Ok(Err(undecided))
            }
        }
    }

    /// Membuang token yang mungkin sudah terpakai. Sesi yang masih hidup tetap bisa dipakai offline.
    fn lose_token(&self, session_id: &str) -> Result<(), SessionError> {
        let marked = self.registry().set_refresh(session_id, RefreshState::Lost);
        let _ = self.vault.delete(&token_name(session_id));
        match marked {
            Err(StoreError::SessionClosed) => Ok(()),
            result => Ok(result?),
        }
    }

    /// Mencabut token sesi yang sudah ditutup. Yang gagal dicoba lagi pada verifikasi berikutnya.
    async fn flush_revocations(&self) {
        let Ok(pending) = self.registry().pending_revocations() else { return };
        for (session_id, name) in pending {
            let Ok(stored) = self.vault.read(&name) else { return };
            let token = stored.and_then(|bytes| Some(SecretString::from(str::from_utf8(&bytes).ok()?)));
            if let Some(token) = token {
                // `Refused` berarti ESAS menjawab dan tidak mengenal client ini lagi.
                match self.sso.revoke(&token).await {
                    Ok(()) | Err(LoginError::Refused) => {}
                    Err(_) => return,
                }
            }
            if self.vault.delete(&name).is_ok() {
                let _ = self.registry().forget_refresh(&session_id);
            }
        }
    }

    /// Urutannya mengikuti "Saat sesi ditutup". Setiap langkah dijalankan walaupun langkah sebelumnya gagal.
    fn close(&self, session_id: &str, state: SessionState, reason: &'static str) -> Result<(), SessionError> {
        let now_ms = self.now().now_ms;
        {
            let mut live = self.live();
            live.barred = Some((session_id.to_owned(), state, reason));
            live.access_token = None;
            live.confirmed_at_ms = None;
        }
        let registry = self.registry();
        let stopped = registry.stop_automation(reason, now_ms);
        let closed = match registry.close_session(session_id, state, reason, now_ms) {
            Err(StoreError::SessionClosed) => Ok(()),
            result => result,
        };
        let pending = registry.pending_revocations().unwrap_or_default();
        drop(registry);
        if !pending.iter().any(|(id, _)| id == session_id) {
            let _ = self.vault.delete(&token_name(session_id));
        }
        stopped?;
        Ok(closed?)
    }

    // Izin dan keadaan

    /// Satu-satunya jalan untuk memperoleh [`VerifiedSession`].
    pub fn authorize(&self, need: Need) -> Result<VerifiedSession, Refusal> {
        let standing = self.standing().map_err(|_| Refusal::Unreadable)?;
        if let Some(refusal) = standing.refusal {
            return Err(refusal);
        }
        if !matches!(need, Need::Away | Need::FreshAway) && standing.lock.is_some() {
            return Err(Refusal::Locked);
        }
        if matches!(need, Need::Fresh | Need::FreshAway) && standing.state != SessionState::Online {
            return Err(Refusal::NotFresh);
        }
        let session = standing.session.ok_or(Refusal::SignedOut)?;
        Ok(VerifiedSession {
            session_id: session.id,
            principal: session.principal,
            now_ms: standing.at.now_ms,
        })
    }

    pub fn status(&self) -> Result<Status, SessionError> {
        let standing = self.standing()?;
        let is_live = standing.state.is_live();
        let session = standing.session.as_ref();
        Ok(Status {
            state: standing.state,
            session_id: session.map(|session| session.id.clone()),
            account: session.map(|session| session.principal.clone()),
            grace_left_ms: session
                .filter(|_| is_live)
                .map(|session| session.verification.grace_expires_at_ms - standing.at.now_ms),
            needs_sign_in: is_live
                && self.needs_esas()
                && session.is_some_and(|s| matches!(s.refresh, RefreshState::Lost | RefreshState::None)),
            lock: standing.lock,
            reason: standing.reason,
        })
    }

    /// Sesi uji coba tidak punya token ESAS untuk diperbarui.
    fn needs_esas(&self) -> bool {
        #[cfg(feature = "pilot")]
        return self.entitlement.is_none();
        #[cfg(not(feature = "pilot"))]
        true
    }

    fn standing(&self) -> Result<Standing, StoreError> {
        let at = self.now();
        let session = self.registry().current_session()?;
        let live = self.live();
        let (state, reason, refusal) = match &session {
            None => (SessionState::SignedOut, None, Some(Refusal::SignedOut)),
            Some(stored) if !stored.state.is_live() => {
                (stored.state, stored.reason.clone(), refusal_of(stored.state))
            }
            Some(stored) => match (&live.barred, stored.verification.lapse(at.wall_ms, at.now_ms)) {
                (Some((id, state, reason)), _) if *id == stored.id => {
                    (*state, Some((*reason).to_owned()), refusal_of(*state))
                }
                (_, Some(Lapse::Grace)) => {
                    (SessionState::Expired, Some("grace_ended".into()), Some(Refusal::Expired))
                }
                (_, Some(Lapse::ClockRollback)) => {
                    (SessionState::Expired, Some("clock_rollback".into()), Some(Refusal::ClockRollback))
                }
                (_, None) => {
                    let confirmed = live.confirmed_at_ms.filter(|_| live.session_id == stored.id);
                    let is_fresh = confirmed.is_some_and(|asked| at.now_ms - asked <= FRESH_MS);
                    (if is_fresh { SessionState::Online } else { SessionState::OfflineGrace }, None, None)
                }
            },
        };
        // Diperiksa setiap kali, sehingga lisensi yang habis menolak pekerjaan sebelum sesinya sempat ditutup.
        #[cfg(feature = "pilot")]
        let (state, reason, refusal) = match self.unentitled(at).filter(|_| refusal.is_none()) {
            Some((refusal, reason)) => (SessionState::Expired, Some(reason.to_owned()), Some(refusal)),
            None => (state, reason, refusal),
        };
        let lock = live.lock.reason().filter(|_| state.is_live());
        Ok(Standing { session, state, reason, refusal, lock, at })
    }

    // Kunci aplikasi

    /// Dipanggil tiap beberapa detik oleh aplikasi.
    pub fn tick(&self, os_locked: bool) {
        self.now();
        if os_locked {
            self.lock_for(LockReason::OsLocked);
        }
    }

    /// Menyimpan pengaturan perangkat. Waktu kunci yang baru langsung berlaku.
    pub fn change_settings(&self, settings: &DeviceSettings) -> Result<(), SessionError> {
        let session = self.authorize(Need::Local)?;
        self.registry().save_device_settings(
            &session.principal.id,
            &session.session_id,
            settings,
            session.now_ms,
        )?;
        self.live().lock.lock_after(settings.lock_after_minutes);
        Ok(())
    }

    pub fn input(&self) {
        self.now();
        self.live().lock.input();
    }

    /// Lama sejak input terakhir di perangkat ini, di aplikasi mana pun. Tidak pernah membuka kunci.
    pub fn used_elsewhere(&self, idle: Duration) {
        let mut live = self.live();
        let at = live.timeline.now();
        live.lock.used(at, millis(Some(idle)));
    }

    pub fn lock(&self) {
        self.lock_for(LockReason::Manual);
    }

    fn lock_for(&self, reason: LockReason) {
        let locked = self.live().lock.lock(reason);
        if locked {
            self.stop_automation_for_lock();
        }
    }

    fn stop_automation_for_lock(&self) {
        let now_ms = self.live().timeline.now().now_ms;
        // Kunci di memori sudah berlaku. Otomasi juga memeriksanya, jadi kegagalan menulis tidak membuka apa pun.
        let _ = self.registry().stop_automation("app_locked", now_ms);
    }

    pub fn unlock(&self, proof: Proof) -> Result<(), SessionError> {
        if !proof.is_for(Presence::UnlockApp) {
            return Err(SessionError::ProofRefused);
        }
        self.open_lock()?;
        Ok(())
    }

    fn open_lock(&self) -> Result<(), Refusal> {
        let standing = self.standing().map_err(|_| Refusal::Unreadable)?;
        if let Some(refusal) = standing.refusal {
            return Err(refusal);
        }
        self.live().lock.open();
        Ok(())
    }

    /// Bukti kehadiran lewat browser, untuk perangkat tanpa verifikasi OS. Hanya berlaku untuk `proves`.
    pub async fn begin_relogin(&self, proves: impl Into<Act>) -> Result<LoginAttempt, SessionError> {
        let standing = self.standing()?;
        if let Some(refusal) = standing.refusal {
            return Err(refusal.into());
        }
        let subject = standing.session.ok_or(Refusal::SignedOut)?.principal.subject;
        Ok(self.sso.begin(Purpose::Reauthenticate { subject, proves: proves.into() }).await?)
    }

    pub async fn unlock_with_login(&self, attempt: LoginAttempt) -> Result<(), SessionError> {
        self.relogin(attempt, &Presence::UnlockApp.into()).await?;
        self.open_lock()?;
        Ok(())
    }

    /// Login ulang sebagai bukti kehadiran untuk tindakan selain membuka kunci dan PIN.
    pub async fn confirm_with_login(
        &self,
        attempt: LoginAttempt,
        act: impl Into<Act>,
    ) -> Result<Confirmation, SessionError> {
        let act = act.into();
        self.relogin(attempt, &act).await?;
        Ok(Confirmation::Login(Reauthenticated { act, since: Instant::now() }))
    }

    /// Memastikan orang yang sama masuk lagi. Sesi utama tidak berubah dan token barunya dicabut.
    async fn relogin(&self, attempt: LoginAttempt, needed: &Act) -> Result<(), SessionError> {
        if !matches!(&attempt.purpose, Purpose::Reauthenticate { proves, .. } if proves.covers(needed)) {
            return Err(SessionError::ProofRefused);
        }
        let login = self.sso.complete(attempt).await?;
        let _ = self.sso.revoke(&login.refresh_token).await;
        let current = self.stored()?.ok_or(Refusal::SignedOut)?;
        if (login.issuer, login.subject) != (current.principal.issuer, current.principal.subject) {
            return Err(LoginError::AccountMismatch.into());
        }
        Ok(())
    }

    pub fn set_pin(&self, pin: &SecretString, proof: Proof) -> Result<(), PinError> {
        if !is_valid_pin(pin) {
            return Err(PinError::Invalid);
        }
        if !proof.is_for(Presence::SetLockPin) {
            return Err(PinError::ProofRefused);
        }
        self.store_pin(pin)
    }

    pub async fn set_pin_with_login(
        &self,
        pin: &SecretString,
        attempt: LoginAttempt,
    ) -> Result<(), PinError> {
        if !is_valid_pin(pin) {
            return Err(PinError::Invalid);
        }
        self.relogin(attempt, &Presence::SetLockPin.into()).await.map_err(|error| match error {
            SessionError::Refused(refusal) => PinError::Session(refusal),
            _ => PinError::ProofRefused,
        })?;
        self.store_pin(pin)
    }

    fn store_pin(&self, pin: &SecretString) -> Result<(), PinError> {
        let session = self.authorize(Need::Fresh)?;
        let _one = self.pin.lock().unwrap_or_else(PoisonError::into_inner);
        Pin::of(&*self.vault, &session.principal.id).set(pin)
    }

    /// Hanya membuka kunci. PIN tidak pernah menghasilkan [`Proof`].
    pub fn unlock_with_pin(&self, pin: &SecretString) -> Result<(), PinError> {
        let _one = self.pin.lock().unwrap_or_else(PoisonError::into_inner);
        let account = self.live_account()?;
        Pin::of(&*self.vault, &account).check(pin)?;
        Ok(self.open_lock()?)
    }

    /// `None` bila akun ini belum punya PIN di perangkat ini.
    pub fn pin_attempts_left(&self) -> Option<u8> {
        let account = self.live_account().ok()?;
        Pin::of(&*self.vault, &account).attempts_left().ok()?
    }

    fn live_account(&self) -> Result<String, Refusal> {
        let standing = self.standing().map_err(|_| Refusal::Unreadable)?;
        match standing.refusal {
            Some(refusal) => Err(refusal),
            None => Ok(standing.session.ok_or(Refusal::SignedOut)?.principal.id),
        }
    }

    /// Waktu yang tidak mundur walaupun jam perangkat dimundurkan, untuk pekerjaan yang masih boleh selesai.
    pub fn now_ms(&self) -> i64 {
        self.now().now_ms
    }

    /// Menghentikan otomasi perangkat karena keadaan yang tidak bisa dipercaya.
    pub fn stop_automation(&self, reason: &str) -> Result<(), SessionError> {
        let now_ms = self.now_ms();
        Ok(self.registry().stop_automation(reason, now_ms)?)
    }

    /// Melepas penghentian otomasi, dengan sesi segar dan orangnya hadir.
    pub fn release_automation(&self, proof: &Confirmation) -> Result<(), SessionError> {
        let session = self.authorize(Need::Fresh)?;
        if !proof.is_for(Presence::ReleaseStop) {
            return Err(SessionError::ProofRefused);
        }
        let stored = self.stored()?.filter(|stored| stored.id == session.session_id);
        let stored = stored.ok_or(Refusal::SignedOut)?;
        self.registry().release_automation(&stored, proof.method(), session.now_ms)?;
        Ok(())
    }

    // Alat bantu. `live` dan `registry` tidak pernah dipegang bersamaan, sehingga urutannya tidak bisa saling kunci.

    /// Membaca jam. Jeda panjang sejak pembacaan terakhir langsung mengunci aplikasi.
    fn now(&self) -> Moment {
        let (at, locked) = {
            let mut live = self.live();
            let at = live.timeline.now();
            (at, live.lock.observe(at))
        };
        if locked {
            self.stop_automation_for_lock();
        }
        at
    }

    fn stored(&self) -> Result<Option<StoredSession>, SessionError> {
        Ok(self.registry().current_session()?)
    }

    fn live(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn registry(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn unless_out_of_room(written: Result<(), SessionError>) -> Result<(), SessionError> {
    match written {
        Err(SessionError::Store(error)) if error.is_out_of_room() => Ok(()),
        written => written,
    }
}

fn decide(answer: Access) -> Decision {
    match answer {
        Access::Granted(tenants) if tenants.is_empty() => Decision::Closed("no_access"),
        Access::Granted(tenants) => Decision::Granted(tenants),
        Access::OtherAccount => Decision::Closed("account_mismatch"),
        // Hanya sampai di sini dengan access token yang baru terbit.
        Access::Rejected => Decision::Closed("no_access"),
        Access::NoDecision { retry_after } => Decision::None { retry_after_ms: millis(retry_after) },
    }
}

fn refusal_of(state: SessionState) -> Option<Refusal> {
    match state {
        SessionState::Online | SessionState::OfflineGrace => None,
        SessionState::Expired => Some(Refusal::Expired),
        SessionState::Revoked => Some(Refusal::Revoked),
        SessionState::SignedOut => Some(Refusal::SignedOut),
    }
}

fn token_name(session_id: &str) -> String {
    format!("session/{session_id}/refresh")
}

fn millis(wait: Option<std::time::Duration>) -> i64 {
    wait.map_or(0, |wait| i64::try_from(wait.as_millis()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_new_login_proves_one_purpose_for_five_minutes() {
        let login = |age| {
            let since = Instant::now().checked_sub(age).expect("mesin menyala lebih lama dari ini");
            Confirmation::Login(Reauthenticated { act: Presence::ExportBackup.into(), since })
        };
        assert!(login(Duration::ZERO).is_for(Presence::ExportBackup));
        assert!(!login(Duration::ZERO).is_for(Presence::RestoreBackup));
        assert!(!login(PROOF_LIFE + Duration::from_secs(1)).is_for(Presence::ExportBackup));
    }
}
