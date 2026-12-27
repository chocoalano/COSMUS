//! Koneksi provider, izin cloud, dan pratinjau pengiriman. Aturannya di `docs/06-security.md` bagian "Persetujuan
//! pengiriman ke cloud".

use cosmus_ai_gateway::cloud::{self, CloudError, Connection};
use cosmus_domain::{
    address::BaseUrl,
    cost::{CostLimits, Price},
    new_id,
    work::{Ability, Provider, Region},
};
use cosmus_presence::{Act, Purpose as Presence};
use cosmus_sso_client::Confirmation;
use cosmus_storage_sqlite::{
    Actor, CloudModel, EgressRefusal, How, InputKind, Job, Limits, NewConnection, NewProof, RunRequest,
    Source, StoreError, Workspace,
};
use cosmus_telegram_bridge::team::CloudQuestion;
use secrecy::{ExposeSecret, SecretString};

use crate::{AppError, AppService, flows::stored, material::CLOUD_ROOM, scope::Part, worker::request_for};

/// Batas satu run cloud. Masukan dihitung sebagai byte UTF-8, yang selalu paling sedikit sebanyak tokennya.
const LIMITS: Limits = Limits { input_tokens: 131_072, output_tokens: 8_192, model_calls: 1 };
/// Pengganti digest selama pratinjau, karena isinya belum disusun.
const NO_DIGEST: &str = "0000000000000000000000000000000000000000000000000000000000000000";
pub(crate) const KEY_BYTES: std::ops::RangeInclusive<usize> = 8..=512;

/// Isi lengkap yang akan dikirim. Menyetujuinya berarti memanggil [`AppService::send_to_cloud`] dengan nilai ini.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudPreview {
    pub task_id: String,
    pub task_title: String,
    pub connection: Connection,
    /// Host yang dihubungi, atau alamat dasar lengkap untuk layanan yang kompatibel.
    pub host: String,
    pub system: String,
    pub prompt: String,
    pub limits: Limits,
    /// Batas atas token masukan dari isi ini.
    pub input_ceiling: i64,
    /// Biaya terbesarnya dengan harga koneksi ini, dalam sepersejuta dolar. Dicadangkan saat dikirim.
    pub cost: i64,
    run_id: String,
    expected_version: i64,
    profile: (String, i64),
    sources: Vec<Source>,
    digest: String,
}

/// Tujuan baru yang bentuknya sudah diperiksa, bersama kuncinya. Belum ada yang disimpan.
#[derive(Debug, Clone)]
pub struct NewModel {
    connection: Connection,
    key: SecretString,
    price: Price,
}

/// Harga baru untuk koneksi yang sudah ada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPrice {
    /// ID koneksi dan versinya.
    pub model: (String, i64),
    pub price: Price,
}

impl NewPrice {
    pub fn act(&self) -> Act {
        let ((id, version), Price { input, output }) = (&self.model, self.price);
        Act::on(Presence::EnableCloud, format!("harga {id} {version} {input} {output}"))
    }
}

/// Yang dibuktikan saat mengganti batas biaya. Bukti untuk angka lain tidak berlaku.
pub fn cost_limits_act(limits: CostLimits) -> Act {
    let shown = |limit: Option<i64>| limit.map_or_else(|| "-".to_owned(), |limit| limit.to_string());
    Act::on(Presence::EnableCloud, format!("batas {} {}", shown(limits.daily), shown(limits.monthly)))
}

impl NewModel {
    /// `base` hanya untuk layanan yang kompatibel dengan OpenAI. `price` ditulis orangnya dari halaman harga provider.
    pub fn new(
        provider: Provider,
        region: Option<Region>,
        base: Option<&str>,
        model_ref: &str,
        key: &SecretString,
        price: Price,
    ) -> Result<Self, AppError> {
        let key = key.expose_secret().trim();
        if !KEY_BYTES.contains(&key.len()) || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(AppError::InvalidKey);
        }
        let base = base.map(BaseUrl::parse).transpose()?;
        let model_ref = model_ref.trim().to_owned();
        if !provider.accepts(region, base.as_ref()) || !provider.names(&model_ref) {
            return Err(StoreError::InvalidConnection.into());
        }
        Ok(Self { connection: Connection { provider, region, base, model_ref }, key: key.into(), price })
    }

    pub const fn connection(&self) -> &Connection {
        &self.connection
    }

    pub const fn price(&self) -> Price {
        self.price
    }

    /// Yang dibuktikan saat menghubungkannya. Bukti untuk tujuan, model, atau harga lain tidak berlaku.
    pub fn act(&self) -> Act {
        let Connection { provider, region, base, model_ref } = &self.connection;
        let region = region.map_or("", Region::as_str);
        let base = base.as_ref().map(ToString::to_string).unwrap_or_default();
        let Price { input, output } = self.price;
        let to = format!("{} {region} {base} {model_ref} {input} {output}", provider.as_str());
        Act::on(Presence::EnableCloud, to)
    }
}

/// Yang dibuktikan saat mengizinkan ruang kerja memakai cloud. Bukan izin untuk satu koneksi atau pengiriman.
pub fn whole_workspace() -> Act {
    Act::on(Presence::EnableCloud, "workspace")
}

impl CloudPreview {
    /// Yang dibuktikan saat menyetujui pengiriman ini. ID run hanya ada pada pratinjau ini, dan isinya dibandingkan
    /// lagi sebelum run itu dibuat.
    pub fn act(&self) -> Act {
        Act::on(Presence::ExternalSend, &*self.run_id)
    }

    /// Permintaan tanpa isi, untuk disusun dari keadaan ruang kerja sekarang. `task` dan `profile` adalah ID dan
    /// versinya.
    pub(crate) fn blank(run_id: String, task: (&str, i64), sources: &[Source], profile: (&str, i64)) -> Self {
        Self {
            task_id: task.0.into(),
            task_title: String::new(),
            connection: Connection {
                provider: Provider::OpenAi,
                region: None,
                base: None,
                model_ref: String::new(),
            },
            host: String::new(),
            system: String::new(),
            prompt: String::new(),
            limits: LIMITS,
            input_ceiling: 0,
            cost: 0,
            run_id,
            expected_version: task.1,
            profile: (profile.0.into(), profile.1),
            sources: sources.to_vec(),
            digest: NO_DIGEST.into(),
        }
    }

    /// Mengisi permintaan ini tanpa mengubah apa pun.
    pub(crate) fn previewed(self, workspace: &Workspace, by: &Actor<'_>) -> Result<(Self, Job), AppError> {
        let job = workspace.preview_run(by, &self.request())?;
        Ok((self.filled(workspace, by.now_ms, &job)?, job))
    }

    /// Yang ditanyakan lewat chat untuk isi ini.
    pub(crate) fn question(&self, job: &Job) -> CloudQuestion {
        let count = |is_meant: fn(&InputKind) -> bool| {
            job.inputs.iter().filter(|input| is_meant(&input.kind)).count()
        };
        CloudQuestion {
            run_id: self.run_id.clone(),
            task_id: self.task_id.clone(),
            task_version: self.expected_version,
            profile_id: self.profile.0.clone(),
            profile_version: self.profile.1,
            digest: self.digest.clone(),
            host: self.host.clone(),
            model: self.connection.model_ref.clone(),
            // Hasil yang direvisi ikut dikirim bersama catatannya.
            results: count(|kind| matches!(kind, InputKind::Result)) + usize::from(job.revision.is_some()),
            excerpts: count(|kind| matches!(kind, InputKind::Excerpt)),
            readings: count(|kind| matches!(kind, InputKind::Reading { .. } | InputKind::Sight)),
            characters: self.system.chars().count() + self.prompt.chars().count(),
            input_ceiling: self.input_ceiling,
            cost: Some(self.cost),
            output_tokens: self.limits.output_tokens,
            is_check: job.is_check,
        }
    }

    pub(crate) fn request(&self) -> RunRequest<'_> {
        RunRequest {
            task_id: &self.task_id,
            expected_version: self.expected_version,
            how: How::Cloud {
                run_id: &self.run_id,
                profile_id: &self.profile.0,
                profile_version: self.profile.1,
                limits: LIMITS,
                digest: &self.digest,
            },
            sources: &self.sources,
            request_key: &self.run_id,
        }
    }

    /// Mengisi pratinjau dari pekerjaan yang akan benar-benar dijalankan.
    fn filled(self, workspace: &Workspace, now_ms: i64, job: &Job) -> Result<Self, AppError> {
        let connection = connection_of(job).ok_or(StoreError::InvalidState)?;
        let request = request_for(job, LIMITS.output_tokens, CLOUD_ROOM);
        let input_ceiling = cloud::input_ceiling(&request);
        if input_ceiling > LIMITS.input_tokens {
            return Err(AppError::InputTooLong);
        }
        let tokens = (input_ceiling, LIMITS.output_tokens);
        let cost = workspace.most_cost(&self.profile.0, tokens, now_ms)?;
        let parcel = cloud::parcel(&connection, &request).map_err(CloudError::from)?;
        Ok(Self {
            task_title: job.title.clone(),
            host: host_of(&connection)?,
            digest: hex(&parcel.digest()),
            connection,
            system: request.system,
            prompt: request.prompt,
            input_ceiling,
            cost,
            ..self
        })
    }
}

impl AppService {
    // Koneksi

    /// Menyimpan kunci ke vault, lalu mencatat koneksinya. Tidak menghubungi provider. `proof` harus untuk
    /// [`NewModel::act`], jadi orangnya sudah melihat tujuan dan model yang sama.
    pub fn connect_model(&self, new: &NewModel, proof: Confirmation) -> Result<String, AppError> {
        self.confirmed(&proof, new.act())?;
        self.change_now(Ability::Connect, "model.connect", |workspace, by| {
            let secret_ref = format!("provider/{}", new_id());
            let key = new.key.expose_secret().as_bytes();
            self.vault.write(&secret_ref, key).map_err(|_| StoreError::VaultUnavailable)?;
            let to = &new.connection;
            let connection = NewConnection {
                provider: to.provider,
                region: to.region,
                base: to.base.clone(),
                model_ref: &to.model_ref,
                secret_ref: &secret_ref,
                price: new.price,
            };
            workspace
                .connect_model(by, &connection, &stored(&proof))
                .inspect_err(|_| drop(self.vault.delete(&secret_ref)))
        })
    }

    /// Mencoba kunci dan ID modelnya tanpa mengirim isi.
    pub async fn check_connection(&self, id: &str, version: i64) -> Result<(), AppError> {
        let found = self.change_now(Ability::Connect, "model.check", |workspace, _| {
            must_allow_cloud(workspace)?;
            let secret_ref = workspace.connection_secret(id, version)?;
            let model = workspace.profiles()?.into_iter().find(|model| model.id == id);
            Ok((secret_ref, model.ok_or(StoreError::Missing)?))
        })?;
        let (secret_ref, model) = found;
        let target = model.cloud.ok_or(StoreError::Missing)?;
        let connection = connected(target, model.model_ref);
        let key = self.provider_key(&secret_ref)?;
        let checked = cloud::check(&self.providers, &connection, &key).await;
        let code = checked.as_ref().err().map(|error| error.code());
        self.change(Ability::Connect, "model.check", |workspace, by| workspace.record_check(by, id, code))?;
        Ok(checked?)
    }

    /// Menghapus kunci dari vault dan menghentikan run yang memakainya.
    pub fn disconnect_model(&self, id: &str, version: i64) -> Result<(), AppError> {
        let secret_ref = self.change(Ability::Connect, "model.disconnect", |workspace, by| {
            let secret_ref = workspace.connection_secret(id, version)?;
            // Kunci dihapus lebih dulu. Koneksi tanpa kunci tidak berbahaya, kunci tanpa koneksi tidak terlihat.
            self.vault.delete(&secret_ref).map_err(|_| StoreError::VaultUnavailable)?;
            workspace.disconnect_model(by, id, version)?;
            Ok(secret_ref)
        })?;
        self.stop_cloud(Some(&secret_ref));
        Ok(())
    }

    // Biaya

    /// Berlaku mulai pengiriman berikutnya. `proof` harus untuk [`NewPrice::act`].
    pub fn set_price(&self, new: &NewPrice, proof: Confirmation) -> Result<(), AppError> {
        self.confirmed(&proof, new.act())?;
        let (id, version) = &new.model;
        self.change_now(Ability::Connect, "model.price", |workspace, by| {
            workspace.set_price(by, id, *version, new.price, &stored(&proof))
        })
    }

    /// Berlaku seketika. `proof` harus untuk [`cost_limits_act`] dengan angka yang sama.
    pub fn set_cost_limits(&self, limits: CostLimits, proof: Confirmation) -> Result<(), AppError> {
        self.confirmed(&proof, cost_limits_act(limits))?;
        self.change_now(Ability::Connect, "cost.limit", |workspace, by| {
            workspace.set_cost_limits(by, limits, &stored(&proof))
        })
    }

    // Izin

    /// Membutuhkan bukti kehadiran, karena sesudahnya isi workspace bisa keluar dari perangkat.
    pub fn allow_cloud(&self, proof: Confirmation) -> Result<(), AppError> {
        self.confirmed(&proof, whole_workspace())?;
        self.change_now(Ability::Connect, "cloud.allow", |workspace, by| {
            workspace.allow_cloud(by, &stored(&proof))
        })
    }

    /// Berlaku seketika, juga untuk run yang sedang berjalan atau menunggu.
    pub fn forbid_cloud(&self) -> Result<(), AppError> {
        self.change(Ability::Connect, "cloud.forbid", |workspace, by| workspace.forbid_cloud(by))?;
        self.stop_cloud(None);
        Ok(())
    }

    // Pengiriman

    /// Menyusun isi yang akan dikirim tanpa mengirim atau mengubah apa pun. `profile` adalah ID koneksi dan versinya.
    pub fn preview_cloud(
        &self,
        task_id: &str,
        expected_version: i64,
        sources: &[Source],
        profile: (&str, i64),
    ) -> Result<CloudPreview, AppError> {
        let blank = CloudPreview::blank(new_id(), (task_id, expected_version), sources, profile);
        self.change_now(Ability::ChangeWork, "run.preview", |workspace, by| {
            must_allow_cloud(workspace)?;
            let job = workspace.preview_run(by, &blank.request())?;
            Ok(blank.filled(workspace, by.now_ms, &job))
        })?
    }

    /// Menyetujui pengiriman isi yang tampil di `preview`, lalu memasukkannya ke antrean. Isinya disusun ulang di
    /// sini, dan yang berbeda ditolak. `proof` harus untuk [`CloudPreview::act`]. Pratinjau yang sama hanya
    /// menghasilkan satu run.
    pub fn send_to_cloud(&self, preview: &CloudPreview, proof: Confirmation) -> Result<String, AppError> {
        self.confirmed(&proof, preview.act())?;
        self.must_offer(Part::Cloud)?;
        let id = self.change_now(Ability::ChangeWork, "run.start", |workspace, by| {
            if workspace.has_run(by, &preview.run_id)? {
                return Ok(preview.run_id.clone());
            }
            must_allow_cloud(workspace)?;
            self.start_as_seen(workspace, by, preview, &stored(&proof))
        })?;
        self.wake_cloud.notify_one();
        Ok(id)
    }

    fn start_as_seen(
        &self,
        workspace: &Workspace,
        by: &Actor<'_>,
        preview: &CloudPreview,
        proof: &NewProof<'_>,
    ) -> Result<String, StoreError> {
        let job = workspace.preview_run(by, &preview.request())?;
        match preview.clone().filled(workspace, by.now_ms, &job) {
            Ok(now) if now == *preview => workspace.start_cloud_run(by, &preview.request(), proof),
            Err(AppError::Store(StoreError::Egress(refusal))) => Err(refusal.into()),
            _ => Err(EgressRefusal::Changed.into()),
        }
    }

    pub(crate) fn provider_key(&self, secret_ref: &str) -> Result<SecretString, AppError> {
        let key = self.vault.read(secret_ref).map_err(|_| StoreError::VaultUnavailable)?;
        let key = key.as_ref().and_then(|key| std::str::from_utf8(key).ok());
        key.map(SecretString::from).ok_or(AppError::KeyMissing)
    }
}

pub(crate) fn must_allow_cloud(workspace: &Workspace) -> Result<(), StoreError> {
    if workspace.is_cloud_allowed()? { Ok(()) } else { Err(EgressRefusal::CloudOff.into()) }
}

pub(crate) fn connection_of(job: &Job) -> Option<Connection> {
    Some(connected(job.cloud.clone()?, job.model_ref.clone()?))
}

/// Host yang dihubungi, atau alamat dasar lengkap untuk layanan yang kompatibel.
pub(crate) fn host_of(connection: &Connection) -> Result<String, CloudError> {
    Ok(match &connection.base {
        Some(base) => base.to_string(),
        None => connection.destination()?.host().to_owned(),
    })
}

pub(crate) fn connected(target: CloudModel, model_ref: String) -> Connection {
    Connection { provider: target.provider, region: target.region, base: target.base, model_ref }
}

pub(crate) fn hex(digest: &[u8; 32]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
