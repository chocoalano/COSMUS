//! Setiap keadaan sesi, kunci, dan kegagalan punya kalimat yang benar.

use std::time::Duration;

use cosmus_app_core::{
    Action, AddressError, AgendaAccess, AppError, Barred, BlockReason, BotError, Call, Control, ControlKind,
    CrewError, Delivery, ImportError, ImportNotes, LeftOut, LockReason, LoginError, Mark, Pages, PickedFile,
    PinError, Place, Reason, RejectedMission, RejectedPlan, RuleError, RuleFilter, RuleMatch, Run,
    SIMULATION, ServiceError, SessionError, SessionState, SettingsError, Side, Signer, Skill, SourceKey,
    SourceState, Status, StepDenied, StoreError, Stroke, SuggestError, UpdateError, WorkflowError,
    automation::{ActionKey, FlowStatus, Risk, StepStatus},
    connector::{CallStatus, ToolUse},
    notices::{Category, Hours, MatchEnd, NoticeState, Priority},
    rules::{Provider, Route, RunStatus, UsageState},
};
use cosmus_desktop::text::{self, Tone};

const HOUR: i64 = 3_600_000;

fn status(state: SessionState, reason: Option<&str>, grace_left_ms: Option<i64>) -> Status {
    Status {
        state,
        reason: reason.map(Into::into),
        session_id: None,
        account: None,
        grace_left_ms,
        needs_sign_in: false,
        lock: None,
    }
}

#[test]
fn the_session_label_follows_the_state() {
    let label = |status: &Status| text::session(status).text;
    assert_eq!(label(&status(SessionState::Online, None, Some(168 * HOUR))), "Terverifikasi");
    let offline = |hours| label(&status(SessionState::OfflineGrace, None, Some(hours)));
    assert_eq!(offline(167 * HOUR), "Offline · sisa 6 hari");
    assert_eq!(offline(24 * HOUR), "Offline · sisa 1 hari");
    assert_eq!(offline(24 * HOUR - 1), "Offline · sisa 23 jam");
    assert_eq!(offline(HOUR - 1), "Offline · sisa kurang dari 1 jam");
    assert_eq!(label(&status(SessionState::Expired, None, None)), "Perlu masuk ulang");
    assert_eq!(label(&status(SessionState::Revoked, None, None)), "Akses dicabut");

    // Refresh token hilang: masih bisa bekerja offline, tetapi pengguna harus tahu.
    let lost = Status { needs_sign_in: true, ..status(SessionState::OfflineGrace, None, Some(50 * HOUR)) };
    assert_eq!(label(&lost), "Perlu masuk ulang");
    assert!(text::session_detail(&lost).contains("sisa 2 hari"));
}

/// Alasan penutupan dari `sso_client::session`. Alasan yang tidak dikenal tetap menghasilkan kalimat.
#[test]
fn every_closed_session_explains_itself() {
    let closed = |state, reason| text::closed(&status(state, reason, None));
    assert!(closed(SessionState::SignedOut, None).is_none(), "perangkat baru tidak perlu alasan");
    let mut texts = Vec::new();
    for (state, reason, tone) in [
        (SessionState::SignedOut, "user", Tone::Info),
        (SessionState::Expired, "grace_ended", Tone::Attention),
        (SessionState::Expired, "clock_rollback", Tone::Attention),
        (SessionState::Revoked, "grant_refused", Tone::Danger),
        (SessionState::Revoked, "client_disabled", Tone::Danger),
        (SessionState::Revoked, "no_access", Tone::Danger),
        (SessionState::Revoked, "account_mismatch", Tone::Danger),
        (SessionState::Revoked, "alasan-baru", Tone::Danger),
        (SessionState::Expired, "alasan-baru", Tone::Attention),
    ] {
        let notice = closed(state, Some(reason)).unwrap_or_else(|| panic!("{reason} tanpa kalimat"));
        assert_eq!(notice.tone, tone, "{reason}");
        assert!(!notice.text.contains(reason), "kode mentah tampil: {}", notice.text);
        texts.push(notice.text);
    }
    texts.sort();
    texts.dedup();
    assert_eq!(texts.len(), 9, "tiap alasan berbeda");
}

#[test]
fn failures_name_what_to_do() {
    let error = |error: AppError| text::app_error(&error).text;
    assert!(error(LoginError::CallbackPortBusy.into()).contains("17811, 23811, dan 29811"));
    assert!(error(LoginError::NoAccess.into()).contains("Minta admin organisasi"));
    assert_eq!(error(SessionError::VaultUnavailable.into()), error(StoreError::VaultUnavailable.into()));
    let settings = text::settings_error(&SettingsError::Missing("COSMUS_DEV_SSO_ISSUER"));
    assert!(settings.contains("COSMUS_DEV_SSO_ISSUER") && settings.contains(".env.example"));
    assert_eq!(text::clock(Duration::from_secs(245)), "4:05");
    assert!(text::lock(LockReason::Slept, 15).contains("tidur"));
    assert!(text::lock(LockReason::Idle, 5).contains("5 menit"));
}

/// Rincian dari OS atau SQL bisa memuat path dan isi data, jadi tidak pernah tampil.
#[test]
fn internal_details_stay_out_of_messages() {
    let error = StoreError::Io(std::io::Error::other("PENANDA /Users/seseorang"));
    let shown = text::app_error(&error.into()).text;
    assert!(!shown.contains("PENANDA"), "{shown}");
}

#[test]
fn a_disabled_pin_points_to_the_browser() {
    assert_eq!(text::pin_error(PinError::Wrong { left: 4 }).text, "PIN salah. Sisa 4 percobaan.");
    for error in [PinError::Wrong { left: 0 }, PinError::Disabled] {
        assert!(text::pin_error(error).text.contains("lewat browser"));
    }
}

/// Alasan dan kode yang ditulis penyimpanan serta worker. Yang tidak dikenal tetap menghasilkan kalimat.
#[test]
fn every_change_of_a_task_explains_itself() {
    let known = [
        "task.created",
        "task.edited",
        "task.archived",
        "rule.drafted",
        "run.queued",
        "run.started",
        "run.succeeded",
        "run.failed",
        "run.cancelled",
        "run.interrupted",
        "review.approved",
        "review.revision_requested",
    ];
    let mut sentences: Vec<_> = known.iter().map(|reason| text::change_reason(reason)).collect();
    assert!(!sentences.contains(&text::change_reason("alasan-baru")));
    sentences.sort_unstable();
    sentences.dedup();
    assert_eq!(sentences.len(), known.len(), "tiap alasan punya kalimat sendiri");

    let local = [
        "INPUT_TOO_LONG",
        "MODEL_TIMEOUT",
        "RUNTIME_UNAVAILABLE",
        "RUNTIME_DAMAGED",
        "MODEL_FILE_MISSING",
        "MODEL_INCOMPATIBLE",
        "MEMORY_LIMIT",
        "OUTPUT_LIMIT",
        "PROVIDER_ERROR",
        "INTERRUPTED",
        "FORBIDDEN",
        "VERSION_CONFLICT",
        "STORAGE_UNAVAILABLE",
    ];
    let cloud = [
        "INPUT_TOO_LONG",
        "MODEL_TIMEOUT",
        "PROVIDER_ERROR",
        "INTERRUPTED",
        "FORBIDDEN",
        "VERSION_CONFLICT",
        "STORAGE_UNAVAILABLE",
        "NETWORK_DISABLED",
        "COST_UNKNOWN",
        "COST_DAILY_LIMIT",
        "COST_MONTHLY_LIMIT",
        "ONLINE_VERIFICATION_REQUIRED",
        "APPROVAL_REQUIRED",
        "APPROVAL_EXPIRED",
        "EGRESS_CHANGED",
        "PROVIDER_UNREACHABLE",
        "PROVIDER_ADDRESS_REFUSED",
        "CREDENTIAL_REJECTED",
        "CREDENTIAL_MISSING",
        "VAULT_UNAVAILABLE",
        "PROVIDER_FORBIDDEN",
        "PROVIDER_QUOTA",
        "MODEL_NOT_FOUND",
        "RATE_LIMITED",
        "PROVIDER_REJECTED",
        "PROVIDER_BUSY",
        "MODEL_REFUSED",
        "OUTPUT_LIMIT",
        "PROVIDER_INTERRUPTED",
    ];
    for (route, codes) in [(Route::Gguf, &local[..]), (Route::Cloud, &cloud[..])] {
        let mut sentences: Vec<_> = codes.iter().map(|code| text::run_error(code, route)).collect();
        assert!(!sentences.contains(&text::run_error("KODE_BARU", route)));
        sentences.sort_unstable();
        sentences.dedup();
        assert_eq!(sentences.len(), codes.len(), "{route:?}");
    }
    assert!(text::run_error("MODEL_TIMEOUT", Route::Gguf).contains("sepuluh menit"));
    assert!(text::run_error("MODEL_TIMEOUT", Route::Cloud).contains("lima menit"));
}

/// Jeda dari provider disebut sebagai jam, bukan sebagai kode.
#[test]
fn a_limited_run_says_when_to_try_again() {
    let run = |error_code: Option<&str>, retry_at_ms| Run {
        id: "r".into(),
        status: RunStatus::Failed,
        route: Route::Cloud,
        queued_at_ms: 0,
        finished_at_ms: None,
        error_code: error_code.map(Into::into),
        retry_at_ms,
        partial: None,
        result: None,
        sources: Vec::new(),
        calls: Vec::new(),
        review: None,
        workflow_id: None,
        is_check: false,
    };
    let at = 1_798_185_600_000;
    let known = text::run_failure(&run(Some("RATE_LIMITED"), Some(at))).unwrap();
    assert!(known.contains(&text::when(at)), "{known}");
    let unknown = text::run_failure(&run(Some("RATE_LIMITED"), None)).unwrap();
    assert!(unknown.contains("Coba lagi nanti"), "{unknown}");
    assert_eq!(text::run_failure(&run(None, None)), None);
}

#[test]
fn a_recent_time_is_told_as_an_age() {
    let now = 1_798_185_600_000;
    let ago = |seconds: i64| text::ago(now - seconds * 1000, now);
    assert_eq!([ago(0), ago(59)], ["Baru saja"; 2]);
    assert_eq!([ago(60), ago(3_599)], ["1 menit lalu", "59 menit lalu"]);
    assert_eq!([ago(3_600), ago(86_399)], ["1 jam lalu", "23 jam lalu"]);
    assert_eq!(ago(86_400), text::when(now - 86_400_000));
    // Jam perangkat yang dimundurkan tidak menghasilkan usia negatif.
    assert_eq!(ago(-90), "Baru saja");
}

#[test]
fn every_provider_has_its_own_name_and_example() {
    let mut names: Vec<_> = Provider::ALL.iter().map(|provider| text::provider(*provider)).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), Provider::ALL.len());
    for provider in Provider::ALL.iter().filter(|provider| **provider != Provider::Compatible) {
        assert!(text::model_example(*provider).contains(text::provider(*provider)));
    }
}

/// Layanan yang kompatibel disebut dengan alamatnya, juga di riwayat pemakaian setelah koneksinya diputus.
#[test]
fn a_compatible_service_is_called_by_its_host() {
    let call = |scope: &str| Call {
        id: "c".into(),
        provider_key: "openai_compatible".into(),
        scope: scope.into(),
        model_ref: "meta/llama-3.3".into(),
        usage_state: UsageState::Pending,
        input: None,
        output: None,
        cost: None,
    };
    assert_eq!(
        text::model_of(&call("https://ai.contoh.com:8443/v1"), &[]),
        "ai.contoh.com:8443 · meta/llama-3.3"
    );
    assert_eq!(text::model_of(&call("rusak"), &[]), "Kompatibel OpenAI · meta/llama-3.3");
    let known = AppError::from(AddressError::Known(Provider::DeepSeek));
    assert!(text::app_error(&known).text.contains("milik DeepSeek"));
}

#[test]
fn numbers_use_dots_and_usage_says_what_is_known() {
    assert_eq!(
        [0, 999, 1_000, 1_234_567].map(text::number),
        ["0", "999", "1.000", "1.234.567"].map(String::from)
    );
    let call = |usage_state, input, output| Call {
        id: "c".into(),
        provider_key: "local_gguf".into(),
        scope: SIMULATION.into(),
        model_ref: "m".into(),
        usage_state,
        input,
        output,
        cost: None,
    };
    assert_eq!(text::usage(None), "0 token");
    assert_eq!(
        text::usage(Some(&call(UsageState::Reported, Some(1_420), Some(210)))),
        "1.420 masuk + 210 keluar"
    );
    assert_eq!(text::usage(Some(&call(UsageState::Pending, None, None))), "Belum dilaporkan");
    assert_eq!(text::usage(Some(&call(UsageState::Unknown, None, None))), "Tidak diketahui");
}

/// Kode yang ditulis `app_core::transfers`, dan kalimat hasil uji load.
#[test]
fn every_failed_transfer_explains_itself() {
    let codes = [
        "MODEL_FILE_INVALID",
        "MODEL_SHARDED",
        "MODEL_HASH_MISMATCH",
        "MODEL_GATED",
        "MODEL_SOURCE_CHANGED",
        "DOWNLOAD_INTERRUPTED",
        "NETWORK_DISABLED",
        "INSUFFICIENT_DISK",
        "MEMORY_LIMIT",
        "STORAGE_UNAVAILABLE",
        "MODEL_TRANSFER_EXISTS",
        "INTERRUPTED",
    ];
    let mut sentences: Vec<_> = codes.iter().map(|code| text::transfer_error(code)).collect();
    assert!(!sentences.contains(&text::transfer_error("KODE_BARU")));
    sentences.sort_unstable();
    sentences.dedup();
    assert_eq!(sentences.len(), codes.len());
}

/// Memori dan disk memakai satuan yang dipakai OS untuk masing-masing.
#[test]
fn sizes_read_like_the_operating_system() {
    assert_eq!(text::memory(8 << 30), "8 GB");
    assert_eq!(text::memory(1_580 << 20), "1,5 GB");
    assert_eq!(text::memory(700 << 20), "700 MB");
    assert_eq!(text::storage(639_446_688), "640 MB");
    assert_eq!(text::storage(1_834_426_016), "1,8 GB");
    assert_eq!(text::storage(0), "0 MB");
}

#[test]
fn every_reason_for_a_fit_has_its_numbers() {
    let gib = 1 << 30;
    let reason = |reason: Reason| text::fit_reason(&reason);
    assert!(reason(Reason::Fits { needed: 2 * gib, available: 3 * gib }).contains("2 GB, dan 3 GB"));
    assert!(
        reason(Reason::CloseApps { needed: 4 * gib, available: gib }).contains("Tutup beberapa aplikasi")
    );
    assert!(reason(Reason::SmallerContext { tokens: 4_096 }).contains("4.096 token"));
    assert!(
        reason(Reason::TooLarge { needed: 40 * gib, usable: 12 * gib })
            .contains("hanya bisa menyediakan 12 GB")
    );
    assert!(reason(Reason::Disk { needed: 3_000_000_000, free: 1_000_000_000 }).contains("yang kosong 1 GB"));
    assert!(reason(Reason::DeviceUnknown).contains("tidak ditebak"));
}

fn control(kind: ControlKind, label: &str) -> Control {
    Control { kind, identifier: None, label: Some(label.into()), window: None, origin: None }
}

/// Kalimat disusun dari data langkahnya. Nama dari aplikasi lain tidak bisa menyembunyikan karakter.
#[test]
fn every_step_is_told_as_what_will_happen_and_where() {
    let deed = |action: &Action| text::deed("Editor kerja", action);
    let field = control(ControlKind::TextField, "Judul");
    assert_eq!(deed(&Action::Launch), "Membuka Editor kerja");
    assert_eq!(deed(&Action::Focus { window: None }), "Menampilkan Editor kerja di depan");
    let window = Action::Focus { window: Some("Laporan".into()) };
    assert_eq!(deed(&window), "Menampilkan jendela Laporan milik Editor kerja di depan");
    assert_eq!(deed(&Action::Read { control: field.clone() }), "Membaca Judul di Editor kerja");
    let write = Action::SetText { control: field, value: "rahasia".into() };
    assert_eq!(deed(&write), "Mengisi kolom Judul di Editor kerja");
    let press = |label| Action::Invoke { control: control(ControlKind::Button, label), expect: None };
    assert_eq!(deed(&press("Kirim")), "Menekan tombol Kirim di Editor kerja");
    assert_eq!(deed(&press("Kirim\u{202E}")), "Menekan tombol Kirim[U+202E] di Editor kerja");
    assert!(text::deed("Edi\u{200B}tor", &Action::Launch).contains("[U+200B]"));

    let mark = |text: &str| Mark { text: text.into(), window: None };
    let write = |place| Action::ScreenType { mark: mark("Judul"), place, value: "rahasia".into() };
    assert_eq!(deed(&Action::ScreenRead { window: None }), "Membaca layar Editor kerja");
    assert_eq!(deed(&write(Side::On)), "Mengetik tepat di tulisan Judul di Editor kerja");
    assert_eq!(deed(&write(Side::Right)), "Mengetik di kanan tulisan Judul di Editor kerja");
    assert_eq!(deed(&write(Side::Below)), "Mengetik di bawah tulisan Judul di Editor kerja");
    let press = Action::ScreenPress { mark: mark("Kirim\u{202E}"), expect: None };
    assert_eq!(deed(&press), "Menekan tulisan Kirim[U+202E] di Editor kerja");
}

/// AC-48: nama menu, berkas, dan situsnya ikut di kalimatnya, dengan karakter tak terlihat yang dieja.
#[test]
fn the_new_actions_are_told_with_their_exact_target() {
    let deed = |action: &Action| text::deed("Editor", action);
    let path = ["Berkas", "Eks\u{202E}por"].map(String::from).into();
    let menu = Action::Menu { window: None, path, expect: None };
    assert_eq!(deed(&menu), "Memilih menu Berkas > Eks[U+202E]por di Editor");
    let file =
        PickedFile { path: "/Users/ani/Lap\u{200B}oran.pdf".into(), bytes: 1_200, sha256: "a".repeat(64) };
    assert_eq!(text::file(&file), "Lap[U+200B]oran.pdf · /Users/ani/ · 2 KB");
    assert_eq!(deed(&Action::OpenFile { file }), "Membuka berkas Lap[U+200B]oran.pdf di Editor");
    let page = Action::OpenUrl { address: "https://toko.contoh.id/pesanan?x=1".into() };
    assert_eq!(deed(&page), "Membuka alamat https://toko.contoh.id/pesanan?x=1 di Editor");
    let field =
        Control { origin: Some("https://toko.contoh.id".into()), ..control(ControlKind::TextField, "Kota") };
    let enter = Action::Key { control: field, stroke: Stroke::Enter, expect: None };
    assert_eq!(deed(&enter), "Menekan Enter di kolom Kota di Editor, situs https://toko.contoh.id");
}

/// AC-18: usulan yang ditolak punya alasannya sendiri, tanpa isi jawaban modelnya.
#[test]
fn every_refused_suggestion_says_why() {
    let refused = [
        SuggestError::Unreadable,
        SuggestError::UnknownItem,
        SuggestError::NotAllowed,
        SuggestError::Flow(WorkflowError::Plan(RejectedPlan::StepCount)),
        SuggestError::Flow(WorkflowError::Plan(RejectedPlan::Prohibited)),
    ];
    let mut sentences: Vec<_> = refused.map(|error| text::app_error(&error.into()).text.to_string()).into();
    sentences.push(text::app_error(&AppError::NothingToPoint).text.to_string());
    sentences.sort();
    sentences.dedup();
    assert_eq!(sentences.len(), refused.len() + 1);
}

fn all_differ<T: Copy>(items: &[T], sentence: impl Fn(T) -> String, raw: impl Fn(T) -> &'static str) {
    let mut sentences: Vec<_> = items.iter().map(|item| sentence(*item)).collect();
    for (item, sentence) in items.iter().zip(&sentences) {
        assert!(!sentence.contains(raw(*item)), "kode mentah tampil: {sentence}");
    }
    sentences.sort();
    sentences.dedup();
    assert_eq!(sentences.len(), items.len());
}

/// AC-17, AC-23: berhentinya sebuah run selalu punya alasan yang bisa ditindaklanjuti.
#[test]
fn every_reason_a_run_stops_has_its_own_sentence() {
    all_differ(StepDenied::ALL, |denied| text::denied(denied).into(), StepDenied::as_str);
    let others = ["rejected", "restarted", "restored", "not_done", "uncertain", "paused", "waited_too_long"];
    all_differ(&others, |code| text::flow_end(code).into(), |code| code);
    let all = StepDenied::ALL.iter().map(|denied| denied.as_str()).chain(others);
    let mut sentences: Vec<_> = all.map(text::flow_end).collect();
    assert!(!sentences.contains(&text::flow_end("kode_baru")));
    sentences.sort_unstable();
    sentences.dedup();
    assert_eq!(sentences.len(), StepDenied::ALL.len() + others.len());
    assert_eq!(text::app_error(&StepDenied::RunActive.into()).text, text::denied(StepDenied::RunActive));
    assert_eq!(text::app_error(&StepDenied::RunActive.into()).tone, Tone::Attention);
}

#[test]
fn every_word_of_automation_can_be_read_by_a_person() {
    let same = |status: FlowStatus| text::flow_status(status).text;
    all_differ(FlowStatus::ALL, same, FlowStatus::as_str);
    all_differ(ActionKey::ALL, |key| text::action_key(key).into(), ActionKey::as_str);
    all_differ(Risk::ALL, |risk| text::risk(risk).text, Risk::as_str);
    assert_eq!(text::flow_status(FlowStatus::NeedsConfirmation).text, "Perlu verifikasi");
    assert_eq!(text::step_status(StepStatus::NeedsConfirmation).text, "Perlu verifikasi");
    for status in StepStatus::ALL {
        assert!(!text::step_status(*status).text.contains(status.as_str()));
    }
    assert_eq!(text::signer(&Signer::Apple), "Apple");
    assert!(text::signer(&Signer::Team("ABCDE12345".into())).contains("ABCDE12345"));
}

#[test]
fn a_workflow_that_cannot_be_saved_says_why() {
    let plans = [
        RejectedPlan::Unreadable,
        RejectedPlan::StepCount,
        RejectedPlan::VagueControl,
        RejectedPlan::WrongControl,
        RejectedPlan::BadValue,
        RejectedPlan::Prohibited,
        RejectedPlan::BadApp,
        RejectedPlan::Blocked,
    ];
    let errors = plans.into_iter().map(WorkflowError::Plan);
    let errors =
        errors.chain([WorkflowError::UnknownTarget, WorkflowError::BadQuestion, WorkflowError::Values]);
    let mut sentences: Vec<_> = errors.map(|error| text::app_error(&AppError::Flow(error)).text).collect();
    let count = sentences.len();
    sentences.sort();
    sentences.dedup();
    assert_eq!(sentences.len(), count);
}

/// Kata yang ditulis `storage_sqlite::automation` dan `app_core::flows` ke riwayat keamanan.
#[test]
fn every_automation_entry_in_the_history_is_readable() {
    let actions = [
        "target.permission",
        "target.discover",
        "target.add",
        "target.enable",
        "target.disable",
        "target.inspect",
        "workflow.create",
        "workflow.save",
        "workflow.activate",
        "workflow.state",
        "flow.request",
        "flow.cancel",
        "flow.resolve",
        "flow.end",
        "approval.ask",
        "approval.approve",
        "approval.reject",
        "step.dispatch",
        "step.verified",
        "step.failed",
        "step.uncertain",
        "step.denied",
        "automation.release",
    ];
    let mut sentences: Vec<_> = actions.iter().map(|action| text::audit_action(action)).collect();
    assert!(actions.iter().all(|action| !sentences.contains(action)));
    sentences.sort_unstable();
    sentences.dedup();
    assert_eq!(sentences.len(), actions.len());
}

// Inbox

#[test]
fn every_word_of_the_inbox_can_be_read_by_a_person() {
    all_differ(Category::ALL, |category| text::category(category).into(), Category::as_str);
    all_differ(SourceKey::ALL, |key| text::source(key).into(), SourceKey::as_str);
    all_differ(SourceKey::ALL, |key| text::source_about(key).into(), SourceKey::as_str);
    all_differ(Hours::ALL, |hours| text::hours(hours).into(), Hours::as_str);
    all_differ(Priority::ALL, |priority| text::priority(priority).into(), Priority::as_str);
    all_differ(NoticeState::ALL, |state| text::notice_state(state).text, NoticeState::as_str);
}

/// AC-22: batas OS dan izin yang hilang terbaca sebagai keadaan sumbernya.
#[test]
fn a_source_says_whether_it_is_on_waiting_or_impossible() {
    let state = |state, access| text::source_state(state, access).text;
    let granted = AgendaAccess::Granted;
    assert_eq!(state(SourceState::Active, granted), "Menyala");
    assert_eq!(state(SourceState::Disabled, granted), "Mati");
    assert_eq!(state(SourceState::PermissionRequired, granted), "Berhenti karena izinnya sempat dicabut");
    for access in [AgendaAccess::NotAsked, AgendaAccess::Refused] {
        for known in [SourceState::Active, SourceState::Disabled, SourceState::PermissionRequired] {
            assert_eq!(state(known, access), "Izin diperlukan", "{known:?} {access:?}");
        }
    }
    assert_eq!(state(SourceState::Unsupported, granted), "Sumber belum didukung");
    assert_eq!(state(SourceState::Disabled, AgendaAccess::Unsupported), "Sumber belum didukung");

    let help = |access| text::source_help(SourceKey::Calendar, access);
    assert_eq!(help(granted), None);
    let refused = help(AgendaAccess::Refused).unwrap();
    assert!(refused.contains("Pengaturan Sistem") && refused.contains("Kalender"), "{refused}");
    assert!(help(AgendaAccess::NotAsked).unwrap().contains("tidak pernah mengubah"));
    assert!(help(AgendaAccess::Unsupported).is_some());
    assert_eq!(
        text::source_help(SourceKey::OtherApps, AgendaAccess::Unsupported),
        None,
        "sudah di keterangannya"
    );
}

/// Alasannya disusun dari saringan aturan, tidak pernah dari isi notifikasinya.
#[test]
fn a_rule_explains_why_it_worked_and_what_came_of_it() {
    let filter = RuleFilter { categories: vec![Category::EventSoon], hours: Hours::Day };
    assert_eq!(
        text::cause(SourceKey::Calendar, &filter),
        "Kalender · Acara segera dimulai · Pukul 08.00 sampai 17.00"
    );
    let found = |end, made: Option<Place>| {
        let (rule_id, title) = ("r".into(), "Siapkan bahan".into());
        let filter = filter.clone();
        text::match_end(&RuleMatch { rule_id, rule_version: 1, title, filter, end, made, proposal: None })
            .text
    };
    let mut sentences: Vec<_> = MatchEnd::ALL.iter().map(|end| found(*end, None)).collect();
    sentences.push(found(MatchEnd::Proposed, Some(Place::Flow { id: "x".into() })));
    for (end, sentence) in MatchEnd::ALL.iter().zip(&sentences) {
        assert!(!sentence.contains(end.as_str()), "kode mentah tampil: {sentence}");
    }
    sentences.sort();
    sentences.dedup();
    assert_eq!(sentences.len(), MatchEnd::ALL.len() + 1);
}

#[test]
fn a_source_or_rule_that_cannot_be_saved_says_why() {
    let errors =
        [RuleError::NoCategory, RuleError::WrongCategory, RuleError::Retention, RuleError::Unreadable];
    let mut sentences: Vec<_> =
        errors.into_iter().map(|error| text::app_error(&StoreError::Rule(error).into()).text).collect();
    sentences.push(text::app_error(&AppError::SourcePermission).text);
    sentences.sort();
    sentences.dedup();
    assert_eq!(sentences.len(), errors.len() + 1);
    assert_eq!(text::app_error(&AppError::SourcePermission).tone, Tone::Attention);
}

/// Kata yang ditulis `storage_sqlite::inbox` dan `app_core::inbox` ke riwayat keamanan.
#[test]
fn every_inbox_entry_in_the_history_is_readable() {
    let actions = [
        "source.permission",
        "source.configure",
        "source.enable",
        "source.disable",
        "source.suspend",
        "source.clear",
        "notification.mark",
        "rule.save",
        "rule.enable",
        "rule.disable",
        "rule.remove",
        "rule.draft",
        "rule.propose",
        "proposal.accept",
    ];
    let mut sentences: Vec<_> = actions.iter().map(|action| text::audit_action(action)).collect();
    assert!(actions.iter().all(|action| !sentences.contains(action)));
    sentences.sort_unstable();
    sentences.dedup();
    assert_eq!(sentences.len(), actions.len());
}

/// Kata yang ditulis `storage_sqlite::telegram` dan `app_core::telegram` ke riwayat keamanan.
#[test]
fn every_telegram_entry_in_the_history_is_readable() {
    let actions = [
        "telegram.connect",
        "telegram.disconnect",
        "telegram.block",
        "telegram.unblock",
        "telegram.policy",
        "telegram.test",
        "telegram.resend",
        "telegram.pair",
        "telegram.unpair",
        "telegram.allow_approval",
        "telegram.forbid_approval",
        "telegram.approvals",
        "telegram.run",
        "telegram.cancel",
        "telegram.decide",
        "rule.relay",
        "run.succeeded",
        "run.failed",
        "run.cancelled",
        "run.interrupted",
        "agent.create",
        "agent.update",
        "agent.pause",
        "agent.resume",
        "agent.dismiss",
        "role.create",
        "role.update",
        "role.archive",
        "history.export",
        "result.export",
    ];
    let mut sentences: Vec<_> = actions.iter().map(|action| text::audit_action(action)).collect();
    assert!(actions.iter().all(|action| !sentences.contains(action)));
    sentences.sort_unstable();
    sentences.dedup();
    assert_eq!(sentences.len(), actions.len());
}

#[test]
fn every_crew_refusal_says_what_to_do() {
    let errors = [
        CrewError::Inactive,
        CrewError::Busy,
        CrewError::RoleInUse,
        CrewError::RoleNameTaken,
        CrewError::OfficeFull,
    ];
    let sentence = |error: &CrewError| text::app_error(&StoreError::Crew(*error).into()).text;
    let mut sentences: Vec<_> = errors.iter().map(sentence).collect();
    sentences.sort();
    sentences.dedup();
    assert_eq!(sentences.len(), errors.len());
}

#[test]
fn model_skills_are_credited_to_the_model_card() {
    let both = text::skills(&[Skill::Reasoning, Skill::ComputerUse]);
    assert_eq!(both, "Kemampuan menurut kartu modelnya: penalaran dan penggunaan komputer.");
}

#[test]
fn every_bot_failure_says_what_to_do() {
    let errors = [
        BotError::InvalidToken,
        BotError::Refused,
        BotError::Offline,
        BotError::Unreachable,
        BotError::Busy,
        BotError::Broken,
    ];
    let mut sentences: Vec<_> = errors.iter().map(|error| text::app_error(&(*error).into()).text).collect();
    sentences.sort();
    sentences.dedup();
    assert_eq!(sentences.len(), errors.len());
    assert!(text::bot_help(BlockReason::Conflict).contains("/revoke"));
    assert_ne!(text::delivery(Delivery::Unknown).text, text::delivery(Delivery::Failed).text);
}

/// D3: tiap sebab punya kalimat sendiri yang menyebut apa yang bisa dilakukan.
#[test]
fn every_refused_import_says_what_to_do() {
    let errors = [
        ImportError::Kind,
        ImportError::Unreadable,
        ImportError::TooLarge,
        ImportError::TooLong,
        ImportError::NotText,
        ImportError::Damaged,
        ImportError::Locked,
        ImportError::Barred,
        ImportError::TooManyPages,
        ImportError::TooManyScans,
        ImportError::ReaderNotReady,
        ImportError::Empty,
        ImportError::Unsupported,
    ];
    let mut sentences: Vec<_> = errors.map(|error| text::app_error(&error.into()).text).into();
    sentences.sort();
    sentences.dedup();
    assert_eq!(sentences.len(), errors.len());
}

/// F1: tiap sebab punya kalimat sendiri, dan yang palsu tidak pernah menawarkan jalan lain untuk memasangnya.
#[test]
fn every_refused_update_says_what_to_do() {
    let errors = [
        UpdateError::NotAPackage,
        UpdateError::Forged,
        UpdateError::Damaged,
        UpdateError::OtherApp,
        UpdateError::OtherMachine,
        UpdateError::OldSystem,
        UpdateError::NotNewer,
        UpdateError::OlderData,
        UpdateError::NotReplaceable,
        UpdateError::OtherDisk,
        UpdateError::DiskFull,
        UpdateError::OtherMaker,
        UpdateError::Busy,
        UpdateError::Io,
    ];
    let mut sentences: Vec<_> = errors.map(|error| text::app_error(&error.into()).text).into();
    sentences.sort();
    sentences.dedup();
    assert_eq!(sentences.len(), errors.len());
    assert!(text::update_error(UpdateError::Forged).contains("Jangan memakai berkas ini"));
    assert_eq!(text::version("0.2.0+20270101.900"), "0.2.0 (20270101.900)");
    assert_eq!(text::version("0.2.0"), "0.2.0");
}

#[test]
fn an_import_says_what_was_read_and_what_was_left_out() {
    let notes =
        |pages, left_out: &[LeftOut]| text::imported(&ImportNotes { pages, left_out: left_out.to_vec() });
    assert!(notes(None, &[]).is_none(), "berkas teks terbaca seluruhnya");
    let typed = notes(Some(Pages { count: 12, recognised: 0, blank: 0 }), &[]).unwrap();
    assert_eq!((typed.text.as_ref(), typed.tone), ("12 halaman PDF terbaca.", Tone::Good));
    let scanned = notes(Some(Pages { count: 12, recognised: 3, blank: 1 }), &[]).unwrap();
    assert_eq!(scanned.tone, Tone::Attention);
    for part in
        ["11 halaman", "3 di antaranya hasil pindai", "periksa angka", "1 halaman tidak berisi tulisan"]
    {
        assert!(scanned.text.contains(part), "{}", scanned.text);
    }
    let office = notes(None, &[LeftOut::Pictures(2), LeftOut::HiddenSheets(1)]).unwrap();
    assert_eq!(office.text, "2 gambar tidak ikut diimpor. 1 lembar tersembunyi tidak ikut diimpor.");
}

#[test]
fn a_title_becomes_a_safe_file_name() {
    for (title, name) in [
        ("Brief promosi", "Brief promosi"),
        ("Stok 5/6: \"Mei\"", "Stok 5 6 Mei"),
        ("../../.ssh/config", "ssh config"),
        ("...", "hasil"),
        ("ringkasan\u{202E}txt.exe", "ringkasan txt.exe"),
    ] {
        assert_eq!(text::file_name(title), name);
    }
    assert_eq!(text::file_name(&"a".repeat(300)).len(), 80);
}

/// AC-51: sebuah panggilan yang tidak terkirim, dan pekerjaan yang berhenti, punya alasan yang bisa ditindaklanjuti.
#[test]
fn every_connector_outcome_has_its_own_sentence() {
    all_differ(ToolUse::ALL, |choice| text::tool_use(choice).into(), ToolUse::as_str);
    all_differ(Barred::ALL, |why| text::barred(why).into(), Barred::as_str);
    let called = [
        "CONNECTOR_TOOL_FAILED",
        "CONNECTOR_REFUSED",
        "CONNECTOR_SIGN_IN",
        "CONNECTOR_UNAVAILABLE",
        "CONNECTOR_UNSUPPORTED",
        "CONNECTOR_ADDRESS_REFUSED",
        "RATE_LIMITED",
        "ended",
    ];
    all_differ(&called, |code| text::call_end(code).into(), |code| code);
    let ends = called.into_iter().chain(Barred::ALL.iter().map(|why| why.as_str()));
    let mut sentences: Vec<_> = ends.map(text::call_end).collect();
    assert!(!sentences.contains(&text::call_end("KODE_BARU")));
    sentences.sort_unstable();
    sentences.dedup();
    assert_eq!(sentences.len(), called.len() + Barred::ALL.len());

    let stopped = [
        "CONNECTOR_CHANGED",
        "CONNECTOR_LIMIT",
        "CONNECTOR_DENIED",
        "CONNECTOR_STALLED",
        "CONNECTOR_UNREADABLE",
        "CONNECTOR_UNANSWERED",
        "CONNECTOR_SIGN_IN",
        "CONNECTOR_CLIENT_NEEDED",
        "CONNECTOR_UNAVAILABLE",
        "CONNECTOR_UNSUPPORTED",
        "CONNECTOR_REFUSED",
        "CONNECTOR_ADDRESS_REFUSED",
        "PERMISSION_REQUIRED",
        "DEVICE_LOCKED",
        "KODE_BARU",
    ];
    all_differ(&stopped, |code| text::run_error(code, Route::Gguf).into(), |code| code);
    // Setiap larangan yang mengakhiri pekerjaannya punya kalimat. Dua yang lain hanya menolak satu panggilan.
    let unknown = text::run_error("KODE_BARU", Route::Gguf);
    for why in Barred::ALL.iter().filter(|why| !matches!(why, Barred::AlreadySent | Barred::LimitReached)) {
        assert_ne!(text::run_error(why.code(), Route::Gguf), unknown, "{why:?}");
    }
    let statuses = CallStatus::ALL.iter().filter(|status| **status != CallStatus::Allowed);
    let statuses: Vec<_> = statuses.copied().collect();
    all_differ(&statuses, |status| text::call_status(status).text, CallStatus::as_str);
}

/// Menghubungkan yang gagal menyebut apa yang harus diubah, tanpa menyebut SSO-AUTH atau provider AI.
#[test]
fn a_connector_that_cannot_be_added_says_why() {
    let services = [
        ServiceError::SignIn,
        ServiceError::ClientNeeded,
        ServiceError::Unavailable,
        ServiceError::Unsupported,
        ServiceError::Refused,
        ServiceError::AddressRefused,
    ];
    let logins = [
        LoginError::CallbackPortBusy,
        LoginError::TimedOut,
        LoginError::TooManyCallbacks,
        LoginError::TokenRejected,
    ];
    let errors = services.into_iter().map(AppError::from).chain(logins.into_iter().map(AppError::from));
    let errors = errors.chain([
        AppError::InvalidKey,
        AddressError::NotHttps.into(),
        AddressError::NotPublic.into(),
        AddressError::Malformed.into(),
        StoreError::AlreadyConnected.into(),
    ]);
    let mut sentences: Vec<_> = errors.map(|error| text::service_failure(&error).text).collect();
    let count = sentences.len();
    for sentence in &sentences {
        assert!(!sentence.contains("SSO-AUTH") && !sentence.contains("API key"), "{sentence}");
    }
    sentences.sort();
    sentences.dedup();
    assert_eq!(sentences.len(), count);

    let missions = [
        RejectedMission::BadGoal,
        RejectedMission::BadDoors,
        RejectedMission::BadLimits,
        RejectedMission::Unreadable,
    ];
    let mut sentences: Vec<_> = missions.map(|error| text::app_error(&error.into()).text).into();
    sentences.sort();
    sentences.dedup();
    assert_eq!(sentences.len(), missions.len());
}

/// Kata yang ditulis `storage_sqlite::connectors`, `app_core::connectors`, dan `app_core::missions` ke riwayat keamanan.
#[test]
fn every_connector_entry_in_the_history_is_readable() {
    let actions = [
        "connector.add",
        "connector.sign_in",
        "connector.read",
        "connector.tools",
        "connector.remove",
        "connector.preview",
        "connector.start",
        "connector.choose",
        "connector.allow",
        "connector.decline",
        "connector.dispatch",
        "connector.call",
    ];
    let mut sentences: Vec<_> = actions.iter().map(|action| text::audit_action(action)).collect();
    assert!(actions.iter().all(|action| !sentences.contains(action)));
    sentences.sort_unstable();
    sentences.dedup();
    assert_eq!(sentences.len(), actions.len());
}
