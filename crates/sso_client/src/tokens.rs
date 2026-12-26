//! Refresh dan pemeriksaan akses. Arti tiap jawaban ESAS ada di `docs/08-sso-integration.md`.

use std::time::Duration;

use cosmus_domain::{Tenant, is_readable};
use cosmus_egress::EgressError;
use http::{Response, StatusCode, header};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;

use crate::{NAME_CHARS, SsoClient};

/// Kode aplikasi di katalog ESAS adalah COSMUS. Organisasi yang menunggak bisa tetap terdaftar tanpa izin ini.
const ACCESS_PERMISSION: &str = "cosmus.access";

#[derive(Debug)]
pub enum Renewal {
    Renewed {
        access_token: SecretString,
        refresh_token: SecretString,
    },
    /// Token pasti belum diproses, jadi boleh dikirim lagi nanti.
    NotUsed {
        retry_after: Option<Duration>,
    },
    Denied(Denial),
    /// Token mungkin sudah terpakai. Mengirimnya lagi membuat ESAS mencabut semua perangkat akun ini.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denial {
    /// Logout, ganti password, akun ditangguhkan, atau token dipakai ulang. ESAS tidak menyebut yang mana.
    Grant,
    /// Pengelola ESAS menonaktifkan COSMUS.
    Client,
}

#[derive(Debug)]
pub enum Access {
    /// Organisasi yang memberi akses. Bisa kosong.
    Granted(Vec<Tenant>),
    /// Jawaban menunjuk akun atau aplikasi lain.
    OtherAccount,
    /// Access token habis atau dicabut.
    Rejected,
    NoDecision {
        retry_after: Option<Duration>,
    },
}

#[derive(Deserialize)]
pub(crate) struct UserInfo {
    pub sub: String,
    pub aud: String,
    pub name: Option<String>,
    pub email: Option<String>,
    tenants: Option<Vec<TenantInfo>>,
}

#[derive(Deserialize)]
struct TenantInfo {
    id: String,
    slug: String,
    name: String,
    app_role: String,
    permissions: Vec<String>,
}

impl UserInfo {
    /// `None` bila client belum dihubungkan ke katalog aplikasi.
    pub fn tenants(&mut self) -> Option<Vec<Tenant>> {
        let granting = |tenant: &TenantInfo| tenant.permissions.iter().any(|name| name == ACCESS_PERMISSION);
        let tenants = self.tenants.take()?.into_iter().filter(granting).map(|tenant| Tenant {
            name: if is_readable(&tenant.name, NAME_CHARS) { tenant.name } else { tenant.slug.clone() },
            id: tenant.id,
            slug: tenant.slug,
            is_admin: tenant.app_role == "admin",
            permissions: tenant.permissions,
        });
        Some(tenants.collect())
    }
}

#[derive(Deserialize)]
struct TokenPair {
    access_token: String,
    refresh_token: String,
}

#[derive(Deserialize)]
struct Refusal {
    error: String,
}

impl SsoClient {
    /// Mengirim refresh token satu kali. Pemanggil mencatat `in_flight` sebelumnya.
    pub async fn renew(&self, refresh_token: &SecretString) -> Renewal {
        let fields = [("grant_type", "refresh_token"), ("refresh_token", refresh_token.expose_secret())];
        let answer = match self.post("/api/oauth/token", &fields).await {
            Ok(answer) => answer,
            Err(EgressError::NotSent | EgressError::Offline | EgressError::NotAllowed) => {
                return Renewal::NotUsed { retry_after: None };
            }
            Err(_) => return Renewal::Unknown,
        };
        match answer.status() {
            StatusCode::OK => match serde_json::from_slice::<TokenPair>(answer.body()) {
                Ok(pair) => Renewal::Renewed {
                    access_token: pair.access_token.into(),
                    refresh_token: pair.refresh_token.into(),
                },
                Err(_) => Renewal::Unknown,
            },
            // Pembatas laju ESAS berjalan sebelum token dibaca.
            StatusCode::TOO_MANY_REQUESTS => Renewal::NotUsed { retry_after: Some(retry_after(&answer)) },
            status if !status.is_client_error() => Renewal::Unknown,
            _ => match serde_json::from_slice::<Refusal>(answer.body()) {
                Ok(refusal) if refusal.error == "invalid_grant" => Renewal::Denied(Denial::Grant),
                Ok(refusal) if refusal.error == "invalid_client" => Renewal::Denied(Denial::Client),
                _ => Renewal::Unknown,
            },
        }
    }

    /// Menanyakan ESAS apakah akun ini masih punya akses. Tanpa token, jawabannya hanya membuktikan ESAS hidup.
    pub async fn check_access(&self, access_token: Option<&SecretString>, subject: &str) -> Access {
        let token = access_token.map(ExposeSecret::expose_secret);
        let Ok(answer) = self.get("/api/oauth/userinfo", token).await else {
            return Access::NoDecision { retry_after: None };
        };
        match answer.status() {
            StatusCode::OK => {}
            StatusCode::UNAUTHORIZED => return Access::Rejected,
            StatusCode::TOO_MANY_REQUESTS => {
                return Access::NoDecision { retry_after: Some(retry_after(&answer)) };
            }
            _ => return Access::NoDecision { retry_after: None },
        }
        let Ok(mut info) = serde_json::from_slice::<UserInfo>(answer.body()) else {
            return Access::NoDecision { retry_after: None };
        };
        if info.sub != subject || info.aud != self.client_id {
            return Access::OtherAccount;
        }
        info.tenants().map_or(Access::NoDecision { retry_after: None }, Access::Granted)
    }
}

/// Paling cepat satu menit. Paling lama satu jam, agar satu jawaban yang salah tidak menutup verifikasi berhari-hari.
fn retry_after(answer: &Response<Vec<u8>>) -> Duration {
    let seconds =
        answer.headers().get(header::RETRY_AFTER).and_then(|value| value.to_str().ok()?.parse().ok());
    Duration::from_secs(seconds.unwrap_or(60).clamp(60, 3600))
}
