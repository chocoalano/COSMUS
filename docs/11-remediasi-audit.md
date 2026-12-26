# 11 · Remediasi audit

Status setiap temuan audit 26 Desember 2026, sebelum kandidat rilis macOS. Dokumen ini diperbarui bersama kodenya.

- **LULUS**: kodenya diperbaiki, tes penolakannya ada, dan hasilnya diperiksa.
- **BELUM**: masih dikerjakan.
- **TERBLOKIR**: menunggu akses atau keputusan. Yang dibutuhkan disebut di bagian Hambatan.
- **DI LUAR CAKUPAN RILIS**: sengaja tidak masuk paket macOS pertama.

## P0 · Login, tindakan, dan data

| ID | Temuan | Status | Perubahan dan bukti |
| --- | --- | --- | --- |
| A1 | Login lama di browser dapat membuka kunci atau mengganti akun | LULUS | `sso_client/src/lib.rs` `check_login`, `session.rs` `finish_sign_in`. Tes `sso_client/tests/login.rs`, `kunci.rs`, `sesi.rs`, dan `callback.rs`: login baru, login lama, akun lain, dan callback yang bukan milik percobaan. |
| A2 | Bukti selesai, fokus, dan kesegaran target pada layar | LULUS pada tes otomatis, TERBLOKIR pada jendela asli (H1) | `platform_bridge/src/sight.rs`, `macos_screen.rs`, `macos_ax.rs`, `approval/src/gates.rs` `Spot`. Tes `sight.rs`, `approval/tests/layar.rs`, `app_core/tests/otomasi.rs`. |
| A3 | Masa izin habis di tengah ketikan panjang | LULUS pada tes otomatis, TERBLOKIR pada jendela asli (H1) | `approval/src/gates.rs` `START`, `OPERATION`, `PER_UNIT`, `LONGEST`. Tes `approval/tests/gerbang.rs`, `app_core/tests/otomasi.rs` untuk pembatalan di tengah ketikan. |
| A4 | Koneksi dan pengiriman cloud hanya memerlukan klik | LULUS | `app_core/src/cloud.rs` `NewModel::act`, `CloudPreview::act`, migrasi `0010_kehadiran_cloud.sql`. Tes `app_core/tests/cloud.rs`, `storage_sqlite/tests/cloud.rs`, `skema.rs`, `desktop/tests/cloud.rs`. |
| A5 | Penilaian risiko dari kata, bukan dari konteks | LULUS pada tes otomatis | `approval/src/risk.rs`. Tes `approval/tests/risiko.rs`, `platform_bridge/tests/aksesibilitas_macos.rs`. Batasnya disebut di matriks platform. |
| A6 | Asal rencana, huruf mirip, dan bentuk domain tidak tampil | LULUS | `domain/src/letters.rs`, `desktop/src/consent.rs`, `text.rs`. Tes `desktop/tests/otomasi.rs`, `teks.rs`. |
| A7 | Database dan auditnya dapat diganti dengan versi lama | LULUS | `storage_sqlite/src/anchor.rs`. Tes `storage_sqlite/tests/jangkar.rs`, `app_core/tests/pemulihan.rs`. |
| A8 | Teks layar dan aplikasi lain tersimpan tanpa batas waktu | LULUS | `storage_sqlite/src/automation.rs` `purge_seen_text`, `purge_records`, `app_core/src/journal.rs`. Tes `storage_sqlite/tests/otomasi.rs`, dan `app_core/tests/alat/mod.rs` `OnlyKnownWords`, yang memeriksa catatan kerja di akhir setiap tes layanan. |

## P0 · Pemulihan, antrean, dan konsistensi

| ID | Temuan | Status | Perubahan dan bukti |
| --- | --- | --- | --- |
| B1 | Cadangan tidak diperiksa, tidak otomatis, dan ruang kerja rusak tidak bisa dipulihkan | LULUS | `storage_sqlite/src/backup.rs`, `copies.rs`, `desktop/src/recovery.rs`. Tes `storage_sqlite/tests/cadangan.rs`, `app_core/tests/pemulihan.rs`, `desktop/tests/pemulihan.rs`. |
| B2 | Vault, registry, atau disk bermasalah berakhir di jalan buntu | LULUS | `storage_sqlite/src/connection.rs`, `app_core/src/lib.rs` `thaw`, `desktop/src/recovery.rs`. Tes `app_core/tests/ketahanan.rs`, `disk_penuh_macos.rs` pada volume yang benar-benar penuh. |
| B3 | Hasil model yang terpotong atau gagal disimpan hilang | LULUS | `app_core/src/worker.rs`, `ai_gateway/src/cloud.rs`. Tes `app_core/tests/ketahanan.rs`, `cloud.rs`, `ai_gateway/tests/cloud.rs`. |
| B4 | Kegagalan satu pekerja menghentikan yang lain, dan tidak ada log | LULUS | `app_core/src/duties.rs`, `journal.rs`. Tes `app_core/tests/ketahanan.rs`. |
| B5 | Run yang berhenti selalu mulai dari langkah pertama | LULUS | Migrasi `0013_lanjutan.sql`, `app_core/src/flows.rs` `resume_flow`. Tes `storage_sqlite/tests/otomasi.rs`, `app_core/tests/otomasi.rs`, `desktop/tests/otomasi.rs`. Aplikasi lain tidak punya kunci idempotensi, jadi langkah yang belum pasti selalu ditanyakan kepada orang. |
| B6 | Prasyarat yang diarsipkan mengunci tugas, dan tidak ada penghapusan | LULUS | Migrasi `0014_hapus.sql`, `storage_sqlite/src/removal.rs`, `desktop/src/removal.rs`. Tes `storage_sqlite/tests/hapus.rs`, `app_core/tests/pekerjaan.rs`, `cadangan.rs`, `desktop/tests/hapus.rs`. |
| B7 | Papan kerja memuat semuanya sekaligus | LULUS | `app_core/src/board.rs`, `storage_sqlite/src/documents.rs`, `ledger.rs`. Angkanya di bagian Volume besar. |

## P1 · Autonomi dengan persetujuan

| ID | Temuan | Status | Perubahan dan bukti |
| --- | --- | --- | --- |
| C1 | Tidak ada penjadwal | BELUM | |
| C2 | Kunci otomatis tidak mengenal aktivitas di aplikasi lain, dan menunggu dihitung sebagai berjalan | BELUM | |
| C3 | Tidak ada notifikasi native, badge, atau ringkasan Telegram yang lengkap | BELUM | |
| C4 | Rencana hanya datar dan literal | BELUM | |
| C5 | Usulan model tidak bisa menyebut syarat berhasil | BELUM | |
| C6 | Aksi layar terbatas pada klik dan ketik | BELUM | |
| C7 | Antrean persetujuan sulit dibaca | BELUM | |

## P1 · AI, pengetahuan, dan UX

| ID | Temuan | Status | Perubahan dan bukti |
| --- | --- | --- | --- |
| D1 | Petunjuk peran dan keluaran terstruktur | BELUM | |
| D2 | Batas biaya | BELUM | |
| D3 | Impor PDF, DOCX, XLSX, dan ekspor | BELUM | |
| D4 | Checklist memeriksa bahan, bukan hasil | BELUM | |
| D5 | Konfigurasi saat dibuka dari Dock | BELUM | |
| D6 | Editor workflow, teks panjang, dan baris baru | BELUM | |
| D7 | Pencarian, tenggat, dan prioritas tugas | BELUM | |
| D8 | "Otomasi siap" tampil tanpa diperiksa | BELUM | |

## P1 dan P2 · Pengujian nyata dan rilis

| ID | Temuan | Status | Perubahan dan bukti |
| --- | --- | --- | --- |
| E1 | Aplikasi uji macOS di proses terpisah | BELUM | |
| E2 | Provider dan bot asli | TERBLOKIR (H2) | |
| E3 | Klaim di matriks platform | BELUM | |
| E4 | Windows dan Linux | DI LUAR CAKUPAN RILIS | |
| F1 | Ikon, paket, penandatanganan, dan pembaruan | LULUS untuk ikon, paket, dan hardened runtime. Uji coba memakai paket tanpa Developer ID dan notarisasi atas keputusan pemilik produk, dan rilis publik tetap TERBLOKIR (H3). BELUM untuk pembaruan otomatis (R43) | `assets/app`, `crates/desktop/macos`, `scripts/rilis-macos.sh`, `.github/workflows/release.yml`. Bukti paket di [10-platform-matrix.md](10-platform-matrix.md#kandidat-internal). R43 di [13-backlog-rilis.md](13-backlog-rilis.md). |
| F2 | Tinjauan keamanan independen | TERBLOKIR (H4) | |

## Volume besar

2.000 tugas, 6.000 pengerjaan, dan 300 dokumen berisi 5.000 kata. Median pada build pengembangan di mesin uji, diukur dengan `cargo test -p cosmus-app-core --test volume -- --ignored --nocapture`.

| Yang diukur | Sebelum | Sesudah |
| --- | --- | --- |
| Membuka ruang kerja | 171 ms | 49 ms |
| Memilih tugas | 216 ms | 3 ms |
| Mencari satu kata yang ada di semua dokumen | 280 ms | 75 ms |
| Mencari tiga kata, yang terakhir awalan dari ribuan kata | 2,4 detik | 1,5 detik |
| Mencari awalan `kata12` | 302 ms | 104 ms |
| Membuat tugas | 161 ms | 45 ms |

Mesinnya sibuk selama pengukuran, jadi selisih kecil tidak berarti. Papan tidak dibaca ulang selama databasenya tidak berubah, dan bagian yang tidak bergantung pada pilihan di layar dipakai lagi. Memori proses tes berubah dari 26 MB menjadi 28 MB saat papannya dibuka.

## Hambatan

| ID | Yang tertahan | Yang dibutuhkan | Yang berwenang |
| --- | --- | --- | --- |
| H1 | Tes layar pada jendela asli | Pengenal tulisan macOS bekerja lagi, kemungkinan setelah memori Mac longgar atau Mac dimulai ulang. Untuk aplikasi di proses lain, juga izin Aksesibilitas dan Perekaman Layar | Pemilik Mac |
| H2 | Integrasi OpenAI, Claude, Gemini, DeepSeek, Qwen, layanan kompatibel, dan Telegram | Kunci uji dengan batas biaya, dan bot uji | Pemilik akun tiap layanan |
| H3 | Developer ID dan notarisasi | Sertifikat dan akses App Store Connect | Pemegang akun Apple Developer |
| H4 | Tinjauan keamanan independen | Peninjau di luar tim yang menulis kode ini | Pemilik produk |
