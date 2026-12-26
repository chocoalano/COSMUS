//! Penyalahgunaan izin harus gagal saat kompilasi, bukan saat berjalan.

#[test]
fn a_permit_cannot_be_forged_copied_reused_or_granted_with_a_missing_gate() {
    trybuild::TestCases::new().compile_fail("tests/tipe/*.rs");
}
