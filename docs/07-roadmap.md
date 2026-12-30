# 07 · Roadmap implementasi

Status awal paket adalah spesifikasi siap menjadi backlog. Setiap fase meninggalkan hasil yang dapat dijalankan atau diperiksa. Fase inti menguji kantor dan model. Rilis produk mencakup otomasi perangkat, notifikasi, dan Telegram pada platform yang dukungannya telah dibuktikan.

| Fase | Hasil yang dapat dicoba | Ketergantungan | Acceptance |
| --- | --- | --- | --- |
| M0 | Jendela native, versi terpin, matrix kemampuan OS, dan bukti kontrol keamanan | Spesifikasi ini | AC-01, AC-14, AC-22 |
| M1 | Masuk dengan akun SSO-AUTH dan membuka workspace terenkripsi | M0 | AC-01, AC-12, AC-24 sampai AC-31 |
| M2 | Denah dengan agen otonom dan daftar setara | M1 | AC-02, AC-03, AC-13 |
| M3 | Tugas, run, review, sumber, ledger, audit, dan cadangan dengan fixture | M2 | AC-04, AC-05, AC-06, AC-10, AC-11, AC-15, AC-16, AC-40, AC-42 |
| M4 | Lima provider cloud dengan BYOK dan persetujuan pengiriman | M3 | AC-06, AC-07, AC-11, AC-12, AC-37 |
| M5 | Katalog GGUF, unduhan, impor, dan load lokal dalam sandbox | M3 | AC-08, AC-09, AC-11, AC-39 |
| M6 | Workflow perangkat, persetujuan, dan penghentian | M3, POC M0 | AC-17, AC-18, AC-21, AC-23, AC-32, AC-33, AC-34, AC-36, AC-38 |
| M7 | Inbox dan inisiatif dari notifikasi | M6 | AC-19, AC-22, AC-23, AC-35 |
| M8 | Telegram privat untuk laporan, command, dan approval terbatas | M4, M6, M7 | AC-20, AC-23, AC-35 |
| M9 | Layanan cloud kompatibel OpenAI, dan pekerjaan lewat layar untuk aplikasi tanpa API | M4, M6 | AC-17, AC-18, AC-33, AC-34 |
| M10 | Paket rilis bertanda tangan, pengujian penetrasi, dan hasil verifikasi | M4–M9 | AC-41 dan verifikasi keseluruhan AC-01–AC-42 |

Akun dan enkripsi dikerjakan sebelum fitur lain. Menambahkannya belakangan berarti mengubah kunci utama, skema, dan setiap handler.

## Gerbang keamanan tiap fase

Fase belum selesai sebelum semua ini benar:

- Tes untuk ancaman terkait di [model ancaman](09-threat-model.md) ada dan lulus, termasuk kasus penolakannya.
- Setiap tes penolakan dibuktikan dapat gagal, dengan mematikan kontrolnya sementara.
- `cargo deny` dan pemeriksaan crate jaringan, proses, serta `unsafe` lulus.
- Tidak ada command baru tanpa `VerifiedSession`, dan tidak ada tujuan jaringan baru di luar daftar `egress`.
- Dokumen kontrak, skema, dan model ancaman sudah sesuai dengan kode.

## M0 · Pembuktian stack dan platform

Bagian macOS sudah dikerjakan pada 25 Desember 2026. Windows dan Linux belum pernah dijalankan. Hasil lengkapnya ada di [matriks platform](10-platform-matrix.md). Kotak hanya dicentang bila seluruh isinya terbukti.

- [x] Bentuk workspace Cargo, crate boundaries, pins, feature matrix, dan `Cargo.lock`. Crate dibuat saat fasenya tiba, jadi sampai M7 ada lima belas.
- [ ] Buka satu jendela GPUI di Windows 11 x64, Ubuntu 24.04 x64, dan macOS Apple Silicon. Catat sistem, driver, mesin, serta versi toolchain.
- [ ] Verifikasi adaptor keyring dan SQLCipher bundled memuat JSON, FTS5, tabel STRICT, dan Backup API di tiga OS. Buktikan bahwa vault yang tidak tersedia menolak membuka data dan tidak membuat file tanpa enkripsi.
- [ ] Buktikan login PKCE dengan callback loopback terhadap SSO-AUTH lokal di tiga OS, termasuk tiga port terpakai.
- [ ] Buktikan bukti kehadiran: LocalAuthentication di macOS, `UserConsentVerifier` di Windows, dan login ulang SSO di Linux. Catat perilaku pada perangkat tanpa biometrik.
- [ ] Uji apakah GPUI dapat membedakan input buatan program pada tiap OS. Catat hasilnya apa adanya.
- [ ] Buktikan sandbox runtime GGUF per OS: koneksi keluar dan pembacaan folder data harus gagal.
- [x] Buktikan `lc-providers` dapat memakai klien HTTP dari `egress`. Hasilnya tidak bisa, jadi `ai_gateway` memakai adapter sendiri.
- [ ] Buktikan pemanggilan UI Automation, AXUIElement, dan AT-SPI pada satu aplikasi uji yang dapat diakses. Uji cabut izin dan sesi terkunci.
- [ ] Uji package identity Windows untuk Notification Listener. Uji satu sumber connector aplikasi di macOS dan Linux. Catat kemampuan notifikasi yang benar-benar tersedia.
- [x] Pilih aset denah dan sprite versi awal dari desain yang disetujui. Simpan hak penggunaan aset dan ukuran build. Asal dan hak pakainya dicatat di [manifest](../assets/README.md).
- [ ] Pasang CI format, lint, `cargo deny`, aturan `clippy.toml`, tes kontrak, periksa skema, dan smoke build. Catat baseline startup serta memori awal.

**Lulus bila** Tiga binary membuka jendela, login SSO selesai, dan hasil POC per OS terdokumentasi. Capability yang belum terbukti berstatus terbatas atau tidak tersedia sehingga pengguna melihat status yang jujur.

## M1 · Akun SSO dan penyimpanan terenkripsi

Dikerjakan dan diuji di macOS pada 25 Desember 2026. Windows dan Linux belum pernah dijalankan. Buktinya ada di [matriks platform](10-platform-matrix.md).

- [x] Siapkan aplikasi `COSMUS` di katalog SSO-AUTH dan client publiknya sesuai [integrasi SSO](08-sso-integration.md). Selesai di lingkungan pengembangan, dan diaktifkan untuk satu organisasi di sana.
- [x] Bentuk `sso_client` dengan percobaan login, listener, penukaran kode, pemeriksaan ID token, dan `userinfo`.
- [x] Bentuk keadaan sesi, verifikasi 60 detik, masa tenggang 7 hari, deteksi jam mundur, dan reaksi terhadap tidur serta bangun. Jaringan yang pulih dikenali lewat percobaan ulang tiap 15 detik.
- [x] Bentuk refresh tunggal dengan status `in_flight` dan `lost`. Matikan proses pada setiap langkah dan pastikan token lama tidak dikirim ulang.
- [x] Bentuk `secure_store`: kunci di vault, registry dan workspace SQLCipher, artefak terenkripsi, dan pemeriksaan ikatan tenant.
- [x] Jalankan migrasi registry dan workspace beserta skenario serangan skema.
- [x] Pulihkan pembuatan workspace yang terhenti di tengah jalan, misalnya kunci sudah tersimpan tetapi file atau baris registry belum ada.
- [x] Bentuk `egress`, `VerifiedSession`, single instance, kunci aplikasi, bukti kehadiran, layar masuk, pemilih organisasi, dan status sesi.
- [x] Uji dua akun dan dua organisasi, pencabutan satu organisasi, logout dari HRMS, ganti password, dan client yang dinonaktifkan terhadap SSO-AUTH lokal.
- [x] Sediakan pilihan waktu kunci otomatis 1 sampai 60 menit.
- [x] Peringatkan bila folder data berada di lokasi sinkronisasi cloud.
- [x] Tolak berjalan sebagai root atau Administrator, dan matikan core dump.

**Lulus bila** Pengguna masuk dengan akun yang sama seperti HRMS, data tidak terbaca tanpa kunci, dan pencabutan akses mengunci aplikasi dalam 90 detik.

## M2 · Kantor virtual

Dikerjakan dan diuji di macOS pada 25 Desember 2026. Windows dan Linux belum pernah dijalankan. Buktinya ada di [matriks platform](10-platform-matrix.md).

- [x] Bentuk navgraph, reservasi waypoint, rutinitas sepuluh agen, inspector, kotak status, dan pilihan Denah/Daftar.
- [x] Terapkan timer terpusat, pause, reduce motion, pembatas render, dan daftar yang dapat dioperasikan dengan keyboard.
- [x] Uji simulator memakai clock dan RNG fixture. Tambahkan spy outbound dan tes sepuluh menit yang memeriksa jumlah panggilan model, receipt, serta XP. Verifikasi sesi ke ESAS dihitung terpisah.
- [x] Buktikan `office_sim` tidak bergantung pada crate jaringan, persetujuan, atau otomasi.

**Lulus bila** Pengguna yang sudah masuk dapat melihat agen hidup dan mencoba navigasi tanpa koneksi selama masa tenggang, tanpa kenaikan token.

## M3 · Pekerjaan, pengetahuan, dan pemakaian

Dikerjakan dan diuji di macOS pada 25 Desember 2026. Windows dan Linux belum pernah dijalankan. Belum ada model sungguhan di fase ini: build pengembangan memakai simulator berlabel, dan build rilis hanya bisa menjalankan checklist. Sejak 27 Desember 2026 simulator mati kecuali diminta lewat `COSMUS_DEV_SIMULATOR=true`. Buktinya ada di [matriks platform](10-platform-matrix.md#pekerjaan-pengetahuan-dan-cadangan).

- [x] Implementasi proyek, agen, tugas, dependensi DAG, command versioned, dan state machine.
- [x] Buat impor sumber teks/Markdown versi immutable, FTS, selector cuplikan, dan referensi pada output.
- [x] Implementasi antrean, runner lokal, fixture model, pembatas penggunaan, pembatalan, dan recovery.
- [x] Buat persetujuan hasil dan pencatatan XP atomik. Tampilkan revisi, sumber, serta alasan perubahan status.
- [x] Tulis receipt token, koneksi per panggilan, kondisi unknown, UI ledger, dan filter. Validasi fixture 420 input + 210 output, duplicate receipt, cancel, dan restart.
- [x] Bentuk audit berantai HMAC, checkpoint retensi, cadangan berpassphrase, dan pemulihan tanpa wewenang aktif.
- [x] Uji workflow demo brief → naskah → checklist lokal. Pastikan aksi publikasi demo hanya menandai hasil siap dijadwalkan.

**Lulus bila** Alur tugas offline bisa selesai, status konsisten setelah restart, dan ledger membedakan aturan lokal dari panggilan model.

## M4 · Cloud BYOK

Dikerjakan dan diuji di macOS pada 25 Desember 2026. Windows dan Linux belum pernah dijalankan. Semua jawaban model di fase ini berasal dari provider palsu di komputer yang sama, yang meniru format tiap provider dari dokumentasinya. Belum ada kunci, akun, atau provider sungguhan yang dipakai, jadi M4 belum lulus sampai kotak terakhir selesai. Buktinya ada di [matriks platform](10-platform-matrix.md#model-cloud).

- [x] Implementasi profil OpenAI, Claude, Gemini, DeepSeek, dan Qwen Cloud beserta validasi keyring, model, dan region bila relevan.
- [x] Uji streaming/final usage, rate limit, unauthorized, timeout, pembatalan, kemampuan model, dan laporan token yang hilang.
- [x] Selesaikan pratinjau isi, `egress_digest`, persetujuan per run, dan batas panggilan sebelum pengguna menjalankan pekerjaan cloud. Pastikan local-only dan force offline menahan egress.
- [ ] Jalankan smoke test terotorisasi untuk kelima provider dengan akun pengujian. Pisahkan fixture CI dari hasil koneksi nyata. Menunggu kunci API dari akun pengujian untuk tiap provider.

**Lulus bila** Lima provider dibuktikan dengan satu run berhasil dan ledger yang mencocokkan laporan provider, atau status transparan bila provider tidak melaporkan angka.

## M5 · Model lokal

Dikerjakan dan diuji di macOS pada 26 Desember 2026, lalu di Windows pada 30 Desember 2026 atas permintaan pengguna. Linux belum punya runtime, sandbox, atau profil perangkat. Buktinya ada di [matriks platform](10-platform-matrix.md#model-lokal).

- [ ] Siapkan runtime per platform dalam sandbox dengan manifest dan checksum. Selesai untuk macOS Apple Silicon dan Windows x64 dengan CPU.
- [x] Lengkapi sandbox macOS dari M0: batas memori dan CPU, pemeriksaan hash binary sebelum start, serta kredensial yang tidak terlihat di daftar proses.
- [x] Putuskan akses GPU di macOS. Keputusannya tidak memakai GPU, dan alasannya ada di [arsitektur](02-architecture.md#katalog-dan-runtime-model). Windows juga hanya memakai CPU. Backend GPU di Linux diputuskan bersama sandbox-nya.
- [ ] Buat profil RAM, VRAM/unified memory, disk, metadata model, estimator, dan penjelasan setiap rekomendasi. Estimator dan penjelasannya berlaku untuk semua OS, tetapi pembacaan perangkatnya baru lengkap di macOS dan Windows, tanpa VRAM.
- [x] Kurasi katalog Hugging Face dengan revisi dan varian terpin. Implementasi impor serta unduhan staging, verifikasi, dan kelanjutan bila tersedia.
- [x] Uji penolakan file rusak, disk penuh, profil rendah memori, gated model, timeout load, pembersihan proses, dan runtime idle unload.
- [ ] Jalankan satu pekerjaan GGUF offline pada setiap OS dan catat receipt runtime. Selesai di macOS dan di Windows Server 2025 pada mesin CI.

**Lulus bila** Pengguna dapat memilih model yang masuk akal, mengunduh atau mengimpor, melakukan load check, dan menjalankan pekerjaan lokal dengan angka yang dilaporkan runtime.

## M6 · Workflow aplikasi perangkat

Dikerjakan dan diuji di macOS pada 26 Desember 2026. Windows dan Linux belum punya adapter. Buktinya ada di [matriks platform](10-platform-matrix.md#otomasi-perangkat).

- [ ] Buat discovery aplikasi, target terdaftar, per-action capability, izin aktual OS, dan editor workflow versi. Selesai untuk macOS.
- [ ] Implementasikan langkah launch, focus, inspect, set text, dan invoke pada kontrol teruji. Pakai connector resmi saat tersedia. Selesai untuk macOS lewat aksesibilitas. Belum ada connector.
- [x] Bentuk crate `approval` lebih dulu: dua belas gerbang, `ApprovedStep`, digest kanonik, dan uji properti dengan executor palsu. Sambungkan aksi nyata setelah uji itu lulus.
- [x] Ikat aksi pada izinnya. `platform_bridge::perform` hanya menerima `ApprovedStep`, mengambil target dan nilainya dari sana, lalu memeriksa penanda tangan serta daftar aplikasi terlarang sekali lagi.
- [x] Buat preview tanpa efek, classifier risiko, daftar aplikasi terlarang, verifikasi penanda tangan, scope per langkah, dan sheet persetujuan.
- [x] Implementasikan lease UI, bukti kehadiran per kelas risiko, penghentian tersimpan dengan epoch, dan jurnal efek dengan `needs_confirmation`.
- [ ] Jalankan satu workflow baca-saja dan satu workflow mutatif yang dapat dibalik pada aplikasi uji per OS. Verifikasi target berubah, approval kedaluwarsa, izin dicabut, dan sesi terkunci. Semua kasus itu lulus dengan desktop tiruan, dan adapternya lulus pada jendela milik tes. Workflow terhadap aplikasi lain menunggu izin Aksesibilitas dari pengguna.
- [ ] Sediakan tombol berhenti di tray dan pintasan global. Selesai untuk macOS.

**Lulus bila** Workflow terdaftar dapat selesai sesuai approval dan berhenti sebelum efek saat prasyarat berubah.

## M7 · Inbox dan inisiatif notifikasi

Dikerjakan dan diuji di macOS pada 26 Desember 2026. Buktinya ada di [matriks platform](10-platform-matrix.md#inbox-dan-notifikasi).

- [ ] Terbitkan capability matrix berdasarkan POC. Implementasikan sumber resmi yang teruji, connector aplikasi, inbox teredaksi, dan revoke akses. Selesai untuk macOS, kecuali membaca kalender dan pengingat asli, yang menunggu izin dari pengguna. Di Windows dan Linux baru tersedia sumber ruang kerja ini, dan belum dijalankan.
- [x] Tambahkan dedupe, cooldown, prioritas, TTL, dan aturan triase yang dapat membuat draf atau usulan workflow.
- [x] Tampilkan alasan rule yang terpicu. Uji notifikasi positif, negatif, duplikat, data sensitif, dan isi yang berpura-pura menjadi instruksi.
- [x] Verifikasi capture dan usulan lokal menghasilkan 0 panggilan model serta 0 XP.

**Lulus bila** Pengguna memperoleh tindak lanjut yang dapat ditinjau dari sumber yang diizinkan, dengan batas OS yang terlihat di aplikasi.

## M8 · Telegram

Dikerjakan dan diuji di macOS pada 26 Desember 2026 terhadap Bot API tiruan. Buktinya ada di [matriks platform](10-platform-matrix.md#telegram).

- [ ] Terapkan koneksi bot BYOK, pairing chat privat dengan konfirmasi desktop, revocation, isolation scope, dan long polling yang dapat dihentikan. Selesai, kecuali percobaan dengan bot asli, yang menunggu token dari pengguna.
- [x] Tambahkan command registry, dedupe update, TTL callback, rate limit, dan filter data keluar.
- [x] Implementasikan laporan tugas, antrian approval, summary token, dan relay notifikasi metadata yang diizinkan.
- [x] Uji `/run` hanya membuat run `pending_approval`, command lama dibuang, dan error 409 menghentikan integrasi. Approval remote diuji hanya untuk scope baca-saja yang diizinkan. Aksi tulis memerlukan desktop.
- [x] Uji chat grup/asing, update ulang, jaringan putus, perangkat offline, queue berhenti, dan hasil send unknown.

- [x] Izinkan satu chat mengelola tim: tugas, hasil, revisi, delegasi, dan semua persetujuan. Keputusan pemilik pada 27 Desember 2026.
- [x] **Langsung baca**: satu perintah dari chat dibaca dan dilaporkan tanpa pertanyaan, untuk aplikasi yang dipilih di desktop. Perintah yang menunggu izin berlanjut sendiri. Keputusan pemilik pada 27 Desember 2026.
- [x] Bacakan aplikasi yang disebut sebuah tugas sebelum agennya menulis laporan.

**Lulus bila** Pengguna dapat memantau dan meminta pekerjaan dari Telegram, sementara keputusan sensitif tetap melalui alur persetujuan yang ditetapkan.

## M9 · Layanan kompatibel OpenAI dan bertindak lewat layar

Diminta pengguna pada 26 Desember 2026. Selesai di macOS pada hari yang sama. Yang belum: percobaan pada aplikasi asli, yang menunggu izin Aksesibilitas dan Perekaman Layar dari pengguna, dan koneksi ke layanan kompatibel yang asli, yang menunggu kunci pengguna. Windows dan Linux belum punya adapter layar.

- [x] Koneksi cloud menerima alamat dasar sendiri (`OPENAI_API_BASE`) bersama kuncinya (`OPENAI_API_KEY`) untuk layanan yang kompatibel dengan OpenAI. Kuncinya disimpan di vault OS. Alamatnya tampil di pratinjau dan ikut terikat pada persetujuan tiap run.
- [ ] Untuk aplikasi tanpa API atau kontrol aksesibilitas, bekerja lewat layar: tangkap jendela aplikasi yang diizinkan, baca di perangkat, hapus tangkapannya, susun rencana, minta persetujuan, lalu bertindak. Selesai untuk macOS pada jendela milik tes sendiri. Aplikasi asli belum dicoba.
- [x] Rencana dari model masuk sebagai usulan. Rencana itu tidak berjalan sebelum ditinjau dan disetujui orang, dan tetap melewati dua belas gerbang.
- [x] Uji bahwa tangkapan layar tidak pernah tertulis ke disk, log, atau jaringan, dan bahwa isi layar yang berpura-pura menjadi instruksi tidak mengubah izin atau persetujuan.

**Lulus bila** Pekerjaan pada aplikasi yang tidak punya API bisa diselesaikan dari usulan yang disetujui pengguna, tanpa tangkapan layar yang tersisa.

## Tampilan kaca dan perkenalan sistem

Diminta pengguna pada 26 Desember 2026, di luar urutan fase. Selesai di macOS pada hari yang sama. Yang belum: jendela aslinya dilihat orang, dan efek buramnya di Windows serta Linux. Aturannya di [05-design-system.md](05-design-system.md#kaca).

- [x] Permukaan kaca bergaya macOS di tema terang dan gelap, dengan kontras yang diuji di atas wallpaper hitam dan putih. Kembali solid bila OS meminta transparansi dikurangi.
- [x] Sheet persetujuan, pratinjau pengiriman, dan halaman tinjauannya tetap solid, dengan tes yang menjaganya.
- [x] Perkenalan sistem sebelum layar masuk pertama, satu kali per perangkat, bisa dilewati dan diputar ulang. Berjalan tanpa jaringan, dengan 0 panggilan model.
- [ ] Efek buram di Windows dan Linux. Sampai terbukti, keduanya memakai palet solid.

## Panduan mulai, tur menu, dan halaman Model AI

Diminta pemilik pada 28 Desember 2026. Keputusan dan batasnya di [16-panduan-mulai.md](16-panduan-mulai.md).

- [x] Halaman Model AI dibuka dengan keadaannya dan satu langkah berikutnya. Model cloud diatur di halaman yang sama.
- [x] Panduan mulai menahan menu lain sampai langkah wajibnya selesai, tanpa menahan **Hentikan otomasi**, **Kunci**, dan pekerjaan yang sudah ada.
- [x] Tur menu sesudah persiapan, bisa dilewati dan diputar lagi.
- [ ] Panduannya diselesaikan orang dengan izin macOS yang asli.

## M10 · Paket rilis dan verifikasi

- [ ] Jalankan skenario AC-01 sampai AC-42 dan simpan matriks AC × OS × status bukti.
- [ ] Lakukan pengujian penetrasi oleh orang yang tidak menulis kodenya, dengan model ancaman sebagai daftar periksa. Temuan kritis dan tinggi menahan rilis.
- [ ] Selesaikan usulan S1 di SSO-AUTH, atau catat keputusan tertulis untuk menerima risikonya.
- [ ] Terbitkan SBOM dan hash. Simpan kunci penandatanganan di luar mesin pengembang.
- [ ] Buat installer atau bundle untuk target yang disepakati. Jalankan pemeriksaan signing, notarization bila berlaku, dan manifest runtime terverifikasi.
- [ ] Lakukan uji instal baru, upgrade, backup, restore, pemulihan crash, rotasi credential, dan peluncuran tanpa internet di dalam serta di luar masa tenggang.
- [ ] Ukur cold start p95 dari 20 peluncuran per profil. Ukur RSS dan CPU desktop idle selama 60 detik setelah stabil. Uji 10 agen bergerak pada jendela 1280×800, dengan dan tanpa panel ledger terbuka. Laporkan p95 frame dan error setiap platform.
- [ ] Rekam profil referensi Intel i5-1135G7/16 GiB untuk Windows/Linux dan Apple M1/8 GiB untuk macOS, atau profil pengganti yang dicatat alasannya. Laporkan runtime lokal dan VRAM/unified memory secara terpisah.
- [ ] Uji secara manual keyboard, skala 125%/150%, reduce motion, inbox, approval, emergency stop, dan pesan Telegram teredaksi.
- [ ] Tampilkan dukungan per aplikasi, provider, dan jenis notifikasi berdasarkan bukti. Tandai rute terbatas dan tindakan yang tersedia.

**Lulus bila** Setiap AC memiliki bukti sesuai platform. Temuan yang menghalangi akun, enkripsi, isolasi, persetujuan, penggunaan token yang benar, atau penghentian kerja menahan rilis fitur terkait.

## Perintah minimum setelah workspace dibuat

```bash
scripts/check.sh policy                 # format, cargo deny, dan batas crate
scripts/check.sh code cosmus-egress     # clippy dan tes untuk crate yang diubah
scripts/check.sh                        # semuanya, seperti CI
python3 scripts/uji_sso.py              # 19 skenario terhadap SSO-AUTH asli
cargo build --locked --release -p cosmus-desktop
```

Gunakan fixture sintetis untuk uji routine. Smoke test berizin memeriksa native OS, SSO-AUTH, provider, dan Telegram. Catat hasil dalam bentuk AC, platform, build commit, jenis fixture atau koneksi nyata, dan bukti. Mulai dari M0, lalu bangun satu alur **masuk dengan SSO → agen berjalan → tugas dimulai → hasil ditinjau → token dan XP terlihat** sebelum memperluas otomasi perangkat.
