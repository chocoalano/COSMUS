# 15 · Keputusan rilis macOS

Keadaan per 28 Desember 2026, untuk pemilik produk dan peninjau. Status dan bukti setiap temuan ada di [11-remediasi-audit.md](11-remediasi-audit.md), dan rincian per kemampuan di [10-platform-matrix.md](10-platform-matrix.md).

## Keputusan: NO_GO

COSMUS untuk macOS belum boleh dirilis ke publik. Semua temuan yang bisa diperbaiki di kode sudah diperbaiki dan lulus di tes otomatis. Yang menahan rilis adalah bukti yang tidak bisa dihasilkan dari kode saja:

| Syarat GO | Keadaan |
| --- | --- |
| Keamanan tindakan | Lulus di tes otomatis dan di jendela milik tes. Belum terbukti untuk klik dan ketikan ke aplikasi lain di Mac ini (H1) |
| Pemulihan data | Lulus, termasuk disk yang benar-benar penuh, salinan yang rusak, dan pembaruan yang dimatikan di tengah |
| Tidak ada kirim ganda | Lulus terhadap provider dan bot tiruan. Belum dicoba terhadap yang asli (H2) |
| Kemampuan native | Sebagian. Membaca, mengisi, dan menekan terbukti di jendela tes dan, di mesin CI, pada TextEdit dan Kalkulator. Browser sungguhan belum (H1) |
| Integrasi yang akan dipasarkan | Belum. Satu laporan dari WhatsApp sampai ke Telegram pemiliknya, tetapi provider cloud, balasan lewat WhatsApp, dan layanan connector belum diuji dengan akun uji yang diotorisasi (H2) |
| Developer ID dan notarisasi | Belum. Paketnya ditandatangani ad-hoc, dan Gatekeeper menolaknya (H3) |
| Tinjauan keamanan independen | Belum ada (H4) |

Uji coba undangan tanpa SSO punya syaratnya sendiri di [13-backlog-rilis.md](13-backlog-rilis.md). Lima di antaranya masih menahan (R2, R4, R5, R6, R9).

## Yang menahan, dan siapa yang bisa membukanya

| ID | Yang dibutuhkan | Yang berwenang | Sesudahnya |
| --- | --- | --- | --- |
| H1 | Izin Aksesibilitas dan Perekaman Layar untuk program yang menjalankan ujinya | Pemilik Mac | `COSMUS_UJI_KLIK=1 cargo test -p cosmus-platform-bridge --test formulir_macos --test papan_ketik_macos --test layar_macos --test gulir_macos` selagi Mac tidak dipakai, lalu alur di browser sungguhan |
| H2 | Kunci uji berbatas biaya untuk setiap provider yang akan dipasarkan, dan bot Telegram uji | Pemilik akun tiap layanan | Satu pengiriman, satu jawaban terpotong, dan satu usulan terstruktur untuk tiap provider. Cocokkan biayanya dengan tagihan |
| H3 | Sertifikat Developer ID Application dan kredensial notarisasi | Pemegang akun Apple Developer | `scripts/rilis-macos.sh sso --distribusi`, yang juga memeriksa stapling dan penerimaan Gatekeeper, lalu pasang di Mac yang bersih |
| H4 | Peninjau di luar tim yang menulis kode ini | Pemilik produk | Tinjauan terhadap [06-security.md](06-security.md) dan [09-threat-model.md](09-threat-model.md), dan perbaikan temuannya |
| H5 | Seseorang menekan **Kirim contoh** di COSMUS dan menjawab dialog izinnya | Pemilik Mac | Pemberitahuan dan lencananya terlihat |
| H6 | Kunci rilis, dibuat sebelum paket pertama dibagikan | Pemilik produk | Satu pembaruan dari dalam aplikasi dengan kunci itu, sampai COSMUS terbuka lagi sebagai versi baru |

## Status temuan

| Status | Temuan |
| --- | --- |
| LULUS | A1, A4, A5, A6, A7, A8, B1, B2, B3, B4, B5, B6, B7, B8, C1, C2, C5, C7, D3, D4, D6, D7, D8, E3 |
| LULUS di tes otomatis, TERBLOKIR untuk bukti nyatanya | A2, A3, C4, C6, D5, E1 (H1); D1, D2 (H2); C3 (H2, H5); F1 (H3, H6) |
| TERBLOKIR | E2 (H2), F2 (H4) |
| DI LUAR CAKUPAN RILIS | E4: Windows dan Linux |
| GAGAL | Tidak ada |

## Bukti menurut jenisnya

Kode aplikasinya dibekukan pada 28 Desember 2026 pukul 01.07. Sesudah itu hanya tesnya yang dibetulkan, dan hasil akhirnya ada di `sumber-kandidat.tgz`. Kedua paket uji coba dirakit pukul 00.43, sebelum fitur suara masuk ke kode. Fitur suara dan perubahan lain sesudahnya tidak termasuk di keputusan ini, dan perlu pemeriksaan yang sama sebelum ikut dirilis. Tesnya berjalan di macOS 27.2.1, MacBook Apple M2 dengan RAM 8 GB.

### Tes otomatis

| Perintah | Hasil |
| --- | --- |
| `cargo fmt --all -- --check` | Lulus |
| `cargo clippy --offline --locked --workspace --all-targets -- -D warnings` | Lulus, tanpa peringatan |
| `cargo test --offline --locked --no-fail-fast --workspace` | 1.895 tes lulus sesudah lima kegagalan pertama dibetulkan. Enam dilewati karena membutuhkan paket, jaringan, atau Keychain. Bagian desktop dijalankan terpisah karena disknya hampir penuh |
| `scripts/check.sh pilot` | Lulus. Lint bersih, 122 tes lulus, dan dua dilewati karena membutuhkan paket atau kode SSO-AUTH |
| `scripts/check.sh policy` | Lulus, tanpa `cargo deny` karena alatnya tidak terpasang di mesin ini. Di CI langkah itu ikut berjalan |
| Data yang dibuat versi terpasang, 201 ruang kerja, dibuka dengan migrasi 0024 sampai 0030 | 199 terbuka dan terbaca utuh. Dua sisanya memang diubah oleh tes yang membuatnya, dan hasilnya sama sebelum migrasi itu ada |

Lima kegagalan pertama, tidak satu pun di kode aplikasi:

- Dua angka patokan yang tertinggal: jumlah jenis tindakan (19) dan jumlah pekerja latar (20) bertambah bersama Kendali AI, tarikan, dan agen coding.
- Pencarian kunci di folder data tersandung file sementara yang keburu hilang. Kini folder dibaca ulang, dan tesnya membuktikan kunci yang sengaja ditaruh memang ditemukan.
- Proses pembantu di satu tes baru sempat memegang kunci milik tes lain.
- Dokumen skema di salinan kandidat masih memuat kolom suara.

Untuk membuktikan tesnya bisa gagal, kontrolnya dimatikan satu per satu: 23 untuk pembaruan aplikasi dan 37 untuk kontrol lama, termasuk kedua belas gerbang persetujuan, login, kemunduran database, dan cadangan. Semuanya tertangkap. Tiga lolos pada percobaan pertama, lalu tesnya dilengkapi.

### Aplikasi asli di macOS

| Yang diuji | Hasil |
| --- | --- |
| Jendela milik tes: membaca, menekan, 16.000 karakter, tombol yang berganti nama, jendela kembar, kolom yang menjadi rahasia | Lulus pada 27 Desember 2026 pukul 23.39. Tidak bisa diulang pada kandidat, karena Mac terkunci selama pemeriksaan akhir |
| Layar terkunci | Lulus pada kandidat. Setiap tindakan ditolak, dan aplikasi ujinya menerima nol klik dan nol ketukan |
| TextEdit, Kalkulator, dan aplikasi obrolan tiruan di proses lain | Lulus di mesin CI |
| Browser sungguhan, dan klik serta ketikan ke program lain di Mac ini | Belum (H1) |
| Pemberitahuan, lencana Dock, dan dialog izin yang dilihat orang | Belum (H5) |

### Layanan sungguhan

| Layanan | Hasil |
| --- | --- |
| Telegram dan WhatsApp | Satu laporan WhatsApp sampai ke Telegram pemiliknya pada 27 Desember 2026 pukul 15.37 WIB. Balasan lewat WhatsApp belum |
| Hugging Face dan model lokal | Unduhan, pemeriksaan hash, dan satu tugas dengan Qwen3 0.6B lulus pada pemeriksaan sebelumnya. Tidak diulang untuk kandidat ini |
| SSO-AUTH pengembangan | 19 dari 19 skenario akun, organisasi, dan pencabutan lulus lewat `scripts/uji_sso.py` pada pemeriksaan sebelumnya. Login lewat jendela asli oleh orang belum |
| OpenAI, Claude, Gemini, DeepSeek, Qwen, dan layanan kompatibel | Belum pernah dihubungi (H2) |
| Layanan connector (MCP) | Belum pernah dihubungi (H2) |

### Pemulihan data

Cadangan, salinan yang rusak, disk yang penuh, pemulihan yang dihentikan di tengah, dan versi database yang mundur lulus di `storage_sqlite/tests/cadangan.rs`, `skema.rs`, `jangkar.rs`, `app_core/tests/cadangan.rs`, dan `pemulihan.rs`. Sebelum migrasi, ruang kerjanya disalin dulu, dan migrasi tidak dimulai tanpa salinan itu.

### Pemasangan dan pembaruan

| Perintah | Hasil |
| --- | --- |
| `VERSI=0.1.0 BUILD=20271228.1 scripts/rilis-macos.sh uji-coba --contoh` | Paket jadi |
| `VERSI=0.2.0 BUILD=20271228.2 scripts/rilis-macos.sh uji-coba --contoh` | Paket jadi |
| `VERSI=0.1.0 BUILD=20271228.3 scripts/rilis-macos.sh sso` | Paket jadi. Alamat dan ID klien SSO belum diisi, jadi paket ini belum bisa dipakai masuk. Tidak memuat profil uji coba, alat penerbit, atau jalur komputer perakit |
| Pembaruan 0.1.0 ke 0.2.0 dengan kedua paket itu, di folder sementara | Lulus. Satu byte yang diubah ditolak, versi sebelumnya tersimpan, dan tanda tangannya utuh |
| Pembaruan yang prosesnya dimatikan paksa sedikitnya 40 kali | Lulus. Aplikasinya selalu ada dan utuh |
| `shasum -c`, `hdiutil verify`, `codesign --verify --deep --strict` | Lulus |
| `spctl --assess` | Ditolak, seperti seharusnya untuk tanda tangan ad-hoc (H3) |
| Memasang dan membuka di Mac yang bersih, lalu memperbarui sampai terbuka lagi | Belum (H3, H6) |

## Artefak

Semuanya di `rilis/kandidat-2026-12-28/` di komputer perakit. Folder itu tidak ikut ke repositori.

| Berkas | SHA-256 |
| --- | --- |
| `COSMUS-Pilot-0.1.0-INTERNAL-CONTOH-macos-arm64.dmg` | `45315fc01d1ee4d9ef816e2f7c58f8c95d90bc6f15c1fd34c47acd7d38406fd1` |
| `COSMUS-Pilot-0.2.0-INTERNAL-CONTOH-macos-arm64.dmg` | `9a7f41d58a3625ca890ad76942cc27c56a993c5918f4f9f23a1f46da19e23123` |
| `COSMUS-0.1.0-INTERNAL-macos-arm64.dmg`, build SSO | `366a537be0e539e3f45eeb4f2ae35b41d00c682ea3c3edc90953759d69a8f938` |
| `sumber-kandidat.tgz` | `4b46c47fa04e69601d096e224b02284e98ff71b0207723f2edecfe6ddfba8203` |

| Status | Keadaan |
| --- | --- |
| Penandatanganan | Ad-hoc dengan hardened runtime. Bukan Developer ID (H3) |
| Notarisasi | Tidak (H3) |
| Pembaruan | Build SSO dirakit tanpa kunci rilis, jadi belum bisa diperbarui dari dalam aplikasi. Kedua paket uji coba menyertakan berkas `.cosmusupdate` dengan kunci sekali pakai. Kunci rilis yang asli belum dibuat (H6) |
| Tinjauan independen | Belum ada (H4) |

Paket-paket ini untuk pemeriksaan internal dan tidak untuk dibagikan. Isian penyelenggara di paket uji coba hanya contoh.

## Bekerja saat orangnya pergi

"Autonomous" hanya boleh dipakai dengan penjelasan ini.

**Tetap berjalan**, selama COSMUS terbuka, sesinya berlaku, dan komputernya tidak tidur:

- Tugas aturan dan tugas dengan model di perangkat ini yang sudah diantrekan, dijadwalkan, atau ditandai mulai sendiri.
- **Langsung baca**: membaca aplikasi yang sudah diizinkan di komputer ini, atas perintah dari satu chat Telegram milik pemiliknya, lalu mengirim laporannya ke chat itu. Hanya membaca, dan hanya selama Mac-nya tidak terkunci.
- Usulan run dari jadwal, serta usulan dan draf dari aturan Kotak masuk.
- Cadangan otomatis, pemeriksaan sesi, dan kabar Telegram yang dinyalakan pemilik.
- Sesi Kendali AI, pantauan layar, dan pekerjaan connector yang sudah disetujui, sampai batasnya. Kendali AI dan pantauan berhenti atau menunggu bila komputernya terkunci.

**Selalu menunggu orang**:

- Setiap langkah yang mengisi atau menekan di aplikasi lain, di luar sesi Kendali AI yang sudah disetujui. Di desktop dengan bukti kehadiran, atau dengan tombol sekali pakai di chat Telegram yang diizinkan pemilik.
- Setiap pengiriman pesan, termasuk di Kendali AI, setiap pengiriman ke model cloud, dan setiap alat connector yang mengubah sesuatu.
- Tinjauan hasil, langkah yang akibatnya belum pasti, pemulihan data, dan pemasangan pembaruan.

**Tidak pernah dilakukan**: membayar, mentransfer, menghapus di aplikasi lain, login, dan mengubah pengamanan.

## Yang perlu diketahui sebelum memutuskan

Keputusan pemilik yang mengubah aturan awal:

- **Uji coba tanpa SSO.** Profil `pilot` memakai lisensi bertanda tangan, bukan akun SSO-AUTH. Pemilik produk tidak bisa mencabutnya dari jauh.
- **Telegram bisa menyetujui.** Satu chat yang diizinkan pemilik boleh menyetujui langkah dan pengiriman ke cloud tanpa bukti kehadiran di desktop. Permintaan remediasi awalnya meminta persetujuan tetap hanya di COSMUS.
- **Kendali AI.** Satu bukti kehadiran berlaku untuk beberapa langkah biasa di satu aplikasi. Yang mengirim tetap ditanya.
- **Rekaman layar.** Gambar layar tetap hanya di memori, kecuali sesi Kendali AI yang persetujuannya menyebut direkam. Bawaannya mati, gambarnya tersegel di perangkat, dan dihapus sesudah tujuh hari.
- **Repositori publik.** Kode dan dokumennya terbit di GitHub. Isi yang boleh terbit diputuskan pemilik produk.

Risiko yang tersisa:

- **Menyimpan hasil ke file** tidak meminta bukti kehadiran, sama seperti **Salin**. Kejadiannya tercatat.
- **Batas biaya** boleh dikosongkan. Cadangannya dihitung dari perkiraan terbesar, jadi pengiriman bisa ditahan sebelum batasnya benar-benar tercapai.
- **PDF** dibaca di dalam proses COSMUS oleh pustaka macOS. Pembaruan keamanan macOS adalah perlindungannya.
- **Pengenal tulisan yang teliti** pernah gagal disiapkan macOS saat disk hampir penuh. Pengenal cadangannya lebih sering salah membaca.
- **Pembaruan** tidak meminta bukti kehadiran, karena isinya sudah dibatasi kunci rilis. Selama paketnya ad-hoc, yang diperiksa hanya keutuhan dan pengenalnya, dan macOS mungkin menanyakan lagi izin Keychain, Aksesibilitas, dan Perekaman Layar. Daftar ruang kerja (`registry.db`) tidak disalin sebelum susunannya dinaikkan.
- **Provider cloud** boleh dipakai sesudah izinnya, tetapi belum satu pun terbukti dengan akun uji. Pada build uji coba fitur ini ditahan.
