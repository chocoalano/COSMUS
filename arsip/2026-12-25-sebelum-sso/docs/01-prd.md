# 01 · Product Requirements Document

**Nama kerja** Agent Office  
**Spesifikasi** 1.0 · 25 Desember 2026  
**Bentuk produk** Aplikasi desktop native, local-first, untuk Windows, Linux, dan macOS.

## Visi dan pengguna

Pengguna membuka kantor virtual pixel-art, melihat tim agen yang hidup, lalu menugaskan dan meninjau pekerjaan dari denah yang sama. Kantor tetap hidup tanpa inferensi. Pengguna memilih kapan pekerjaan memakai model lokal atau cloud dan dapat melacak token sampai ke panggilan yang terkait.

Pengguna awal adalah founder, manajer proyek, operator marketing, dan tim kecil yang memakai beberapa provider. Pemilik perangkat mengatur workspace, data lokal, kredensial, dan batas pemakaian. Operator mengelola pekerjaan. Reviewer memutuskan apakah hasil siap dipakai.

## Alur penggunaan utama

1. Buka aplikasi tanpa akun cloud dan buat atau buka workspace lokal.
2. Denah menampilkan sepuluh agen awal di Planner, Coder, QA, Ruang Rapat, Koridor, dan Coffee Corner. Agen memilih rutinitas dari aturan lokal. Pengguna memantau lewat denah atau daftar.
3. Pilih agen, buka tugas, pasang konteks dari workspace, lalu pilih aturan lokal, GGUF terpasang, atau konfigurasi cloud yang sudah dihubungkan.
4. Jalankan tugas. Panel agen menampilkan rute eksekusi, status antrean, model yang dipilih, dan status pemakaian. Pekerjaan berbasis aturan dapat selesai dengan penggunaan model 0.
5. Tinjau hasil dari run yang berhasil. Setujui atau minta revisi. Persetujuan membuka tugas yang bergantung padanya dan memberi XP sekali sesuai aturan.
6. Buka Pemakaian Model untuk melihat input dan output per panggilan serta status yang belum dilaporkan. Pengguna dapat kembali ke denah tanpa mengubah pekerjaan yang sedang berlangsung.

## Cakupan MVP

| Area | Fitur rilis pertama |
| --- | --- |
| Workspace dan proyek | Buat, buka, dan arsipkan proyek di workspace lokal. Pisahkan file data antar-workspace. Tampilkan daftar tugas, dependensi, status, dan pemilik. |
| Kantor virtual | Denah 2D hangat mengikuti referensi visual, pintu dan jalur yang dapat dilalui, sepuluh agen awal, status lokal, inspector agen, jeda, daftar alternatif, dan kurangi animasi. |
| Agen dan pekerjaan | Profil peran, penugasan, pekerjaan dengan aturan atau model, antrean, pembatalan, rekam run dan hasil, tinjauan manusia, revisi, dan XP berdasarkan hasil disetujui. |
| Pengetahuan | Impor `.md` dan `.txt` sebagai versi dokumen, pencarian teks lokal, pratinjau sumber, dan pemilihan cuplikan eksplisit untuk konteks tugas. |
| Model cloud | OpenAI/GPT, Anthropic/Claude, Google Gemini, DeepSeek, dan Qwen Cloud melalui profil BYOK. Dukungan koneksi per provider, model yang dipilih, streaming bila tersedia, serta pemakaian yang dilaporkan. |
| GGUF lokal | Inventaris GGUF, impor, tilik katalog Hugging Face yang dikurasi, profil perangkat, penjelasan kecocokan, unduhan dengan pengguna memulai tindakan, pengujian load singkat, dan inferensi di perangkat. |
| Penggunaan dan data | Buku pemakaian input/output, filter per tugas/model/rute, status pemakaian belum diketahui, kontrol anggaran token per run, cadangan data, dan pemulihan pekerjaan setelah aplikasi berhenti. |

Klasifikasi peran workspace diterapkan pada layanan lokal. Rilis pertama memiliki satu identitas pengguna interaktif per profil OS. Berbagi workspace lintas perangkat, identitas jaringan, SSO, marketplace agen, dan sinkronisasi tim masuk pengembangan setelah MVP. Pipeline awal memakai alat internal baca-saja dan kerja berbasis teks.

## Status produk

| Entitas | Status |
| --- | --- |
| Kantor | Aktif, dijeda, atau diredupkan saat jendela tersembunyi. Keadaan visual agen meliputi diam, menuju ruang, di meja, rapat, istirahat, menjalankan tugas, dan menunggu tinjauan. |
| Tugas | `draft` → `ready` → `queued` → `running` → `review` → `approved`. Reviewer dapat mengembalikan `review` menjadi `revision_requested`. Run gagal, batal, atau terputus mengembalikan tugas ke status yang dapat dijalankan sebelumnya. Arsip merupakan status akhir untuk pekerjaan yang sudah tidak aktif. |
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

Skenario awal memakai Raka sebagai Planner, Nara sebagai Coder, Sari sebagai QA, dan Aruna sebagai Conductor. Contoh misi adalah brief kampanye, draf naskah, dan checklist publikasi. XP contoh adalah 15, 25, dan 20. Level tampilan dihitung sebagai `1 + floor(total_xp_agen / 20)`. Persetujuan checklist hanya menandai materi siap dijadwalkan di workspace.

## Acceptance criteria

| ID | Bukti yang wajib diperoleh |
| --- | --- |
| AC-01 | Aplikasi terpasang, membuka jendela native dan workspace dari kondisi baru tanpa internet di tiga OS target. Mode denah dan daftar tetap dapat dibuka. |
| AC-02 | Sepuluh karakter tercatat sebagai agen dan dapat diinspeksi. Rutinitas bergerak sendiri, mengikuti jalur yang dapat dilalui, dan berhenti ketika pengguna memilih jeda. |
| AC-03 | Simulasi kantor berjalan 10 menit pada denah aktif. Spy gateway menunjukkan 0 panggilan, ledger 0 token baru, dan ledger XP 0 baris baru. Ketentuan yang sama berlaku pada mode daftar dan aktivitas rapat visual. |
| AC-04 | Tugas dengan satu pendahulu terkunci sampai pendahulu disetujui. Menjalankan tugas membuat satu run, menampilkan status, dan menyimpan hasil yang dapat dilihat setelah aplikasi dibuka ulang. |
| AC-05 | Checklist berbasis aturan berhasil dalam mode offline dan mencatat `not_applicable`. Tidak ada `model_calls` untuk run tersebut. Pemakaian model yang sudah ada tetap sama. |
| AC-06 | Fixture model 420 input dan 210 output menghasilkan satu baris penggunaan berjumlah 630. Peristiwa terminal duplikat tidak menambah baris. Panggilan model baru pada revisi punya ID sendiri. |
| AC-07 | Koneksi, satu run yang berhasil, error terstruktur, dan kondisi pemakaian yang tidak dilaporkan dibuktikan untuk setiap provider cloud. Workspace lokal-only dan mode paksa offline menolak eksekusi cloud. |
| AC-08 | Katalog menggunakan profil RAM tersedia, jenis GPU/memori, disk, backend, quantisasi, dan konteks. Kartu menunjukkan alasan kecocokan dan menolak load jika runtime menyatakan tidak kompatibel. |
| AC-09 | Pengguna dapat mengimpor GGUF atau mengunduh entri yang diizinkan dari revisi yang dipilih. Progres, batal, lanjut bila server mendukung, verifikasi, dan uji load menampilkan state yang dapat dipahami. |
| AC-10 | Persetujuan hasil mencatat keputusan dan XP sekali. Revisi menyimpan catatan, memberi 0 XP, dan kembali ke antrean hanya setelah pengguna memulai run baru. |
| AC-11 | Batal, crash saat dispatch, laporan penggunaan terlambat, dan restart tidak membuat run atau pemakaian ganda. Permintaan upstream yang belum pasti terlihat sebagai `unknown`. |
| AC-12 | ID dari workspace lain dan role tanpa izin ditolak pada query, command, job, dan pembacaan file. Kredensial tersimpan di vault OS dan tidak muncul di payload baca, log, atau ekspor. |
| AC-13 | Seluruh aksi utama dapat dicapai dari keyboard. Denah punya daftar yang setara, fokus terlihat, status diberi teks, dan animasi bergerak dapat dikurangi. |
| AC-14 | Matriks performa rilis memenuhi target yang ditetapkan atau mendokumentasikan keputusan perubahan target berbasis hasil pengukuran. Kebijakan uji ditetapkan di roadmap. |
| AC-15 | Impor pengetahuan membuat versi immutable. Pengguna dapat melihat cuplikan sebelum pengiriman cloud dan menelusuri sumber dari hasil yang merujuknya. |
| AC-16 | Pencadangan konsisten dapat dipulihkan memakai fixture workspace. Artefak, keputusan, dan pemakaian tetap terkait. Credential reference yang kehilangan secret meminta koneksi ulang. |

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
| Setujui pekerjaan | Persetujuan terikat pada versi dan parameter konkret. Aksi tulis dan pengiriman eksternal memerlukan persetujuan lokal per langkah. |
| Jalankan dan awasi | Tampilkan status, hasil per langkah, alasan berhenti, dan kontrol **Hentikan otomasi**. Perubahan jendela target, izin, atau rencana menghentikan langkah dan meminta pemeriksaan. |

MVP menguji pembukaan aplikasi, fokus jendela, pembacaan kontrol yang dapat diakses, pengisian kontrol yang disetujui, dan tindakan tombol yang diizinkan pada aplikasi uji. Aksi pembayaran, pengubahan pengamanan perangkat, penghapusan permanen, dan pengoperasian layar masuk di luar cakupan rilis awal. Dukungan tiap aplikasi dan jenis notifikasi ditandai sebagai teruji, terbatas, atau tidak tersedia.

## Inisiatif dari notifikasi

Pengguna mengaktifkan sumber notifikasi yang didukung. Kotak masuk mencatat identitas aplikasi, waktu, kategori, dan cuplikan sesuai izin. Aturan lokal dapat mengelompokkan duplikat, menandai prioritas, membuat draf tugas, mengusulkan workflow, dan meneruskan ringkasan yang sudah diizinkan. Contohnya, notifikasi build gagal dapat membuka draf investigasi dan meminta persetujuan untuk membuka aplikasi log.

Pengambilan notifikasi dan aturan dasar memakai 0 token. Jika pengguna memilih analisis model, prosesnya menjadi run kerja dengan sumber dan tujuan model yang terlihat. Saat sumber notifikasi kehilangan izin atau tidak didukung, antarmuka menampilkan status dan jalur integrasi aplikasi yang tersedia.

## Bot Telegram

Pengguna memasangkan chat privat dengan workspace dari aplikasi. Bot menyediakan `/status`, `/tasks`, `/approvals`, `/run <workflow>`, dan `/cancel <run>` untuk perintah yang telah ditentukan. Permintaan `/run` membuat draf run yang mengikuti aturan persetujuan. Tombol persetujuan Telegram tersedia untuk workflow baca-saja jika pemilik pernah mengaktifkan izin tersebut. Pekerjaan tulis dan pengiriman eksternal dikonfirmasi pada aplikasi desktop.

Laporan dapat mencakup status pekerjaan, antrian persetujuan, ringkasan pemakaian, dan pemberitahuan yang diizinkan. Ringkasan notifikasi memakai metadata minimum. Bot bekerja selama proses desktop dapat menerima update, dengan opsi berjalan di tray yang dipilih pengguna.

## Acceptance criteria tambahan

| ID | Bukti yang wajib diperoleh |
| --- | --- |
| AC-17 | Satu workflow aplikasi yang telah disetujui berhasil dari start hingga postcondition pada aplikasi uji untuk setiap OS target. Revoke izin, target berubah, atau kontrol tidak tersedia menghentikan aksi dan menghasilkan status yang tepat. |
| AC-18 | Simulasi rencana menunjukkan aksi tanpa efek. Persetujuan memuat versi, target, parameter, kanal, masa berlaku, dan ruang lingkup. Aksi tulis/eksternal hanya berjalan setelah persetujuan lokal yang valid dan dapat dipakai sekali. |
| AC-19 | Notifikasi yang didukung dibuat menjadi item inbox dengan deduplikasi. Aturan lokal menghasilkan draf/alert dengan 0 token. Body notifikasi yang memuat instruksi tidak dapat menjalankan program, mengirim pesan, atau mengubah izin. |
| AC-20 | Pengguna dapat memasangkan bot ke chat privat, menerima laporan, meminta pekerjaan, dan memeriksa persetujuan. Chat asing, pairing kedaluwarsa, update duplikat, callback dipakai ulang, dan approval remote yang melebihi izin ditolak. |
| AC-21 | Hentikan otomasi atau sesi OS terkunci mencegah langkah baru. Crash di antara aksi UI dan konfirmasi menghasilkan status `needs_confirmation`. Efek yang belum pasti tidak diputar ulang otomatis. |
| AC-22 | Matriks platform menampilkan akses notifikasi dan automation adapter yang terbukti di OS tersebut. Connector aplikasi tetap berfungsi pada platform yang tidak menyediakan stream notifikasi lintas aplikasi. |
| AC-23 | Aktivitas kantor, notifikasi, Telegram, dan otomasi berbasis aturan berjalan dengan 0 panggilan model. Langkah model dalam workflow memakai run kerja yang eksplisit dan masuk buku pemakaian yang sama. |
