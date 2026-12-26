//! Uji asap login terhadap SSO-AUTH sungguhan. Token langsung dicabut setelah diperiksa.
//!
//! ```sh
//! COSMUS_DEV_SSO_ISSUER=http://localhost:8000 COSMUS_DEV_SSO_CLIENT_ID=... \
//!   cargo run -p cosmus-sso-client --example masuk
//! ```
//!
//! Tambahkan `ulang <sub>` untuk menguji bukti kehadiran lewat login ulang.

use cosmus_egress::{Build, Egress, Issuer, Limits};
use cosmus_sso_client::{Options, Purpose, SsoClient};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let issuer = Issuer::parse(&std::env::var("COSMUS_DEV_SSO_ISSUER")?, Build::Development)?;
    let client_id = std::env::var("COSMUS_DEV_SSO_CLIENT_ID")?;
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let purpose = match arguments.as_slice() {
        [] => Purpose::SignIn,
        [mode, subject] if mode == "ulang" => Purpose::Reauthenticate {
            subject: subject.clone(),
            proves: cosmus_presence::Purpose::UnlockApp.into(),
        },
        _ => return Err("argumen yang dikenal hanya: ulang <sub>".into()),
    };

    let sso = SsoClient::new(Egress::new(issuer, false, Limits::default())?, client_id, Options::default());
    let attempt = sso.begin(purpose).await?;
    println!("Buka di browser:\n{}", attempt.url());
    let login = sso.complete(attempt).await?;
    println!("sub={}", login.subject);
    println!("auth_time={:?}", login.auth_time_s);
    for tenant in &login.tenants {
        println!(
            "tenant={} role_aplikasi={} izin={}",
            tenant.slug,
            if tenant.is_admin { "admin" } else { "user" },
            tenant.permissions.join(",")
        );
    }
    sso.revoke(&login.refresh_token).await?;
    println!("token dicabut");
    Ok(())
}
