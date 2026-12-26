# 07 · Roadmap implementasi

Status awal paket adalah spesifikasi siap menjadi backlog. Setiap fase meninggalkan hasil yang dapat dijalankan atau diperiksa. Fase inti menguji kantor dan model. Rilis produk mencakup otomasi perangkat, notifikasi, dan Telegram pada platform yang dukungannya telah dibuktikan.

| Fase | Hasil yang dapat dicoba | Ketergantungan | Acceptance |
| --- | --- | --- | --- |
| M0 | Jendela native, versi terpin, dan matrix kemampuan OS | Spesifikasi ini | AC-01, AC-14, AC-22 |
| M1 | Denah dengan agen otonom, workspace lokal, dan daftar setara | M0 | AC-01, AC-02, AC-03, AC-12, AC-13 |
| M2 | Tugas, run, review, sumber, dan ledger dengan fixture | M1 | AC-04, AC-05, AC-06, AC-10, AC-11, AC-15 |
| M3 | Lima provider cloud dengan BYOK | M2 | AC-06, AC-07, AC-11, AC-12 |
| M4 | Katalog GGUF, unduhan, impor, dan load lokal | M2 | AC-08, AC-09, AC-11 |
| M5 | Workflow perangkat, persetujuan, dan penghentian | M2, POC M0 | AC-17, AC-18, AC-21, AC-23 |
| M6 | Inbox dan inisiatif dari notifikasi | M5 | AC-19, AC-22, AC-23 |
| M7 | Telegram privat untuk laporan, command, dan approval terbatas | M3, M5, M6 | AC-20, AC-23 |
| M8 | Paket rilis bertanda tangan sesuai platform, backup/restore, dan hasil verifikasi | M3–M7 | AC-16 dan verifikasi keseluruhan AC-01–AC-23 |

## M0 · Pembuktian stack dan platform

- [ ] Bentuk workspace Cargo, crate boundaries, pins, feature matrix, dan `Cargo.lock`.
- [ ] Buka satu jendela GPUI di Windows 11 x64, Ubuntu 24.04 x64, dan macOS Apple Silicon. Catat sistem, driver, mesin, serta versi toolchain.
- [ ] Verifikasi adaptor keyring dan SQLite bundled memuat JSON, FTS5, dan Backup API. Buktikan vault unavailable dengan mode kantor offline.
- [ ] Buktikan pemanggilan UI Automation, AXUIElement, dan AT-SPI pada satu aplikasi uji yang dapat diakses. Uji cabut izin dan sesi terkunci.
- [ ] Uji package identity Windows untuk Notification Listener. Uji satu sumber connector aplikasi di macOS dan Linux. Catat kemampuan notifikasi yang benar-benar tersedia.
- [ ] Pilih aset denah dan atlas versi awal dari desain yang disetujui. Simpan hak penggunaan aset dan ukuran build.
- [ ] Pasang CI format, lint, tes kontrak, periksa skema, dan smoke build. Catat baseline startup serta memori awal.

**Lulus bila** Tiga binary membuka jendela dan hasil POC per OS terdokumentasi. Capability yang belum terbukti berstatus terbatas atau tidak tersedia sehingga pengguna melihat status yang jujur.

## M1 · Workspace dan kantor offline

- [ ] Kerjakan registry, bootstrap database per workspace, pemeriksaan role, migrasi, dan seed proyek demo.
- [ ] Bentuk navgraph, reservasi waypoint, rutinitas sepuluh agen, inspector, kotak status, dan pilihan Denah/Daftar.
- [ ] Terapkan timer terpusat, pause, reduce motion, pembatas render, dan daftar yang dapat dioperasikan dengan keyboard.
- [ ] Uji simulator memakai clock dan RNG fixture. Tambahkan spy outbound dan tes sepuluh menit yang memeriksa jumlah panggilan model, receipt, serta XP.
- [ ] Uji dua workspace. Pastikan ID, query, dan file dari workspace lain tertolak.

**Lulus bila** Pengguna dapat membuka kantor, melihat agen hidup, dan mencoba navigasi tanpa koneksi atau kenaikan token.

## M2 · Pekerjaan, pengetahuan, dan pemakaian

- [ ] Implementasi proyek, agen, tugas, dependensi DAG, command versioned, dan state machine.
- [ ] Buat impor sumber teks/Markdown versi immutable, FTS, selector cuplikan, dan referensi pada output.
- [ ] Implementasi antrean, runner lokal, fixture model, pembatas penggunaan, pembatalan, dan recovery.
- [ ] Buat persetujuan hasil dan pencatatan XP atomik. Tampilkan revisi, sumber, serta alasan perubahan status.
- [ ] Tulis receipt token, koneksi per panggilan, kondisi unknown, UI ledger, dan filter. Validasi fixture 420 input + 210 output, duplicate receipt, cancel, dan restart.
- [ ] Uji workflow demo brief → naskah → checklist lokal. Pastikan aksi publikasi demo hanya menandai hasil siap dijadwalkan.

**Lulus bila** Alur tugas offline bisa selesai, status konsisten setelah restart, dan ledger membedakan aturan lokal dari panggilan model.

## M3 · Cloud BYOK

- [ ] Implementasi profil OpenAI, Claude, Gemini, DeepSeek, dan Qwen Cloud beserta validasi keyring, model, dan region bila relevan.
- [ ] Uji streaming/final usage, rate limit, unauthorized, timeout, pembatalan, kemampuan model, dan laporan token yang hilang.
- [ ] Selesaikan preview konteks dan route sebelum pengguna menjalankan pekerjaan cloud. Pastikan local-only dan force offline menahan egress.
- [ ] Jalankan smoke test terotorisasi untuk kelima provider dengan akun pengujian. Pisahkan fixture CI dari hasil koneksi nyata.

**Lulus bila** Lima provider dibuktikan dengan satu run berhasil dan ledger yang mencocokkan laporan provider, atau status transparan bila provider tidak melaporkan angka.

## M4 · Model lokal

- [ ] Siapkan runtime per platform dengan manifest, checksum, backend CPU dan backend GPU yang teruji.
- [ ] Buat profil RAM, VRAM/unified memory, disk, metadata model, estimator, dan penjelasan setiap rekomendasi.
- [ ] Kurasi katalog Hugging Face dengan revisi dan varian terpin. Implementasi impor serta unduhan staging, verifikasi, dan kelanjutan bila tersedia.
- [ ] Uji penolakan file rusak, disk penuh, profil rendah memori, gated model, timeout load, pembersihan proses, dan runtime idle unload.
- [ ] Jalankan satu pekerjaan GGUF offline pada setiap OS dan catat receipt runtime.

**Lulus bila** Pengguna dapat memilih model yang masuk akal, mengunduh atau mengimpor, melakukan load check, dan menjalankan pekerjaan lokal dengan angka yang dilaporkan runtime.

## M5 · Workflow aplikasi perangkat

- [ ] Buat discovery aplikasi, target terdaftar, per-action capability, izin aktual OS, dan editor workflow versi.
- [ ] Implementasikan langkah launch, focus, inspect, set text, dan invoke pada kontrol teruji. Pakai connector resmi saat tersedia.
- [ ] Buat preview tanpa efek, classifier risiko, approval terikat digest, scope per langkah, dan pemeriksaan target sebelum dispatch.
- [ ] Implementasikan lease UI, kotak persetujuan, stop darurat, dan jurnal efek dengan `needs_confirmation`.
- [ ] Jalankan satu workflow baca-saja dan satu workflow mutatif yang dapat dibalik pada aplikasi uji per OS. Verifikasi target berubah, approval kedaluwarsa, izin dicabut, dan sesi terkunci.

**Lulus bila** Workflow terdaftar dapat selesai sesuai approval dan berhenti sebelum efek saat prasyarat berubah.

## M6 · Inbox dan inisiatif notifikasi

- [ ] Terbitkan capability matrix berdasarkan POC. Implementasikan sumber resmi yang teruji, connector aplikasi, inbox teredaksi, dan revoke akses.
- [ ] Tambahkan dedupe, cooldown, prioritas, TTL, dan aturan triase yang dapat membuat draf atau usulan workflow.
- [ ] Tampilkan alasan rule yang terpicu. Uji notifikasi positif, negatif, duplikat, data sensitif, dan isi yang berpura-pura menjadi instruksi.
- [ ] Verifikasi capture dan usulan lokal menghasilkan 0 panggilan model serta 0 XP.

**Lulus bila** Pengguna memperoleh tindak lanjut yang dapat ditinjau dari sumber yang diizinkan, dengan batas OS yang terlihat di aplikasi.

## M7 · Telegram

- [ ] Terapkan koneksi bot BYOK, pairing chat privat dengan konfirmasi desktop, revocation, isolation scope, dan long polling yang dapat dihentikan.
- [ ] Tambahkan command registry, dedupe update, TTL callback, rate limit, dan filter data keluar.
- [ ] Implementasikan laporan tugas, antrian approval, summary token, dan relay notifikasi metadata yang diizinkan.
- [ ] Uji `/run` membuat permintaan workflow. Approval remote diuji hanya untuk scope baca-saja yang diizinkan. Aksi tulis memerlukan desktop.
- [ ] Uji chat grup/asing, update ulang, jaringan putus, perangkat offline, queue berhenti, dan hasil send unknown.

**Lulus bila** Pengguna dapat memantau dan meminta pekerjaan dari Telegram, sementara keputusan sensitif tetap melalui alur persetujuan yang ditetapkan.

## M8 · Paket rilis dan verifikasi

- [ ] Jalankan skenario AC-01 sampai AC-23 dan simpan matriks AC × OS × status bukti.
- [ ] Buat installer atau bundle untuk target yang disepakati. Jalankan pemeriksaan signing, notarization bila berlaku, dan manifest runtime terverifikasi.
- [ ] Lakukan uji instal baru, upgrade, backup, restore, pemulihan crash, rotasi credential, dan peluncuran tanpa internet.
- [ ] Ukur cold start p95 dari 20 peluncuran per profil. Ukur RSS dan CPU desktop idle selama 60 detik setelah stabil. Uji 10 agen bergerak pada jendela 1280×800, dengan dan tanpa panel ledger terbuka. Laporkan p95 frame dan error setiap platform.
- [ ] Rekam profil referensi Intel i5-1135G7/16 GiB untuk Windows/Linux dan Apple M1/8 GiB untuk macOS, atau profil pengganti yang dicatat alasannya. Laporkan runtime lokal dan VRAM/unified memory secara terpisah.
- [ ] Uji secara manual keyboard, skala 125%/150%, reduce motion, inbox, approval, emergency stop, dan pesan Telegram teredaksi.
- [ ] Tampilkan dukungan per aplikasi, provider, dan jenis notifikasi berdasarkan bukti. Tandai rute terbatas dan tindakan yang tersedia.

**Lulus bila** Setiap AC memiliki bukti sesuai platform. Temuan yang menghalangi isolasi, persetujuan, penggunaan token yang benar, atau penghentian kerja menahan rilis fitur terkait.

## Perintah minimum setelah workspace dibuat

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo tree --locked -p office_sim -e features
cargo build --locked --release -p desktop
```

Gunakan fixture sintetis untuk uji routine. Smoke test berizin memeriksa native OS, provider, dan Telegram. Catat hasil dalam bentuk AC, platform, build commit, jenis fixture atau koneksi nyata, dan bukti. Mulai dari M0, lalu bangun satu alur **agen berjalan → tugas dimulai → hasil ditinjau → token dan XP terlihat** sebelum memperluas otomasi perangkat.
