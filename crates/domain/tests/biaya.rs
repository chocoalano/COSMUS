//! Harga dan batas biaya model cloud.

use cosmus_domain::cost::{CostLimits, MAX_COST, Price, about, exact, parse_limit, parse_price};

#[test]
fn a_cost_is_exact_and_rounds_up() {
    let price = Price::new(4_000_000, 20_000_000).unwrap();
    assert_eq!(price.of(1_000_000, 1_000_000), 24_000_000);
    assert_eq!(price.of(1_500, 200), 6_000 + 4_000);
    // Seperlima dari satuan terkecil tetap satu satuan, supaya pemakaian tidak pernah tercatat gratis.
    let tiny = Price::new(200_000, 0).unwrap();
    assert_eq!((tiny.of(1, 0), tiny.of(5, 0), tiny.of(6, 0)), (1, 1, 2));
    assert_eq!(Price::new(0, 0).unwrap().of(1_000_000, 1_000_000), 0);
}

/// Laporan pemakaian berasal dari luar, jadi angkanya tidak boleh meluap atau mengurangi yang sudah terpakai.
#[test]
fn an_absurd_report_is_capped_and_never_negative() {
    let price = Price::new(10_000_000_000, 10_000_000_000).unwrap();
    assert_eq!(price.of(i64::MAX, i64::MAX), MAX_COST);
    assert_eq!(price.of(-5, -5), 0);
}

#[test]
fn only_a_sensible_price_is_accepted() {
    assert!(Price::new(-1, 0).is_none() && Price::new(0, -1).is_none());
    assert!(Price::new(10_000_000_001, 0).is_none() && Price::new(0, 10_000_000_001).is_none());
    assert!(Price::new(0, 0).unwrap().is_free() && !Price::new(0, 1).unwrap().is_free());
}

#[test]
fn a_price_reads_the_way_a_provider_writes_it() {
    let cases = [
        ("4", Some(4_000_000)),
        (" 0,25 ", Some(250_000)),
        ("0.25", Some(250_000)),
        ("$2.50", Some(2_500_000)),
        ("US$ 2,5", Some(2_500_000)),
        ("0.0375", Some(37_500)),
        ("0", Some(0)),
        ("0.000001", Some(1)),
        ("0.0000001", None),
        ("1.000,50", None),
        ("1,000.50", None),
        ("1.000", None),
        ("2,000", None),
        ("", None),
        (".", None),
        (".5", None),
        ("5.", None),
        ("-1", None),
        ("1e3", None),
        ("٤", None),
        ("empat", None),
        ("10000", Some(10_000_000_000)),
        ("10001", None),
        ("99999999999999999999", None),
    ];
    for (text, wanted) in cases {
        assert_eq!(parse_price(text), wanted, "{text:?}");
    }
}

/// `1.500` bisa berarti seribu lima ratus atau satu setengah. Untuk batas, keduanya terlalu jauh untuk ditebak.
#[test]
fn a_limit_has_at_most_two_decimals_and_is_never_zero() {
    let cases = [
        ("5", Some(5_000_000)),
        ("0,50", Some(500_000)),
        ("12.5", Some(12_500_000)),
        ("1.500", None),
        ("0", None),
        ("0,00", None),
        ("1000000", Some(1_000_000_000_000)),
        ("1000001", None),
    ];
    for (text, wanted) in cases {
        assert_eq!(parse_limit(text), wanted, "{text:?}");
    }
}

#[test]
fn limits_say_whether_they_can_be_kept() {
    let limits = |daily, monthly| CostLimits { daily, monthly };
    for good in [limits(None, None), limits(Some(1), None), limits(None, Some(1)), limits(Some(5), Some(5))] {
        assert!(good.is_sensible(), "{good:?}");
    }
    for bad in [
        limits(Some(0), None),
        limits(None, Some(-1)),
        limits(Some(6), Some(5)),
        limits(Some(MAX_COST + 1), None),
    ] {
        assert!(!bad.is_sensible(), "{bad:?}");
    }
}

#[test]
fn money_reads_the_way_a_person_writes_it() {
    let cases = [
        (0, "US$0,00"),
        (5_000_000, "US$5,00"),
        (2_500_000, "US$2,50"),
        (37_500, "US$0,0375"),
        (1, "US$0,000001"),
        (1_234_567_890_000, "US$1.234.567,89"),
    ];
    for (micros, wanted) in cases {
        assert_eq!(exact(micros), wanted);
    }
    // Biaya tidak pernah tampil lebih kecil dari yang sebenarnya.
    assert_eq!(
        (about(1).as_str(), about(1_300).as_str(), about(1_301).as_str()),
        ("US$0,0001", "US$0,0013", "US$0,0014")
    );
}
