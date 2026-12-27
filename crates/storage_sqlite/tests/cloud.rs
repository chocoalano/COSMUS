//! Koneksi cloud, izin cloud, dan persetujuan per run. AC-07, AC-11, AC-12, AC-37.

mod common;

use common::{Studio, T0, account, tokens};
use cosmus_approval::Denied;
use cosmus_domain::{
    address::BaseUrl,
    cost::Price,
    new_id,
    work::{Provider, Region, Route, RunStatus, TaskStatus, Template, UsageState},
};
use cosmus_storage_sqlite::{
    Actor, CallEnd, CloudModel, EgressRefusal, Finish, How, Job, LedgerFilter, Limits, ModelProfile,
    NewConnection, NewProof, RunRequest, StoreError,
};

const LIMITS: Limits = Limits { input_tokens: 1_000, output_tokens: 500, model_calls: 1 };
const MINUTE: i64 = 60_000;
const HERE: NewProof<'static> = NewProof { method: "os_local_auth", age_ms: 0 };

struct Cloud {
    studio: Studio,
    profile: ModelProfile,
}

fn new(provider: Provider) -> NewConnection<'static> {
    let region = (provider == Provider::QwenCloud).then_some(Region::Singapore);
    let base = (provider == Provider::Compatible).then(|| base("https://ai.contoh.com/v1"));
    let price = Price { input: 1_000_000, output: 2_000_000 };
    NewConnection { provider, region, base, model_ref: "model-uji", secret_ref: "provider/acak", price }
}

fn base(text: &str) -> BaseUrl {
    BaseUrl::parse(text).unwrap()
}

impl Cloud {
    fn new() -> Self {
        let studio = Studio::new();
        let id = studio.ws.connect_model(&studio.at(0), &new(Provider::Anthropic), &HERE).unwrap();
        studio.ws.allow_cloud(&studio.at(0), &HERE).unwrap();
        let profile = studio.ws.profiles().unwrap().into_iter().find(|profile| profile.id == id).unwrap();
        Self { studio, profile }
    }

    fn request<'a>(&'a self, task: &'a str, run_id: &'a str, digest: &'a str) -> RunRequest<'a> {
        RunRequest {
            task_id: task,
            expected_version: self.studio.seen(task).version,
            how: How::Cloud {
                run_id,
                profile_id: &self.profile.id,
                profile_version: self.profile.version,
                limits: LIMITS,
                digest,
            },
            sources: &[],
            request_key: run_id,
        }
    }

    /// Run yang disetujui pemilik `after` milidetik sesudah T0, lalu diambil worker.
    fn running(&self, after: i64) -> (Job, String) {
        let task = self.studio.task("Brief", Template::Brief, &[]);
        let (run, digest) = (new_id(), "a".repeat(64));
        self.studio
            .ws
            .start_cloud_run(&self.studio.at(after), &self.request(&task, &run, &digest), &HERE)
            .unwrap();
        (self.studio.ws.claim_cloud_run(&self.studio.at(after), false).unwrap().unwrap(), digest)
    }

    fn send(&self, job: &Job, digest: &str, after: i64) -> Result<String, StoreError> {
        self.studio.ws.dispatch_cloud_call(&self.studio.at(after), &job.run_id, digest, 300, false)
    }

    fn sql(&self, sql: &str) {
        self.studio.ws.connection().execute_batch(sql).unwrap();
    }
}

fn refusal<T: std::fmt::Debug>(result: Result<T, StoreError>) -> EgressRefusal {
    match result {
        Err(StoreError::Egress(refusal)) => refusal,
        other => panic!("bukan penolakan pengiriman: {other:?}"),
    }
}

#[test]
fn every_provider_can_be_connected_and_disconnected() {
    let studio = Studio::new();
    for provider in Provider::ALL {
        let new = new(*provider);
        let id = studio.ws.connect_model(&studio.at(1), &new, &HERE).unwrap();
        let profile = studio.ws.profiles().unwrap().into_iter().find(|known| known.id == id).unwrap();
        let cloud = profile.cloud.unwrap();
        assert_eq!(
            (cloud.provider, cloud.region, &cloud.base, profile.model_ref.as_str()),
            (*provider, new.region, &new.base, "model-uji")
        );
        assert!(matches!(
            studio.ws.connect_model(&studio.at(2), &new, &HERE),
            Err(StoreError::AlreadyConnected)
        ));

        assert!(matches!(studio.ws.connection_secret(&id, 9), Err(StoreError::VersionConflict)));
        assert_eq!(studio.ws.connection_secret(&id, profile.version).unwrap(), "provider/acak");
        studio.ws.disconnect_model(&studio.at(3), &id, profile.version).unwrap();
        assert!(matches!(studio.ws.connection_secret(&id, profile.version), Err(StoreError::Missing)));
        assert!(studio.ws.profiles().unwrap().is_empty());
    }
    let bad = [
        NewConnection { region: Some(Region::Tokyo), ..new(Provider::OpenAi) },
        NewConnection { region: None, ..new(Provider::QwenCloud) },
        NewConnection { model_ref: "../v1/files", ..new(Provider::Gemini) },
        NewConnection { model_ref: "pemilik/model", ..new(Provider::OpenAi) },
        NewConnection { base: None, ..new(Provider::Compatible) },
        NewConnection { base: Some(base("https://ai.contoh.com/v1")), ..new(Provider::OpenAi) },
    ];
    for new in bad {
        assert!(matches!(
            studio.ws.connect_model(&studio.at(1), &new, &HERE),
            Err(StoreError::InvalidConnection)
        ));
    }
}

/// Model yang sama di dua alamat adalah dua koneksi, dan catatan pemakaiannya menyebut alamatnya.
#[test]
fn an_address_is_part_of_the_connection() {
    let mut cloud = Cloud::new();
    let (ws, at) = (&cloud.studio.ws, cloud.studio.at(1));
    let first = NewConnection { model_ref: "meta/llama-3.3", ..new(Provider::Compatible) };
    let second = NewConnection { base: Some(base("https://lain.contoh.com:8443/v1")), ..first.clone() };
    ws.connect_model(&at, &first, &HERE).unwrap();
    let id = ws.connect_model(&at, &second, &HERE).unwrap();
    assert!(matches!(ws.connect_model(&at, &second, &HERE), Err(StoreError::AlreadyConnected)));
    let details = "SELECT group_concat(details_json) FROM audit_events WHERE action = 'model.connect'";
    let details: String = ws.connection().query_row(details, [], |row| row.get(0)).unwrap();
    assert!(details.contains("https://lain.contoh.com:8443/v1"), "riwayat menyebut alamatnya: {details}");

    cloud.profile = ws.profiles().unwrap().into_iter().find(|profile| profile.id == id).unwrap();
    let (job, digest) = cloud.running(2);
    assert_eq!(job.cloud.as_ref().and_then(|cloud| cloud.base.clone()), second.base);
    cloud.send(&job, &digest, 3).unwrap();
    let query = "SELECT provider_key || ' ' || provider_scope || ' ' || model_ref FROM model_calls";
    let call: String = cloud.studio.ws.connection().query_row(query, [], |row| row.get(0)).unwrap();
    assert_eq!(call, "openai_compatible https://lain.contoh.com:8443/v1 meta/llama-3.3");
}

/// AC-12: yang dibaca layar dan riwayat tidak menyebut nama entri kunci di vault.
#[test]
fn the_name_of_the_key_stays_inside_the_store() {
    let cloud = Cloud::new();
    let events = cloud.studio.ws.audit_events(50).unwrap();
    assert!(events.iter().any(|event| event.action == "model.connect"));
    assert!(events.iter().any(|event| event.action == "cloud.allow"));
    let details: String = cloud
        .studio
        .ws
        .connection()
        .query_row("SELECT group_concat(details_json) FROM audit_events", [], |row| row.get(0))
        .unwrap();
    for text in [format!("{:?}{events:?}", cloud.studio.ws.profiles().unwrap()), details] {
        assert!(!text.contains("acak"), "{text}");
    }
}

#[test]
fn a_workspace_is_local_until_someone_proves_they_allow_cloud() {
    let studio = Studio::new();
    assert!(!studio.ws.is_cloud_allowed().unwrap());
    studio.ws.allow_cloud(&studio.at(1), &NewProof { method: "sso_reauth", ..HERE }).unwrap();
    assert!(studio.ws.is_cloud_allowed().unwrap());
    let proof: String = studio
        .ws
        .connection()
        .query_row(
            "SELECT b.purpose || b.method FROM workspace_preferences p JOIN presence_proofs b ON b.id = p.cloud_proof_id",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(proof, "enable_cloudsso_reauth");
    studio.ws.forbid_cloud(&studio.at(2)).unwrap();
    assert!(!studio.ws.is_cloud_allowed().unwrap());
}

/// AC-37 dan AC-06.
#[test]
fn an_approved_run_is_sent_once_and_recorded_as_reported() {
    let cloud = Cloud::new();
    let (job, digest) = cloud.running(10);
    assert_eq!(
        (job.route, job.limits, job.model_ref.as_deref()),
        (Route::Cloud, Some(LIMITS), Some("model-uji"))
    );
    assert_eq!(job.cloud, Some(CloudModel { provider: Provider::Anthropic, region: None, base: None }));
    assert_eq!(job.secret_ref.as_deref(), Some("provider/acak"));

    let call = cloud.send(&job, &digest, 20).unwrap();
    assert_eq!(refusal(cloud.send(&job, &digest, 21)), EgressRefusal::NoCallsLeft);
    let ws = &cloud.studio.ws;
    ws.settle_cloud_call(&call, CallEnd::Completed, Some(&tokens(420, 210)), Some("msg-1"), T0 + 30).unwrap();
    ws.finish_run(&job.run_id, Finish::Succeeded { text: "Hasil." }, T0 + 30).unwrap();
    let ledger = ws.usage(&LedgerFilter { route: Some(Route::Cloud), ..LedgerFilter::default() }).unwrap();
    assert_eq!((ledger.total, ledger.reported, ledger.entries.len()), (630, 1, 1));
    let source: String = ws
        .connection()
        .query_row(
            "SELECT u.source || c.provider_key || c.provider_response_id FROM usage_receipts u JOIN model_calls c ON c.id = u.call_id",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(source, "provider_reportedanthropicmsg-1");
    assert!(ws.audit_events(50).unwrap().iter().any(|event| event.action == "cloud.send"));
}

/// Satu klik tidak cukup. Tanpa orang yang baru membuktikan diri, tidak ada koneksi dan tidak ada run yang antre.
#[test]
fn connecting_and_sending_need_a_person_who_is_there() {
    let cloud = Cloud::new();
    let (ws, at) = (&cloud.studio.ws, cloud.studio.at(5));
    let stale = NewProof { age_ms: 5 * MINUTE, ..HERE };
    let is_refused = |result: Result<String, StoreError>| {
        matches!(result, Err(StoreError::Denied(Denied::PresenceRequired)))
    };
    let other = NewConnection { model_ref: "model-lain", ..new(Provider::OpenAi) };
    assert!(is_refused(ws.connect_model(&at, &other, &stale)));
    assert!(matches!(ws.allow_cloud(&at, &stale), Err(StoreError::Denied(Denied::PresenceRequired))));

    let task = cloud.studio.task("Brief", Template::Brief, &[]);
    let (run, digest) = (new_id(), "a".repeat(64));
    let request = cloud.request(&task, &run, &digest);
    assert!(is_refused(ws.start_run(&at, &request)), "tanpa bukti");
    assert!(is_refused(ws.start_cloud_run(&at, &request, &stale)), "bukti yang sudah lama");
    assert_eq!((cloud.studio.count("task_runs"), cloud.studio.seen(&task).status), (0, TaskStatus::Ready));

    ws.start_cloud_run(&at, &request, &HERE).unwrap();
    let proofs = "SELECT group_concat(b.purpose || ':' || (b.subject_id = e.run_id)) FROM egress_approvals e \
                  JOIN presence_proofs b ON b.id = e.proof_id";
    let proofs: String = ws.connection().query_row(proofs, [], |row| row.get(0)).unwrap();
    assert_eq!(proofs, "external_send:1");
    cloud.sql("DROP TRIGGER egress_approvals_keep_proof; UPDATE egress_approvals SET proof_id = NULL");
    let job = ws.claim_cloud_run(&at, false).unwrap().unwrap();
    assert_eq!(refusal(cloud.send(&job, &digest, 6)), EgressRefusal::NotApproved);
}

/// AC-37: tiap syarat menahan pengiriman sendirian, dan tidak meninggalkan catatan panggilan.
#[test]
fn a_run_is_not_sent_once_any_condition_has_changed() {
    let member = "UPDATE workspace_members SET role = 'viewer' WHERE subject = 'operator'";
    let gone = "UPDATE workspace_members SET active = 0 WHERE subject = 'operator'";
    let changes: [(&str, &str, i64, EgressRefusal); 9] = [
        ("isi berubah", "", 20, EgressRefusal::Changed),
        (
            "cloud dimatikan",
            "UPDATE workspace_preferences SET egress_mode = 'local_only', cloud_proof_id = NULL",
            20,
            EgressRefusal::CloudOff,
        ),
        (
            "persetujuan dicabut",
            "UPDATE egress_approvals SET revoked_at_ms = 5",
            20,
            EgressRefusal::NotApproved,
        ),
        ("peran turun", member, 20, EgressRefusal::Forbidden),
        ("anggota keluar", gone, 20, EgressRefusal::Forbidden),
        ("koneksi diputus", "UPDATE model_profiles SET active = 0", 20, EgressRefusal::ConnectionChanged),
        ("koneksi berubah", "UPDATE model_profiles SET version = 2", 20, EgressRefusal::ConnectionChanged),
        ("lewat 30 menit", "", 10 + 30 * MINUTE + 1, EgressRefusal::Expired),
        ("sebelum disetujui", "", 9, EgressRefusal::Expired),
    ];
    for (name, change, after, expected) in changes {
        let cloud = Cloud::new();
        let operator = cloud.studio.member("operator", "operator");
        let by = Actor { principal_id: &operator.id, session_id: "s-2", now_ms: T0 + 10 };
        let task = cloud.studio.task("Brief", Template::Brief, &[]);
        let (run, digest) = (new_id(), "a".repeat(64));
        cloud.studio.ws.start_cloud_run(&by, &cloud.request(&task, &run, &digest), &HERE).unwrap();
        let job = cloud.studio.ws.claim_cloud_run(&by, false).unwrap().unwrap();
        cloud.sql(change);
        let sent = if name == "isi berubah" { "b".repeat(64) } else { digest };
        let late = Actor { now_ms: T0 + after, ..by };
        let refused = cloud.studio.ws.dispatch_cloud_call(&late, &job.run_id, &sent, 300, false);
        assert_eq!(refusal(refused), expected, "{name}");
        assert_eq!(cloud.studio.count("model_calls"), 0, "{name}");
    }
    let cloud = Cloud::new();
    let (job, digest) = cloud.running(10);
    assert!(cloud.send(&job, &digest, 10 + 30 * MINUTE).is_ok(), "tepat 30 menit masih berlaku");
}

/// AC-12: sesi orang lain di workspace yang sama tidak mengirim isi yang bukan ia setujui.
#[test]
fn an_approval_serves_only_the_person_who_gave_it() {
    let cloud = Cloud::new();
    let other = cloud.studio.member("orang lain", "admin");
    let other = Actor { principal_id: &other.id, session_id: "s-2", now_ms: T0 + 20 };
    let task = cloud.studio.task("Brief", Template::Brief, &[]);
    let (run, digest) = (new_id(), "a".repeat(64));
    cloud
        .studio
        .ws
        .start_cloud_run(&cloud.studio.at(10), &cloud.request(&task, &run, &digest), &HERE)
        .unwrap();
    assert_eq!(cloud.studio.ws.claim_cloud_run(&other, false).unwrap(), None);
    let job = cloud.studio.ws.claim_cloud_run(&cloud.studio.at(20), false).unwrap().unwrap();
    let sent = cloud.studio.ws.dispatch_cloud_call(&other, &job.run_id, &digest, 300, false);
    assert_eq!(refusal(sent), EgressRefusal::NotApproved);
    assert!(cloud.send(&job, &digest, 21).is_ok());
}

/// Selagi aplikasinya terkunci hanya tombol di chat yang mengirim. Persetujuan di komputernya menunggu kuncinya dibuka.
#[test]
fn what_was_approved_at_the_desk_stays_behind_the_lock() {
    let cloud = Cloud::new();
    let (job, digest) = cloud.running(10);
    let by = cloud.studio.at(11);
    let refused = cloud.studio.ws.dispatch_cloud_call(&by, &job.run_id, &digest, 300, true);
    assert_eq!(refusal(refused), EgressRefusal::NotApproved);
    cloud.send(&job, &digest, 12).unwrap();

    let next = cloud.studio.task("Tulis lagi", Template::General, &[]);
    let (run, digest) = (new_id(), "c".repeat(64));
    cloud
        .studio
        .ws
        .start_cloud_run(&cloud.studio.at(13), &cloud.request(&next, &run, &digest), &HERE)
        .unwrap();
    assert_eq!(cloud.studio.ws.claim_cloud_run(&cloud.studio.at(14), true).unwrap(), None);
    let job = cloud.studio.ws.claim_cloud_run(&cloud.studio.at(15), false).unwrap().unwrap();
    assert_eq!(job.run_id, run);
}

#[test]
fn only_a_running_cloud_run_can_be_sent() {
    let cloud = Cloud::new();
    let (job, digest) = cloud.running(10);
    cloud.studio.ws.finish_run(&job.run_id, Finish::Cancelled, T0 + 11).unwrap();
    assert!(matches!(cloud.send(&job, &digest, 12), Err(StoreError::InvalidState)));
    let local = cloud.studio.task("Lokal", Template::Brief, &[]);
    cloud.studio.start(&local, 20);
    let job = cloud.studio.ws.claim_run(T0 + 20).unwrap().unwrap();
    assert!(matches!(cloud.send(&job, &digest, 21), Err(StoreError::InvalidState)));
}

/// Pratinjau memakai jalur yang sama dengan run sungguhan, lalu dibatalkan seluruhnya.
#[test]
fn a_preview_shows_the_run_without_leaving_a_trace() {
    let cloud = Cloud::new();
    let ws = &cloud.studio.ws;
    let task = cloud.studio.task("Brief", Template::Brief, &[]);
    let (run, digest) = (new_id(), "a".repeat(64));
    let before = (cloud.studio.seen(&task), ws.audit_events(50).unwrap());
    let preview = ws.preview_run(&cloud.studio.at(5), &cloud.request(&task, &run, &digest)).unwrap();
    assert_eq!((cloud.studio.seen(&task), ws.audit_events(50).unwrap()), before);
    assert_eq!(
        cloud.studio.count("task_runs")
            + cloud.studio.count("command_dedup WHERE operation_scope = 'run.start'"),
        0
    );

    assert!(!ws.has_run(&cloud.studio.at(5), &run).unwrap());
    ws.start_cloud_run(&cloud.studio.at(6), &cloud.request(&task, &run, &digest), &HERE).unwrap();
    assert!(ws.has_run(&cloud.studio.at(6), &run).unwrap());
    let other = account("orang lain");
    assert!(!ws.has_run(&Actor { principal_id: &other.id, ..cloud.studio.at(6) }, &run).unwrap());
    assert_eq!(
        ws.claim_cloud_run(&cloud.studio.at(7), false).unwrap().unwrap(),
        preview,
        "yang dikerjakan sama dengan pratinjaunya"
    );
}

#[test]
fn a_run_needs_a_live_connection_to_be_queued() {
    let cloud = Cloud::new();
    let task = cloud.studio.task("Brief", Template::Brief, &[]);
    let (run, digest) = (new_id(), "a".repeat(64));
    cloud.sql("UPDATE model_profiles SET version = 2");
    let request = cloud.request(&task, &run, &digest);
    assert!(matches!(
        cloud.studio.ws.start_cloud_run(&cloud.studio.at(1), &request, &HERE),
        Err(StoreError::VersionConflict)
    ));
    cloud.sql("UPDATE model_profiles SET version = 3, active = 0");
    assert!(matches!(
        cloud.studio.ws.start_cloud_run(&cloud.studio.at(1), &request, &HERE),
        Err(StoreError::Missing)
    ));
    let local = cloud.studio.profile();
    let How::Cloud { limits, .. } = request.how else { unreachable!() };
    let mixed = How::Cloud {
        run_id: &run,
        profile_id: &local.id,
        profile_version: local.version,
        limits,
        digest: &digest,
    };
    let mixed = RunRequest { how: mixed, ..request };
    assert!(matches!(
        cloud.studio.ws.start_cloud_run(&cloud.studio.at(1), &mixed, &HERE),
        Err(StoreError::Missing)
    ));
    assert_eq!(cloud.studio.seen(&task).status, TaskStatus::Ready);
}

/// Run lokal dan cloud diambil pekerja yang berbeda, sehingga provider yang lambat tidak menahan pekerjaan lokal.
#[test]
fn local_and_cloud_runs_wait_in_separate_lines() {
    let cloud = Cloud::new();
    let first = cloud.studio.task("Cloud", Template::Brief, &[]);
    let (run, digest) = (new_id(), "a".repeat(64));
    cloud
        .studio
        .ws
        .start_cloud_run(&cloud.studio.at(5), &cloud.request(&first, &run, &digest), &HERE)
        .unwrap();
    let second = cloud.studio.task("Lokal", Template::Brief, &[]);
    let local = cloud.studio.start(&second, 6);
    assert_eq!(cloud.studio.ws.claim_run(T0 + 7).unwrap().unwrap().run_id, local);
    assert_eq!(cloud.studio.ws.claim_run(T0 + 7).unwrap(), None);
    assert_eq!(cloud.studio.ws.claim_cloud_run(&cloud.studio.at(7), false).unwrap().unwrap().run_id, run);
}

/// Mematikan cloud juga mencabut yang sudah disetujui, walaupun nanti dinyalakan lagi.
#[test]
fn forbidding_cloud_revokes_what_was_waiting() {
    let cloud = Cloud::new();
    let (job, digest) = cloud.running(10);
    cloud.studio.ws.forbid_cloud(&cloud.studio.at(11)).unwrap();
    cloud.studio.ws.allow_cloud(&cloud.studio.at(12), &HERE).unwrap();
    assert_eq!(refusal(cloud.send(&job, &digest, 13)), EgressRefusal::NotApproved);
}

/// AC-11. Laporan yang tidak masuk akal atau ID jawaban yang diputar ulang tidak menggagalkan penutupan panggilan.
#[test]
fn an_unusable_report_becomes_unknown_instead_of_staying_open() {
    let cloud = Cloud::new();
    let ws = &cloud.studio.ws;
    let mut usage = tokens(10, 5);
    usage.reasoning = Some(6);
    for (response, usage) in [("sama", tokens(10, 5)), ("sama", tokens(10, 5)), ("lain", usage)] {
        let (job, digest) = cloud.running(10);
        let call = cloud.send(&job, &digest, 20).unwrap();
        ws.settle_cloud_call(&call, CallEnd::Completed, Some(&usage), Some(response), T0 + 30).unwrap();
        ws.finish_run(&job.run_id, Finish::Succeeded { text: "x" }, T0 + 30).unwrap();
    }
    let ledger = ws.usage(&LedgerFilter::default()).unwrap();
    assert_eq!((ledger.reported, ledger.unknown, ledger.total), (1, 2, 15));
}

/// AC-11. Aplikasi mati sesudah pengiriman. Tidak ada yang dikirim ulang.
#[test]
fn a_crash_after_sending_leaves_one_unknown_call() {
    let mut cloud = Cloud::new();
    let (job, digest) = cloud.running(10);
    cloud.send(&job, &digest, 20).unwrap();
    cloud.studio.reopen();
    assert_eq!(cloud.studio.ws.recover_runs(T0 + 40).unwrap(), 1);
    assert_eq!(cloud.studio.ws.claim_cloud_run(&cloud.studio.at(41), false).unwrap(), None);
    let detail = cloud.studio.ws.task_detail(&job.task_id).unwrap();
    assert_eq!(detail.runs[0].status, RunStatus::Interrupted);
    assert_eq!(detail.runs[0].calls[0].usage_state, UsageState::Unknown);
}

#[test]
fn a_limited_run_remembers_when_to_try_again() {
    let cloud = Cloud::new();
    let (job, _) = cloud.running(10);
    let finish = Finish::Limited { retry_at_ms: Some(T0 + 90_000) };
    cloud.studio.ws.finish_run(&job.run_id, finish, T0 + 20).unwrap();
    let detail = cloud.studio.ws.task_detail(&job.task_id).unwrap();
    let run = &detail.runs[0];
    assert_eq!(
        (run.status, run.error_code.as_deref(), run.retry_at_ms),
        (RunStatus::Failed, Some("RATE_LIMITED"), Some(T0 + 90_000))
    );
    assert_eq!(cloud.studio.seen(&job.task_id).status, TaskStatus::Ready);
}
