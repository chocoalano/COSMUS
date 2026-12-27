//! D2: batas biaya harian dan bulanan. Biayanya dicadangkan sebelum isinya keluar, lalu dicocokkan dengan laporannya.

mod common;

use common::{DAY, Studio, T0, tokens};
use cosmus_approval::Denied;
use cosmus_domain::{
    cost::{CostLimits, Price},
    new_id,
    work::{Provider, Template},
};
use cosmus_storage_sqlite::{
    CallEnd, EgressRefusal, How, LedgerFilter, Limits, ModelProfile, NewConnection, NewProof, RunRequest,
    StoreError,
};

const LIMITS: Limits = Limits { input_tokens: 1_000, output_tokens: 500, model_calls: 1 };
const HERE: NewProof<'static> = NewProof { method: "os_local_auth", age_ms: 0 };
/// US$1 masukan dan US$2 jawaban per satu juta token.
const PRICE: Price = Price { input: 1_000_000, output: 2_000_000 };
/// Batas atas token masukan dari isinya. Bersama 500 token jawaban, cadangannya 300 + 1.000.
const CEILING: i64 = 300;
const RESERVED: i64 = 1_300;

struct Cloud {
    studio: Studio,
    profile: ModelProfile,
}

struct Sent {
    run: String,
    result: Result<String, StoreError>,
}

impl Cloud {
    fn at_price(price: Price) -> Self {
        let studio = Studio::new();
        let new = NewConnection {
            provider: Provider::Anthropic,
            region: None,
            base: None,
            model_ref: "model-uji",
            secret_ref: "provider/acak",
            price,
        };
        let id = studio.ws.connect_model(&studio.at(0), &new, &HERE).unwrap();
        studio.ws.allow_cloud(&studio.at(0), &HERE).unwrap();
        let profile = studio.ws.profiles().unwrap().into_iter().find(|profile| profile.id == id).unwrap();
        Self { studio, profile }
    }

    fn new() -> Self {
        Self::at_price(PRICE)
    }

    fn limit(&self, daily: Option<i64>, monthly: Option<i64>, after: i64) {
        let limits = CostLimits { daily, monthly };
        self.studio.ws.set_cost_limits(&self.studio.at(after), limits, &HERE).unwrap();
    }

    /// Satu run yang disetujui, diambil worker, lalu dicoba dikirim, semuanya di saat yang sama.
    fn send(&self, after: i64) -> Sent {
        let (ws, by) = (&self.studio.ws, self.studio.at(after));
        let task = self.studio.task(&new_id(), Template::Brief, &[]);
        let (run, digest) = (new_id(), "a".repeat(64));
        let how = How::Cloud {
            run_id: &run,
            profile_id: &self.profile.id,
            profile_version: self.profile.version,
            limits: LIMITS,
            digest: &digest,
        };
        let expected_version = self.studio.seen(&task).version;
        let request = RunRequest { task_id: &task, expected_version, how, sources: &[], request_key: &run };
        ws.start_cloud_run(&by, &request, &HERE).unwrap();
        assert_eq!(ws.claim_cloud_run(&by, false).unwrap().unwrap().run_id, run);
        let result = ws.dispatch_cloud_call(&by, &run, &digest, CEILING, false);
        Sent { run, result }
    }

    fn sent(&self, after: i64) -> String {
        self.send(after).result.unwrap()
    }

    fn refused(&self, after: i64) -> EgressRefusal {
        let Sent { run, result } = self.send(after);
        let calls = self.studio.count(&format!("model_calls WHERE run_id = '{run}'"));
        assert_eq!(calls, 0, "yang ditolak tidak meninggalkan panggilan");
        match result {
            Err(StoreError::Egress(refusal)) => refusal,
            other => panic!("bukan penolakan pengiriman: {other:?}"),
        }
    }

    /// Terpakai hari ini dan bulan ini.
    fn spent(&self, after: i64) -> (i64, i64) {
        let costs = self.studio.ws.costs(T0 + after).unwrap();
        (costs.today, costs.month)
    }

    fn sql(&self, sql: &str) -> rusqlite::Result<()> {
        self.studio.ws.connection().execute_batch(sql)
    }
}

#[test]
fn a_cost_is_reserved_before_sending_and_replaced_by_the_report() {
    let cloud = Cloud::new();
    assert_eq!(cloud.spent(0), (0, 0));
    let call = cloud.sent(10);
    assert_eq!(cloud.spent(11), (RESERVED, RESERVED));
    let ws = &cloud.studio.ws;
    ws.settle_cloud_call(&call, CallEnd::Completed, Some(&tokens(100, 50)), None, T0 + 12).unwrap();
    assert_eq!(cloud.spent(13), (200, 200));
    let ledger = ws.usage(&LedgerFilter::default()).unwrap();
    assert_eq!((ledger.entries[0].call.as_ref().unwrap().cost, ledger.cost), (Some(200), 200));
}

/// Dua worker yang mulai bersamaan tidak boleh sama-sama memakai sisa batas yang sama.
#[test]
fn two_runs_cannot_share_what_is_left() {
    let cloud = Cloud::new();
    cloud.limit(Some(2 * RESERVED - 1), None, 1);
    let first = cloud.sent(10);
    assert_eq!(cloud.refused(11), EgressRefusal::DailyLimit);
    let ws = &cloud.studio.ws;
    ws.settle_cloud_call(&first, CallEnd::Completed, Some(&tokens(100, 50)), None, T0 + 12).unwrap();
    cloud.sent(13);
    assert_eq!(cloud.spent(14).0, 200 + RESERVED);
}

#[test]
fn a_limit_can_be_used_up_to_the_last_unit() {
    let cloud = Cloud::new();
    cloud.limit(Some(RESERVED), Some(RESERVED), 1);
    cloud.sent(10);
    assert_eq!(cloud.refused(11), EgressRefusal::DailyLimit);
}

/// Jawaban yang terputus tetap ditagih. Tanpa laporan, cadangannya tetap dihitung sampai laporannya datang.
#[test]
fn a_cut_answer_counts_and_a_missing_report_keeps_the_reservation() {
    let cloud = Cloud::new();
    let ws = &cloud.studio.ws;
    let partial = cloud.sent(10);
    ws.settle_cloud_call(&partial, CallEnd::Failed, Some(&tokens(300, 20)), None, T0 + 11).unwrap();
    assert_eq!(cloud.spent(12).0, 340);
    let silent = cloud.sent(20);
    ws.settle_cloud_call(&silent, CallEnd::Cancelled, None, None, T0 + 21).unwrap();
    assert_eq!(cloud.spent(22).0, 340 + RESERVED);
    ws.record_usage(&silent, &tokens(300, 0), T0 + 23).unwrap();
    assert_eq!(cloud.spent(24).0, 340 + 300);
    // Laporan yang berbeda untuk panggilan yang sama tidak mengubah biayanya.
    ws.record_usage(&silent, &tokens(1, 0), T0 + 25).unwrap();
    assert_eq!(cloud.spent(26).0, 340 + 300);
}

/// Laporan yang tidak masuk akal ditolak skema, dan cadangannya tetap dihitung.
#[test]
fn an_unusable_report_keeps_the_reservation() {
    let cloud = Cloud::new();
    let call = cloud.sent(10);
    let ws = &cloud.studio.ws;
    ws.settle_cloud_call(&call, CallEnd::Completed, Some(&tokens(-1, 50)), None, T0 + 11).unwrap();
    assert_eq!(cloud.spent(12).0, RESERVED);
}

#[test]
fn a_new_day_frees_the_daily_limit_but_not_the_monthly_one() {
    let cloud = Cloud::new();
    cloud.limit(Some(RESERVED), Some(2 * RESERVED), 1);
    // T0 ada di pertengahan Januari 2027, jadi dua hari berikutnya masih bulan yang sama di zona waktu mana pun.
    cloud.sent(10);
    assert_eq!(cloud.refused(11), EgressRefusal::DailyLimit);
    cloud.sent(DAY + 10);
    assert_eq!(cloud.spent(DAY + 11), (RESERVED, 2 * RESERVED));
    assert_eq!(cloud.refused(2 * DAY + 10), EgressRefusal::MonthlyLimit);
    assert_eq!(cloud.spent(31 * DAY), (0, 0));
    cloud.sent(31 * DAY);
}

#[test]
fn a_connection_without_a_price_sends_nothing() {
    let cloud = Cloud::new();
    // Koneksi dari versi sebelum ada harga.
    cloud.sql("DELETE FROM model_prices").unwrap();
    assert_eq!(cloud.refused(10), EgressRefusal::NoPrice);
    let ws = &cloud.studio.ws;
    ws.set_price(&cloud.studio.at(11), &cloud.profile.id, cloud.profile.version, PRICE, &HERE).unwrap();
    cloud.sent(12);
}

/// Layanan yang tidak menagih tetap bisa dipakai walaupun batasnya sudah habis.
#[test]
fn a_free_model_is_not_held_by_a_limit() {
    let cloud = Cloud::new();
    cloud.limit(Some(RESERVED), None, 1);
    cloud.sent(10);
    assert_eq!(cloud.refused(11), EgressRefusal::DailyLimit);
    let free = Price { input: 0, output: 0 };
    let (ws, profile) = (&cloud.studio.ws, &cloud.profile);
    ws.set_price(&cloud.studio.at(12), &profile.id, profile.version, free, &HERE).unwrap();
    cloud.sent(13);
    assert_eq!(cloud.spent(14).0, RESERVED);
}

/// Harga baru berlaku untuk pengiriman berikutnya. Yang sudah terkirim tetap dihitung dengan harga saat itu.
#[test]
fn a_new_price_does_not_rewrite_the_past() {
    let cloud = Cloud::new();
    let (ws, profile) = (&cloud.studio.ws, &cloud.profile);
    let call = cloud.sent(10);
    let double = Price { input: 2_000_000, output: 4_000_000 };
    ws.set_price(&cloud.studio.at(11), &profile.id, profile.version, double, &HERE).unwrap();
    ws.settle_cloud_call(&call, CallEnd::Completed, Some(&tokens(100, 50)), None, T0 + 12).unwrap();
    assert_eq!(cloud.spent(13).0, 200);
    cloud.sent(14);
    assert_eq!(cloud.spent(15).0, 200 + 2 * RESERVED);
    let shown = ws.profiles().unwrap().into_iter().find(|known| known.id == profile.id).unwrap();
    assert_eq!((shown.price, shown.version), (Some(double), profile.version));
}

/// Menaikkan batas atau menurunkan harga bisa membuat lebih banyak yang keluar, jadi keduanya butuh orangnya.
#[test]
fn prices_and_limits_change_only_with_a_fresh_proof() {
    let cloud = Cloud::new();
    let (ws, by, profile) = (&cloud.studio.ws, cloud.studio.at(5), &cloud.profile);
    let stale = NewProof { method: "os_local_auth", age_ms: 5 * 60_000 };
    let limits = CostLimits { daily: Some(5), monthly: None };
    let is_refused =
        |result: Result<(), StoreError>| matches!(result, Err(StoreError::Denied(Denied::PresenceRequired)));
    assert!(is_refused(ws.set_cost_limits(&by, limits, &stale)));
    assert!(is_refused(ws.set_price(&by, &profile.id, profile.version, PRICE, &stale)));
    let wrong = ws.set_price(&by, &profile.id, profile.version + 1, PRICE, &HERE);
    assert!(matches!(wrong, Err(StoreError::VersionConflict)));
    for bad in [CostLimits { daily: Some(0), monthly: None }, CostLimits { daily: Some(9), monthly: Some(8) }]
    {
        assert!(matches!(ws.set_cost_limits(&by, bad, &HERE), Err(StoreError::InvalidConnection)));
    }
    assert_eq!(ws.costs(T0 + 6).unwrap().limits, CostLimits::default());
    ws.set_cost_limits(&by, limits, &HERE).unwrap();
    assert_eq!(ws.costs(T0 + 6).unwrap().limits, limits);
    ws.set_cost_limits(&cloud.studio.at(7), CostLimits::default(), &HERE).unwrap();
    assert_eq!(ws.costs(T0 + 8).unwrap().limits, CostLimits::default());
    let actions: Vec<_> = ws.audit_events(50).unwrap().into_iter().map(|event| event.action).collect();
    assert_eq!(actions.iter().filter(|action| *action == "cost.limit").count(), 2);
}

/// Kontrol yang sama di database, seandainya kodenya melewatinya.
#[test]
fn the_database_holds_the_same_rules() {
    let cloud = Cloud::new();
    cloud.limit(Some(5), None, 1);
    let refused = [
        "UPDATE cost_limits SET daily_micros = 1000000",
        "DELETE FROM cost_limits",
        "UPDATE model_prices SET input_micros = 0, output_micros = 0",
        "INSERT INTO cost_limits (slot, proof_id, set_at_ms) SELECT 1, cloud_proof_id, 1 FROM workspace_preferences",
    ];
    for sql in refused {
        assert!(cloud.sql(sql).is_err(), "{sql}");
    }
    cloud.limit(None, None, 2);
    let call = cloud.sent(10);
    for sql in [
        "UPDATE call_costs SET reserved_micros = 0",
        "UPDATE call_costs SET actual_micros = 0",
        "DELETE FROM call_costs",
    ] {
        assert!(cloud.sql(sql).is_err(), "{sql}");
    }
    let ws = &cloud.studio.ws;
    ws.settle_cloud_call(&call, CallEnd::Completed, Some(&tokens(100, 50)), None, T0 + 12).unwrap();
    assert!(cloud.sql("UPDATE call_costs SET actual_micros = 0").is_err(), "hanya sekali");

    // Panggilan cloud yang tidak lewat gerbangnya tidak bisa ditandai terkirim.
    let Sent { run, result } = {
        cloud.limit(Some(1), None, 20);
        cloud.send(21)
    };
    assert!(result.is_err());
    let call = ws.prepare_call(&run, "default", T0 + 22).unwrap();
    let error = ws.dispatch_call(&call, T0 + 22).unwrap_err().to_string();
    assert!(error.contains("reserved cost"), "{error}");
}

/// Data yang lebih lama tidak membawa izin, tetapi batas biayanya tetap berlaku.
#[test]
fn accepting_older_data_keeps_the_limits() {
    let cloud = Cloud::new();
    cloud.limit(Some(7), Some(70), 1);
    cloud.studio.ws.accept_older(&cloud.studio.at(5), "os_local_auth").unwrap();
    let limits = CostLimits { daily: Some(7), monthly: Some(70) };
    assert_eq!(cloud.studio.ws.costs(T0 + 6).unwrap().limits, limits);
    assert!(!cloud.studio.ws.is_cloud_allowed().unwrap());
}
