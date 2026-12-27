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
| A2 | Bukti selesai, fokus, dan kesegaran target pada layar | LULUS pada tes otomatis dan jendela asli milik tes, TERBLOKIR pada aplikasi di proses lain (H1) | `platform_bridge/src/sight.rs`, `macos_screen.rs`, `macos_ax.rs`, `macos_hand.rs` `must_be_on_top`, `approval/src/gates.rs` `Spot`. Tes `sight.rs`, `approval/tests/layar.rs`, `app_core/tests/otomasi.rs`, dan `platform_bridge/tests/layar_macos.rs` dengan 13 pemeriksaan pada jendela macOS. |
| A3 | Masa izin habis di tengah ketikan panjang | LULUS pada tes otomatis dan jendela asli milik tes, TERBLOKIR pada aplikasi di proses lain (H1) | `approval/src/gates.rs` `START`, `OPERATION`, `PER_UNIT`, `LONGEST`. Tes `approval/tests/gerbang.rs`, `app_core/tests/otomasi.rs` untuk pembatalan di tengah ketikan, dan `platform_bridge/tests/layar_macos.rs` untuk 1.000 karakter di jendela macOS. |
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

Temuan tambahan selama perbaikan:

| ID | Temuan | Status | Perubahan dan bukti |
| --- | --- | --- | --- |
| B8 | Perintah pengguna gagal dengan "database is locked" selama cadangan otomatis sedang menulis | LULUS | `storage_sqlite/src/connection.rs` memakai transaksi IMMEDIATE. Tes `storage_sqlite/tests/kerja.rs` `a_command_waits_while_another_connection_is_writing`, yang gagal sebelum perbaikannya. |

## P1 · Autonomi dengan persetujuan

| ID | Temuan | Status | Perubahan dan bukti |
| --- | --- | --- | --- |
| C1 | Tidak ada penjadwal | LULUS | `domain/src/schedule.rs`, migrasi `0015_jadwal.sql`, `storage_sqlite/src/schedules.rs`, `app_core/src/schedules.rs`, `desktop/src/schedules.rs`. Tes `domain/tests/jadwal.rs`, `storage_sqlite/tests/jadwal.rs`, `skema.rs`, `app_core/tests/jadwal.rs`, `desktop/tests/jadwal.rs`. |
| C2 | Kunci otomatis tidak mengenal aktivitas di aplikasi lain, dan menunggu dihitung sebagai berjalan | LULUS | `platform_bridge/src/macos_hand.rs` `user_idle`, `sso_client/src/lock.rs` `used`, `app_core/src/duties.rs` `DeviceState`, `desktop/src/flows.rs` `stopped_panel`. Batas waktu bekerja terpisah dari waktu menunggu sejak migrasi `0013_lanjutan.sql`. Tes `sso_client/tests/kunci.rs`, `app_core/tests/ketahanan.rs`, `otomasi.rs`, `platform_bridge/tests/mesin.rs`, `desktop/tests/otomasi.rs`. |
| C3 | Tidak ada notifikasi native, badge, atau ringkasan Telegram yang lengkap | LULUS pada tes otomatis dan lencana Dock asli, TERBLOKIR untuk pemberitahuan macOS yang tampil dan Telegram asli (H2, H5) | `app_core/src/attention.rs`, `desktop/src/attention.rs`, `telegram_bridge/src/report.rs`, migrasi registry `0009_pemberitahuan.sql`. Tes `desktop/tests/pemberitahuan.rs`, `storage_sqlite/tests/notifikasi.rs`, `telegram.rs`, `app_core/tests/telegram.rs`, `notifikasi.rs`, `ketahanan.rs`, `telegram_bridge/tests/laporan.rs`, `platform_bridge/tests/penghenti_macos.rs`. |
| C4 | Rencana hanya datar dan literal | LULUS pada tes otomatis, TERBLOKIR pada aplikasi di proses lain (H1) | `workflow_engine/src/stage.rs`, `app_core/src/flows.rs`, `approval/src/plan.rs` `Taken`, `desktop/src/stages.rs`. Nilai bertipe dari langkah membaca, syarat, pengulangan dengan jumlah tetap, dan waktu tunggu. Tes `workflow_engine/tests/tahap.rs`, `app_core/tests/tahap.rs`, `desktop/tests/otomasi.rs`. Setiap tahap ditanyakan sendiri dengan nilai yang sebenarnya, sesuai aturan bahwa tidak ada "setujui semua". |
| C5 | Usulan model tidak bisa menyebut syarat berhasil | LULUS | `workflow_engine/src/suggest.rs` `bukti`, `approval/src/plan.rs` `lacks_proof`, `desktop/src/builder.rs`. Tes `workflow_engine/tests/usulan.rs`, `desktop/tests/usulan.rs`. Tanda selesai hanya boleh menunjuk tulisan atau jendela yang bisa dilihat pengamat, dan yang tidak punya tanda disebut saat menyusun. |
| C6 | Aksi layar terbatas pada klik dan ketik | LULUS pada tes otomatis, TERBLOKIR pada browser dan aplikasi yang sungguhan (H1) | `approval/src/plan.rs`, `risk.rs` `judge_enter`, `gates.rs` `judge`, `apps.rs` `Standing::Browser`, `platform_bridge/src/macos_ax.rs`, `files.rs`, `desktop/src/builder.rs`, `consent.rs`. Pilihan, menu, Tab, Enter, Escape, pintasan dari daftar tertutup, dokumen yang dipilih orangnya, dan pengisian di situs yang alamatnya disetujui. Menggulir sudah ada sejak `screen.scroll`. Tidak satu pun ditawarkan ke model. Tes `approval/tests/aksi.rs`, `platform_bridge/tests/aksesibilitas_macos.rs`, `papan_ketik_macos.rs`, `storage_sqlite/tests/otomasi.rs`, `app_core/tests/otomasi.rs`, `workflow_engine/tests/usulan.rs`, dan `desktop/tests/otomasi.rs`. Batasnya ditulis di 10-platform-matrix.md. |
| C7 | Antrean persetujuan sulit dibaca | LULUS pada tes otomatis | `desktop/src/queue.rs`. Halaman **Menunggu Anda** menampilkan tiap permintaan dengan yang ditanyakan sekarang, langkahnya, akibatnya, peminta, dan usianya. Sebelumnya header hanya membuka permintaan terbaru, dan sisanya di Kantor mengarah ke Tugas yang tidak menampilkannya. Permintaan dikelompokkan untuk dibaca saja: `AGENTS.md` melarang "setujui semua", jadi tiap baris tetap dijawab sendiri. Tes di `desktop/tests/otomasi.rs`: `several_requests_are_listed_with_what_each_will_do`, `refusing_from_the_list_returns_to_what_is_left`, dan `an_uncertain_run_is_in_the_list_too`. |

## P1 · AI, pengetahuan, dan UX

| ID | Temuan | Status | Perubahan dan bukti |
| --- | --- | --- | --- |
| D1 | Petunjuk peran dan keluaran terstruktur | LULUS pada tes otomatis, TERBLOKIR pada provider asli (H2) | `app_core/src/worker.rs` `request_for`, `plans.rs`, `ai_gateway` `Request.shape`. Tes `app_core/tests/usulan.rs`, `ai_gateway/tests/cloud.rs`, `lokal.rs`, `desktop/tests/usulan.rs`. |
| D2 | Batas biaya | LULUS pada tes otomatis, TERBLOKIR untuk mencocokkannya dengan tagihan provider asli (H2) | `domain/src/cost.rs`, migrasi `0026_biaya.sql`, `storage_sqlite/src/costs.rs`, `cloud.rs` `admit`, `desktop/src/costs.rs`. Biaya terbesar dicadangkan bersama izin mengirim, digantikan laporan pemakaian satu kali, dan tetap dihitung bila tidak dilaporkan. Harga wajib diisi orangnya. Batas harian dan bulanan boleh dikosongkan, karena setiap pengiriman tetap ditanyakan. Tes `domain/tests/biaya.rs`, `storage_sqlite/tests/biaya.rs`, `skema.rs`, `app_core/tests/cloud.rs`, `kendali.rs`, `kelola_tim.rs`, `telegram_bridge/tests/tim.rs`, dan `desktop/tests/cloud.rs`. |
| D3 | Impor PDF, DOCX, XLSX, dan ekspor | LULUS pada tes otomatis di macOS. Belum dicoba dengan dokumen kerja sungguhan | `documents/src`, `platform_bridge/src/macos_pdf.rs`, `app_core/src/import.rs`, `report.rs` `export_result`, `desktop/src/desk.rs`, `tasks.rs`. Haknya diperiksa sebelum berkasnya dibuka. Tiap penolakan punya sebab dan kalimat sendiri, dan yang tidak ikut terbaca disebutkan. Halaman pindaian dibaca Vision di perangkat ini. Hasil disimpan sebagai Markdown dan tabelnya sebagai CSV lewat dialog OS, dan tercatat. Tes `documents/tests/word.rs`, `tabel.rs`, `platform_bridge/tests/pdf_macos.rs`, `domain/tests/checklist.rs`, `app_core/tests/dokumen.rs`, `desktop/tests/pekerjaan.rs`, dan `teks.rs`. Batasnya ditulis di 10-platform-matrix.md. |
| D4 | Checklist memeriksa bahan, bukan hasil | LULUS | `domain/src/checklist.rs`. Tes `domain/tests/checklist.rs`, `app_core/tests/pekerjaan.rs`. |
| D5 | Konfigurasi saat dibuka dari Dock | LULUS pada tes otomatis, TERBLOKIR untuk bundel yang dibuka dari Dock (H1) | `app_core/src/cli.rs`, `desktop/src/connections.rs`. Environment tetap didukung. Kunci dan alamat bisa diambil dari konfigurasi terminal yang dipilih orangnya, dibaca sebagai teks dan tidak pernah dijalankan. Kuncinya masuk Keychain dan alamatnya masuk koneksi saat dihubungkan. Tes `app_core/tests/pengaturan.rs`, `app_core/tests/dock.rs` (dua proses), dan `desktop/tests/cloud.rs`. |
| D6 | Editor workflow, teks panjang, dan baris baru | LULUS | `desktop/src/builder.rs`, `text_field.rs`, `flows.rs`. Langkah diubah di tempatnya, isian yang belum disimpan ditanyakan sebelum ditinggalkan, run lama tetap memakai versinya, dan teks yang terlalu panjang atau berisi baris baru tetap utuh sampai orangnya memilih perbaikannya. Tes `desktop/tests/otomasi.rs` dan `desktop/src/text_field.rs`. |
| D7 | Pencarian, tenggat, dan prioritas tugas | LULUS | Migrasi `0016_tenggat.sql`, `desktop/src/tasks.rs` `found`, `terms_of`. Tes `storage_sqlite/tests/jadwal.rs`, `desktop/tests/jadwal.rs`. |
| D8 | "Otomasi siap" tampil tanpa diperiksa | LULUS | `app_core/src/readiness.rs`, `desktop/src/text.rs` `automation`, `desktop/src/flows.rs` `reader_panel`. Tes `desktop/tests/otomasi.rs` `ready_means_the_reader_was_proven`, dan `platform_bridge/tests/pembaca_macos.rs` dengan pengenal tulisan macOS yang asli. |

## P1 dan P2 · Pengujian nyata dan rilis

| ID | Temuan | Status | Perubahan dan bukti |
| --- | --- | --- | --- |
| E1 | Aplikasi uji macOS di proses terpisah | LULUS untuk penolakan tanpa izin, dan untuk tekanan, teks panjang, dan pergantian target lewat aksesibilitas di jendela tes sendiri. TERBLOKIR di mesin ini untuk fokus, klik, dan ketikan ke program lain (H1), dan menunggu mesin CI | `platform_bridge/tests/formulir_macos.rs` dengan aplikasi uji `tests/formulir`. Dua celah yang ditemukannya ditutup di `macos_ax.rs`: `is_still_open` dan `press`. Hasil per baris di [10-platform-matrix.md](10-platform-matrix.md#aplikasi-uji-di-proses-terpisah). |
| E2 | Provider dan bot asli | TERBLOKIR (H2) | Satu laporan dari WhatsApp yang sungguhan sampai ke Telegram pemiliknya pada 27 Desember 2026, dan pemiliknya sendiri yang memastikan. Belum ada uji terencana dengan akun uji, dan belum pernah ada permintaan ke provider cloud yang asli. |
| E3 | Klaim di matriks platform | LULUS | `docs/10-platform-matrix.md` menyebut untuk setiap baris apakah buktinya fixture internal atau jendela asli. |
| E4 | Windows dan Linux | DI LUAR CAKUPAN RILIS | |
| F1 | Ikon, paket, penandatanganan, dan pembaruan | LULUS untuk ikon, paket, hardened runtime, dan pembaruan dengan kunci sekali pakai di folder tes. TERBLOKIR untuk Developer ID dan notarisasi (H3), dan untuk pembaruan yang dibagikan sampai kunci rilisnya dibuat pemilik produk (H6) | `assets/app`, `crates/desktop/macos`, `scripts/rilis-macos.sh`, `.github/workflows/release.yml`. Pembaruannya di `crates/updater`, `crates/release_tool`, `app_core/src/updates.rs`, dan `desktop/src/updates.rs`, dan salinan sebelum migrasi di `storage_sqlite/src/copies.rs`. Tes `updater/tests/paket.rs`, `updater/tests/terputus.rs`, `platform_bridge/tests/bundel_macos.rs`, `app_core/tests/pembaruan.rs`, `desktop/tests/pembaruan.rs`, dan `storage_sqlite/tests/skema.rs`. Bukti di [10-platform-matrix.md](10-platform-matrix.md#pembaruan-dari-dalam-aplikasi). |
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
| H1 | Membaca, mengklik, dan mengetik di aplikasi pada proses lain | Izin Aksesibilitas dan Perekaman Layar untuk program yang menjalankan ujinya | Pemilik Mac |
| H2 | Integrasi OpenAI, Claude, Gemini, DeepSeek, Qwen, layanan kompatibel, dan Telegram | Kunci uji dengan batas biaya, dan bot uji | Pemilik akun tiap layanan |
| H3 | Developer ID dan notarisasi | Sertifikat dan akses App Store Connect | Pemegang akun Apple Developer |
| H4 | Tinjauan keamanan independen | Peninjau di luar tim yang menulis kode ini | Pemilik produk |
| H5 | Melihat pemberitahuan macOS yang asli | Seseorang menekan **Kirim contoh** di `COSMUS.app` dan menjawab dialog izinnya | Pemilik Mac |
| H6 | Berkas pembaruan yang diterima COSMUS milik peserta | Kunci rilis di Keychain pemilik produk, dibuat sebelum paket pertama dibagikan. Caranya di [panduan pemilik produk](panduan/pemilik-produk.md#memperbarui-peserta) | Pemilik produk |
