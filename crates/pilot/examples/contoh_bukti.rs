//! Menulis satu bukti contoh dengan naskah legal yang sekarang dan isian contoh:
//! `cargo run -p cosmus-pilot --example contoh_bukti -- keluaran.pdf`.

use cosmus_pilot::{Consent, Decision, Document, Facts, Participant, day_start};

const TERMS: &str = include_str!("../../../docs/legal/syarat-uji-coba.md");
const PRIVACY: &str = include_str!("../../../docs/legal/pemberitahuan-privasi.md");

fn main() {
    let path = std::env::args().nth(1).expect("sebutkan berkas tujuannya");
    let facts: Facts = [
        ("WHATSAPP_PEMILIK", "+447700900123"),
        ("PENYELENGGARA_NAMA", "Penyelenggara Contoh"),
        ("PENYELENGGARA_BENTUK", "perorangan"),
        ("PENYELENGGARA_ALAMAT", "Jalan Contoh 1, Jakarta"),
        ("KONTAK_DUKUNGAN", "dukungan@contoh.id, telepon 021 5550100"),
        ("KONTAK_PRIVASI", "privasi@contoh.id"),
        ("DURASI_HARI", "14"),
        ("BIAYA", "tidak ada"),
        ("DOMISILI_SENGKETA", "Pengadilan Negeri Jakarta Selatan"),
        ("RETENSI_BUKTI", "1 tahun sejak masa aktif lisensi berakhir"),
    ]
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .into();
    let document =
        |text: &str| Document::fill(text, "1.0-contoh", "9 Januari 2027", &facts).expect("semua isian ada");
    let consent = Consent {
        id: "CSM-7K3M9QRT".into(),
        participant: Participant::new(
            "UND-0001",
            "Peserta Contoh",
            "PT Contoh Sejahtera",
            "Manajer Operasional",
        )
        .expect("isian sah"),
        decision: Decision::Accepted,
        decided_at_ms: day_start("2027-01-09").expect("tanggal sah") + 34_200_000,
        terms: document(TERMS),
        privacy: document(PRIVACY),
        app_version: env!("CARGO_PKG_VERSION").into(),
    };
    std::fs::write(path, consent.into_evidence().pdf).expect("berkas tertulis");
}
