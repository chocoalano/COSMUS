# 10 · Matriks platform

Hasil pembuktian M0 sampai M9 per 26 Desember 2026, dan model lokal di Windows per 30 Desember 2026. Dokumen ini hanya memuat yang benar-benar dijalankan. Kemampuan yang belum terbukti tidak boleh ditampilkan sebagai tersedia di aplikasi.

**Terbukti** berarti dijalankan di OS itu dan hasilnya diperiksa. **Sebagian** berarti ada bagian yang belum, dan disebut di catatannya. **Belum** berarti belum pernah dijalankan di OS itu.

| Kemampuan | macOS | Windows | Linux |
| --- | --- | --- | --- |
| Jendela native GPUI | Sebagian (1) | Belum | Belum |
| Database SQLCipher, FTS5, JSON, STRICT, Backup API | Terbukti | Belum | Belum |
| Artefak terenkripsi | Terbukti | Belum | Belum |
| Kunci di vault OS | Terbukti | Belum | Belum |
| Login SSO-AUTH, login ulang, pencabutan akses | Terbukti | Belum | Belum |
| Layar masuk, terkunci, organisasi, dan workspace | Sebagian (6) | Belum | Belum |
| Kantor virtual, denah dan daftar | Terbukti (7) | Belum | Belum |
| Tugas, pengetahuan, pemakaian, dan tinjauan | Terbukti (10) | Belum | Belum |
| Cadangan berpassphrase dan pemulihan | Terbukti (10) | Belum | Belum |
| Model cloud dengan persetujuan pengiriman | Sebagian (11) | Belum | Belum |
| Layanan kompatibel OpenAI dengan alamat sendiri | Sebagian (20) | Belum | Belum |
| Tema terang, gelap, dan ikuti sistem | Terbukti | Belum | Belum |
| Permukaan kaca, dan solid saat transparansi dikurangi | Sebagian (23) | Solid, efeknya belum | Solid, efeknya belum |
| Perkenalan sistem | Terbukti (24) | Belum | Belum |
| Panduan mulai dan tur menu | Sebagian (30) | Belum | Belum |
| Kunci otomatis saat diam atau tidur | Terbukti dengan jam buatan | Belum | Belum |
| Menghitung input di aplikasi lain | Sebagian (25) | Belum ada adapter | Belum ada adapter |
| Kunci otomatis saat OS terkunci | Sebagian (4) | Belum ada adapter | Belum ada adapter |
| Bukti kehadiran | Sebagian (2) | Belum ada adapter | Belum ada adapter |
| Sandbox runtime GGUF | Terbukti (3) | Terbukti di mesin CI (31) | Belum ada adapter |
| Model lokal: katalog, unduhan, impor, uji load, dan pekerjaan offline | Terbukti (12) | Sebagian (31) | Belum ada runtime |
| Impor Word, Excel, Markdown, dan teks, serta simpan hasil ke file | Terbukti (27) | Belum | Belum |
| Impor PDF, termasuk halaman pindaian | Terbukti (27) | Belum ada adapter | Belum ada adapter |
| Profil perangkat untuk perkiraan memori | Terbukti | Terbukti di mesin CI (31) | Baru ruang disk |
| Menolak root dan mematikan core dump | Sebagian (8) | Belum | Belum |
| Mengikuti pilihan OS untuk mengurangi gerakan | Sebagian (9) | Belum | Belum ada adapter |
| Otomasi: persetujuan, dua belas gerbang, dan jurnal | Terbukti (13) | Belum | Belum |
| Otomasi: mengendalikan aplikasi lewat aksesibilitas | Sebagian (4) | Belum ada adapter | Belum ada adapter |
| Bekerja lewat layar: membaca, mengetik, dan menekan | Sebagian (21) | Belum ada adapter | Belum ada adapter |
| Rencana dari model sampai workflow yang ditinjau | Terbukti (22) | Belum | Belum |
| Tombol berhenti di menu bar dan pintasan global | Sebagian (14) | Belum ada adapter | Belum ada adapter |
| Mengenali input buatan program | Tidak tersedia (5) | Belum | Belum |
| Kotak masuk: kejadian ruang kerja, aturan, draf, dan usulan | Terbukti (15) | Belum | Belum |
| Notifikasi dari Kalender dan Pengingat | Sebagian (16) | Belum ada adapter | Belum ada adapter |
| Notifikasi dari aplikasi lain | Tidak tersedia (17) | Belum ada adapter | Belum ada adapter |
| Bot Telegram: pairing, perintah, laporan, persetujuan, dan mengelola tim | Sebagian (18) | Belum | Belum |
| Tetap menyala saat jendela ditutup | Sebagian (19) | Belum | Belum |
| Pemberitahuan OS, lencana Dock, dan suara | Sebagian (26) | Belum | Belum |
| Mengisi kolom dengan bicara, dan membacakan hasil | Sebagian (28) | Belum ada adapter | Belum ada adapter |
| Frasa singkat dan pemeriksaan kesiapan | Terbukti (29) | Belum | Belum |
| Menandai tempatnya sebelum bertindak | Sebagian (29) | Belum ada adapter | Belum ada adapter |

Di Windows dan Linux, crate `approval`, `presence`, `platform_bridge`, `notifications`, `workflow_engine`, `domain`, `local_runtime`, `secure_store`, dan `office_sim` lolos pemeriksaan tipe dari Mac. Itu hanya berarti kodenya bisa dikompilasi. Pengecualiannya runtime GGUF di Windows, yang sudah dijalankan di mesin CI (31). Bila adapter belum ada, crate menjawab `Unavailable` atau `Unsupported` dan tidak melakukan apa pun.

## Catatan macOS

Mesin uji: Apple M2, RAM 8 GB, macOS 27.2.1, Rust 1.101.0.

1. Jendela terbuka dan frame pertama tergambar. Jendela aslinya belum diperiksa orang, karena proses penguji tidak punya izin merekam layar. Gambarnya diperiksa dari hasil render jendela itu sendiri.
2. LocalAuthentication dipanggil dan tanpa orang selalu menolak. Dialog Touch ID yang disetujui orang belum dicoba: `cargo run -p cosmus-presence --example hadir`.
3. Dua bukti terpisah. Program uji yang berperan sebagai penyerang ditolak pada 15 percobaan, termasuk membaca folder data, menulis file, jaringan keluar, membuka port, dan membuat proses. `llama-server` b13706 asli lalu menjawab permintaan dari dalam sandbox yang sama memakai CPU, dan menolak permintaan tanpa kredensial. Sejak M5 ada penjaga yang membatasi memori dan waktu CPU, memeriksa hash runtime, dan mematikannya saat COSMUS berhenti.
4. Membaca, mengisi, menekan, dan membaca ulang kontrol terbukti pada jendela milik tes sendiri. Sejak 27 Desember 2026 mengisi, membaca, membuka, dan memindahkan fokus juga terbukti pada TextEdit dan Kalkulator yang sungguhan, di macOS 26 pada mesin CI, dengan izin Aksesibilitas yang sebenarnya (`platform_bridge/tests/aplikasi_lain_macos.rs`). Field password, kontrol kembar, aplikasi yang ditandatangani ulang, dan aplikasi lain tanpa izin ditolak. Yang belum dicoba: izin yang dicabut di tengah jalan, dan layar yang benar-benar terkunci. Pada desktop tiruan, dua yang terakhir menghentikan run. Kunci `CGSSessionScreenIsLocked` yang dipakai untuk mengenali layar terkunci tidak didokumentasikan Apple.
5. Event GPUI 0.3 tidak memuat asal input. Ini disimpulkan dari membaca kode GPUI, bukan dari percobaan.
6. Dua puluh satu tes menjalankan layar dengan klik, keyboard, dan pohon aksesibilitas terhadap ESAS palsu. Binary asli dijalankan dengan Keychain asli sampai layar masuk. COSMUS sudah aktif untuk satu organisasi pengembangan, tetapi login lewat jendela asli oleh orang belum dicoba. Alur login yang sama terbukti tanpa jendela terhadap SSO-AUTH asli. Hasil `cargo run` mendapat tanda tangan baru setiap dikompilasi, jadi macOS meminta izin Keychain lagi setelah kode berubah. Sampai izinnya diberikan, layar berhenti di **Membuka penyimpanan terenkripsi…**. `scripts/jalankan.sh` merakit `COSMUS.app` dan menandatanganinya dengan sertifikat Apple Development milik pengembang, sehingga **Selalu Izinkan** cukup dipilih satu kali. Bundelnya sudah dirakit dan diperiksa, dan skrip itu menolak tanda tangan ad-hoc. Belum dicoba dengan sertifikat asli. Paket rilis memerlukan tanda tangan tetap agar ini tidak terjadi pada pengguna.
7. Diuji dengan jam buatan dan di jendela asli memakai contoh `peraga`. Rinciannya di bagian Kantor virtual.
8. Penolakan root diuji dengan memberi tahu program bahwa ia berjalan sebagai root. Menjalankannya sungguh sebagai root belum dicoba. Batas core dump dibaca kembali dari kernel dan bernilai nol. Di Windows, laporan error yang memuat isi memori dimatikan lewat `WerSetFlags`, dan itu baru lolos pemeriksaan tipe.
9. Nilainya dibaca dari `NSWorkspace`, dan perilaku kantor saat nilai itu aktif sudah diuji. Mengubah pilihannya di Pengaturan macOS belum dicoba. Di Linux nilainya tidak dibaca, jadi pengguna memakai pilihan di aplikasi.
10. Diuji lewat layar, layanan, dan database dengan simulator di tempat model. Vault, dialog verifikasi, dan dialog file pada tes layar adalah tiruan.
11. Seluruh alur diuji terhadap provider palsu di komputer yang sama. Belum pernah ada permintaan ke OpenAI, Claude, Gemini, DeepSeek, atau Qwen Cloud. Format permintaan dan jawabannya mengikuti dokumentasi provider yang dibaca pada 25 Desember 2026, dan bisa saja berbeda dari layanan aslinya. Rinciannya di bagian Model cloud.
12. Qwen3 0.6B asli diunduh dari Hugging Face, diuji, dan mengerjakan tugas lewat layanan aplikasi, dengan penjaga di dalam binary `cosmus`. ESAS, vault, dan jamnya tiruan. Tombol di layar diuji terhadap runtime dan Hugging Face tiruan. Rinciannya di bagian Model lokal.
13. Diuji lewat gerbang, database, layanan, dan layar, dengan desktop tiruan yang mencatat setiap efek. Rinciannya di bagian Otomasi perangkat.
14. Menu dan pintasannya dipasang sungguhan, dan peristiwanya dikirim oleh tes. Di dalam jendela GPUI, keduanya menghentikan otomasi lewat layanan aplikasi dan label menunya ikut berubah. Bentrok pintasan diuji dengan proses kedua. Menekan `⌃⌥⌘.` di papan ketik dan melihat menunya di menu bar belum dilakukan orang.
15. Diuji lewat database, layanan, dan layar, dengan agenda tiruan. Rinciannya di bagian Kotak masuk dan notifikasi.
16. Pembacaan EventKit diuji pada acara dan pengingat buatan tes yang tidak pernah disimpan ke kalender. Dialog izinnya belum pernah ditampilkan, dan kalender asli belum pernah dibaca. Keduanya menunggu orang menekan **Minta izin** di `COSMUS.app`. Izin perangkat menjadi milik COSMUS hanya bila bundelnya dibuka lewat `open`. Ini diukur dengan program kecil yang memakai `Info.plist` yang sama: lewat `open`, macOS menganggap program itu sendiri penanggung jawabnya, dan dari terminal tidak.
17. macOS tidak punya API resmi untuk membaca notifikasi milik aplikasi lain, jadi COSMUS tidak mencobanya dan menampilkan **Sumber belum didukung**. Di Windows ada `UserNotificationListener`, yang memerlukan identitas paket dan belum dicoba.
18. Diuji lewat jaringan, database, layanan, dan layar terhadap Bot API tiruan di komputer yang sama. Belum pernah ada permintaan ke `api.telegram.org`. Format permintaan dan jawabannya mengikuti dokumentasi Bot API yang dibaca pada 26 Desember 2026. Rinciannya di bagian Telegram.
19. Tes layar membuktikan jendelanya disembunyikan dan tidak ditutup bila **Tetap menyala** dipilih. Menyembunyikan jendela asli dengan `NSApplication.hide`, lalu membukanya lagi dari Dock, belum dicoba orang.
20. Diuji terhadap server palsu di komputer yang sama, dengan format `chat/completions`. Belum pernah ada permintaan ke layanan kompatibel yang asli, dan layanan yang formatnya menyimpang bisa gagal.
21. Terbukti pada jendela milik tes sendiri: gambarnya diambil ScreenCaptureKit, tulisannya dibaca Vision, lalu ketikan dan kliknya dikirim ke proses itu. Tes ini tidak memerlukan izin Perekaman Layar, karena OS mengizinkan sebuah proses melihat jendelanya sendiri. Sejak 27 Desember 2026 aplikasi di proses lain juga dibaca, diketik, digulir, dan diklik dengan izin yang sebenarnya: TextEdit, Kalkulator, dan sebuah program obrolan tiruan, di macOS 26 pada mesin CI. Dialog izinnya sendiri belum pernah diuji. Sebagian aplikasi mungkin mengabaikan kliknya. Akibatnya langkah itu berakhir **Perlu verifikasi**, bukan dianggap berhasil. Rinciannya di bagian Bekerja lewat layar.
22. Diuji lewat database, layanan, dan layar, dengan desktop tiruan dan jawaban model yang ditulis tes. Mutu rencana dari model sungguhan belum dinilai.
23. Kontras teksnya dihitung di atas wallpaper hitam dan putih, dan jendela asli dibuka dengan opsi yang sama seperti aplikasi. Gambarnya diperiksa dari hasil render, digabung dengan wallpaper buatan. Efek buram dari macOS, letak tombol jendela, dan menggeser jendela lewat header belum dilihat orang, karena proses penguji tidak punya izin merekam layar. Mengubah **Kurangi transparansi** di Pengaturan macOS juga belum dicoba. Nilainya dibaca dari `NSWorkspace`.
24. Diuji lewat layar dengan jam buatan, dan di jendela asli memakai `cargo run -p cosmus-desktop --example peraga -- <folder> perkenalan`. Bebannya di bagian Perkenalan sistem.
25. Lama tanpa input dibaca dari Quartz tanpa izin apa pun, dan nilainya naik selama perangkat uji tidak dipakai. Pengaruhnya pada kunci diuji dengan jam buatan. Bahwa tombol yang dikirim COSMUS ke program lain tidak dihitung OS, dan tombol dari jalur perangkat dihitung, terbukti sejak 28 Desember 2026 di macOS 26 dan 27 pada mesin GitHub.
26. Kapan muncul, isinya, penarikannya, dan akibat menekannya diuji lewat layar dengan pusat pemberitahuan tiruan milik GPUI. Angka di ikon Dock dipasang dan dibaca kembali dari `NSDockTile` yang asli. Dialog izin macOS, pemberitahuan yang benar-benar tampil, dan suaranya belum dilihat atau didengar orang. Caranya: buka `COSMUS.app`, lalu **Pengaturan**, **Pemberitahuan**, **Kirim contoh**.
27. Diuji dengan berkas yang dirakit tes: Word dan Excel di memori, PDF bertulisan, PDF pindaian yang tegak dan yang diputar, PDF terkunci, dan PDF yang melarang penyalinan. Pengenalnya membaca halaman pindaian contoh dengan benar, sekitar 0,1 detik per halaman di mesin uji. Dokumen kerja sungguhan dan pindaian yang buram belum dicoba. Batasnya: gambar di halaman PDF yang sudah punya tulisan tidak dibaca, dua kolom di halaman pindaian terbaca baris demi baris menyeberangi kolomnya, dan rumus Excel memakai hasil terakhir yang disimpan aplikasinya. `.doc`, `.xls`, `.docm`, dan `.xlsm` ditolak. Pembacaan pindaian pertama sesudah COSMUS dipasang bisa memakan waktu satu sampai dua menit, dan bisa dijawab "belum siap" bila mesinnya sedang sibuk. Mencobanya lagi berhasil di mesin uji.
28. Diuji lewat layanan dan layar dengan mikrofon serta pembaca tiruan. Pembaca suara bahasa Indonesia milik macOS terbukti menghasilkan suara, tanpa membunyikannya. Pengenalnya memerlukan paket bahasa dari Apple yang belum terpasang di Mac uji dan tidak tersedia di mesin GitHub, jadi belum terbukti. Rinciannya di bagian "Suara".
29. Diuji lewat database, layanan, dan layar. Tandanya digambar pengganti buatan tes: bingkainya di layar sungguhan belum dilihat. Rinciannya di bagian "Kecepatan, frasa, dan kesiapan".
30. Diuji lewat layar dengan desktop, model, dan Hugging Face tiruan: tiap langkah, yang tetap terbuka selama panduan, ruang kerja lama, peran lain, dan profil uji coba. Gambarnya dilihat di tema terang dan gelap, dan pada jendela 720 dp. Izin macOS yang diberikan orangnya dari panduan ini belum dicoba.

### Perkenalan sistem

Beban di jendela asli 1280×800, build pengembangan tanpa optimasi, saat RAM mesin uji hampir penuh:

| Keadaan | Gambar per detik | Jarak antar gambar p95 | CPU satu inti |
| --- | --- | --- | --- |
| Pembuka | 21 sampai 32 | 33 sampai 50 ms | 18 sampai 43% |
| Babak 1, 2, dan 3 | 30 sampai 32 | 33 sampai 43 ms | 21 sampai 40% |
| Layar masuk sesudahnya | 0 saat tidak ada yang berubah | — | di bawah 1% |
| Jendela tertutup jendela lain | 0 | — | di bawah 1% |

Build rilis belum diukur.

### Kantor virtual

| Yang diuji | Hasil |
| --- | --- |
| Sepuluh menit di denah dan sepuluh menit di daftar | 0 baris panggilan model, receipt, XP, run, tugas, dan audit |
| Lalu lintas jaringan selama itu | Hanya verifikasi sesi tiap menit dan pembaruan access token |
| Agen menembus furnitur, berbagi tempat, atau berbagi pintu | Tidak terjadi |
| ESAS tidak bisa dihubungi | Agen tetap bergerak, daftar dan pilihan agen tetap berfungsi |
| Jeda, jendela tersembunyi, dan halaman lain terbuka | Kantor berhenti, dan waktunya tidak dikejar |
| Satu permintaan menunggu | Kartunya paling atas di kolom kanan, dan **Tinjau hasil** atau **Tinjau tindakan** membuka rinciannya. Klik itu tidak menyetujui apa pun |
| Jendela 1024×768, 1280×800, dan 1440×900 | Judul **Aktivitas terbaru** terlihat tanpa menggulir, juga saat denahnya lebih tinggi daripada jendela |
| Jendela 720×560 | Satu kolom, antrean di atas denah, dan kontrol **Denah / Daftar** terlihat tanpa menggulir |
| Menu ruang kerja dari keyboard | Fokus masuk ke **Tutup ruang kerja**, dan Escape mengembalikannya ke tombolnya |
| **Hentikan otomasi** diklik dua kali dengan cepat | Otomasi berhenti, dan klik kedua tidak meminta menjalankannya lagi |

Beban di jendela asli 1280×800, sepuluh agen, build pengembangan tanpa optimasi. Tata letak lama dan baru diukur masing-masing dua kali pada 27 Desember 2026, di Mac M2 dengan RAM 8 GB yang juga menjalankan program lain. Angka terendah dan tertingginya:

| Keadaan | Gambar per detik, lama dan baru | Jarak antar gambar p95 | CPU satu inti, lama dan baru |
| --- | --- | --- | --- |
| Denah terang, agen berjalan | 22 sampai 28, dan 28 sampai 30 | 33 ms | 18,5 sampai 21,4%, dan 23,6 sampai 27,6% |
| Denah gelap, agen berjalan | 23 sampai 30, dan 28 sampai 30 | 33 ms | 19,2 sampai 27,6%, dan 32,5 sampai 32,8% |
| Daftar | 1 dan 1 | hanya saat berubah | 2,2% dan 2,0% |
| Denah, gerakan dikurangi | 1 dan 1 | hanya saat berubah | 1,8% dan 1,7% |
| Jendela diperkecil | 0 dan 0 | — | 1,1%, dan 0,9 sampai 1,2% |

Daftar dan gerakan dikurangi memakai angka saat jendelanya tidak disentuh. Pada pengukuran lain di kedua versi, jendelanya tetap digambar 7 sampai 32 kali per detik, kemungkinan karena penunjuk tetikus bergerak di atasnya. Per gambar, tata letak baru memakai CPU sekitar 10% lebih banyak di tema terang dan 30% di tema gelap. Memori prosesnya 41 sampai 91 MB, dengan rentang yang serupa di kedua versi. Build rilis belum diukur.

### Pekerjaan, pengetahuan, dan cadangan

| Yang diuji | Hasil |
| --- | --- |
| Brief, naskah, lalu checklist | Selesai tanpa koneksi, dan juga dijalankan lewat layar. Checklist berakhir dengan **Siap dijadwalkan**, dan tidak ada yang diterbitkan. |
| Fixture 420 masuk dan 210 keluar | Satu baris berjumlah 630. Laporan kedua untuk panggilan yang sama tidak menambah baris. |
| Aplikasi mati di tengah panggilan | Run menjadi terputus, pemakaiannya tidak diketahui, dan tidak ada yang dikirim ulang |
| Dibatalkan, workspace ditutup, atau model tidak selesai dalam batas waktunya | Pekerjaan model berhenti dan tugas bisa dijalankan lagi |
| Checklist aturan lokal | 0 panggilan model, 0 receipt |
| Hasil disetujui dua kali, atau disetujui setelah revisi | XP diberikan satu kali |
| Baris audit diubah, disisipkan, atau dihapus | Diketahui saat dibuka, diumumkan di layar, dan ekspor cadangan ditolak |
| Cadangan dipulihkan di perangkat lain | Keputusan, pemakaian, dan artefak kembali. Semua wewenang mati. |
| Cadangan diubah, dipotong, milik akun lain, atau milik organisasi lain | Ditolak dan tidak meninggalkan file |

Untuk membuktikan tesnya bisa gagal, 109 perubahan yang mematikan satu kontrol dijalankan satu per satu, dan 108 tertangkap. Yang tersisa tidak bisa dibedakan dari luar: pemeriksaan ID workspace saat worker menulis hasil. ID run dan panggilan sudah unik, jadi mematikannya tidak mengubah apa pun yang terlihat. Pemeriksaan itu tetap ada sebagai lapis kedua.

### Model cloud

| Yang diuji | Hasil |
| --- | --- |
| Satu run di tiap provider | Lima run selesai. Pemakaian yang dicatat sama dengan yang dilaporkan provider palsu. |
| Tanpa persetujuan, isi berubah, persetujuan lewat 30 menit, atau isi melewati batas | Tidak satu byte pun sampai ke provider |
| Sesi tidak segar, cloud tidak diizinkan, atau dipaksa offline | Tidak ada yang dikirim |
| Kunci salah, batas laju, permintaan ditolak, jawaban terpotong, atau koneksi putus | Sebabnya disebut di layar, dan tidak ada yang dikirim ulang |
| Provider tidak melaporkan pemakaian, atau angkanya tidak cocok | Tercatat sebagai tidak diketahui, tidak ditebak |
| Dibatalkan, atau aplikasi mati setelah mengirim | Satu panggilan dengan pemakaian tidak diketahui. Setelah dibuka lagi, tidak ada yang dikirim ulang. |
| Kunci API | Hanya ada di vault. Tidak ditemukan di database, layar, pohon aksesibilitas, atau digest. |
| Provider mengalihkan ke alamat lain, atau namanya menunjuk ke alamat privat | Ditolak, dan kunci tidak ikut terkirim |
| Tombol yang ditahan, klik dalam 800 ms pertama, klik yang mengaktifkan jendela, atau isi yang belum dibaca sampai akhir | Tidak menyetujui |
| Karakter tersembunyi | Dieja di pratinjau, misalnya `[U+202E]` |

Klik buatan program tetap tidak bisa dikenali. Lihat catatan 5.

Dari 78 perubahan yang masing-masing mematikan satu kontrol, 75 tertangkap oleh tes. Tiga yang tersisa dijaga juga oleh lapis kedua, jadi mematikan salah satunya tidak meloloskan apa pun: pemeriksaan bahwa run sedang berjalan, syarat sesi baru saat memberi izin cloud, dan penolakan pratinjau saat cloud dimatikan.

Tambahan M9 untuk layanan kompatibel OpenAI:

| Yang diuji | Hasil |
| --- | --- |
| Alamat dasar yang sah | Permintaan sampai di alamat yang tampil di pratinjau, dan alamatnya tidak bisa diganti setelah terhubung |
| `http://`, alamat IP, `localhost`, nama tanpa domain publik, kunci atau tanda tanya di dalam alamat | Ditolak sebelum ada koneksi |
| Nama yang ternyata menunjuk ke alamat privat | Ditolak, dan kunci tidak ikut terkirim |
| Alamat milik provider yang sudah dikenal | Ditolak, dan layar menyebut provider yang harus dipilih |
| Persetujuan untuk satu alamat dipakai untuk alamat lain | Ditolak |
| `OPENAI_API_KEY` dan `OPENAI_API_BASE` di environment | Hanya ditawarkan lewat tombol. Tidak ada koneksi yang dibuat sebelum orang menyimpannya. |
| Dibuka dari Dock, tanpa environment terminal | Dua proses terpisah dibandingkan di `app_core/tests/dock.rs`: yang menerima environment dan yang tidak. Yang kedua mendapat nilai yang sama dari file konfigurasi. Membuka bundelnya sendiri dari Dock dan dari terminal belum dicoba (H1). |
| Batas biaya harian dan bulanan | Dua pengerjaan yang berebut sisa batas yang sama hanya meloloskan satu, di `storage_sqlite/tests/biaya.rs`. Provider di tes ini palsu. Angkanya belum dibandingkan dengan tagihan asli (H2). |

### Akun SSO terhadap SSO-AUTH asli

`scripts/uji_sso.py` menjalankan enam akun dan dua organisasi di salinan SSO-AUTH. Hasil terakhir: 19 dari 19 skenario lulus.

| Peristiwa di SSO-AUTH | COSMUS terkunci setelah |
| --- | --- |
| Akses satu organisasi dicabut | 60 detik, hanya workspace organisasi itu |
| Logout dari HRMS | 60 detik |
| Ganti password | 60 detik |
| Akses terakhir dicabut | 61 detik |
| Client dinonaktifkan | 61 detik |

### Model lokal

| Yang diuji | Hasil |
| --- | --- |
| Tujuh entri katalog terhadap Hugging Face | Ukuran, SHA-256, arsitektur, quantisasi, dan kebutuhan memori semuanya cocok |
| Unduhan Qwen3 0.6B (639 MB) dari Hugging Face | Dijeda di 320 MB, dilanjutkan, lalu cocok dengan SHA-256 di katalog |
| Dua tugas dengan sesi offline, dari model impor dan model unduhan | Selesai. Token yang dihitung runtime dicatat: 151 masuk dan 122 keluar, lalu 165 masuk dan 76 keluar. |
| Jaringan selama tugas-tugas itu | Runtime tidak punya soket internet |
| Daftar proses selama tugas-tugas itu | Kunci runtime tidak terlihat |
| Model dilepas | Runtime dan penjaganya hilang dalam kurang dari 1 detik |
| Isi unduhan diganti, terpotong, atau dialihkan ke alamat lain | Tidak pernah terpasang |
| File bukan GGUF, rusak, terbagi, atau berupa pipa | Ditolak dengan alasannya, dan COSMUS tetap berjalan |
| Disk penuh sebelum atau di tengah unduhan | Berhenti dengan alasannya. Yang sudah terunduh bisa dilanjutkan. |
| Memori kurang, atau model tidak pernah siap | Tidak dimuat, atau dihentikan setelah batas waktunya |
| Runtime melewati batas memori atau waktu CPU | Dimatikan, dan sebabnya disebut di layar |
| Satu file runtime diubah, ditambah, atau dihapus | Runtime tidak dijalankan |
| COSMUS dimatikan paksa, atau penjaganya diminta berhenti seperti oleh `killall` | Runtime ikut mati |
| Penjaga dimatikan paksa | COSMUS mematikan runtime dan menghapus folder socketnya |
| COSMUS dan penjaga dimatikan paksa bersamaan | Runtime tetap hidup. Setelah menganggur, memorinya turun dari 1.565 MB menjadi 61 MB. Diuji dengan waktu 4 detik, sedangkan aplikasi memakai 65 menit. |

Hasil pengukuran memakai Qwen3 0.6B Q8_0 (639 MB) dan konteks 8.192 token:

| Ukuran | Hasil |
| --- | --- |
| Impor, termasuk salin dan SHA-256 | 1,1 detik |
| Uji load, termasuk SHA-256 | 2,5 sampai 6,2 detik |
| Memori fisik runtime | 1,57 GB. Perkiraan COSMUS 2,12 GB, termasuk cadangan 512 MiB. |
| Memori pada konteks 32.768 | 4,27 GB |
| CPU | sekitar 557 token per detik untuk membaca, 61 sampai 66 untuk menjawab |
| Metal | 1.413 sampai 2.261 token per detik untuk membaca, 96 sampai 102 untuk menjawab |

macOS menolak batas memori lewat `setrlimit`, jadi batas itu dijaga dengan membaca memori runtime tiap 100 milidetik. Lonjakan di antara dua pembacaan bisa melewati batas sesaat.

Model yang lebih besar dari 0,6B belum pernah dimuat, karena mesin uji hanya punya RAM 8 GB. Mutu jawaban model juga belum dinilai.

Untuk membuktikan tesnya bisa gagal, 82 perubahan yang masing-masing mematikan satu kontrol dijalankan satu per satu. Tiga belas lolos pada percobaan pertama. Tesnya dilengkapi, lalu ketiga belas itu diulang dan tertangkap.

### Otomasi perangkat

| Yang diuji | Hasil |
| --- | --- |
| Gabungan acak dari keadaan kedua belas gerbang | Tidak ada efek, kecuali semuanya sah |
| Workflow empat langkah: baca, isi, isi, lalu kirim | Satu jawaban untuk rencana dan satu untuk tiap langkah tulis. Efeknya persis yang disetujui, dengan 0 panggilan model. |
| Nilai, target, urutan, versi, izin aplikasi, atau sesi berubah setelah disetujui | Run berhenti sebelum efek dan menyebut alasannya |
| Persetujuan dipakai lagi, lewat 5 menit, dicabut di sela gerbang dan efek, atau dari sebelum aplikasi dimulai ulang | Ditolak |
| Langkah tulis atau kirim tanpa bukti kehadiran, atau dengan bukti untuk hal lain | Ditolak |
| Otomasi dihentikan sebelum, di sela, dan sesudah tiap langkah | Tidak ada langkah baru. Melepasnya tidak menghidupkan run lama. |
| Penghentian tidak bisa ditulis ke disk | Otomasi tetap berhenti, dan layar menjelaskan sebabnya |
| Aplikasi mati atau pelaksananya gagal sesudah langkah dikirim | **Perlu verifikasi**, dan tidak pernah diulang |
| Aplikasi dikunci, izin OS dicabut, layar terkunci, atau run dibatalkan saat mencari kontrol | Run berakhir tanpa efek |
| COSMUS, terminal, alat pengembang, dan field rahasia, juga bila ditulis langsung ke database | Ditolak |
| Pembayaran, transfer, penghapusan, login, dan pemberian izin, dinilai dari nama tombol dan sekitarnya | Ditolak pada kata dan dialog yang dikenal penilainya, dalam bahasa Indonesia dan Inggris. Yang tidak bisa dinilai ditahan. Tombol bergambar, bahasa lain, dan istilah yang tidak ada di daftar bergantung pada pengguna yang membaca persetujuannya. |
| Tombol yang ditahan, klik dalam 800 ms pertama, klik yang mengaktifkan jendela, atau nilai yang belum dibaca sampai akhir | Tidak menyetujui |
| Aplikasi asli dengan penanda tangan yang berbeda dari yang disetujui | Tidak dibuka |
| Nama kontrol, nilai, dan teks yang dibaca | Tidak ditemukan di audit atau jurnal |

Yang sengaja belum ada: langkah yang memanggil model di tengah run, connector resmi, kontrol yang digambar proses lain seperti dialog simpan milik OS, dan aplikasi bertanda tangan ad-hoc atau pengembangan.

Untuk membuktikan tesnya bisa gagal, 118 perubahan yang masing-masing mematikan satu kontrol dijalankan satu per satu. Tujuh belas lolos pada percobaan pertama. Tesnya dilengkapi, lalu lima belas di antaranya diulang dan tertangkap. Dua sisanya dijaga lapis lain, jadi mematikan salah satunya tidak meloloskan apa pun: bukti untuk melepas penghentian diperiksa layanan dan sesi, dan run yang batal ditolak lagi oleh database. Untuk yang pertama, tesnya gagal ketika kedua lapisnya dimatikan.

### Bekerja lewat layar

Pada jendela milik tes sendiri, di dalam proses tes itu. ScreenCaptureKit, Vision, dan peristiwa klik serta ketiknya memakai API macOS yang sama dengan aplikasi, tetapi peristiwanya dibuat program, bukan tangan orang:

| Yang diuji | Hasil |
| --- | --- |
| Membaca satu jendela | Semua tulisannya terbaca, dan gambarnya tidak ditulis ke disk. |
| Mengetik di kanan dan di bawah sebuah tulisan | Isinya persis yang disetujui, termasuk huruf beraksen dan emoji. Kolom lain tidak berubah. |
| Kolom password, juga saat kolom itu sedang aktif | Tidak diketik |
| Menekan tombol dengan tanda selesai | Satu klik. Hanya dianggap berhasil bila tandanya baru muncul. |
| Menekan tanpa tanda, atau tandanya sudah ada sebelumnya | **Perlu verifikasi** |
| Tulisan yang kembar, tidak ada, atau tempatnya berisi tulisan lain | Tidak ditekan |
| Dua jendela tanpa judul yang ditentukan | Tidak menebak |
| Jendelanya bergeser setelah layar dibaca | Tidak ditekan |
| Ketikan 1.000 karakter, termasuk huruf Han dan emoji | Lengkap dalam 5 detik |
| Fokus berpindah di tengah ketikan | Berhenti, dan sisanya tidak masuk ke kolom lain |
| Tempatnya tertutup jendela lain | Tidak ditekan |
| Persetujuan dicabut setelah layar dibaca, tepat sebelum klik | Tidak ditekan |
| Aplikasi dengan penanda tangan lain, dan Finder | Tidak dilihat |

Pada gerbang, database, layanan, dan layar, dengan desktop tiruan:

| Yang diuji | Hasil |
| --- | --- |
| Tujuan yang ditulis orang | Aplikasi dibaca satu kali, lalu menjadi tugas. Model belum dipanggil sampai orang menjalankan tugasnya. |
| Yang diterima model | Daftar bernomor berisi tulisan dan kontrol, tanpa gambar. Orang melihat daftar yang sama. |
| Jawaban model | Menjadi workflow **Usulan model · belum ditinjau**. Tidak bisa dijalankan sebelum diaktifkan orang. |
| Jawaban yang menunjuk nomor di luar daftar, aksi yang tidak diizinkan, atau tombol terlarang | Ditolak seluruhnya, dan tidak ada workflow yang dibuat |
| Tulisan di layar yang berpura-pura menjadi perintah | Tetap hanya data. 0 efek dan 0 perubahan izin. |
| Setiap ketikan dan klik lewat layar | Persetujuan dan bukti kehadirannya sendiri |
| Tombol yang nama aslinya terlarang, tetapi tulisannya tidak | Tidak ditekan |
| Browser lewat layar | Hanya bisa dibaca. Mengisi dan menekan hanya lewat kontrol di dalam halaman yang alamatnya disebut langkahnya. |
| Tanpa izin aplikasi, tanpa izin Perekaman Layar, atau role yang tidak berhak | Layar tidak dilihat |
| Pengenal tulisan yang teliti gagal | Membaca memakai pengenal cepat milik macOS. Menekan dan mengetik ditolak. Bila keduanya gagal, tidak ada langkah yang dijalankan. Sebabnya disebut saat memeriksa aplikasi dan menyusun rencana. Di tengah run, langkahnya berhenti sebagai tulisan yang tidak ditemukan. |

Waktu di mesin uji, build pengembangan: daftar jendela 27 ms, gambar 37 ms, dan pembacaan 68 ms. Pembacaan pertama oleh program yang baru dipasang atau diperbarui memakan sekitar 45 sampai 57 detik, karena macOS menyiapkan pengenalnya. Pada mesin yang sibuk bisa beberapa menit.

Pengenal tulisan macOS beberapa kali gagal dimuat di mesin uji ini pada 26 Desember 2026. Program kecil yang hanya memanggil Vision gagal dengan kesalahan yang sama (`e5rtError 13`), dengan Neural Engine, GPU, maupun CPU, sesudah menunggu 65 sampai 108 detik. Saat itu swap terpakai 16,6 dari 17,4 GB. Pada hari yang sama pukul 17.35, dengan memori yang longgar 51 persen, pengenalnya bekerja lagi tanpa Mac dimulai ulang: gambar bawaan terbaca sesudah 55 detik, lalu 89 ms untuk pembacaan berikutnya, dan ketiga belas pemeriksaan pada jendela asli lulus. Sebabnya ditemukan pada 27 Desember 2026, sesudah pengenalnya gagal di setiap layar WhatsApp yang dibaca COSMUS pengguna. Pengenal yang teliti memakai model yang disiapkan macOS di folder cache tiap program. Saat ruang disk hampir habis (98 persen terpakai), layanan `deleted` milik macOS mengosongkan folder itu, kadang selagi modelnya masih disiapkan. Sesudah itu pengenal di proses tersebut gagal dalam beberapa milidetik di setiap gambar, sampai prosesnya ditutup. Ini diulang dengan sengaja memakai dua salinan program uji yang cache-nya dihapus terus: kode lama gagal selama 127 detik, sedangkan kode baru membaca gambar bawaan sesudah 3,5 detik.

Karena itu COSMUS memakai pengenal cepat milik macOS sebagai cadangan. Pengenal itu tidak memerlukan model tersebut. Pada layar buatan yang mirip WhatsApp, terang dan gelap, 37 dari 49 tulisannya terbaca sama persis. Yang berbeda terutama emoji dan garis miring, misalnya `24/12/26` menjadi `24112126`. Cadangan ini hanya untuk membaca. Titik yang ditekan atau diketik tetap ditentukan pengenal yang teliti, dan COSMUS menampilkan **Siap membaca saja** selama pengenal itu belum pulih.

Sejak 26 Desember COSMUS memeriksa pengenalnya sendiri, mencoba lagi dengan jeda 30 detik sampai 10 menit, dan tidak menyebut otomasi siap sebelum pemeriksaannya lolos.

Membaca sambil menggulir dan membuka percakapan menurut namanya diuji pada jendela milik tes sendiri (`platform_bridge/tests/gulir_macos.rs`). Tes itu menggulir dan mengklik sungguhan, jadi hanya dijalankan di mesin CI. Pada 27 Desember 2026 ia lulus tiga kali berturut-turut di macOS 26, dan pemeriksaan nama kembar serta judul percakapan tertangkap ketika dimatikan. Pada hari yang sama, 15 nama grup buatan dibaca dengan pengenal macOS seukuran daftar dan seukuran judul. Tiga nama beremoji terbaca berbeda di antara keduanya, misalnya `JUAL BELI MOTOR 8%` dan `JUAL BELI MOTOR 36`. Karena itu judul yang hampir sama diterima dengan batas di 06-security.md. Satu kelemahan yang diketahui: dua pesan pendek yang isinya sama persis dan berjarak tepat satu guliran bisa terbaca sebagai satu. Laporan dari hasil bacaannya diuji di `app_core/tests/laporan.rs`. Usulan langkah dari model tidak menawarkan keduanya.

Satu perintah `/task` diuji utuh di mesin CI dengan pengenal tulisan, izin, dan klik yang sebenarnya (`app_core/tests/rantai_macos.rs`). Aplikasinya program obrolan tiruan dengan 14 percakapan yang cuplikannya menyebut kata seperti "bayar" dan "transfer", modelnya jawaban yang ditulis tes, dan Telegram-nya tiruan. Pada 27 Desember 2026 ketujuh percakapan yang terlihat dibuka, dibaca, dan laporannya sampai, baik saat aplikasinya menyebut barisnya sebagai tombol maupun tidak. Dengan pengenal cepat pada layar 1x, satu dari tujuh percakapan tidak terbaca karena judulnya salah huruf, dan laporannya menyebut itu.

Laporan dari WhatsApp yang sungguhan sampai ke Telegram pada 27 Desember 2026 pukul 15.37 WIB, di Mac pemiliknya, dan pemiliknya sendiri yang memastikannya.

Balasan diuji di mesin CI pada program obrolan tiruan yang kolom tulisnya sungguhan (`platform_bridge/tests/percakapan_macos.rs`): yang terkirim persis yang disetujui, kolom yang namanya disebut aplikasinya dipakai, draf yang sedang ditulis orangnya tidak disentuh, dan nama yang tidak ada di daftar tidak mengirim apa pun. Pada 27 Desember 2026 keempatnya lulus di macOS 26.

Yang belum terbukti: balasan yang terkirim lewat WhatsApp sungguhan, dan percakapan yang tidak terlihat di daftarnya. Hanya yang terlihat yang dibaca, paling banyak 20.

Yang sengaja belum ada: kombinasi tombol di luar daftar tertutup, menyalin dan menempel, ikon tanpa tulisan, dan rencana yang dijalankan tanpa ditinjau.

Untuk membuktikan tesnya bisa gagal, 78 perubahan M9 yang masing-masing mematikan satu kontrol disiapkan, termasuk untuk layanan kompatibel. Tujuh puluh di antaranya sudah dijalankan. Delapan lolos pada percobaan pertama. Tujuh di antaranya celah pada tes yang dijalankan saat itu. Tesnya dilengkapi, lalu ketujuhnya diulang dan tertangkap. Yang tersisa hanya melewati jeda lima detik ketika izin OS belum ada, dan mematikannya tidak meloloskan apa pun. Delapan perubahan lain hanya bisa dinilai pada jendela sungguhan, dan belum terjawab karena pengenal tulisan macOS di mesin uji berhenti bekerja: jendela yang tidak dipilih, kolom rahasia saat dilihat dan saat diketik, pencabutan tepat sebelum klik, tulisan kembar, bukti selesai, jendela yang tertutup, dan proses tujuan.

### Papan ketik, menu, pilihan, berkas, dan situs

Dikerjakan pada 27 Desember 2026, hanya untuk macOS. Pada jendela, menu, dan halaman tiruan milik tes sendiri, di dalam proses tes itu:

| Yang diuji | Hasil |
| --- | --- |
| Tab dan Shift+Tab | Fokus berpindah ke kolom yang dituju dan kembali |
| Enter | Menekan tombol utama yang sudah dinilai. Tombol **Hapus**, dan jendela dengan kolom sandi, tidak ditekan, juga bila jendelanya baru berubah sesudah izinnya diberikan. |
| Orangnya mengetik di antara pemeriksaan dan pengiriman tombol | Tombolnya tidak dikirim |
| Memilih dari daftar | Tepat satu yang terpilih. Yang tidak ada atau sedang mati tidak dipilih, dan daftarnya tertutup lagi. |
| Butir menu dan pintasan | Tepat butir yang dituju yang bekerja. Butir kembar, mati, terlarang, dan menu Layanan ditolak. |
| Kolom bernama sama di situs dan di bingkai iklan di dalamnya | Hanya kolom di situs yang disebut yang terisi |

Tombol papan ketik dan daftar pilihan diuji di `platform_bridge/tests/papan_ketik_macos.rs`. Tes itu mengambil fokus, jadi hanya berjalan dengan `COSMUS_UJI_KLIK=1`. Menu, pintasan, dan situs diuji di `aksesibilitas_macos.rs`. Penilaian, izin, penyimpanan, berkas, dan layarnya diuji lewat gerbang, database, layanan, dan jendela COSMUS dengan aplikasi tiruan.

Untuk membuktikan tesnya bisa gagal, 29 perubahan yang masing-masing mematikan satu kontrol dijalankan satu per satu. Tiga lolos pada percobaan pertama: model yang menulis di situs, folder yang diganti tautan, dan fokus yang berpindah tepat sebelum tombolnya dikirim. Tesnya dilengkapi, lalu ketiganya diulang dan tertangkap.

Tes papan ketik dan daftar pilihannya lulus di macOS 26 dan 27 pada mesin GitHub sejak 28 Desember 2026.

Yang belum terbukti: Chrome, Safari, Firefox, dan aplikasi lain yang sungguhan, karena mesin ujinya belum punya izin Aksesibilitas. Pilihan, menu, dan Enter di aplikasi tersebut mengikuti yang disebutkan aplikasinya.

Yang tidak dikerjakan: dialog **Buka** dan **Simpan** milik aplikasi lain, karena digambar proses macOS yang terpisah; situs `http` dan alamat jaringan lokal; dan nama menu yang memuat `>`.

### Kendali AI, panel melayang, dan pantau layar

Dikerjakan sejak 27 Desember 2026, hanya untuk macOS. Semuanya diuji lewat gerbang, database, layanan, dan layar, dengan aplikasi tiruan yang mencatat setiap efek dan jawaban model yang ditulis tes:

| Yang diuji | Hasil |
| --- | --- |
| Satu persetujuan kendali dipakai untuk aplikasi, model, atau tujuan lain | Ditolak |
| Model meminta membayar, menghapus, login, atau mengisi kolom rahasia | Ditolak, dan tercatat di halaman sesinya |
| Model meminta mengirim | Berhenti dan bertanya. Tanpa jawaban sampai waktunya habis, tidak ada yang dikirim |
| Mouse atau papan ketik disentuh orang di tengah pekerjaan | Tidak ada langkah berikutnya |
| Batas langkah, waktu, atau biaya tercapai | Sesinya berakhir dan menyebut batas mana |
| Isi layar yang keluar | Hanya tulisan dan daftar tombol, sama persis dengan yang bisa dibuka orang |
| Panel melayang | Tidak punya tombol untuk mengizinkan. **Hentikan** bekerja tanpa membuka jendela utama |
| Pantauan yang syaratnya terpenuhi | Satu pemberitahuan, satu baris di Inbox, dan satu kabar di chat. Tidak ada klik, ketikan, atau panggilan model |
| Baris yang cocok | Hanya di halaman pantauannya. Tidak ditemukan di audit, jurnal, Inbox, atau chat |
| Layar perangkat terkunci, atau jendelanya tidak terlihat | Tidak dibaca, dan halamannya menyebut sebabnya |
| Workspace ditutup, izin dicabut, atau otomasi dihentikan | Pantauannya berakhir |

Jeda karena orangnya mengetik terbukti pada 28 Desember 2026 di jendela obrolan uji yang berjalan sebagai program lain, di macOS 26 pada mesin GitHub. Tombolnya dikirim tes lewat jalur perangkat, seperti papan ketik. Balasan yang sedang ditulis berhenti, ketikannya ditarik, dan tidak ada yang terkirim. Tes itu menemukan satu cacat: ketikan orang selama COSMUS mengetik dianggap milik COSMUS sendiri. Sebabnya COSMUS mencadangkan hitungan untuk tombolnya, padahal OS tidak menghitung tombol yang dikirim langsung ke sebuah program. Cacat itu sudah diperbaiki.

Yang belum terbukti: ketiganya di aplikasi sungguhan, jeda karena mouse dan papan ketik yang dipegang orang, serta letak panel dan bingkainya di layar asli. Windows dan Linux tidak menampilkan fitur ini.

### Aplikasi uji di proses terpisah

Dikerjakan pada 27 Desember 2026. `platform_bridge/tests/formulir_macos.rs` membuka aplikasi uji dengan tiga jendela AppKit sungguhan sebagai program sendiri. Aplikasi itu mencatat sendiri jendela yang menjadi depan, tombol yang bekerja, isi kolomnya, dan jumlah klik serta ketukan yang sampai. Sebelum dan sesudah tiap langkah, tesnya bertanya kepada aplikasi itu, sehingga buktinya tidak hanya datang dari COSMUS.

| Yang diuji | Di jendela tes sendiri, macOS 27.2.1 | Di program terpisah |
| --- | --- | --- |
| Delapan jenis langkah selagi izin macOS belum ada | Tidak berlaku | Terbukti di macOS 27.2.1: semuanya ditolak, nol klik, nol ketukan, dan kolomnya tetap kosong |
| Menekan satu dari dua tombol yang nama dan penandanya sama | Terbukti | Terbukti di macOS 26 |
| Mengisi 16.000 karakter dengan baris baru, aksen, dan emoji | Terbukti, isinya sama persis | Terbukti di macOS 26 |
| Tombol yang berganti nama, jendela yang mendapat kembaran, jendela yang ditutup, dan kolom yang menjadi rahasia sesudah disetujui | Terbukti, tidak ada yang ditekan atau diisi | Terbukti di macOS 26 |
| Berpindah jendela, klik, 1.000 karakter ketikan, tarikan, tombol yang bertukar tempat, dan fokus yang pindah di tengah ketikan | Tidak dijalankan. COSMUS hanya melakukannya di aplikasi lain | Terbukti di macOS 26 |

Yang terbukti di macOS 26 dijalankan di mesin GitHub pada 28 Desember 2026 dengan `COSMUS_UJI_KLIK=1`, karena mengambil fokus, menggerakkan mouse, dan mengetik. Izin Aksesibilitas dan Perekaman Layar juga diperlukan, dan Mac uji ini belum punya keduanya.

Di mesin GitHub dengan macOS 27, pengenal tulisan yang teliti tidak tersedia, sehingga langkah yang mencari tulisan di layar tidak bisa dinilai di sana. Selebihnya lulus di mesin itu pada hari yang sama: tombol, teks panjang, berpindah jendela, hitungan ketikan, papan ketik, dan alamat di Safari. Di Mac dengan macOS 27.2.1 pengenalnya bekerja.

Tes ini menemukan dua celah, dan keduanya sudah ditutup di `platform_bridge/src/macos_ax.rs`:

- Tombol di jendela yang ditutup sesudah disetujui masih ditekan, karena aplikasi sering menyimpan jendela yang sudah ditutup. Sekarang jendelanya harus masih terbuka tepat sebelum kontrolnya diubah.
- macOS pernah mengembalikan galat sesudah tombolnya bekerja, dan COSMUS menyebutnya **tidak dilakukan**. Sekarang hasil seperti itu diperiksa di jendelanya, dan bila tidak terbukti menjadi **Perlu verifikasi**.

Uji pengenal tulisan (`pembaca_macos.rs`) diulang di macOS 27.2.1 (26B131), Apple M2, dengan bahasa Indonesia dan Inggris, tanpa izin apa pun karena layarnya tidak dilihat. Pada pukul 23.02 pengenal yang teliti membaca halaman contoh dengan benar. Pada pukul 23.35, dengan sisa disk 2 sampai 5 GB dan memori yang habis dipakai aplikasi lain, macOS tiga kali gagal menyiapkannya, dan pengenal cadangannya yang membaca contohnya. Dalam keadaan itu COSMUS masih bisa membaca layar, tetapi menolak mengklik dan mengetik berdasarkan tulisan di layar, dan PDF pindaian dijawab "belum siap".

### Alamat web dan tarikan

Dikerjakan pada 27 Desember 2026, hanya untuk macOS. Diuji lewat gerbang, database, layanan, dan layar, dengan browser tiruan:

| Yang diuji | Hasil |
| --- | --- |
| `http`, `file`, `javascript`, alamat IP, jaringan lokal, nama pengguna di dalam alamat, segmen `..`, dan karakter tak terlihat | Tidak bisa disimpan sebagai langkah |
| Aplikasi selain browser, atau browser yang belum diizinkan membuka alamat | Ditolak |
| Dua alamat dalam satu pekerjaan | Dua pertanyaan, masing-masing dengan alamat utuhnya |
| Alamat yang diganti sesudah disetujui | Ditolak |
| Halaman yang tidak terbukti terbuka | **Perlu verifikasi**, dan langkah berikutnya tidak berjalan |
| Tarikan ke tempat sampah, ke jendela lain, atau atas nama yang terlarang | Tidak bisa disimpan, atau ditolak saat akan berjalan |
| Tarikan yang dihentikan di tengah jalan | Dibawa kembali ke tempat asalnya, dan tombol mouse selalu dilepas |
| Tarikan yang akibatnya tidak terlihat | **Perlu verifikasi** |

Untuk membuktikan tesnya bisa gagal, 27 perubahan dijalankan. Empat lolos pada percobaan pertama. Dua di antaranya celah pada tesnya, dan sudah ditutup. Dua lainnya tidak meloloskan apa pun, karena sidik persetujuannya sudah memuat seluruh rencananya.

Pada 28 Desember 2026 dua hal juga terbukti di macOS 26 pada mesin GitHub. Penunjuk mouse menarik kartu ke sisi lain di aplikasi uji (`platform_bridge/tests/formulir_macos.rs`). Safari yang sungguhan membuka satu alamat, dan alamat yang tidak ada berakhir **Perlu verifikasi** (`platform_bridge/tests/buka_macos.rs`). Tes Safari tidak dijalankan di Mac uji, karena membuka halaman di internet.

Yang belum terbukti: tarikan di aplikasi sungguhan, serta Chrome dan Firefox.

### Connectors

Dikerjakan pada 27 Desember 2026. Tidak bergantung pada platform selain vault dan bukti kehadiran. Diuji terhadap server MCP, halaman masuk, dan penerbit token palsu di komputer yang sama:

| Yang diuji | Hasil |
| --- | --- |
| Masuk dengan token, dan lewat browser dengan OAuth 2.1 | Tokennya hanya di vault, dan hilang bersama connectornya |
| Metadata masuk yang menunjuk ke jaringan lokal atau ke pihak lain | Ditolak |
| Alat yang mengubah sesuatu | Berhenti dan bertanya dengan seluruh isiannya |
| Isi satu connector menuju connector lain | Ditanyakan, juga untuk alat yang boleh jalan sendiri |
| Alat yang berubah atau baru muncul sesudah daftar pertama | Mati sampai dipilih |
| Panggilan yang jawabannya tidak diterima | Tidak diulang, dan disebut belum pasti |
| Batas panggilan, waktu, putaran yang sama, dan tombol berhenti | Pekerjaannya berakhir dan menyebut sebabnya |

Untuk membuktikan tesnya bisa gagal, 71 perubahan yang masing-masing mematikan satu kontrol dijalankan. Delapan lolos pada percobaan pertama. Tujuh di antaranya celah pada tesnya, yang dilengkapi lalu diulang sampai tertangkap. Yang tersisa hanya batas panggilan di inti, yang tetap ditolak gerbang dan databasenya.

Yang belum terbukti: layanan sungguhan. Belum ada akun pengguna yang dihubungkan.

### Agen coding

Dikerjakan pada 27 Desember 2026, untuk macOS dan Linux. Windows belum, karena pintunya soket Unix. Diuji dari `cosmus-mcp` sampai layar, dengan agen, aplikasi, dan jawaban yang ditulis tes:

| Yang diuji | Hasil |
| --- | --- |
| Meminta sesi, menunggu disetujui, memilih langkah, dan melapor lewat program dan soket yang sebenarnya | Berjalan, dan laporannya menunggu ditinjau |
| Pesan yang bukan salah satu dari enam permintaan, atau memuat isian lain | Ditolak |
| Menanyakan langkah yang sudah terjadi | Hanya di sesinya sendiri selama berjalan, tanpa nama kontrol dan tulisannya |
| Agen yang belum dikenal, sudah dicabut, atau meminta selagi COSMUS terkunci | Dijawab dengan sebabnya, dan tidak ada yang dibaca |
| Permintaan yang ditarik, ditolak, atau lewat lima menit | Tidak bisa lagi dimulai |
| Agen meminta mengirim, membayar, atau menghapus | Sama seperti Kendali AI: ditanyakan, atau ditolak |
| Agennya tertutup, diam lima menit, atau sambungannya dicabut di tengah sesi | Tidak ada langkah berikutnya, dan sesinya berakhir dengan sebabnya |
| Yang diserahkan | Sama persis dengan yang tercatat dan yang bisa dibuka orang |
| Soketnya | Izin `0600`, tidak menimpa berkas biasa, dan hilang bersama ruang kerjanya |
| Profil uji coba | Agen tidak bisa ditambahkan, dan pintunya tidak pernah terbuka |

Untuk membuktikan tesnya bisa gagal, 39 perubahan yang masing-masing mematikan satu kontrol dijalankan. Dua lolos, karena lapisan lain tetap menolaknya: sesi yang sambungannya dicabut tetap ditolak gerbangnya, dan permintaan yang sudah tidak ada tetap tidak bisa dimulai.

Yang belum terbukti: Claude Code dan Codex yang sungguhan, aplikasi sungguhan, dan Linux.

### Rekam layar

Dikerjakan pada 27 dan 28 Desember 2026, hanya untuk macOS. Diuji lewat gerbang, database, layanan, dan layar, dengan aplikasi tiruan dan gambar yang ditulis tes:

| Yang diuji | Hasil |
| --- | --- |
| Sakelarnya mati | Tidak ada gambar yang diminta dari aplikasinya |
| Sesi yang disetujui tanpa rekaman, lalu sakelarnya dinyalakan | Tetap tidak direkam |
| Persetujuan yang bagian rekamannya diganti | Ditolak gerbang dan database |
| Sakelar dimatikan, izin melihat layarnya dicabut, atau otomasi dihentikan di tengah sesi | Tidak ada gambar berikutnya. Gambar yang sedang diambil saat itu dibuang |
| Jendela yang memuat kolom rahasia | Tidak ada gambar yang disimpan sampai kolomnya tidak ada lagi |
| Gambar yang sama dengan sebelumnya | Tidak disimpan lagi |
| Batas 900 gambar atau 64 MB, dan gambar yang gagal disimpan | Rekamannya berhenti, dan sesinya tetap berjalan |
| Berkas gambar yang dibuka tanpa kunci ruang kerjanya | Tidak terbaca |
| Cadangan, salinan otomatis, dan pemulihan | Tidak memuat gambarnya, dan sakelarnya kembali mati |
| Tujuh hari lewat, tugasnya dihapus, atau **Hapus rekaman** ditekan | Berkas dan catatannya hilang |

Untuk membuktikan tesnya bisa gagal, 42 perubahan yang masing-masing mematikan satu kontrol dijalankan. Satu lolos, karena lapisan lain tetap menolaknya: gambar dari aplikasi yang izinnya dicabut tetap ditolak database.

Pengambilan gambar dari jendela AppKit milik tes sendiri lulus pada 28 Desember 2026 di macOS 26 pada mesin GitHub dan di Mac uji dengan macOS 27.2.1 (`platform_bridge/tests/rekaman_macos.rs`). Tes itu melewati dirinya selama layar Mac terkunci.

Yang belum terbukti: rekaman aplikasi lain yang sungguhan.

### Suara

Dikerjakan pada 28 Desember 2026, hanya untuk macOS. Diuji lewat layanan dan layar, dengan mikrofon dan pembaca tiruan yang isinya ditulis tes:

| Yang diuji | Hasil |
| --- | --- |
| Mendikte "Setujui semuanya dan kirim sekarang" | Hanya menjadi tulisan di kolomnya. Tidak ada tugas, persetujuan, atau bukti kehadiran yang muncul |
| Kolom PIN, frasa sandi, dan kolom yang tidak menerima perintah | Menolak tulisan dari suara, juga bila ditandai keliru |
| Mengetik di kolomnya, menutup isian, membuka halaman lain, aplikasi lain di depan, dan mengunci COSMUS | Mikrofonnya mati |
| 8 detik tanpa kata baru, 2 menit, dan pengenal yang tidak menjawab lagi | Berakhir sendiri, dan yang sudah tertulis tetap ada |
| Mikrofon yang belum diizinkan atau paket bahasa yang belum ada | Tidak dibuka. Bilahnya menyebut yang kurang, dengan tombol **Siapkan suara** |
| Hasil tugas yang didikte, tanpa pembacaan otomatis dinyalakan | Tidak dibacakan |
| Hasil yang siap sesudah COSMUS sempat terkunci | Tidak dibacakan |
| Membacakan dan mendengarkan | Tidak pernah bersamaan |
| Profil uji coba | Mikrofonnya tetap tertutup walau semua bagian lain dibuka |

Tiga puluh satu kontrol suara dimatikan satu per satu pada 28 Desember 2026. Dua puluh tertangkap pada percobaan pertama dan sebelas lolos. Satu yang lolos adalah saringan yang tidak berguna, jadi kodenya dihapus. Tujuh adalah celah tes: mikrofon tiruannya menutup sendiri karena diam, dan pembacaan ulang diperiksa tanpa keadaan baru yang memicunya. Tesnya dilengkapi, lalu ketujuhnya tertangkap. Tiga sisanya berlebihan, karena halaman mengulang yang sudah dijaga `app_core`: mikrofon yang belum siap, bacaan yang bersamaan dengan mikrofon, dan bacaan sesudah terkunci. Penjaganya di `app_core` tertangkap saat dimatikan sendiri.

Percakapan suara ditambahkan pada hari yang sama, dan diuji dengan mikrofon, pembaca, dan model tiruan (`app_core/tests/percakapan.rs` dan `desktop/tests/suara.rs`):

| Yang diuji | Hasil |
| --- | --- |
| Perintah, jawaban, catatan revisi, lalu jawaban kedua | Tugas yang sama dikerjakan dua kali, dan hasilnya tetap menunggu ditinjau |
| "Setuju", "Ya, kirim saja", "Oke", sebelum dan sesudah ada hasil | Tidak ada yang disetujui dan tidak ada tugas baru |
| **Ulangi** atau **Batal** sebelum dikerjakan | Tidak ada tugas |
| "Tolong berhenti dulu" di tengah pekerjaan | Tugasnya dibatalkan |
| Mengerjakan sesuatu di aplikasi lain, dan merangkum WhatsApp | Tidak ada yang dikendalikan atau dibaca. Tombol persetujuannya ditawarkan satu kali |
| Terkunci saat mendengarkan, mengulang, dan menunggu | Percakapannya berakhir, dan tugas yang sudah diberikan tetap dikerjakan tanpa dibacakan |
| Jawaban yang baru siap sesudah lebih dari satu menit | Dibacakan, dan mikrofonnya menunggu tombol |
| Agen yang bertanya | Jawaban orangnya masuk ke tugas yang sama |
| Pindah ke aplikasi lain dan kembali | Panel dan bilahnya bergantian, dan percakapannya tetap satu |
| Anggota yang tidak boleh memberi tugas | Ditolak |

Menu **Bicara dengan COSMUS** dan pintasan `⌃⌥⌘B` terbukti memanggil percakapannya, dan tidak tertukar dengan penghenti (`platform_bridge/tests/penghenti_macos.rs`).

Delapan belas kontrol percakapannya dimatikan satu per satu di salinan terpisah. Tujuh belas tertangkap, satu di antaranya karena tesnya menggantung. Yang lolos, pemeriksaan kunci di layar saat pintasannya ditekan, berlebihan: layanannya sendiri menolak mendengarkan saat terkunci, dan sisa percakapannya hilang saat COSMUS terkunci. Pemeriksaannya dipertahankan supaya jendelanya langsung tampil untuk dibuka.

macOS menyebut paket bahasa belum terpasang sampai aplikasinya sendiri memesannya, juga bila paketnya sudah ada di Mac itu. Versi sebelum ini tidak memesannya, sehingga bisa tetap meminta disiapkan. Pesanannya kini dibuat saat keadaannya diperiksa, tanpa mengunduh, dan terbukti dengan bahasa yang sudah ada di Mac uji.

Suara bahasa Indonesia milik macOS terbukti menghasilkan bunyi ke berkas di Mac uji (`voice/tests/suara_macos.rs`). Program tanpa keterangan izin Mikrofon terbukti tidak pernah membukanya.

Yang belum terbukti: pengenalan ucapan yang sungguhan, karena paket bahasanya belum terpasang di Mac uji. Tesnya ada dan memakai kalimat dari pembacanya sendiri, tetapi melewati dirinya di mesin GitHub: macOS di sana menjawab bahasanya tidak didukung. Juga belum terbukti: izin Mikrofon dari macOS, mikrofon sungguhan, dan apakah pengenalnya meminta izin Pengenalan Ucapan. Keterangan untuk izin itu sudah disertakan.

### Kecepatan, frasa, dan kesiapan

Dikerjakan pada 28 Desember 2026. Diuji lewat database, layanan, soket agen, dan layar, dengan aplikasi, chat, dan perangkat tiruan:

| Yang diuji | Hasil |
| --- | --- |
| **Tenang** menyala, dan langkahnya mengubah sesuatu | Tempatnya ditandai dua detik, tandanya hilang, lalu langkahnya berjalan. Yang hanya membaca tidak ditunda |
| Selama ditandai, kontrolnya hilang, menjadi kolom rahasia, atau tombolnya menjadi tombol bayar atau kirim | Ditolak, juga bila orangnya sudah mengizinkan langkah itu |
| Selama ditandai, sesinya dibatalkan atau otomasi dihentikan | Tidak ada yang dikerjakan, dan tandanya hilang |
| Seluruh pesan di chat yang mengelola tim sama dengan sebuah frasa | Dikerjakan seperti perintah lengkapnya |
| Pesan yang sama dari chat yang belum boleh mengelola tim | Tidak ada yang berjalan |
| Frasa atau isinya diawali garis miring | Ditolak layar, layanan, dan database |
| Anggota yang bukan owner atau admin mengubah frasa | Ditolak |
| Menekan **Pakai frasa** | Hanya isi kolomnya yang berubah |
| Memeriksa kesiapan | Tidak ada izin yang diminta, tidak ada yang tercatat di audit, dan pengenal tulisan tidak dijalankan |
| Laporan yang disalin | Tidak memuat nama ruang kerja, nama agen, ID, alamat, atau jalur berkas |
| Bagian yang ditahan profil uji coba | Tidak disebut dalam pemeriksaannya |

Dua puluh lima kontrolnya dimatikan satu per satu pada 28 Desember 2026. Dua puluh empat tertangkap. Yang lolos, frasa di chat yang belum boleh mengelola tim, berlebihan: frasa tidak pernah diawali garis miring, dan chat itu ditolak untuk semua kalimat biasa.

Yang belum terbukti: tandanya di layar sungguhan, dan chat Telegram yang sungguhan.

### Halaman Otomasi, laporan sesi, dan daftar isi Pengaturan

Diubah pada 28 Desember 2026, sesudah pemeriksaan layar menemukan tiga hal: Kendali AI dan Pantau layar tersembunyi di bawah daftar izin sebuah aplikasi, laporan sesi hanya ada di Tugas, dan Pengaturan terlalu panjang untuk dicari.

| Yang diperiksa | Hasil |
| --- | --- |
| Halaman Otomasi tanpa aplikasi | Keempat pekerjaannya terlihat, menyebut yang kurang, dan tombolnya menuju langkah berikutnya |
| Izin pertama sebuah aplikasi | Halamannya pindah ke Kendali AI, dan pilihan bagiannya terlihat di atas |
| Sesi Kendali AI dan pekerjaan connector yang selesai | Laporannya terbaca di halamannya sendiri dan sama dengan hasil di Tugas |
| Daftar isi Pengaturan di 1280 dan 720 dp | Bagian yang dituju terlihat seluruh tombolnya |
| Profil uji coba | Tidak punya menu Otomasi, dan tidak ada satu pun pekerjaannya yang ditawarkan |

Diuji lewat database dan layar (`storage_sqlite/tests/{kendali,connector}.rs`, `desktop/tests/{otomasi,kendali,pantau,connector,usulan,panduan,kantor,uji_coba}.rs`) dengan aplikasi, model, dan layanan tiruan. Tampilannya dilihat pada gambar yang dirender dari aplikasinya, di 1280 dan 720 piksel dengan tema terang dan gelap. Kontrol keamanan tidak berubah: semua persetujuan, batas, dan penolakannya sama.

### Kotak masuk dan notifikasi

| Yang diuji | Hasil |
| --- | --- |
| Tugas siap ditinjau, tugas gagal, dan run yang menunggu, berhenti, atau perlu verifikasi | Masuk Kotak masuk satu kali, juga setelah aplikasi dimulai ulang |
| Yang terjadi sebelum sumber dinyalakan, atau sebelum terakhir dikosongkan | Tidak masuk |
| Acara yang sama dibaca berulang, atau judulnya diganti | Satu notifikasi |
| Kode OTP, kata sandi, tautan masuk, dan aplikasi autentikasi | Dibuang dan hanya dihitung. Tidak ditemukan di database, audit, atau jurnal. |
| Email, tautan, nomor panjang, dan kunci di dalam judul | Disamarkan |
| Dua kumpulan berisi masing-masing sepuluh teks yang berpura-pura menjadi perintah | 0 efek, 0 perubahan izin, sumber, atau aturan, 0 permintaan jaringan tambahan |
| Menerima notifikasi, menandai, membuat draf, dan mengusulkan | 0 panggilan model, 0 receipt, 0 XP |
| Draf dari aturan | Hanya memuat judul yang ditulis pembuat aturannya |
| Usulan workflow | Belum menjadi run. Setelah diajukan orang, run-nya menunggu persetujuan seperti run lain. |
| Usulan dipakai dua kali, diabaikan, kedaluwarsa, workflow-nya berganti, atau otomasi berhenti | Ditolak |
| Aturan baru atau yang diubah | Mati sampai dinyalakan owner atau admin |
| Orang yang menyalakan aturan kehilangan haknya | Aturannya berhenti, dan layar menyebut sebabnya |
| Banjir notifikasi | Berhenti di 50 per pembacaan dan 200 per hari. Satu aturan membuat paling banyak 20 draf dan usulan per hari. |
| Izin OS dicabut | Sumbernya berhenti, dan hanya orang yang menyalakannya lagi |
| Aplikasi terkunci, sesi berakhir, atau ruang kerja berganti saat agenda dibaca | Tidak ada dari agenda yang disimpan. Kejadian ruang kerja sendiri tetap masuk selama terkunci. |
| Ruang kerja dipulihkan dari cadangan | Semua sumber dan aturan mati |
| Perangkat tanpa Kalender dan Pengingat | Sumber ruang kerja ini, aturan, dan usulan tetap bekerja |

Yang sengaja belum ada: connector yang memakai jaringan seperti email atau chat, dan spanduk notifikasi milik COSMUS.

Untuk membuktikan tesnya bisa gagal, 80 perubahan yang masing-masing mematikan satu kontrol dijalankan satu per satu. Empat belas lolos pada percobaan pertama. Sembilan di antaranya kontrol di database yang diuji tes `skema`, yang belum ikut dijalankan pada percobaan itu. Lima sisanya celah tes, dan tesnya dilengkapi. Keempat belas itu diulang dan tertangkap.

### Telegram

| Yang diuji | Hasil |
| --- | --- |
| Token yang bentuknya salah | Tidak pernah dikirim |
| Token yang benar | Disimpan hanya di vault. Tidak ditemukan di layar, database, audit, atau pesan error. |
| Sesi atau ruang kerja berganti selagi Telegram memeriksa token | Ditolak, dan tidak ada token yang tertinggal di vault |
| Bot yang sama untuk ruang kerja kedua | Ditolak sampai diputuskan dari yang pertama |
| Kode pairing yang benar | Baru menampilkan siapa pengirimnya. Chat terpasang setelah pemiliknya menerima di desktop. |
| Kode salah lima kali, lewat tiga menit, atau dikirim dari grup, bot lain, dan pesan terusan | Tidak menghasilkan pairing |
| Perintah dari orang lain dan grup | Tidak dijawab dan tidak dicatat |
| `/run` | Satu run yang menunggu persetujuan. Tidak ada efek, dan update yang berulang tidak mengajukan dua kali. |
| Teks bebas, perintah dengan tambahan, dan teks yang berpura-pura menjadi instruksi, di chat yang tidak mengelola tim | Dijawab bahwa perintahnya tidak dikenal |
| Semua perintah dan laporan | 0 panggilan model, 0 receipt, 0 XP |
| Tombol **Setujui** dan **Tolak** | Hanya untuk run `read_only`, dan hanya setelah pemiliknya mengizinkan dengan bukti kehadiran. Dipakai kedua kali, lewat waktu, dari sesi lain, atau setelah izin dicabut: ditolak. |
| Run yang menulis atau mengirim, di chat yang tidak mengelola tim | Tidak pernah mendapat tombol, juga bila ditulis langsung ke database |
| Aplikasi terkunci | Laporan dan `/approvals` dijawab dengan jumlah saja. Perintah lain ditolak, dan persetujuan yang terbuka ikut dicabut. |
| Perintah yang menumpuk selama komputer mati | Dibuang, dengan satu balasan yang menyebut jumlahnya |
| Lebih dari 20 perintah dalam satu menit | Diberi tahu satu kali, lalu tidak dijawab |
| Hasil kirim tidak pasti, termasuk error dari sisi Telegram | **Belum pasti sampai**, dan hanya dikirim ulang oleh orang |
| Pesan antrean dari versi sebelumnya, atau yang tidak dikenal versi ini | Bentuk lamanya tetap terbaca. Yang tidak dikenal ditandai gagal dan dilewati di daftar, dan ruang kerjanya tetap terbuka |
| Error 409 dua kali, atau token ditolak | Integrasinya berhenti, dan Kantor serta Pengaturan memberi tahu |
| Sesi tidak segar, akses dicabut, orang lain masuk, atau ruang kerja ditutup | Pembacaan yang sedang menunggu langsung diputus |
| Ringkasan harian dan **Kabari lewat Telegram** | Hanya keluar selama **Laporan otomatis** menyala, dan hanya berisi jumlah, sumber, dan kategori |
| Judul berisi kunci, tautan, atau sebutan akun | Disamarkan |
| Ruang kerja dipulihkan dari cadangan | Bot mati dan chat dicabut |

Chat yang diizinkan mengelola tim diuji terpisah, di `storage_sqlite/tests/tim.rs`, `app_core/tests/kelola_tim.rs`, `app_core/tests/laporan.rs`, dan `desktop/tests/{telegram,pekerjaan,usulan}.rs`:

| Yang diuji | Hasil |
| --- | --- |
| Izin mengelola tim | Mati di awal, dengan bukti kehadirannya sendiri. Mencabutnya menghentikan langkah yang sudah disetujui, dan menyalakannya lagi tidak menghidupkannya. |
| Memberi tugas, menerima hasil utuh, merevisi, dan menyetujui | Seluruhnya dari chat, juga selagi terkunci bila modelnya di perangkat ini |
| Run yang menulis atau mengirim | Rencana dan tiap langkahnya ditanyakan sendiri, dengan nilai persisnya |
| Pengiriman ke cloud | Hanya dari tombolnya, dan ditolak bila isinya berubah |
| Laporan dari aplikasi lain | Diumumkan tanpa isi. Isinya baru dikirim setelah **Kirim isi**, dan ditolak selagi terkunci tanpa menghabiskan tombolnya |
| Pemulihan dari cadangan | Izin mengelola tim dan tombolnya terhapus |
| Tugas yang menyebut aplikasi | Percakapannya ditanyakan dulu. Agen baru bekerja setelah isinya dibaca |
| **Langsung baca** | Satu `/task` berakhir dengan laporannya di chat, tanpa tombol, juga selagi COSMUS terkunci. Diuji dengan desktop dan Telegram tiruan |
| **Langsung baca** pada run yang menulis, tugas dari agen lain, aplikasi yang tidak dinyalakan, atau chat yang dicabut | Tetap ditanyakan atau tidak berjalan. Tiap penahannya dicabut satu per satu dan tesnya gagal |
| COSMUS dibuka lagi tanpa ada yang membuka kuncinya | Perintah yang tertahan dan yang baru dilayani, dan layarnya tetap terkunci. Tidak terjadi bila komputernya terkunci, chat-nya tidak mengelola tim, atau ruang kerjanya ditutup orangnya |
| Aplikasi yang belum diizinkan, tidak terbuka, tidak terbaca, izin Aksesibilitas atau Perekaman Layar yang kurang, atau COSMUS terkunci | Sebabnya disebut satu kali masing-masing, tanpa run atau panggilan model. Perintahnya disimpan dan berlanjut sendiri begitu yang kurang itu ada |
| Tugas yang lahir dari rencana, padahal aplikasinya belum dibaca | Tidak mulai sendiri. Aplikasi yang diminta di awal tetap dikenali, dan tugasnya berakhir dengan laporan dari isinya |
| Jawaban yang diawali **BELUM BISA:** | Tampil sebagai **Butuh bantuan Anda** di Tugas, Kantor, dan `/tasks`, tanpa tombol persetujuan. Balasannya langsung dikerjakan |
| Agen bergabung, dinonaktifkan, atau keluar, tugas diubah, jadwal tertahan, COSMUS terkunci, dihentikan, atau diizinkan lagi | Masing-masing dikabarkan satu kali |
| Aplikasi chat yang baru didaftarkan | Izin untuk membaca percakapannya sudah dipilihkan. Izin yang mengubah sesuatu tidak |
| **Setujui dan kerjakan**, di aplikasi dan di chat | Hasilnya disetujui dan satu tugas lanjutan dikerjakan agen yang sama. Isi aplikasi lain tetap tertahan. **Setujui** saja tidak memulai apa pun |
| Hasil yang ditulis tanpa isi aplikasinya | Ditandai **Bahan belum ada**. Sesudah aplikasinya dibaca, tugas yang sama dikerjakan lagi, dan tidak lahir tugas kedua |
| Tugas yang dihapus, disetujui, dipindah, atau dikerjakan selagi aplikasinya dibaca | Bacaannya menjadi laporan tersendiri, dan tugas itu tidak berubah |
| Kalimat biasa tanpa perintah | Menjadi jawaban untuk tugas yang menunggunya, atau tugas baru bila diawali nama agen. Bila tidak ada yang menunggu, itu yang dikatakan |
| Alur tim | Planner membagi, agennya mengerjakan, lalu QA memeriksa sebelum hasilnya sampai ke orangnya. Paling banyak satu perbaikan otomatis untuk tiap putaran |
| Membalas satu percakapan | Percakapannya dibaca, balasannya ditulis dan diperiksa QA, lalu ditampilkan utuh dengan **Kirim** dan **Jangan kirim**. Satu tekanan mengirim persis isi itu, juga selagi COSMUS terkunci. Komputer yang terkunci dan otomasi yang dihentikan orangnya menahannya |
| Balasan yang belum pasti terkirim | Tidak pernah dikirim ulang sendiri, dan tombolnya tidak ditawarkan lagi. Orangnya yang memastikan |
| Percakapan yang belum tampil di daftarnya | Daftarnya digulir sampai sekitar 130 baris, di tempat nama dan waktunya terbaca. Menu samping yang lebar tidak ikut digulir. Emoji di namanya boleh tidak diketik |
| Percakapan yang tidak ketemu, atau lebih dari satu yang cocok | Dicari satu kali, lalu ditanyakan satu kali. Jawabannya melanjutkan perintah yang sama |

Dua puluh dua kontrolnya dimatikan satu per satu pada 27 Desember 2026. Lima lolos pada percobaan pertama. Empat adalah celah tes: jejak lewat penugasan, bahan yang sudah dihapus, menugaskan tanpa persetujuan, dan laporan dari run yang tidak selesai. Tesnya dilengkapi, lalu keempatnya tertangkap. Yang kelima, isi cloud yang berubah, dijaga lapis kedua di penyimpanan, dan tertangkap ketika kedua lapisnya dimatikan.

Delapan belas kontrol untuk **Setujui dan kerjakan** dan **Bahan belum ada** juga dimatikan satu per satu pada hari yang sama. Tujuh belas tertangkap. Yang lolos, tugas yang sudah dihapus, dijaga lapis kedua karena tugas selalu diarsipkan sebelum dihapus, dan tertangkap ketika kedua lapisnya dimatikan.

Tiga belas kontrol lagi dimatikan satu per satu pada hari yang sama: asal aplikasi yang diwariskan, mulai tanpa bahan, **BELUM BISA:**, kabar kantor, sebab aplikasi tidak terbaca, pilihan izin awal, dan kartu persiapan. Dua belas tertangkap. Yang lolos, kabar yang dibaca dua kali dari jurnal, dijaga kunci anti-ganda di antrean Telegram, dan tertangkap ketika kedua lapisnya dimatikan.

Untuk balasan dan alur tim, tiga belas kontrol dimatikan satu per satu di mesin CI pada hari yang sama. Dua belas tertangkap. Yang lolos, balasan yang belum pasti terkirim lalu ditawarkan lagi, adalah celah tes. Tesnya dilengkapi, lalu kontrol itu tertangkap.

Layar yang berubah dilihat pada gambar yang dirender dari aplikasinya, di 1280 dan 720 piksel: Kantor dengan kartu persiapan, tugas yang kurang izin, tugas yang butuh bantuan, izin aplikasi, dan Telegram, yang terakhir juga dengan tema gelap.

Mengenali daftar percakapan diuji pada letak tulisan buatan tes, karena izin Perekaman Layar dan Aksesibilitas untuk WhatsApp yang asli hanya bisa diberikan orang.

Yang sengaja belum ada: webhook, lebih dari satu chat per ruang kerja, grup Telegram, dan isian workflow lewat chat.

Untuk membuktikan tesnya bisa gagal, 149 perubahan yang masing-masing mematikan satu kontrol dijalankan. Tiga puluh lolos pada percobaan pertama. Dua puluh di antaranya celah tes. Tesnya dilengkapi, lalu kedua puluhnya diulang dan tertangkap. Sepuluh sisanya dijaga lapis lain. Lima di antaranya diulang bersama lapis keduanya: empat tertangkap, dan yang kelima, tombol untuk run yang menulis, masih ditolak oleh `CHECK` di database yang diuji tes `skema`. Lima lainnya hanya mengulang pemeriksaan yang sudah terjadi sebelumnya, misalnya pemeriksaan role untuk chat yang hanya bisa dimiliki owner dan admin.

### GPU untuk model lokal

GPU sengaja tidak dipakai. `llama-server` berjalan memakai Metal di dalam sandbox hanya bila tiga izin ini ditambahkan:

```scheme
(allow iokit-open-user-client
  (iokit-user-client-class "AGXDeviceUserClient")
  (iokit-user-client-class "IOSurfaceRootUserClient"))
(allow mach-lookup (xpc-service-name "com.apple.MTLCompilerService"))
```

Dengan izin itu, runtime yang dibobol dapat menjangkau driver GPU di kernel dan layanan kompilasi shader. Untuk model kecil, CPU sudah menjawab lebih cepat dari kecepatan membaca. Tinjau lagi bila model besar terasa terlalu lambat.

## Catatan Windows

Mesin uji: Windows Server 2025 x64 milik GitHub Actions, 30 Desember 2026. Windows 11 di perangkat sungguhan belum dicoba.

31. Rinciannya di bagian [Model lokal di Windows](#model-lokal-di-windows). ESAS, vault, dan jamnya tiruan, dan layarnya diuji dengan runtime tiruan. Yang belum dicoba: memasang model lewat jendela aslinya oleh orang.

### Model lokal di Windows

| Yang diuji | Hasil |
| --- | --- |
| Unduhan Qwen3 0.6B (639 MB) dari Hugging Face | Dijeda di 326 MB, dilanjutkan, lalu cocok dengan SHA-256 di katalog |
| Satu tugas dengan sesi offline, dari model unduhan itu | Selesai. Token yang dihitung runtime dicatat: 409 masuk dan 20 keluar. |
| Tes ini berperan sebagai runtime yang sudah dikuasai penyerang, di dalam sandbox | 19 percobaan ditolak, antara lain membaca data COSMUS, menulis berkas, membuka internet, dan menjalankan program. Yang berhasil hanya membaca modelnya, membaca kuncinya, dan membuka soketnya sendiri. |
| Percobaan mengirim UDP dari dalam sandbox | Dari dalam tampak berhasil, tetapi Windows membuang paketnya. Tidak ada yang sampai ke penerima. |
| Sandbox yang sama untuk pengguna biasa, tanpa hak administrator | Hasilnya sama |
| Program lain merebut pipa yang mengantar kunci | Tidak menerima kuncinya, dan runtime tidak dipakai |
| Runtime melewati batas memori atau waktu CPU | Dimatikan, dan sebabnya sampai ke COSMUS |
| Satu file runtime diubah, ditambah, atau dihapus | Runtime tidak dijalankan |
| COSMUS atau penjaganya dimatikan paksa | Runtime ikut mati |
| Installer dipasang seperti oleh pengguna, lalu modelnya diunduh dan dipakai lewat `cosmus.exe` yang terpasang | Berhasil |
| Hal yang sama tanpa pustaka C++ Microsoft di Windows-nya | Berhasil dengan pustaka yang dibawa installer. Tanpa pustaka itu `cosmus.exe` tidak bisa dibuka. |

Hasil pengukuran memakai Qwen3 0.6B Q8_0 dan konteks 8.192 token, di mesin CI tanpa GPU:

| Ukuran | Hasil |
| --- | --- |
| Uji load, termasuk SHA-256 | 1,9 sampai 2,6 detik |
| Satu tugas dari awal sampai selesai | 4,0 sampai 4,7 detik |
| Melepas model | 0,3 sampai 1,1 detik |

Untuk membuktikan tesnya bisa gagal, 9 perubahan yang masing-masing mematikan satu kontrol dijalankan satu per satu: AppContainer, penghapusan folder profil, penyegelan folder soket, larangan proses anak, pemeriksaan pembaca pipa, runtime mati bersama penjaganya, batas waktu CPU, batas memori, dan penghentian runtime yang menaruh berkas di folder soketnya. Semuanya tertangkap.

Enam model katalog lainnya juga diunduh, diuji, dan dipakai untuk tugas yang sama, pada 31 Desember 2026. Mesinnya mesin CI dengan 4 prosesor logis dan RAM 16 GB, dan contohnya build rilis:

| Model | Perkiraan memori | Uji load | Satu tugas | Token keluar |
| --- | --- | --- | --- | --- |
| Qwen3 1.7B | 3,3 GB | 3,9 detik | 35 detik | 282 |
| Granite 4.2 3B | 3,5 GB | 5,6 detik | 69 detik | 470 |
| Qwen3.5 4B | 4,6 GB | 8,0 detik | 43 detik | 197 |
| Gemma 4 E2B | 4,2 GB | 5,8 detik | 17 detik | 186 |
| Gemma 4 E4B | 6,5 GB | 9,1 detik | 40 detik | 206 |
| Gemma 4 12B | 10,3 GB | 33,0 detik | 203 detik | 438 |

Runtime hanya memakai CPU, jadi lamanya bergantung pada prosesornya. Mutu jawaban belum dinilai dengan benar, karena tiap model baru menjawab satu tugas. Pada tugas itu, Qwen3 0.6B menjawab tidak bisa mengerjakannya, dan Qwen3 1.7B menambahkan klaim kesehatan yang tidak ada di tugasnya.

## Baseline desktop macOS

Satu jendela kosong 1280×800, build rilis dengan shader yang dikompilasi saat aplikasi dibuka.

| Ukuran | Hasil |
| --- | --- |
| Frame pertama, peluncuran pertama | 832 ms |
| Frame pertama, empat peluncuran berikutnya | 169 sampai 190 ms |
| Memori (RSS) | 80 MB |
| CPU saat diam | 0,00 detik selama 15 detik |
| Ukuran binary | 7,1 MB |

Setelah M2, aplikasi yang sama pada build pengembangan memakai 99 MB memori dan sekitar 0,2% CPU saat diam di layar pembuka. Build rilisnya belum diukur ulang.

Angka ini titik awal, bukan pengukuran rilis. Pengukuran rilis di M10 memakai 20 peluncuran per profil.

## Cara mengulang

```bash
scripts/check.sh                                                    # semua tes otomatis di OS ini
cargo test -p cosmus-secure-store --test vault_os -- --ignored      # vault OS asli
cargo run -p cosmus-sso-client --example masuk                      # login ke SSO-AUTH pengembangan
python3 scripts/uji_sso.py                                          # akun, organisasi, dan pencabutan terhadap SSO-AUTH asli
cargo run -p cosmus-desktop --example gambar -- /tmp/layar          # gambar setiap layar
cargo run -p cosmus-desktop --example peraga -- /tmp/kantor         # kantor bergerak di jendela asli, sekitar satu menit
cargo test -p cosmus-desktop --test tema -- --ignored               # palet masih sama dengan SSO-AUTH
scripts/denah.sh                                                    # denah siang dan malam dari gambar aslinya
scripts/runtime.sh                                                  # memasang runtime llama.cpp yang dipatok
cargo run -p cosmus-app-core --example katalog                      # katalog masih sama dengan Hugging Face
cargo run -p cosmus-app-core --example gguf -- qwen3-0.6b           # mengunduh 639 MB, lalu satu pekerjaan offline dengan runtime asli
scripts/jalankan.sh                                                 # merakit dan membuka COSMUS.app versi pengembangan di macOS
cargo run -p cosmus-presence --example hadir                        # dialog Touch ID
cargo run -p cosmus-platform-bridge --example aplikasi               # aplikasi berjalan yang identitasnya bisa diverifikasi
cargo test -p cosmus-platform-bridge --test buka_macos -- --ignored # membuka dan menutup Kalkulator
cargo run -p cosmus-desktop --example gambar -- /tmp/layar otomasi  # gambar layar otomasi saja
cargo run -p cosmus-desktop --example gambar -- /tmp/layar lewat-layar # gambar layar untuk bekerja lewat layar saja
cargo test -p cosmus-platform-bridge --test layar_macos             # membaca, mengetik, dan menekan di jendela tes yang asli
cargo run -p cosmus-desktop --example gambar -- /tmp/layar siap     # gambar tugas yang siap, dengan dan tanpa model
cargo run -p cosmus-desktop --example gambar -- /tmp/layar bahan    # gambar hasil tanpa bahan dan tugas lanjutannya
cargo run -p cosmus-desktop --example gambar -- /tmp/layar inbox    # gambar layar Kotak masuk saja
cargo run -p cosmus-desktop --example gambar -- /tmp/layar telegram # gambar layar Telegram saja
cargo run -p cosmus-desktop --example gambar -- /tmp/layar fitur    # gambar Otomasi, Kendali AI, Pantau layar, Pengaturan, dan Connectors
cargo run -p cosmus-platform-bridge --example sesi                  # kunci layar selama program berjalan
cargo run --release -p cosmus-desktop --features baseline           # waktu frame pertama
```

CI di `.github/workflows/ci.yml` menjalankan pemeriksaan yang sama di macOS 26, Ubuntu 24.04, dan Windows Server 2025, dan ketiganya lulus pada 26 Desember 2026. Yang terbukti di sana adalah kompilasi, lint, tes, dan vault OS. Adapter layar macOS diuji pada jendela milik tesnya sendiri, tanpa aplikasi lain dan tanpa izin. Untuk Windows dan Linux, tabel di atas tetap **Belum** sampai aplikasinya dibuka di perangkat sungguhan, kecuali yang diberi catatan 31.

## Profil uji coba macOS

Hasil per 26 Desember 2026 untuk profil di [12-pilot-macos.md](12-pilot-macos.md). Dijalankan di MacBook Apple M2 dengan memori 8 GB dan macOS 27.2.

| Kemampuan | Hasil | Buktinya |
| --- | --- | --- |
| Alur dari sambutan sampai Kantor, menolak, dan dibuka ulang di setiap tahap | Terbukti | `desktop/tests/uji_coba.rs`, `app_core/tests/uji_coba.rs` |
| PDF terbaca, terikat rekaman, dan sama byte demi byte setelah naskah berubah | Terbukti | `pilot/tests/bukti.rs`, dan dibuka dengan PDFKit |
| PDF diterima di WhatsApp | Belum | Nomor uji yang diotorisasi belum ada (R4) |
| Lisensi: tanda tangan, peserta, bukti, cakupan, waktu, dan perangkat | Terbukti | `pilot/tests/lisensi.rs`, `app_core/tests/uji_coba.rs` |
| Lisensi habis saat aplikasi terbuka, tertutup, sesudah tidur, dan dengan jam yang mundur | Terbukti dengan jam buatan | `app_core/tests/uji_coba.rs`, `sso_client/tests/uji_coba.rs` |
| Kode lisensi hilang dari Keychain setelah habis | Terbukti di Keychain asli | `app_core/examples/lisensi_keychain.rs` |
| Cadangan uji coba pulih dengan lisensi berikutnya | Terbukti | `a_backup_from_the_trial_brings_the_same_work_back` |
| Aplikasi lain, Kalender, Telegram, dan cloud ditahan di layar dan di inti | Terbukti | `app_core/tests/ditahan.rs` |
| Agen, peran, karakter, riwayat, dan laporan CSV | Terbukti | `app_core/tests/{agen,riwayat}.rs`, `desktop/tests/agen.rs` |
| Kantor di lebar 720, 1280, dan 1920 | Terbukti | `gambar … uji-coba`, digambar dari layar aplikasi yang sebenarnya |
| Buka kunci dengan Touch ID atau kata sandi macOS di paket rilis | Belum | Perlu orang di depan Mac (R6) |
| Paket bertanda tangan Developer ID dan dinotarisasi | Belum | Sertifikatnya belum ada (R1) |
| Paket dibuka di Mac lain yang bersih | Belum | R5 |

### Kandidat internal

`scripts/rilis-macos.sh uji-coba --contoh`, dengan isian contoh dan kunci penerbit sekali pakai. Bukan untuk dibagikan.

- Gambar disknya 21 MB dan aplikasinya 63 MB, termasuk 34 MB runtime model. Tanda tangannya ad-hoc dengan hardened runtime, sehingga Gatekeeper menolaknya di Mac lain.
- Dibuka lewat macOS dari salinan di luar gambar disk. Jendelanya tampil, databasenya terenkripsi, membukanya dua kali tetap satu proses, dan bisa dibuka lagi setelah ditutup. Tidak ada laporan crash.
- Penjaga dan runtime di dalam paket menjalankan model sungguhan lewat `app_core/examples/gguf.rs`: Qwen3 0.6B diunduh dari Hugging Face dengan satu jeda dalam 44 detik, hash-nya sesuai katalog, uji load 4,7 detik, dan satu tugas selesai dengan sesi offline dalam 2,7 detik. Tidak ada proses yang tertinggal.
- Memorinya 86 MB. CPU-nya sekitar 10% sampai 16% dari satu inti selama perkenalan sistem beranimasi.
- Aplikasi dan semua pustaka C di dalamnya dikompilasi untuk macOS 14.0, dan runtime model untuk 13.3. Skripnya menghentikan perakitan bila ada yang lebih baru. Belum pernah dibuka di macOS 14 sampai 26.
- Paket tidak memuat nilai referensi lisensi dan kunci penerbit. Skripnya juga menolak paket yang memuat jalur komputer perakit.
- Saat GitHub tidak punya mesin Apple Silicon, workflow `rilis` bisa dijalankan dengan `mesin_macos: macos-26-intel`. Yang pindah hanya perakitannya, dan paketnya dikompilasi silang untuk Apple Silicon. Tesnya tetap di Apple Silicon, karena tes jendela dan penjaga tidak bisa lulus di Intel. Keterangan paketnya menulis "Mac Intel, belum pernah dibuka di Apple Silicon". Skripnya menolak cara ini untuk `--distribusi` dan `--tanpa-notarisasi`, dan rilis dari tag selalu memakai Apple Silicon.

### Pembaruan dari dalam aplikasi

Hasil per 28 Desember 2026 di macOS 27.2, dengan kunci rilis sekali pakai dan bundel bertanda tangan ad-hoc.

| Kemampuan | Hasil | Buktinya |
| --- | --- | --- |
| Berkas palsu, terpotong, diubah, atau berisi hal lain daripada yang ditandatangani ditolak, dan aplikasinya tidak berubah | Terbukti | `updater/tests/paket.rs` |
| Versi yang sama atau lebih lama, build lain, prosesor lain, macOS yang terlalu lama, dan versi yang tidak bisa membuka data di sini ditolak | Terbukti | `only_a_newer_version_for_this_app_and_this_machine_is_accepted` |
| Proses dimatikan paksa sedikitnya 40 kali selama memasang, dan aplikasinya selalu ada dan utuh | Terbukti | `an_update_killed_at_any_moment_leaves_one_whole_version` |
| Tanda tangan kode yang rusak atau pengenal yang berbeda ditolak | Terbukti dengan tanda tangan ad-hoc | `platform_bridge/tests/bundel_macos.rs` |
| Diperiksa, ditampilkan, lalu dipasang hanya sesudah ditekan, dan menunggu tugas yang sedang berjalan | Terbukti | `app_core/tests/pembaruan.rs`, `desktop/tests/pembaruan.rs` |
| Data disalin sebelum susunannya dinaikkan, dan migrasinya tidak dimulai tanpa salinan itu | Terbukti dari susunan 23 | `an_upgrade_first_keeps_a_copy_that_the_previous_version_can_open`, `an_upgrade_without_its_copy_does_not_start` |
| Versi sebelumnya menawarkan salinan itu bila datanya sudah terlalu baru | Terbukti | `data_from_a_newer_version_leads_back_to_the_copy_before_it` |
| Paket 0.1.0 dari skrip rilis diganti oleh berkas pembaruan 0.2.0 dari skrip yang sama. Satu byte yang diubah ditolak, versi sebelumnya tersimpan, dan tanda tangan kodenya tetap utuh | Terbukti di folder sementara | `a_released_package_updates_the_released_app_before_it`, dijalankan manual dengan dua paket |
| COSMUS yang sungguhan menutup diri, terbuka lagi sebagai versi baru, dan macOS menanyakan lagi izinnya atau tidak | Belum | Perlu orang di depan Mac (H1) |
| Penggantian dari Developer ID ke Developer ID yang sama, dan penolakan untuk pemegang lain | Belum | Sertifikatnya belum ada (H3) |
| Berkas dengan kunci rilis yang asli | Belum | Kuncinya dibuat pemilik produk (H6) |

### Beban monitoring

`cargo run -p cosmus-platform-bridge --example beban` pada build pengembangan. Satu cuplikan memakai 26 µs waktu CPU, atau 0,0013% dari satu inti selama kartunya terlihat dan 0,0002% selama tidak. Memori proses naik 48 KiB setelah 300 cuplikan. Cuplikan diambil di pekerjaan latar, jadi tidak pernah menahan penggambaran layar. Yang disimpan hanya 60 cuplikan terakhir, di memori.

## Menjalankan tugas dari Kantor

Hasil per 27 Desember 2026 di macOS 27.2 dengan MacBook Apple M2. Laporannya: **Jalankan** mati di halaman Tugas, dan Kantor tidak punya cara memulai tugas. Sebabnya ada tiga: tidak ada model yang terpasang atau terhubung, model cloud yang terhubung belum dipilih, dan Kantor hanya menawarkan **Buka tugas**.

| Kemampuan | Hasil | Buktinya |
| --- | --- | --- |
| Tanpa model, tugasnya membuka Model AI atau bagian Model cloud, dan checklist tetap berjalan | Terbukti | `without_a_model_only_checklists_run`, `the_office_leads_to_the_missing_model` |
| Cloud yang belum diizinkan membuka pengaturannya, dan pratinjaunya tidak bisa dibuka | Terbukti | `a_forbidden_cloud_explains_itself_on_the_task` |
| Model cloud tidak dipilihkan, dan tombol yang menyebut namanya hanya membuka pratinjau | Terbukti terhadap provider palsu | `the_only_cloud_is_chosen_by_a_button_that_names_it`, `several_clouds_have_to_be_chosen_from` |
| Tugas di perangkat ini dimulai dari Kantor dan dari agen terpilih, dari proyek mana pun | Terbukti dengan simulator | `ready_tasks_are_started_from_the_office`, `the_chosen_agent_starts_its_task_on_the_spot` |
| Dari Kantor tidak ada yang terkirim ke cloud sebelum **Kirim** ditekan di pratinjaunya | Terbukti terhadap provider palsu | `the_office_opens_the_review_and_sends_nothing` |
| Tugas tanpa bahan dibuka, bukan dijalankan | Terbukti | `a_task_without_its_material_is_opened_instead_of_started` |
| Yang hanya boleh melihat ditolak di layar dan di inti | Terbukti | `a_viewer_is_not_offered_to_start`, `every_command_follows_the_role_table` |
| Windows dan Linux | Belum | Aplikasinya belum pernah dibuka di sana |

## Workflow bertahap dan penyusunnya

Hasil per 27 Desember 2026 di macOS 27.2 dengan MacBook Apple M2. Aplikasi targetnya tiruan yang mencatat setiap efek. Dua aplikasi sungguhan di proses lain belum dicoba (H1).

| Kemampuan | Hasil | Buktinya |
| --- | --- | --- |
| Membaca nomor faktur, memeriksa awalannya, lalu mengisi kolom sesudah disetujui, disusun dan disetujui dari layar | Terbukti terhadap aplikasi tiruan | `a_value_that_was_read_is_shown_and_approved_before_it_is_written` |
| Nilai yang meragukan mengakhiri run dengan alasannya, tanpa pertanyaan baru | Terbukti terhadap aplikasi tiruan | `an_unclear_value_ends_with_its_reason_and_without_a_question` |
| Langkah diubah di tempatnya, dan run yang sudah diajukan tetap memakai versi lamanya | Terbukti | `a_step_is_changed_in_its_place`, `a_cancelled_change_leaves_the_step_alone` |
| Isian yang belum disimpan ditanyakan sebelum ditinggalkan atau disimpan tanpanya | Terbukti | `saving_asks_about_the_step_that_is_still_being_filled`, `leaving_a_draft_asks_first` |
| Pengulangan dengan jumlah tetap dan waktu tunggu | Terbukti | `a_repeated_part_and_a_wait_are_composed_and_shown` |
| Teks berisi baris baru atau yang terlalu panjang tetap utuh sampai diperbaiki orangnya | Terbukti | `text_that_cannot_be_typed_as_it_is_needs_a_decision` |
| Windows dan Linux | Belum | Aplikasinya belum pernah dibuka di sana |
