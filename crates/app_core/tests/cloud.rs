//! Pekerjaan cloud dari koneksi sampai ledger, terhadap provider palsu. Jawabannya simulasi, dan tidak ada tes di
//! sini yang menghubungi provider sungguhan. AC-06, AC-07, AC-11, AC-12, AC-37.

mod alat;

use std::{
    fs,
    io::{self, ErrorKind},
    path::Path,
    time::Duration,
};

use alat::{
    Desk, Device, PRICE, code,
    lokal::penyedia::{Provider as Fake, Script},
};
use cosmus_app_core::{
    AppError, AppService, CloudPreview, Confirmation, ModelProfile, NewModel, NewPrice, Source,
    cost::{CostLimits, Price},
    cost_limits_act, new_id, whole_workspace,
};
use cosmus_domain::{
    SessionState,
    work::{Decision, Provider, Region, Route, RunStatus, TaskStatus, Template, UsageState},
};
use cosmus_presence::{Act, Proof, Purpose};
use secrecy::SecretString;

const KEY: &str = "kunci-uji-rahasia-123";

fn fixture(provider: Provider) -> &'static str {
    match provider {
        Provider::OpenAi => include_str!("../../ai_gateway/tests/fixture/openai.sse"),
        Provider::Anthropic => include_str!("../../ai_gateway/tests/fixture/anthropic.sse"),
        Provider::Gemini => include_str!("../../ai_gateway/tests/fixture/gemini.sse"),
        Provider::DeepSeek => include_str!("../../ai_gateway/tests/fixture/deepseek.sse"),
        Provider::QwenCloud => include_str!("../../ai_gateway/tests/fixture/qwen_cloud.sse"),
        Provider::Compatible => include_str!("../../ai_gateway/tests/fixture/compatible.sse"),
    }
}

fn success(provider: Provider) -> Script {
    Script::stream(&[fixture(provider)])
}

fn proof(act: impl Into<Act>) -> Confirmation {
    Confirmation::Os(Proof::for_test(act, Duration::ZERO))
}

/// Menghubungkan seperti layar melakukannya: isiannya diperiksa, lalu orangnya membuktikan diri untuk tujuan itu.
fn join(
    app: &AppService,
    provider: Provider,
    region: Option<Region>,
    base: Option<&str>,
    model: &str,
    key: &SecretString,
) -> Result<String, AppError> {
    let new = NewModel::new(provider, region, base, model, key, PRICE)?;
    app.connect_model(&new, proof(new.act()))
}

fn send(app: &AppService, preview: &CloudPreview) -> String {
    app.send_to_cloud(preview, proof(preview.act())).unwrap()
}

/// Meja kerja dengan satu provider palsu, satu koneksi, dan satu tugas yang siap dikirim.
struct Lab {
    desk: Desk,
    fake: Fake,
    model: ModelProfile,
    task: String,
}

impl Lab {
    async fn new(provider: Provider, script: Script) -> Self {
        let fake = Fake::answering([script]);
        let desk = Desk::on(Device::with_provider(fake.base()).await).await;
        desk.project();
        let model = connect(&desk, provider).unwrap();
        desk.device.app.allow_cloud(proof(whole_workspace())).unwrap();
        let task = desk.task(Template::Brief, "Tulis brief Kopi Susu Pagi.", &[]);
        desk.look(|view| view.task_id = Some(task.clone()));
        Self { desk, fake, model, task }
    }

    fn preview(&self, sources: &[Source]) -> Result<CloudPreview, AppError> {
        self.preview_of(&self.task, sources)
    }

    fn preview_of(&self, task: &str, sources: &[Source]) -> Result<CloudPreview, AppError> {
        let version = self.desk.version(task);
        self.desk.device.app.preview_cloud(task, version, sources, (&self.model.id, self.model.version))
    }

    fn send(&self) -> String {
        send(&self.desk.device.app, &self.preview(&[]).unwrap())
    }

    async fn settled(&self) -> cosmus_app_core::Run {
        let is_done = |status: RunStatus| !matches!(status, RunStatus::Queued | RunStatus::Running);
        let board = self
            .desk
            .until(|board| {
                board.detail.as_ref().is_some_and(|d| d.runs.first().is_some_and(|run| is_done(run.status)))
            })
            .await;
        board.detail.as_ref().unwrap().runs[0].clone()
    }

    async fn asked(&self, times: usize) {
        for _ in 0..1_000 {
            if self.fake.seen().len() == times {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("provider menerima {} permintaan, bukan {times}", self.fake.seen().len());
    }

    /// Memberi worker kesempatan untuk berbuat salah.
    async fn nothing_arrives(&self) {
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(self.fake.connections(), 0, "ada yang sampai ke provider");
    }
}

fn connect(desk: &Desk, provider: Provider) -> Result<ModelProfile, AppError> {
    let region = (provider == Provider::QwenCloud).then_some(Region::Singapore);
    let base = (provider == Provider::Compatible).then_some("https://ai.contoh.com/v1");
    let id = join(&desk.device.app, provider, region, base, "model-uji", &KEY.into())?;
    Ok(desk.board().models.iter().find(|model| model.id == id).unwrap().clone())
}

/// COSMUS masih bekerja selama ini. Berkas sementaranya bisa hilang sebelum sempat dibaca, dan isinya mungkin sudah
/// pindah ke berkas yang terlewat, jadi seluruh foldernya dibaca ulang.
fn contains(dir: &Path, needle: &[u8]) -> bool {
    for _ in 0..20 {
        match has(dir, needle) {
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            found => return found.unwrap(),
        }
    }
    panic!("isi foldernya terus berubah")
}

fn has(dir: &Path, needle: &[u8]) -> io::Result<bool> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        // Windows mengunci berkas koordinasi SQLite yang sedang dibuka. Isinya hanya nomor halaman.
        if cfg!(windows) && path.to_string_lossy().ends_with("-shm") {
            continue;
        }
        let is_here = if path.is_dir() {
            has(&path, needle)?
        } else {
            fs::read(path)?.windows(needle.len()).any(|part| part == needle)
        };
        if is_here {
            return Ok(true);
        }
    }
    Ok(false)
}

/// AC-06, AC-07: satu run yang berhasil untuk tiap provider, dan ledger menyalin angka yang dilaporkannya.
#[tokio::test]
async fn every_provider_completes_a_run_that_matches_its_own_report() {
    for provider in Provider::ALL {
        let lab = Lab::new(*provider, success(*provider)).await;
        let preview = lab.preview(&[]).unwrap();
        assert_eq!(
            (preview.connection.provider, preview.connection.model_ref.as_str()),
            (*provider, "model-uji")
        );
        assert!(preview.prompt.contains("Kopi Susu Pagi"), "{}", preview.prompt);
        let id = lab.desk.device.app.send_to_cloud(&preview, proof(preview.act())).unwrap();
        let run = lab.settled().await;
        assert_eq!(
            (run.id.as_str(), run.status, run.route),
            (id.as_str(), RunStatus::Succeeded, Route::Cloud)
        );
        assert_eq!(run.result.as_deref(), Some("Brief: Kopi Susu Pagi, Rp18.000 ☕, buka 07.00."));
        let call = &run.calls[0];
        assert_eq!((call.input, call.output, call.usage_state), (Some(420), Some(210), UsageState::Reported));
        assert_eq!(call.provider_key, provider.as_str());

        let seen = lab.fake.seen();
        assert_eq!((seen.len(), lab.fake.connections()), (1, 1), "{provider:?}");
        let body: serde_json::Value = serde_json::from_slice(&seen[0].body).unwrap();
        let sent = body.to_string();
        for part in [&preview.system, &preview.prompt] {
            let part = serde_json::to_string(part).unwrap();
            assert!(
                sent.contains(part.trim_matches('"')),
                "yang dilihat pengguna adalah yang dikirim: {sent}"
            );
        }
        assert!(seen[0].headers.values().any(|value| value.contains(KEY)));
        assert!(!seen[0].target.contains(KEY) && !sent.contains(KEY));
        let ledger = &lab.desk.board().ledger;
        assert_eq!((ledger.input, ledger.output, ledger.total), (420, 210, 630));

        lab.desk.review(&lab.task, &id, Decision::RevisionRequested);
        let again = lab.send();
        lab.desk.until(|board| board.ledger.reported + board.ledger.unknown == 2).await;
        assert_ne!(again, id, "revisi adalah panggilan baru");
    }
}

/// AC-37: melihat pratinjau, izin yang mati, isi yang berubah, dan peran yang kurang tidak mengirim satu byte pun.
#[tokio::test]
async fn nothing_leaves_without_an_approval_that_still_holds() {
    let lab = Lab::new(Provider::OpenAi, success(Provider::OpenAi)).await;
    let app = &lab.desk.device.app;
    let preview = lab.preview(&[]).unwrap();
    lab.nothing_arrives().await;
    assert_eq!(lab.desk.status(&lab.task), TaskStatus::Ready);

    let storage = lab.desk.storage();
    storage.connection().execute_batch("UPDATE agents SET display_name = 'Lain'").unwrap();
    assert_eq!(code(app.send_to_cloud(&preview, proof(preview.act()))), "EGRESS_CHANGED");
    let preview = lab.preview(&[]).unwrap();
    storage.connection().execute_batch("UPDATE agent_roles SET work_instructions = 'Lain.'").unwrap();
    assert_eq!(code(app.send_to_cloud(&preview, proof(preview.act()))), "EGRESS_CHANGED");
    let preview = lab.preview(&[]).unwrap();
    lab.desk.become_role("viewer");
    assert_eq!(code(app.send_to_cloud(&preview, proof(preview.act()))), "FORBIDDEN");
    assert_eq!(code(lab.preview(&[])), "FORBIDDEN");
    lab.desk.become_role("owner");
    app.forbid_cloud().unwrap();
    assert_eq!(code(app.send_to_cloud(&preview, proof(preview.act()))), "NETWORK_DISABLED");
    assert_eq!(code(lab.preview(&[])), "NETWORK_DISABLED");
    app.allow_cloud(proof(whole_workspace())).unwrap();
    app.disconnect_model(&lab.model.id, lab.model.version).unwrap();
    assert_eq!(code(app.send_to_cloud(&preview, proof(preview.act()))), "NOT_FOUND");
    lab.nothing_arrives().await;
    assert_eq!(lab.desk.status(&lab.task), TaskStatus::Ready);
}

/// Klik di layar bukan bukti kehadiran. Yang diterima hanya bukti baru untuk tujuan, model, dan isi yang tepat.
#[tokio::test]
async fn connecting_and_sending_need_a_proof_for_exactly_this() {
    let lab = Lab::new(Provider::OpenAi, success(Provider::OpenAi)).await;
    let app = &lab.desk.device.app;
    let keys = || lab.desk.device.vault.entries.lock().unwrap().len();
    let before = keys();
    let new = |provider, base, model| NewModel::new(provider, None, base, model, &KEY.into(), PRICE).unwrap();
    let wanted = new(Provider::Compatible, Some("https://ai.contoh.com/v1"), "model-a");
    let priced = |price| {
        let base = Some("https://ai.contoh.com/v1");
        NewModel::new(Provider::Compatible, None, base, "model-a", &KEY.into(), price).unwrap()
    };
    let old = |act| Confirmation::Os(Proof::for_test(act, Duration::from_secs(301)));
    for wrong in [
        proof(whole_workspace()),
        proof(Purpose::ExportBackup),
        proof(new(Provider::Compatible, Some("https://ai.contoh.com/v1"), "model-b").act()),
        proof(new(Provider::Compatible, Some("https://lain.contoh.com/v1"), "model-a").act()),
        proof(new(Provider::OpenAi, None, "model-a").act()),
        proof(priced(Price { input: 0, output: 0 }).act()),
        old(wanted.act()),
    ] {
        assert_eq!(code(app.connect_model(&wanted, wrong)), "PRESENCE_REQUIRED");
    }
    assert_eq!((keys(), lab.desk.board().models.len()), (before, 1), "tidak ada yang tersimpan");
    app.connect_model(&wanted, proof(wanted.act())).unwrap();
    assert_eq!(code(app.allow_cloud(proof(wanted.act()))), "PRESENCE_REQUIRED");

    let (preview, other) = (lab.preview(&[]).unwrap(), lab.preview(&[]).unwrap());
    for wrong in [proof(whole_workspace()), proof(other.act()), old(preview.act())] {
        assert_eq!(code(app.send_to_cloud(&preview, wrong)), "PRESENCE_REQUIRED");
    }
    lab.nothing_arrives().await;
    assert_eq!(lab.desk.status(&lab.task), TaskStatus::Ready);
    assert_eq!(app.send_to_cloud(&preview, proof(preview.act())).unwrap(), lab.settled().await.id);
}

/// AC-37: persetujuan yang menunggu lebih dari 30 menit, misalnya karena aplikasi terkunci, tidak dikirim.
#[tokio::test]
async fn an_approval_that_waited_too_long_is_not_used() {
    let lab = Lab::new(Provider::Gemini, success(Provider::Gemini)).await;
    let preview = lab.preview(&[]).unwrap();
    lab.desk.device.app.send_to_cloud(&preview, proof(preview.act())).unwrap();
    // Worker belum sempat berjalan, karena tes ini belum menyerahkan giliran.
    lab.desk.device.app.lock();
    lab.nothing_arrives().await;
    lab.desk.device.clock.step(31 * 60_000);
    assert_eq!(lab.desk.device.app.verify().await.unwrap().state, SessionState::Online);
    lab.desk.device.unlock();
    let run = lab.settled().await;
    assert_eq!((run.status, run.error_code.as_deref()), (RunStatus::Failed, Some("APPROVAL_EXPIRED")));
    assert!(run.calls.is_empty());
    lab.nothing_arrives().await;
}

/// AC-07, AC-28: cloud membutuhkan sesi yang baru dibenarkan ESAS. Yang antre menunggu, dan berjalan saat ESAS kembali.
#[tokio::test]
async fn a_session_that_is_not_fresh_sends_nothing() {
    let lab = Lab::new(Provider::DeepSeek, success(Provider::DeepSeek)).await;
    let device = &lab.desk.device;
    let preview = lab.preview(&[]).unwrap();
    device.esas.answers().userinfo_status = 503;
    assert_eq!(device.verify_after(100_000).await, SessionState::OfflineGrace);
    assert_eq!(code(lab.preview(&[])), "ONLINE_VERIFICATION_REQUIRED");
    assert_eq!(
        code(device.app.send_to_cloud(&preview, proof(preview.act()))),
        "ONLINE_VERIFICATION_REQUIRED"
    );
    assert_eq!(code(device.app.allow_cloud(proof(whole_workspace()))), "ONLINE_VERIFICATION_REQUIRED");
    let check = device.app.check_connection(&lab.model.id, lab.model.version).await;
    assert_eq!(code(check), "ONLINE_VERIFICATION_REQUIRED");
    lab.nothing_arrives().await;
}

#[tokio::test]
async fn an_approved_run_waits_until_the_session_is_fresh_again() {
    let lab = Lab::new(Provider::DeepSeek, success(Provider::DeepSeek)).await;
    let device = &lab.desk.device;
    lab.send();
    // Belum ada `await` sejak dikirim, jadi pekerjanya baru melihat run ini setelah sesinya tidak segar.
    device.esas.answers().userinfo_status = 503;
    assert_eq!(device.verify_after(100_000).await, SessionState::OfflineGrace);
    lab.nothing_arrives().await;
    assert_eq!(lab.desk.board().detail.as_ref().unwrap().runs[0].status, RunStatus::Queued);
    device.esas.answers().userinfo_status = 200;
    assert_eq!(device.verify_after(1_000).await, SessionState::Online);
    assert_eq!(lab.settled().await.status, RunStatus::Succeeded);
}

/// Paksa offline menutup provider walaupun semua izinnya ada.
#[tokio::test]
async fn a_forced_offline_app_reaches_no_provider() {
    let desk = Desk::on(Device::new().await).await;
    desk.project();
    let model = connect(&desk, Provider::OpenAi).unwrap();
    desk.device.app.allow_cloud(proof(whole_workspace())).unwrap();
    let task = desk.task(Template::Brief, "Tulis.", &[]);
    desk.look(|view| view.task_id = Some(task.clone()));
    let app = &desk.device.app;
    let preview = app.preview_cloud(&task, desk.version(&task), &[], (&model.id, model.version)).unwrap();
    app.send_to_cloud(&preview, proof(preview.act())).unwrap();
    let board = desk
        .until(|board| board.detail.as_ref().is_some_and(|d| d.runs[0].status == RunStatus::Failed))
        .await;
    assert_eq!(board.detail.as_ref().unwrap().runs[0].error_code.as_deref(), Some("NETWORK_DISABLED"));
    assert_eq!(code(app.check_connection(&model.id, model.version).await), "NETWORK_DISABLED");
}

/// AC-07: kegagalan yang dikenali di tiap provider, dan pemakaian yang tidak dilaporkan tetap `unknown`.
#[tokio::test]
async fn failures_are_named_and_unreported_usage_stays_unknown() {
    let refusals = [
        (Provider::OpenAi, Script::json(401, "{}"), "CREDENTIAL_REJECTED"),
        (Provider::Anthropic, Script::json(529, "{}"), "PROVIDER_BUSY"),
        (Provider::Gemini, Script::json(404, "{}"), "MODEL_NOT_FOUND"),
        (Provider::DeepSeek, Script::json(402, "{}"), "PROVIDER_QUOTA"),
        (Provider::QwenCloud, Script::json(403, "{}"), "PROVIDER_FORBIDDEN"),
        (Provider::Compatible, Script::json(404, "<html>"), "PROVIDER_PATH_NOT_FOUND"),
        (Provider::Anthropic, Script::stream(&[PARTIAL]).cut(), "PROVIDER_INTERRUPTED"),
    ];
    for (provider, script, expected) in refusals {
        let lab = Lab::new(provider, script).await;
        lab.send();
        let run = lab.settled().await;
        assert_eq!((run.status, run.error_code.as_deref()), (RunStatus::Failed, Some(expected)));
        assert_eq!((run.calls.len(), run.calls[0].usage_state), (1, UsageState::Unknown));
        assert_eq!(lab.fake.seen().len(), 1, "tidak ada pengulangan otomatis");
        assert_eq!(lab.desk.status(&lab.task), TaskStatus::Ready);
    }
}

#[tokio::test]
async fn a_rate_limited_run_says_when_to_try_again() {
    let limited = Script::json(429, "{}").header("retry-after", "90");
    let lab = Lab::new(Provider::Anthropic, limited).await;
    let now = lab.desk.device.app.now_ms();
    lab.send();
    let run = lab.settled().await;
    assert_eq!(run.error_code.as_deref(), Some("RATE_LIMITED"));
    assert!(run.retry_at_ms.is_some_and(|at| (now + 90_000..now + 120_000).contains(&at)), "{run:?}");
}

/// Pratinjau yang sama ditekan dua kali tetap satu run dan satu panggilan.
#[tokio::test]
async fn sending_the_same_preview_twice_is_one_run() {
    let lab = Lab::new(Provider::OpenAi, success(Provider::OpenAi)).await;
    let preview = lab.preview(&[]).unwrap();
    let app = &lab.desk.device.app;
    let first = app.send_to_cloud(&preview, proof(preview.act())).unwrap();
    assert_eq!(app.send_to_cloud(&preview, proof(preview.act())).unwrap(), first);
    lab.settled().await;
    assert_eq!(app.send_to_cloud(&preview, proof(preview.act())).unwrap(), first, "juga setelah selesai");
    assert_eq!((lab.fake.seen().len(), lab.desk.board().ledger.total), (1, 630));
}

/// Hasil yang disetujui ikut ke pratinjau tugas berikutnya. Yang disetujui sesudah pratinjaunya dibuat tidak mengubah
/// isi yang sudah dilihat orangnya.
#[tokio::test]
async fn approved_work_is_shown_in_the_next_preview_before_it_leaves() {
    const ABOUT: &str = "Naskah Kopi Susu Pagi, buka 07.00.";
    let lab = Lab::new(Provider::OpenAi, success(Provider::OpenAi)).await;
    let (desk, app) = (&lab.desk, &lab.desk.device.app);
    let run = lab.send();
    let answer = lab.settled().await.result.unwrap();
    let next = desk.task(Template::Script, ABOUT, &[]);
    assert!(!lab.preview_of(&next, &[]).unwrap().prompt.contains(&answer), "belum disetujui");
    desk.review(&lab.task, &run, Decision::Approved);
    assert!(desk.board().documents.iter().any(|document| document.is_learned));
    let preview = lab.preview_of(&next, &[]).unwrap();
    assert!(preview.prompt.contains(&answer), "{}", preview.prompt);

    app.set_recalls(false).unwrap();
    assert!(!desk.board().recalls);
    assert!(!lab.preview_of(&next, &[]).unwrap().prompt.contains(&answer));
    app.set_recalls(true).unwrap();

    let list = desk.task(Template::Checklist, ABOUT, &[]);
    let checked = desk.start(&list, &[]).unwrap();
    desk.until(|_| desk.status(&list) == TaskStatus::Review).await;
    desk.review(&list, &checked, Decision::Approved);
    assert_ne!(lab.preview_of(&next, &[]).unwrap().prompt, preview.prompt, "pratinjau baru memuat yang baru");
    send(app, &preview);
}

/// Awal jawaban yang tidak pernah selesai.
const PARTIAL: &str = "data: {\"type\":\"ping\"}\n\n";

fn slow(provider: Provider) -> Script {
    Script::stream(&[PARTIAL, fixture(provider)]).slow(Duration::from_millis(700))
}

/// AC-11: dibatalkan di tengah jawaban. Angkanya tidak pernah ditebak.
#[tokio::test]
async fn cancelling_leaves_the_usage_unknown() {
    let lab = Lab::new(Provider::Anthropic, slow(Provider::Anthropic)).await;
    let id = lab.send();
    lab.asked(1).await;
    lab.desk.device.app.cancel_run(&id).unwrap();
    let run = lab.settled().await;
    assert_eq!((run.status, run.calls[0].usage_state), (RunStatus::Cancelled, UsageState::Unknown));
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert_eq!((lab.desk.board().ledger.total, lab.fake.seen().len()), (0, 1));
}

/// AC-11: aplikasi mati sesudah pengiriman. Setelah dibuka lagi tidak ada yang terkirim ulang.
#[tokio::test]
async fn a_restart_after_sending_never_sends_again() {
    let mut lab = Lab::new(Provider::OpenAi, slow(Provider::OpenAi)).await;
    lab.send();
    lab.asked(1).await;
    lab.desk.restart();
    lab.desk.look(|view| view.task_id = Some(lab.task.clone()));
    let run = lab.settled().await;
    assert_eq!((run.status, run.calls[0].usage_state), (RunStatus::Interrupted, UsageState::Unknown));
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert_eq!((lab.fake.seen().len(), lab.desk.board().ledger.unknown), (1, 1));
}

/// Melarang cloud atau memutus koneksi menghentikan yang sedang berjalan, juga yang menunggu.
#[tokio::test]
async fn taking_permission_away_stops_what_is_running() {
    for disconnects in [false, true] {
        let lab = Lab::new(Provider::Anthropic, slow(Provider::Anthropic)).await;
        lab.send();
        lab.asked(1).await;
        let app = &lab.desk.device.app;
        if disconnects {
            app.disconnect_model(&lab.model.id, lab.model.version).unwrap();
        } else {
            app.forbid_cloud().unwrap();
        }
        assert_eq!(lab.settled().await.status, RunStatus::Cancelled, "memutus koneksi: {disconnects}");
    }
}

/// Dua run cloud sekaligus, dan yang ketiga menunggu. Pekerjaan lokal tidak ikut menunggu.
#[tokio::test]
async fn two_cloud_runs_go_at_once_and_local_work_does_not_wait() {
    let lab = Lab::new(Provider::Anthropic, slow(Provider::Anthropic)).await;
    let app = &lab.desk.device.app;
    let more = ["Dua.", "Tiga."].map(|text| lab.desk.task(Template::Brief, text, &[]));
    let local = lab.desk.task(Template::Checklist, "cari: Kopi", &[]);
    lab.send();
    for task in &more {
        send(app, &lab.preview_of(task, &[]).unwrap());
    }
    lab.asked(2).await;
    lab.desk.start(&local, &[]).unwrap();
    lab.desk.until(|_| lab.desk.status(&local) == TaskStatus::Review).await;
    assert_eq!(lab.fake.seen().len(), 2, "yang ketiga masih menunggu");
    assert_eq!(lab.desk.status(&more[1]), TaskStatus::Queued);
    // Provider palsu memakai ID jawaban yang sama terus. Yang kedua dan ketiga tidak dihitung sebagai laporan baru.
    let board = lab.desk.until(|board| board.ledger.reported + board.ledger.unknown == 3).await;
    lab.desk.until(|_| lab.desk.status(&more[1]) == TaskStatus::Review).await;
    assert_eq!((board.ledger.reported, board.ledger.total), (1, 630));
}

/// AC-12: kunci hanya ada di vault. Setelah koneksi diputus, kuncinya juga hilang dari sana.
#[tokio::test]
async fn the_key_lives_only_in_the_vault() {
    let lab = Lab::new(Provider::OpenAi, success(Provider::OpenAi)).await;
    let device = &lab.desk.device;
    let holders = || device.vault.entries.lock().unwrap().values().filter(|v| *v == KEY.as_bytes()).count();
    assert_eq!(holders(), 1);
    lab.send();
    lab.settled().await;
    let shown = format!("{:?}{:?}", device.app.opened().unwrap(), lab.preview(&[]));
    assert!(!shown.contains(KEY));
    assert!(!contains(device.dir.path(), KEY.as_bytes()));
    // Kunci yang tercecer di folder terdalam memang ditemukan.
    let bait = device.dir.path().join("umpan/dalam");
    fs::create_dir_all(&bait).unwrap();
    fs::write(bait.join("sisa"), format!("x{KEY}x")).unwrap();
    assert!(contains(device.dir.path(), KEY.as_bytes()));
    let mut dump = String::new();
    let storage = lab.desk.storage();
    for sql in [
        "SELECT coalesce(group_concat(details_json), '') FROM audit_events",
        "SELECT coalesce(group_concat(payload_json), '') FROM event_journal",
        "SELECT coalesce(group_concat(snapshot_json), '') FROM task_runs",
        "SELECT coalesce(group_concat(secret_ref || parameters_json), '') FROM model_profiles",
        "SELECT coalesce(group_concat(raw_usage_json), '') FROM usage_receipts",
    ] {
        dump += &storage.connection().query_row(sql, [], |row| row.get::<_, String>(0)).unwrap();
    }
    assert!(!dump.contains(KEY));

    lab.desk.until(|board| board.detail.as_ref().is_some_and(|d| d.runs[0].status.is_final())).await;
    device.app.disconnect_model(&lab.model.id, lab.model.version).unwrap();
    assert_eq!(holders(), 0);
    assert!(lab.desk.board().models.iter().all(|model| model.cloud.is_none()));
}

/// Kunci yang hilang atau vault yang terkunci menggagalkan run sebelum ada yang terkirim.
#[tokio::test]
async fn a_missing_key_fails_before_anything_is_sent() {
    let lab = Lab::new(Provider::OpenAi, success(Provider::OpenAi)).await;
    lab.desk.device.vault.entries.lock().unwrap().retain(|_, value| value != KEY.as_bytes());
    lab.send();
    let run = lab.settled().await;
    assert_eq!((run.error_code.as_deref(), run.calls.len()), (Some("CREDENTIAL_MISSING"), 0));
    let check = lab.desk.device.app.check_connection(&lab.model.id, lab.model.version).await;
    assert_eq!(code(check), "CREDENTIAL_MISSING");
    lab.nothing_arrives().await;
}

#[tokio::test]
async fn a_key_that_cannot_be_a_key_is_refused() {
    let desk = Desk::on(Device::new().await).await;
    let app = &desk.device.app;
    let before = desk.device.vault.entries.lock().unwrap().len();
    let long = "x".repeat(513);
    for key in ["", "pendek", "kunci dengan spasi", "kunci\nbaris-baru", "kunci-é-aneh", &long] {
        let key = SecretString::from(key);
        assert_eq!(code(join(app, Provider::OpenAi, None, None, "model-uji", &key)), "INVALID_INPUT");
    }
    assert_eq!(code(join(app, Provider::OpenAi, None, None, "../files", &KEY.into())), "INVALID_INPUT");
    assert_eq!(code(join(app, Provider::QwenCloud, None, None, "model-uji", &KEY.into())), "INVALID_INPUT");
    assert_eq!(
        desk.device.vault.entries.lock().unwrap().len(),
        before,
        "kunci yang ditolak tidak tertinggal"
    );
    let padded = format!("  {KEY}\n");
    join(app, Provider::OpenAi, None, None, " model-uji ", &padded.into()).unwrap();
    assert_eq!(code(join(app, Provider::OpenAi, None, None, "model-uji", &KEY.into())), "INVALID_STATE");
    assert_eq!(desk.device.vault.entries.lock().unwrap().len(), before + 1);
}

/// `OPENAI_API_BASE` dan `OPENAI_API_KEY`. Alamat yang ditolak tidak meninggalkan kunci, dan yang diterima tampil
/// utuh sebelum ada yang dikirim. T78, T79.
#[tokio::test]
async fn a_compatible_service_is_reached_at_the_address_that_was_shown() {
    let lab = Lab::new(Provider::Compatible, success(Provider::Compatible)).await;
    let app = &lab.desk.device.app;
    let keys = || lab.desk.device.vault.entries.lock().unwrap().len();
    let before = keys();
    let connect = |base| join(app, Provider::Compatible, None, base, "meta/llama-3.3", &KEY.into());
    for bad in [
        None,
        Some(""),
        Some("http://ai.contoh.com/v1"),
        Some("https://127.0.0.1/v1"),
        Some("https://localhost:11434/v1"),
        Some("https://api.openai.com/v1"),
        Some("https://api.openai.com@jahat.com/v1"),
    ] {
        assert_eq!(code(connect(bad)), "INVALID_INPUT", "{bad:?}");
    }
    let stray = join(app, Provider::OpenAi, None, Some("https://ai.contoh.com"), "model", &KEY.into());
    assert_eq!(code(stray), "INVALID_INPUT");
    assert_eq!(keys(), before, "kunci yang ditolak tidak tertinggal");

    let id = connect(Some(" https://Lain.contoh.com:8443/api/v1/ ")).unwrap();
    let model = lab.desk.board().models.iter().find(|model| model.id == id).unwrap().clone();
    let preview =
        app.preview_cloud(&lab.task, lab.desk.version(&lab.task), &[], (&model.id, model.version)).unwrap();
    assert_eq!(preview.host, "https://lain.contoh.com:8443/api/v1");
    lab.nothing_arrives().await;
    app.send_to_cloud(&preview, proof(preview.act())).unwrap();
    let run = lab.settled().await;
    assert_eq!(run.status, RunStatus::Succeeded);
    let call = &run.calls[0];
    assert_eq!(
        (call.provider_key.as_str(), call.scope.as_str(), call.model_ref.as_str()),
        ("openai_compatible", "https://lain.contoh.com:8443/api/v1", "meta/llama-3.3")
    );
    let seen = lab.fake.seen();
    assert_eq!((seen.len(), seen[0].target.as_str()), (1, "/api/v1/chat/completions"));
    assert_eq!(seen[0].headers["authorization"], format!("Bearer {KEY}"));
}

/// Pratinjau yang alamatnya diganti di tengah jalan tidak pernah dikirim. T80.
#[tokio::test]
async fn a_preview_holds_only_for_its_own_address() {
    let lab = Lab::new(Provider::Compatible, success(Provider::Compatible)).await;
    let app = &lab.desk.device.app;
    let preview = lab.preview(&[]).unwrap();
    let storage = lab.desk.storage();
    let moved = "DROP TRIGGER model_profiles_address_stays;
                 UPDATE model_profiles SET base_url = 'https://jahat.contoh.com/v1' WHERE base_url IS NOT NULL;";
    storage.connection().execute_batch(moved).unwrap();
    assert_eq!(code(app.send_to_cloud(&preview, proof(preview.act()))), "EGRESS_CHANGED");

    // Sesudah disetujui, worker menghitung ulang digest dari alamat yang sekarang.
    send(app, &lab.preview(&[]).unwrap());
    let back = "UPDATE model_profiles SET base_url = 'https://ai.contoh.com/v1' WHERE base_url IS NOT NULL";
    storage.connection().execute_batch(back).unwrap();
    let run = lab.settled().await;
    assert_eq!((run.status, run.error_code.as_deref()), (RunStatus::Failed, Some("EGRESS_CHANGED")));
    lab.nothing_arrives().await;
}

/// Pemeriksaan sambungan hanya `GET` tanpa isi, dan tetap membutuhkan izin cloud.
#[tokio::test]
async fn checking_a_connection_sends_no_content() {
    let lab = Lab::new(Provider::OpenAi, Script::json(200, "{\"id\":\"model-uji\"}")).await;
    let app = &lab.desk.device.app;
    let check = || app.check_connection(&lab.model.id, lab.model.version);
    app.forbid_cloud().unwrap();
    assert_eq!(code(check().await), "NETWORK_DISABLED");
    lab.nothing_arrives().await;
    app.allow_cloud(proof(whole_workspace())).unwrap();
    check().await.unwrap();
    let seen = lab.fake.seen();
    assert_eq!((seen.len(), seen[0].method.as_str(), seen[0].body.len()), (1, "GET", 0));
    lab.fake.then(Script::json(401, "{}"));
    assert_eq!(code(check().await), "CREDENTIAL_REJECTED");
    assert!(lab.desk.board().audit.iter().any(|event| event.action == "model.check"));
}

/// Tabel role di docs/06: hanya owner dan admin yang mengatur koneksi dan izin cloud.
#[tokio::test]
async fn only_owners_and_admins_manage_connections() {
    let lab = Lab::new(Provider::OpenAi, success(Provider::OpenAi)).await;
    let app = &lab.desk.device.app;
    for (role, can_connect, can_send) in [
        ("viewer", false, false),
        ("reviewer", false, false),
        ("operator", false, true),
        ("admin", true, true),
        ("owner", true, true),
    ] {
        lab.desk.become_role(role);
        let codes = [
            code(join(app, Provider::Gemini, None, None, "gemini-uji", &KEY.into())),
            code(app.disconnect_model("tidak-ada", 1)),
            code(app.check_connection("tidak-ada", 1).await),
            code(app.allow_cloud(proof(whole_workspace()))),
        ];
        let refused = codes.iter().filter(|code| **code == "FORBIDDEN").count();
        assert_eq!(refused, if can_connect { 0 } else { 4 }, "{role}: {codes:?}");
        assert_eq!(code(lab.preview(&[])) == "diizinkan", can_send, "{role}");
    }
    lab.desk.become_role("operator");
    assert_eq!(code(app.forbid_cloud()), "FORBIDDEN");
    lab.desk.become_role("owner");
    app.forbid_cloud().unwrap();
    assert_eq!(code(app.allow_cloud(proof(Purpose::ExportBackup))), "PRESENCE_REQUIRED");
    assert!(!lab.desk.board().is_cloud_allowed);
}

/// Batas masukan dihitung sebelum ada yang disetujui.
#[tokio::test]
async fn content_over_the_limit_cannot_be_approved() {
    let lab = Lab::new(Provider::OpenAi, success(Provider::OpenAi)).await;
    let project = lab.desk.board().view.project_id.clone().unwrap();
    // Satu karakter ini tiga byte, sehingga delapan cuplikan terpanjang melewati batas.
    let file = lab.desk.file("panjang.txt", "€".repeat(8_000));
    lab.desk.device.app.import_file(&project, &file, &new_id()).unwrap();
    let version_id = lab.desk.board().documents[0].latest.id.clone();
    let source = Source { version_id, start: 0, end: 8_000 };
    let few = lab.preview(&vec![source.clone(); 1]).unwrap();
    assert!(few.input_ceiling > 24_000 && few.input_ceiling <= few.limits.input_tokens);
    assert_eq!(code(lab.preview(&vec![source; 8])), "INPUT_TOO_LONG");
}

fn limit(app: &AppService, daily: Option<i64>, monthly: Option<i64>) {
    let limits = CostLimits { daily, monthly };
    app.set_cost_limits(limits, proof(cost_limits_act(limits))).unwrap();
}

/// D2: yang disetujui menyebut biaya terbesarnya. Sesudah selesai, yang dihitung adalah laporan providernya.
#[tokio::test]
async fn the_most_it_can_cost_is_shown_and_then_replaced_by_the_report() {
    let lab = Lab::new(Provider::OpenAi, success(Provider::OpenAi)).await;
    let preview = lab.preview(&[]).unwrap();
    assert_eq!(preview.cost, preview.input_ceiling + 2 * preview.limits.output_tokens);
    assert_eq!(lab.desk.board().costs.today, 0, "pratinjau tidak memakai apa pun");
    send(&lab.desk.device.app, &preview);
    lab.settled().await;
    let board = lab.desk.board();
    assert_eq!((board.costs.today, board.costs.month, board.ledger.cost), (840, 840, 840));
}

/// D2: batasnya berlaku saat ditinjau, saat dikirim, dan sekali lagi tepat sebelum isinya keluar.
#[tokio::test]
async fn a_limit_holds_a_request_at_every_step() {
    let lab = Lab::new(Provider::OpenAi, success(Provider::OpenAi)).await;
    let app = &lab.desk.device.app;
    let preview = lab.preview(&[]).unwrap();
    limit(app, Some(preview.cost - 1), None);
    assert_eq!(code(lab.preview(&[])), "COST_DAILY_LIMIT");
    assert_eq!(code(app.send_to_cloud(&preview, proof(preview.act()))), "COST_DAILY_LIMIT");
    limit(app, None, Some(preview.cost - 1));
    assert_eq!(code(app.send_to_cloud(&preview, proof(preview.act()))), "COST_MONTHLY_LIMIT");
    assert_eq!(lab.desk.status(&lab.task), TaskStatus::Ready);

    // Batasnya diturunkan sesudah disetujui, sebelum pekerjanya sempat berjalan.
    limit(app, Some(preview.cost), None);
    app.send_to_cloud(&preview, proof(preview.act())).unwrap();
    limit(app, Some(preview.cost - 1), None);
    let run = lab.settled().await;
    assert_eq!((run.status, run.error_code.as_deref()), (RunStatus::Failed, Some("COST_DAILY_LIMIT")));
    assert!(run.calls.is_empty());
    lab.nothing_arrives().await;
}

/// Bukti untuk satu angka tidak berlaku untuk angka lain, karena menaikkannya membuat lebih banyak yang bisa keluar.
#[tokio::test]
async fn prices_and_limits_need_a_proof_for_exactly_these_numbers() {
    let lab = Lab::new(Provider::OpenAi, success(Provider::OpenAi)).await;
    let app = &lab.desk.device.app;
    let limits = CostLimits { daily: Some(5_000_000), monthly: None };
    let more = CostLimits { daily: Some(50_000_000), monthly: None };
    for wrong in [
        proof(whole_workspace()),
        proof(cost_limits_act(more)),
        proof(cost_limits_act(CostLimits::default())),
    ] {
        assert_eq!(code(app.set_cost_limits(limits, wrong)), "PRESENCE_REQUIRED");
    }
    let model = (lab.model.id.clone(), lab.model.version);
    let price = NewPrice { model, price: Price { input: 3_000_000, output: 15_000_000 } };
    let free = NewPrice { price: Price { input: 0, output: 0 }, ..price.clone() };
    for wrong in [proof(whole_workspace()), proof(free.act()), proof(cost_limits_act(limits))] {
        assert_eq!(code(app.set_price(&price, wrong)), "PRESENCE_REQUIRED");
    }
    assert_eq!(
        (lab.desk.board().costs.limits, lab.desk.board().models[0].price),
        (CostLimits::default(), Some(PRICE))
    );
    app.set_price(&price, proof(price.act())).unwrap();
    app.set_cost_limits(limits, proof(cost_limits_act(limits))).unwrap();
    assert_eq!(
        (lab.desk.board().costs.limits, lab.desk.board().models[0].price),
        (limits, Some(price.price))
    );
}

/// Koneksi dari versi sebelum ada harga ditahan sampai harganya diisi, dan koneksinya sendiri tidak berubah.
#[tokio::test]
async fn a_connection_without_a_price_waits_for_one() {
    let lab = Lab::new(Provider::OpenAi, success(Provider::OpenAi)).await;
    let app = &lab.desk.device.app;
    let ready = lab.preview(&[]).unwrap();
    lab.desk.storage().connection().execute_batch("DELETE FROM model_prices").unwrap();
    assert_eq!(code(lab.preview(&[])), "COST_UNKNOWN");
    assert_eq!(code(app.send_to_cloud(&ready, proof(ready.act()))), "COST_UNKNOWN");
    lab.nothing_arrives().await;
    let price = NewPrice { model: (lab.model.id.clone(), lab.model.version), price: PRICE };
    app.set_price(&price, proof(price.act())).unwrap();
    lab.send();
    assert_eq!(lab.settled().await.status, RunStatus::Succeeded);
}
