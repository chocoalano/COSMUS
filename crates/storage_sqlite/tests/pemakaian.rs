//! Buku pemakaian. AC-05, AC-06, AC-11.

mod common;

use common::{DAY, Studio, T0, tokens};
use cosmus_domain::work::{Decision, Route, Template, UsageState};
use cosmus_storage_sqlite::{CallEnd, LedgerFilter, Recorded, Usage};

/// AC-06: 420 input dan 210 output menjadi satu baris berjumlah 630.
#[test]
fn one_model_run_is_one_row_of_630_tokens() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    studio.start(&task, 2);
    studio.work(3, Some((420, 210)));
    let ledger = studio.ws.usage(&LedgerFilter::default()).unwrap();
    assert_eq!((ledger.input, ledger.output, ledger.total), (420, 210, 630));
    assert_eq!((ledger.entries.len(), ledger.unknown), (1, 0));
    let call = ledger.entries[0].call.as_ref().unwrap();
    assert_eq!((call.usage_state, call.input, call.output), (UsageState::Reported, Some(420), Some(210)));
    assert_eq!(call.scope, "simulation");
}

/// AC-06: laporan akhir yang datang dua kali.
#[test]
fn a_repeated_report_adds_nothing_and_a_different_one_is_kept_out() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    let run = studio.start(&task, 2);
    studio.ws.claim_run(T0 + 3).unwrap().unwrap();
    let call = studio.ws.prepare_call(&run, "simulation", T0 + 3).unwrap();
    studio.ws.dispatch_call(&call, T0 + 3).unwrap();
    studio.ws.settle_call(&call, CallEnd::Completed, Some(&tokens(420, 210)), T0 + 4).unwrap();
    assert_eq!(studio.ws.record_usage(&call, &tokens(420, 210), T0 + 5).unwrap(), Recorded::Same);
    assert_eq!(studio.ws.record_usage(&call, &tokens(999, 1), T0 + 6).unwrap(), Recorded::Conflict);
    let ledger = studio.ws.usage(&LedgerFilter::default()).unwrap();
    assert_eq!((ledger.total, studio.count("usage_receipts")), (630, 1));
    assert_eq!(studio.ws.work_tokens().unwrap(), ledger.total);
    let conflicts: Vec<_> =
        studio.ws.audit_events(50).unwrap().into_iter().filter(|e| e.action == "usage.conflict").collect();
    assert_eq!(conflicts.len(), 1, "perbedaannya tercatat untuk diperiksa");
}

/// AC-06: revisi memakai panggilan dengan ID sendiri.
#[test]
fn a_revision_is_a_new_call() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    let run = studio.start(&task, 2);
    studio.work(3, Some((420, 210)));
    studio.review(&task, &run, Decision::RevisionRequested);
    studio.start(&task, 60);
    studio.work(61, Some((500, 100)));
    let ledger = studio.ws.usage(&LedgerFilter::default()).unwrap();
    let ids: Vec<_> = ledger.entries.iter().map(|e| e.call.as_ref().unwrap().id.clone()).collect();
    assert_eq!((ids.len(), ids[0] != ids[1], ledger.total), (2, true, 1_230));
}

#[test]
fn a_missing_report_is_unknown_and_never_zero() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    studio.start(&task, 2);
    studio.work(3, None);
    let ledger = studio.ws.usage(&LedgerFilter::default()).unwrap();
    assert_eq!((ledger.unknown, ledger.reported, ledger.total), (1, 0, 0));
    let call = ledger.entries[0].call.as_ref().unwrap();
    assert_eq!((call.usage_state, call.input, call.output), (UsageState::Unknown, None, None));
}

#[test]
fn a_report_that_does_not_add_up_is_refused() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    let run = studio.start(&task, 2);
    studio.ws.claim_run(T0 + 3).unwrap().unwrap();
    let call = studio.ws.prepare_call(&run, "simulation", T0 + 3).unwrap();
    assert!(studio.ws.record_usage(&call, &tokens(1, 1), T0 + 4).is_err(), "belum pernah dikirim");
    studio.ws.dispatch_call(&call, T0 + 4).unwrap();
    let more_cache_than_input = Usage { cache_read: Some(8), cache_write: Some(3), ..tokens(10, 5) };
    for usage in [tokens(-1, 5), Usage { reasoning: Some(6), ..tokens(10, 5) }, more_cache_than_input] {
        assert!(studio.ws.record_usage(&call, &usage, T0 + 5).is_err(), "{usage:?}");
    }
    assert_eq!(studio.count("usage_receipts"), 0);
}

/// AC-05: aturan lokal tampil di ledger tanpa mengubah angka model.
#[test]
fn the_ledger_separates_rules_from_model_calls_and_filters_them() {
    let studio = Studio::new();
    let brief = studio.task("Brief", Template::Brief, &[]);
    let check = studio.task("Periksa", Template::Checklist, &[]);
    studio.start(&brief, 2);
    studio.work(3, Some((420, 210)));
    studio.start(&check, 10 * DAY);
    studio.work(10 * DAY + 1, None);

    let totals = |filter: LedgerFilter| {
        let ledger = studio.ws.usage(&filter).unwrap();
        (ledger.total, ledger.reported, ledger.local_runs, ledger.entries.len())
    };
    assert_eq!(totals(LedgerFilter::default()), (630, 1, 1, 2));
    assert_eq!(totals(LedgerFilter { route: Some(Route::Rules), ..Default::default() }), (0, 0, 1, 1));
    assert_eq!(totals(LedgerFilter { route: Some(Route::Gguf), ..Default::default() }), (630, 1, 0, 1));
    assert_eq!(totals(LedgerFilter { route: Some(Route::Cloud), ..Default::default() }), (0, 0, 0, 0));
    assert_eq!(totals(LedgerFilter { task_id: Some(brief), ..Default::default() }), (630, 1, 0, 1));
    let model = |name: &str| LedgerFilter { model_ref: Some(name.into()), ..Default::default() };
    assert_eq!(
        totals(model(&studio.profile().model_ref)),
        (630, 1, 0, 1),
        "aturan lokal bukan panggilan model"
    );
    assert_eq!(totals(model("model lain")), (0, 0, 0, 0));
    assert_eq!(totals(LedgerFilter { from_ms: Some(T0 + DAY), ..Default::default() }), (0, 0, 1, 1));
    assert_eq!(totals(LedgerFilter { to_ms: Some(T0 + DAY), ..Default::default() }), (630, 1, 0, 1));
    assert_eq!(totals(LedgerFilter { project_id: Some("lain".into()), ..Default::default() }), (0, 0, 0, 0));
}

/// Jumlah tetap dari seluruh filter walaupun barisnya terbatas.
#[test]
fn totals_cover_more_than_the_rows_shown() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    for round in 0..4 {
        let run = studio.start(&task, 100 * round + 2);
        studio.work(100 * round + 3, Some((10, 5)));
        studio.review(&task, &run, Decision::RevisionRequested);
    }
    let ledger = studio.ws.usage(&LedgerFilter { limit: 3, ..Default::default() }).unwrap();
    assert_eq!((ledger.entries.len(), ledger.has_more, ledger.total), (3, true, 60));
}
