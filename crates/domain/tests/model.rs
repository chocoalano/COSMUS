//! Kecocokan model dengan perangkat, tanpa runtime.

use cosmus_domain::model::{Device, Fit, Level, Needs, Reason, fit, memory_limit};

const GIB: u64 = 1 << 30;

fn device(total: u64, available: u64, disk: u64) -> Device {
    Device {
        ram_total: Some(total * GIB),
        ram_available: Some(available * GIB),
        disk_free: Some(disk * GIB),
        chip: Some("Apple M2".into()),
        is_memory_shared: true,
    }
}

/// Bobot 2 GiB dan 64 KiB per token, sehingga 8192 token memakan 512 MiB.
const SMALL: Needs = Needs { weights: 2 * GIB, kv_per_token: 65_536, max_context: 40_960 };

fn has(fit: &Fit, is_it: impl Fn(&Reason) -> bool) -> bool {
    fit.reasons.iter().any(is_it)
}

#[test]
fn a_model_that_fits_the_free_memory_is_recommended_with_its_numbers() {
    let fit = fit(&SMALL, &device(16, 8, 100), 8_192, 0);
    assert_eq!((fit.level, fit.context), (Level::Recommended, 8_192));
    // Bobot, konteks, dan 512 MiB untuk runtime.
    assert_eq!(fit.needed, 3 * GIB);
    assert_eq!(fit.reasons, [Reason::Fits { needed: 3 * GIB, available: 8 * GIB }]);
}

#[test]
fn a_model_that_fits_only_after_closing_other_apps_says_so() {
    let fit = fit(&SMALL, &device(16, 2, 100), 8_192, 0);
    assert_eq!((fit.level, fit.context), (Level::Adjust, 8_192));
    assert_eq!(fit.reasons, [Reason::CloseApps { needed: 3 * GIB, available: 2 * GIB }]);
}

#[test]
fn a_smaller_context_is_offered_before_a_model_is_refused() {
    // 8 GiB menyisakan 6 GiB. Bobot 4 GiB dan 512 MiB menyisakan 1,5 GiB untuk konteks.
    let hungry = Needs { weights: 4 * GIB, kv_per_token: 262_144, max_context: 40_960 };
    let fit = fit(&hungry, &device(8, 8, 100), 8_192, 0);
    assert_eq!((fit.level, fit.context), (Level::Adjust, 4_096));
    assert!(has(&fit, |reason| *reason == Reason::SmallerContext { tokens: 4_096 }));
}

#[test]
fn a_model_larger_than_the_device_is_refused_with_the_reason() {
    let huge = Needs { weights: 7 * GIB, ..SMALL };
    let fit = fit(&huge, &device(8, 8, 100), 8_192, 0);
    assert_eq!(fit.level, Level::NotCompatible);
    let [Reason::TooLarge { needed, usable }] = fit.reasons[..] else { panic!("{:?}", fit.reasons) };
    assert!(needed > 7 * GIB, "{needed}");
    assert_eq!(usable, 6 * GIB);
}

#[test]
fn a_quarter_of_a_large_memory_is_left_for_the_system() {
    let huge = Needs { weights: 48 * GIB, ..SMALL };
    assert_eq!(fit(&huge, &device(64, 64, 100), 8_192, 0).level, Level::NotCompatible);
    let fits = Needs { weights: 47 * GIB, ..SMALL };
    assert_eq!(fit(&fits, &device(64, 64, 100), 8_192, 0).level, Level::Recommended);
}

#[test]
fn the_context_never_exceeds_what_the_model_knows() {
    let short = Needs { max_context: 3_000, ..SMALL };
    assert_eq!(fit(&short, &device(16, 8, 100), 8_192, 0).context, 3_000);
    assert_eq!(fit(&SMALL, &device(16, 8, 100), 512, 0).context, 512);
}

#[test]
fn a_full_disk_blocks_the_download_but_not_the_installed_model() {
    let download = fit(&SMALL, &device(16, 8, 2), 8_192, 2 * GIB);
    assert_eq!(download.level, Level::Adjust);
    assert!(!download.has_disk);
    assert!(has(&download, |reason| *reason == Reason::Disk { needed: 3 * GIB, free: 2 * GIB }));

    let installed = fit(&SMALL, &device(16, 8, 0), 8_192, 0);
    assert!(installed.has_disk);
    assert_eq!(installed.level, Level::Recommended);
}

#[test]
fn an_unreadable_device_is_unknown_and_never_recommended() {
    let blind = Device { ram_total: None, ..device(16, 8, 100) };
    assert_eq!(fit(&SMALL, &blind, 8_192, 0).level, Level::Unknown);
    let unsure = Device { ram_available: None, ..device(16, 8, 100) };
    assert_eq!(fit(&SMALL, &unsure, 8_192, 0).level, Level::Unknown);
    let no_disk = Device { disk_free: None, ..device(16, 8, 100) };
    assert_eq!(fit(&SMALL, &no_disk, 8_192, GIB).level, Level::Unknown);
}

#[test]
fn absurd_numbers_from_a_file_do_not_overflow() {
    let absurd = Needs { weights: u64::MAX, kv_per_token: u64::MAX, max_context: u32::MAX };
    assert_eq!(fit(&absurd, &device(16, 8, 100), 32_768, u64::MAX).level, Level::NotCompatible);
}

#[test]
fn the_memory_limit_leaves_room_above_the_estimate_but_not_the_whole_device() {
    assert_eq!(memory_limit(2 * GIB, &device(16, 8, 1)), 3 * GIB);
    // Seperempat di atas perkiraan dan 512 MiB, tetapi 1 GiB selalu tersisa.
    assert_eq!(memory_limit(6 * GIB, &device(8, 8, 1)), 7 * GIB);
}
