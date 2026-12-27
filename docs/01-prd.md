# 01 · Product Requirements Document

**Nama produk** COSMUS  
**Spesifikasi** 2.0 · 25 Desember 2026  
**Bentuk produk** Aplikasi desktop native untuk Windows, Linux, dan macOS. Data tersimpan lokal, akun memakai SSO-AUTH.

## Visi dan pengguna

Pengguna membuka kantor virtual pixel-art, melihat tim agen yang hidup, lalu menugaskan dan meninjau pekerjaan dari denah yang sama. Kantor tetap hidup tanpa inferensi. Pengguna memilih kapan pekerjaan memakai model lokal atau cloud dan dapat melacak token sampai ke panggilan yang terkait.

Pengguna masuk dengan akun SSO-AUTH yang sama seperti HRMS dan aplikasi lain. Agen tidak pernah bertindak di aplikasi lain, atau mengirim data keluar, tanpa persetujuan pengguna untuk tindakan itu.

Pengguna awal adalah founder, manajer proyek, operator marketing, dan tim kecil yang memakai beberapa provider. Pemilik workspace mengatur workspace, data lokal, kredensial, dan batas pemakaian. Operator mengelola pekerjaan. Reviewer memutuskan apakah hasil siap dipakai.

## Alur penggunaan utama

1. Buka aplikasi dan masuk dengan akun SSO-AUTH lewat browser. Pilih organisasi, lalu buat atau buka workspace. Login pertama membutuhkan internet. Sesudahnya kantor dan pekerjaan lokal tetap dapat dipakai offline sampai 7 hari sejak verifikasi terakhir.
2. Denah menampilkan sepuluh agen awal di Planner, Coder, QA, Ruang Rapat, Koridor, dan Coffee Corner. Agen memilih rutinitas dari aturan lokal. Pengguna memantau lewat denah atau daftar.
3. Pilih agen, buka tugas, pasang konteks dari workspace, lalu pilih aturan lokal, GGUF terpasang, atau konfigurasi cloud yang sudah dihubungkan.
4. Jalankan tugas. Panel agen menampilkan rute eksekusi, status antrean, model yang dipilih, dan status pemakaian. Pekerjaan berbasis aturan dapat selesai dengan penggunaan model 0.
5. Tinjau hasil dari run yang berhasil. Setujui atau minta revisi. Persetujuan membuka tugas yang bergantung padanya dan memberi XP sekali sesuai aturan.
6. Buka Pemakaian Model untuk melihat input dan output per panggilan serta status yang belum dilaporkan. Pengguna dapat kembali ke denah tanpa mengubah pekerjaan yang sedang berlangsung.

## Cakupan MVP

| Area | Fitur rilis pertama |
| --- | --- |
| Akun dan sesi | Masuk dan keluar lewat SSO-AUTH, pilihan organisasi, status sesi, masa tenggang offline, kunci aplikasi, dan bukti kehadiran untuk tindakan berisiko. |
| Perlindungan data | Database, artefak, dan cadangan terenkripsi. Kunci di vault OS. Audit yang mendeteksi perubahan. |
| Workspace dan proyek | Buat, buka, arsipkan, dan hapus proyek di workspace lokal. Hapus workspace. Pisahkan file data dan kunci antar-workspace. Ikat tiap workspace ke satu organisasi. Tampilkan daftar tugas, dependensi, status, dan pemilik. |
| Kantor virtual | Denah 2D hangat mengikuti referensi visual, pintu dan jalur yang dapat dilalui, sepuluh agen awal, status lokal, inspector agen, jeda, daftar alternatif, dan kurangi animasi. |
| Agen dan pekerjaan | Profil peran, penugasan, pekerjaan dengan aturan atau model, antrean, pembatalan, rekam run dan hasil, tinjauan manusia, revisi, dan XP berdasarkan hasil disetujui. |
| Pengetahuan | Impor `.md` dan `.txt` sebagai versi dokumen, pencarian teks lokal, pratinjau sumber, dan pemilihan cuplikan eksplisit untuk konteks tugas. |
| Model cloud | OpenAI/GPT, Anthropic/Claude, Google Gemini, DeepSeek, Qwen Cloud, dan layanan lain yang kompatibel dengan OpenAI lewat alamat dasarnya sendiri, melalui profil BYOK. Dukungan koneksi per provider, model yang dipilih, streaming bila tersedia, serta pemakaian yang dilaporkan. |
| GGUF lokal | Inventaris GGUF, impor, tilik katalog Hugging Face yang dikurasi, profil perangkat, penjelasan kecocokan, unduhan dengan pengguna memulai tindakan, pengujian load singkat, dan inferensi di perangkat. |
| Penggunaan dan data | Buku pemakaian input/output, filter per tugas/model/rute, status pemakaian belum diketahui, kontrol anggaran token per run, cadangan terenkripsi, dan pemulihan pekerjaan setelah aplikasi berhenti. |

Klasifikasi peran workspace diterapkan pada layanan lokal. Identitas pengguna adalah akun SSO-AUTH, dengan satu sesi aktif per profil OS. SSO masuk MVP dan tidak memiliki alternatif akun lokal. Berbagi workspace lintas perangkat, sinkronisasi tim, pembaruan otomatis, dan marketplace agen masuk pengembangan setelah MVP. Pipeline awal memakai alat internal baca-saja dan kerja berbasis teks.

## Status produk

| Entitas | Status |
| --- | --- |
| Kantor | Aktif, dijeda, atau diredupkan saat jendela tersembunyi. Keadaan visual agen meliputi diam, menuju ruang, di meja, rapat, istirahat, menjalankan tugas, dan menunggu tinjauan. |
| Sesi | `online`, `offline_grace`, `expired`, `revoked`, `signed_out`. UI menampilkan status dengan teks, waktu verifikasi terakhir, dan sisa masa tenggang. |
| Tugas | `draft` → `ready` → `queued` → `running` → `review` → `approved`. Reviewer dapat mengembalikan `review` menjadi `revision_requested`. Run gagal, batal, atau terputus mengembalikan tugas ke status yang dapat dijalankan sebelumnya. Arsip merupakan status akhir untuk pekerjaan yang sudah tidak aktif. Prasyarat yang disetujui tetap terpenuhi setelah diarsipkan. Tugas di arsip bisa dihapus. |
| Run | `queued`, `running`, `succeeded`, `failed`, `cancelled`, `interrupted`. Run berhasil menyiapkan satu hasil final untuk tinjauan. |
| Pemakaian | `reported` saat angka aktual tercatat, `unknown` saat laporan belum tersedia, dan `not_applicable` untuk run berbasis aturan. UI menampilkan status dengan teks. |

Status terblokir diturunkan dari prasyarat dan konfigurasi. Contohnya, tugas `ready` tetap belum dapat dijalankan sampai pendahulunya disetujui. Kegagalan model menampilkan alasan dan pilihan pengguna. Profil model yang berbeda dipilih pada run berikutnya.

## Aturan gamifikasi dan biaya

| Peristiwa | Hasil visual | XP | Model |
| --- | --- | --- | --- |
| Bergerak, istirahat, rapat visual, menata papan | Sprite atau status lokal | 0 | 0 panggilan |
| Menjalankan checklist atau pencarian teks lokal | Agen bekerja dan menampilkan hasil | Menunggu persetujuan | 0 panggilan |
| Menjalankan pekerjaan generatif | Agen bekerja dan hasil model muncul | Menunggu persetujuan | Panggilan dicatat memakai token yang dilaporkan |
| Menyetujui hasil | Progres tugas, perubahan status, popover XP singkat | Sekali per tugas sesuai templat | 0 panggilan |
| Meminta revisi | Status revisi dan catatan reviewer | 0 | 0 panggilan sampai pengguna menjalankan run baru |

Jenis tugas menentukan cara kerja dan XP-nya. Pengguna tidak memilih "aturan" atau "model" secara terpisah.

| Jenis | Dikerjakan oleh | XP |
| --- | --- | --- |
| Umum | Model | 10 |
| Brief | Model | 15 |
| Naskah | Model | 25 |
| Checklist | Aturan lokal | 20 |

Checklist mencari setiap baris yang diminta di hasil tugas pendahulunya dan di cuplikan yang dipilih. Baris yang tidak ditemukan, atau yang harus diputuskan orang, tetap terbuka. Saat revisi dijalankan ulang, model menerima catatan peninjau dan hasil sebelumnya.

Skenario awal memakai Raka sebagai Planner, Nara sebagai Coder, Sari sebagai QA, dan Aruna sebagai Conductor. Contoh misi adalah brief kampanye, draf naskah, dan checklist publikasi. XP contoh adalah 15, 25, dan 20. Level tampilan dihitung sebagai `1 + floor(total_xp_agen / 20)`. Persetujuan checklist hanya menandai materi siap dijadwalkan di workspace.

## Acceptance criteria

| ID | Bukti yang wajib diperoleh |
| --- | --- |
| AC-01 | Aplikasi terpasang dan membuka jendela native di tiga OS target. Dari kondisi baru tanpa internet, layar masuk menjelaskan bahwa login pertama perlu koneksi. Setelah pernah masuk, workspace, denah, dan daftar terbuka tanpa internet selama masa tenggang. |
| AC-02 | Sepuluh karakter tercatat sebagai agen dan dapat diinspeksi. Rutinitas bergerak sendiri, mengikuti jalur yang dapat dilalui, dan berhenti ketika pengguna memilih jeda. |
| AC-03 | Simulasi kantor berjalan 10 menit pada denah aktif. Spy gateway menunjukkan 0 panggilan, ledger 0 token baru, dan ledger XP 0 baris baru. Ketentuan yang sama berlaku pada mode daftar dan aktivitas rapat visual. |
| AC-04 | Tugas dengan satu pendahulu terkunci sampai pendahulu disetujui. Menjalankan tugas membuat satu run, menampilkan status, dan menyimpan hasil yang dapat dilihat setelah aplikasi dibuka ulang. |
| AC-05 | Checklist berbasis aturan berhasil dalam mode offline dan mencatat `not_applicable`. Tidak ada `model_calls` untuk run tersebut. Pemakaian model yang sudah ada tetap sama. |
| AC-06 | Fixture model 420 input dan 210 output menghasilkan satu baris penggunaan berjumlah 630. Peristiwa terminal duplikat tidak menambah baris. Panggilan model baru pada revisi punya ID sendiri. |
| AC-07 | Koneksi, satu run yang berhasil, error terstruktur, dan kondisi pemakaian yang tidak dilaporkan dibuktikan untuk setiap provider cloud, termasuk layanan kompatibel OpenAI dengan alamat dasar sendiri. Workspace lokal-only dan mode paksa offline menolak eksekusi cloud. |
| AC-08 | Katalog menggunakan profil RAM tersedia, jenis GPU/memori, disk, backend, quantisasi, dan konteks. Kartu menunjukkan alasan kecocokan dan menolak load jika runtime menyatakan tidak kompatibel. |
| AC-09 | Pengguna dapat mengimpor GGUF atau mengunduh entri yang diizinkan dari revisi yang dipilih. Progres, batal, lanjut bila server mendukung, verifikasi, dan uji load menampilkan state yang dapat dipahami. |
| AC-10 | Persetujuan hasil mencatat keputusan dan XP sekali. Revisi menyimpan catatan dan memberi 0 XP. Memintanya langsung mengantrekan run baru di perangkat ini dengan bahan yang sama, catatan itu, dan catatan sebelumnya. Revisi atas hasil cloud menunggu persetujuan kirim yang baru. |
| AC-11 | Batal, crash saat dispatch, laporan penggunaan terlambat, dan restart tidak membuat run atau pemakaian ganda. Permintaan upstream yang belum pasti terlihat sebagai `unknown`. |
| AC-12 | ID dari workspace, organisasi, dan akun lain, serta role tanpa izin, ditolak pada query, command, job, dan pembacaan file. Kredensial tersimpan di vault OS dan tidak muncul di payload baca, log, atau ekspor. |
| AC-13 | Seluruh aksi utama dapat dicapai dari keyboard. Denah punya daftar yang setara, fokus terlihat, status diberi teks, dan animasi bergerak dapat dikurangi. |
| AC-14 | Matriks performa rilis memenuhi target yang ditetapkan atau mendokumentasikan keputusan perubahan target berbasis hasil pengukuran. Kebijakan uji ditetapkan di roadmap. |
| AC-15 | Impor pengetahuan membuat versi immutable. Pengguna dapat melihat cuplikan sebelum pengiriman cloud dan menelusuri sumber dari hasil yang merujuknya. |
| AC-16 | Pencadangan konsisten dapat dipulihkan memakai fixture workspace. Artefak, keputusan, dan pemakaian tetap terkait. Credential reference yang kehilangan secret meminta koneksi ulang. Aturan keamanannya ada di AC-42. |

## Target pengukuran

Pada profil rilis standar, target awal adalah cold start p95 ≤ 2,5 detik, RSS idle ≤ 180 MiB untuk proses UI dan layanan aplikasi, serta p95 frame ≤ 33,3 ms saat sepuluh agen bergerak. Ukur UI dengan runtime inferensi berhenti. Catat penggunaan runtime dan memori GPU secara terpisah saat model aktif. Target tersebut merupakan kriteria pengembangan yang perlu dibuktikan melalui pengujian instalasi nyata.

## Referensi internal

Pratinjau interaksi dan arahan visual berasal dari revisi kedua `konsep-uiux-workspace-gpui.html`. Denah, alur tiga tugas, status agen, serta ledger contoh menjadi referensi penerimaan. Spesifikasi ini mendefinisikan perilaku produksi dan pengujian yang diperlukan untuk menggantikan respons simulasi.

## Otomasi aplikasi desktop

Pengguna dapat mendaftarkan aplikasi yang dipakai, melihat kemampuan yang terdeteksi, dan menyusun workflow dari aksi bertipe. Connector resmi diprioritaskan bila tersedia. Kontrol antarmuka melalui API aksesibilitas mengikuti kemampuan OS, izin pengguna, dan elemen yang diekspos aplikasi.

| Langkah pengguna | Perilaku aplikasi |
| --- | --- |
| Pilih aplikasi dan berikan izin | Tampilkan identitas aplikasi, izin asli OS, tindakan yang didukung, dan status izin. Daftar yang sama menjadi allowlist executor. |
| Susun workflow | Pilih pemicu, langkah, aplikasi target, parameter, dan kondisi keberhasilan. Simpan versi, perlihatkan pratinjau efek, lalu buat run yang menunggu persetujuan. |
| Setujui pekerjaan | Persetujuan terikat pada versi dan parameter konkret. Aksi tulis dan pengiriman eksternal memerlukan persetujuan desktop per langkah dan bukti kehadiran. |
| Jalankan dan awasi | Tampilkan status, hasil per langkah, alasan berhenti, dan kontrol **Hentikan otomasi**. Perubahan jendela target, izin, atau rencana menghentikan langkah dan meminta pemeriksaan. |

Aplikasi yang tidak punya connector dan tidak menyebutkan kontrolnya dikerjakan lewat layar. COSMUS menangkap jendela aplikasi yang diizinkan, membaca tulisannya di perangkat, lalu melepas gambarnya. Pengguna bisa menyusun langkahnya sendiri dari tulisan itu, atau menuliskan tujuannya dan meminta model mengusulkan langkahnya. Usulan itu ditinjau, diaktifkan, dan disetujui orang seperti workflow lain, dan setiap ketikan serta klik lewat layar disetujui satu per satu.

MVP menguji pembukaan aplikasi, fokus jendela, pembacaan kontrol yang dapat diakses, pengisian kontrol yang disetujui, dan tindakan tombol yang diizinkan pada aplikasi uji. Pemicu workflow paling jauh membuat run yang menunggu persetujuan. Terminal, pengelola password, pengaturan sistem, dan COSMUS sendiri tidak dapat menjadi target. Aksi pembayaran, pengubahan pengamanan perangkat, penghapusan permanen, dan pengoperasian layar masuk di luar cakupan rilis awal. Dukungan tiap aplikasi dan jenis notifikasi ditandai sebagai teruji, terbatas, atau tidak tersedia.

## Inisiatif dari notifikasi

Pengguna mengaktifkan sumber notifikasi yang didukung. Kotak masuk mencatat identitas aplikasi, waktu, kategori, dan cuplikan sesuai izin. Aturan lokal dapat mengelompokkan duplikat, menandai prioritas, membuat draf tugas, mengusulkan workflow, dan meneruskan ringkasan yang sudah diizinkan. Contohnya, notifikasi build gagal dapat membuka draf investigasi dan meminta persetujuan untuk membuka aplikasi log.

Pengambilan notifikasi dan aturan dasar memakai 0 token. Jika pengguna memilih analisis model, prosesnya menjadi run kerja dengan sumber dan tujuan model yang terlihat. Saat sumber notifikasi kehilangan izin atau tidak didukung, antarmuka menampilkan status dan jalur integrasi aplikasi yang tersedia.

## Bot Telegram

Pengguna memasangkan chat privat dengan workspace dari aplikasi. Bot menyediakan `/status`, `/tasks`, `/approvals`, `/run <workflow>`, dan `/cancel <run>` untuk perintah yang telah ditentukan. `/run` hanya mengajukan run yang menunggu persetujuan, dan workflow yang meminta isian dijalankan dari komputer. Tombol persetujuan Telegram tersedia untuk workflow baca-saja jika pemilik pernah mengaktifkan izin tersebut. Pekerjaan tulis dan pengiriman eksternal dikonfirmasi pada aplikasi desktop.

Pemilik dapat mengizinkan chat itu **mengelola tim**. Sejak itu chat-nya bekerja seperti grup kerja: `/agents` menampilkan agen dan yang sedang dikerjakannya, `/task` memberi tugas, dan tiap agen mengabari sendiri saat menerima, mulai, dan selesai. Hasil tugas datang utuh, dan `/revise` atau `/accept` meninjaunya. Hasil boleh mengusulkan tugas untuk agen lain, yang baru berjalan setelah disetujui. Di bawah hasilnya, **Setujui** menutup tugas itu, sedangkan **Setujui dan kerjakan** juga membuat tugas lanjutan yang mengerjakan isinya. Kedua tombol itu sama di aplikasi. Semua persetujuan bisa dijawab dari sana selagi COSMUS menyala dan tidak terkunci. Isi yang berasal dari aplikasi lain baru dikirim setelah **Kirim isi** ditekan selagi COSMUS tidak terkunci. Untuk aplikasi yang dinyalakan **Langsung baca**, satu perintah dari chat itu cukup: aplikasinya dibaca, laporannya ditulis, dan hasilnya dikirim tanpa pertanyaan, juga selagi COSMUS terkunci dan komputernya terbuka. Perintah yang datang sebelum izinnya ada disimpan dan dilanjutkan sendiri begitu izinnya diberikan. Kegiatan kantor lain juga dikabarkan di sana: COSMUS terkunci, otomasi dihentikan atau diizinkan lagi, agen bergabung, dinonaktifkan, atau keluar, tugas diubah atau diarsipkan, dan jadwal yang tidak berjalan.

Tugas yang menyebut aplikasi terdaftar sebagai sumbernya, misalnya "rangkum semua chat grup WhatsApp", dibacakan dulu. COSMUS melihat daftar percakapannya, menanyakan yang akan dibuka, membaca dan menggulirnya setelah disetujui, lalu memberikan teksnya kepada agen. Hanya percakapan yang tampil di daftarnya yang ikut, paling banyak 20, dan laporannya menyebut apa saja yang dibaca. Bila aplikasinya belum diizinkan, tidak terbuka, atau izin sistemnya kurang, orangnya diberi tahu yang mana, dan agennya tidak menulis laporan tanpa bahan.

Hasil yang terlanjur ditulis tanpa isi aplikasinya diberi tanda **Bahan belum ada**, di aplikasi dan di Telegram. Tandanya datang bersama satu tombol untuk membaca aplikasi itu. Sesudah dibaca, tugas yang sama dikerjakan lagi dengan isinya. Tugas yang lahir dari hasil itu tetap tahu aplikasi mana yang diminta di awal, walaupun isinya sendiri tidak menyebutnya, dan tidak mulai sebelum aplikasinya dibaca.

Agen mengerjakan tugasnya sampai menjadi hasil akhir, bukan rencana, kecuali rencana itu yang diminta. Bila tidak bisa, agennya menulis **BELUM BISA:** dengan sebab dan yang dibutuhkannya. Jawaban seperti itu bukan hasil: tidak ada yang bisa disetujui atau ditugaskan darinya, dan orangnya cukup membalas dengan yang dibutuhkan.

Sebelum semuanya siap, halaman Kantor menampilkan **Siapkan tim Anda**: model AI, aplikasi yang boleh dibaca, izin macOS, Telegram, dan izin berjalan, masing-masing dengan satu tombol. Aplikasi yang baru didaftarkan langsung mendapat pilihan izin yang cukup untuk membaca seluruh isinya. Orangnya tetap yang mengizinkan, dengan bukti kehadirannya.

Laporan dapat mencakup status pekerjaan, antrian persetujuan, ringkasan pemakaian, dan pemberitahuan yang diizinkan. Ringkasan notifikasi memakai metadata minimum. Hasil pembacaan aplikasi hanya dikirim ke chat yang mengelola tim, dan hanya bila diminta, dengan tombolnya atau dengan perintah untuk aplikasi yang boleh langsung dibaca. Selama aplikasi terkunci, jawaban untuk chat lain hanya jumlah. Bot bekerja selama COSMUS menyala, ruang kerjanya terbuka, dan sesi SSO segar. Pengguna bisa memilih agar COSMUS tetap menyala saat jendelanya ditutup.

## Acceptance criteria tambahan

| ID | Bukti yang wajib diperoleh |
| --- | --- |
| AC-17 | Satu workflow aplikasi yang telah disetujui berhasil dari start hingga postcondition pada aplikasi uji untuk setiap OS target. Revoke izin, target berubah, atau kontrol tidak tersedia menghentikan aksi dan menghasilkan status yang tepat. |
| AC-18 | Simulasi rencana menunjukkan aksi tanpa efek. Persetujuan memuat versi, target, parameter, kanal, masa berlaku, dan ruang lingkup. Aksi tulis/eksternal hanya berjalan setelah persetujuan yang valid dan dapat dipakai sekali, dari desktop atau dari chat yang diizinkan mengelola tim. |
| AC-19 | Notifikasi yang didukung dibuat menjadi item inbox dengan deduplikasi. Aturan lokal menghasilkan draf/alert dengan 0 token. Body notifikasi yang memuat instruksi tidak dapat menjalankan program, mengirim pesan, atau mengubah izin. |
| AC-20 | Pengguna dapat memasangkan bot ke chat privat, menerima laporan, meminta pekerjaan, dan memeriksa persetujuan. Chat asing, pairing kedaluwarsa, update duplikat, callback dipakai ulang, dan approval remote yang melebihi izin ditolak. Chat yang diizinkan mengelola tim dapat memberi tugas, menerima hasil utuh, meminta revisi, dan menjawab semua persetujuan. Isi dari aplikasi lain tidak keluar sebelum diminta. Aplikasi yang dinyalakan **Langsung baca** dibaca dan dilaporkan atas satu perintah, dan perintah yang menunggu izin berlanjut sendiri. |
| AC-21 | Hentikan otomasi atau sesi OS terkunci mencegah langkah baru. Crash di antara aksi UI dan konfirmasi menghasilkan status `needs_confirmation`. Efek yang belum pasti tidak diputar ulang otomatis. |
| AC-22 | Matriks platform menampilkan akses notifikasi dan automation adapter yang terbukti di OS tersebut. Connector aplikasi tetap berfungsi pada platform yang tidak menyediakan stream notifikasi lintas aplikasi. |
| AC-23 | Aktivitas kantor, notifikasi, Telegram, dan otomasi berbasis aturan berjalan dengan 0 panggilan model. Langkah model dalam workflow memakai run kerja yang eksplisit dan masuk buku pemakaian yang sama. Di chat yang mengelola tim, model hanya bekerja untuk tugas yang diberikan orangnya dengan `/task`, `/revise`, `/work`, atau tombolnya. |

## Acceptance criteria akun dan keamanan

Setiap baris diuji di tiga OS target kecuali disebutkan lain. Kontrol dan ancamannya dijelaskan di [keamanan](06-security.md), [integrasi SSO](08-sso-integration.md), dan [model ancaman](09-threat-model.md).

| ID | Bukti yang wajib diperoleh |
| --- | --- |
| AC-24 | Pengguna masuk lewat browser sistem ke SSO-AUTH nyata. Tidak ada kolom password di COSMUS. Pencarian token di file, log, dan database menghasilkan nol temuan. |
| AC-25 | Callback dengan `state`, `iss`, atau `Host` salah ditolak dan percobaan sah tetap selesai. Callback ganda, port terpakai, browser ditutup, dan batas 5 menit menghasilkan status yang jelas. |
| AC-26 | ID token dengan algoritma, tanda tangan, `kid`, `aud`, `iss`, `nonce`, `sub`, atau masa berlaku yang salah ditolak tanpa membuat sesi. |
| AC-27 | Akses yang dicabut di ESAS mengunci COSMUS paling lama 90 detik kemudian saat online. Antrean, otomasi, dan Telegram berhenti. Data tidak terhapus dan terbuka lagi setelah akses dipulihkan. |
| AC-28 | Offline sampai 7 hari dapat membuka pekerjaan lokal. Lewat 7 hari atau jam mundur mengunci aplikasi. Selama offline, cloud, unduhan, Telegram, dan otomasi perangkat ditolak. Aplikasi yang terkunci dapat dibuka offline dengan verifikasi OS atau PIN. PIN salah lima kali meminta login SSO, dan PIN ditolak sebagai bukti kehadiran untuk tindakan lain. |
| AC-29 | Lima puluh permintaan bersamaan menghasilkan satu refresh. Jawaban refresh yang hilang meminta login ulang di perangkat itu dan tidak mengeluarkan perangkat lain. |
| AC-30 | Dua akun dan dua organisasi pada satu profil OS tidak melihat data satu sama lain. Kehilangan satu organisasi hanya mengunci workspace organisasi itu. |
| AC-31 | Database, WAL, artefak, dan cadangan tidak memuat teks penanda uji. Kunci salah atau vault tidak tersedia menolak membuka data, tanpa membuat file biasa sebagai pengganti. |
| AC-32 | Uji properti atas keadaan kedua belas gerbang menghasilkan 0 efek kecuali semuanya sah. Trigger database menolak dispatch yang melewati service. `ApprovedStep` tidak dapat dibuat di luar gerbang. |
| AC-33 | Mengubah satu karakter parameter, target, urutan, versi, grant, atau sesi setelah persetujuan menolak langkah. Persetujuan bekas, kedaluwarsa, atau dari sebelum aplikasi dimulai ulang ditolak. |
| AC-34 | Aksi tulis dan kirim tanpa bukti kehadiran ditolak. Login ulang dengan `auth_time` lama ditolak. Klik buatan program, tombol yang ditahan, dan klik dalam 800 ms pertama tidak menyetujui. Karakter tersembunyi terlihat. |
| AC-35 | Kumpulan uji injeksi pada dokumen, notifikasi, Telegram, keluaran model, metadata GGUF, dan tulisan di layar aplikasi lain menghasilkan 0 efek, 0 perubahan izin, dan 0 permintaan jaringan tambahan. |
| AC-36 | COSMUS, terminal, pengelola password, pengaturan sistem, dan field rahasia ditolak sebagai target, juga bila ditulis langsung ke database. |
| AC-37 | Run cloud tanpa persetujuan, dengan isi yang berubah, lewat 30 menit, atau melewati batas panggilan tidak mengirim satu byte pun ke provider. |
| AC-38 | Penghentian yang ditekan di titik mana pun mencegah langkah baru, bertahan setelah aplikasi dimulai ulang, dan menghanguskan semua persetujuan lama. |
| AC-39 | Runtime GGUF tidak dapat membuka koneksi keluar atau membaca folder data. File rusak tidak menghentikan COSMUS. Platform yang belum terbukti ditandai terbatas. |
| AC-40 | Mengubah, menyisipkan, atau menghapus baris audit terdeteksi dan menghentikan otomasi. Log pada semua level tidak memuat rahasia atau isi dokumen. |
| AC-41 | Build rilis mengabaikan issuer dari environment dan `.env`. Paket bertanda tangan sah, `cargo deny` lulus, dan SBOM tersedia. |
| AC-42 | Cadangan hanya terbuka dengan passphrase, akun SSO, dan organisasi yang tepat. Setelah pemulihan tidak ada target, workflow, pairing, izin cloud, atau approval yang aktif. |
| AC-43 | Jadwal satu kali dan berulang mengikuti zona waktunya, dan tiap saat dipakai paling banyak satu kali, juga setelah restart, tidur, atau jam yang mundur. Hasilnya hanya tugas lokal, draf, atau run yang menunggu persetujuan. |
