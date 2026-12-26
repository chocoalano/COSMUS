# 06 · Keamanan dan kontrol

## Identitas dan batas kepercayaan

Rilis awal memakai identitas pengguna OS yang sedang membuka aplikasi. Pada onboarding, aplikasi mengikat identitas stabil dari adapter OS pada principal lokal dan membuat membership owner. Setiap command mendapatkan konteks principal, workspace, role, kanal, dan request ID dari composition root. Credential vault mendukung akun OS tersebut. Kunci sesi saat OS mengunci perangkat dan periksa ulang identitas sesi untuk aksi perangkat.

Isolasi workspace memakai file database berbeda, pemisahan direktori artefak, serta otorisasi tiap akses. Administrator perangkat atau proses lain dengan hak akses setara pada profil OS berada di luar batas proteksi aplikasi. Pemisahan manusia yang membutuhkan kerahasiaan antar pengguna lokal menggunakan akun OS yang berbeda. Membership aplikasi mengatur hak operasi di dalam Agent Office.

## Role dan penegakan hak

| Kemampuan | Owner | Admin | Operator | Reviewer | Viewer |
| --- | --- | --- | --- | --- | --- |
| Baca data workspace sesuai scope | Ya | Ya | Ya | Ya | Ya |
| Buat/edit proyek dan tugas, mulai/batal run yang diizinkan | Ya | Ya | Ya | — | — |
| Putuskan review hasil kerja | Ya | Ya | — | Ya | — |
| Atur koneksi model, workflow, target aplikasi, sumber notifikasi, Telegram | Ya | Ya | — | — | — |
| Buat permintaan workflow perangkat | Ya | Ya | Ya | — | — |
| Beri/tolak approval perangkat yang memenuhi policy | Ya | Ya | — | Ya | — |
| Ubah membership dan pulihkan workspace | Ya | — | — | — | — |
| Hentikan otomasi pada sesi OS sendiri | Ya | Ya | Ya | Ya | Ya |

Pembacaan konfigurasi, audit, prompt, notifikasi, dan konteks memakai scope yang sama serta redaksi menurut kemampuan. `owner` terakhir harus tetap aktif. Adapter database dan worker memeriksa workspace aktif dan authority saat tindakan dipanggil, termasuk pada job yang sudah mengantre. Role di fixture integrasi dapat beragam. Rilis awal menyediakan satu principal interaktif per profil OS dan permintaan Telegram bertindak atas principal yang sudah dibuktikan pairing.

Lakukan deny-by-default untuk aksi di luar kapabilitas dan validasi kepemilikan pada setiap query, command, stream, serta operasi file. Route registry hanya mengarah ke database yang akan diperiksa. [OWASP Authorization Cheat Sheet](https://cheatsheetseries.owasp.org/cheatsheets/Authorization_Cheat_Sheet.html)

## Isolasi data dan input

- Tentukan path workspace dari UUID registry, validasi `workspace_meta`, periksa membership, lalu bind repo pada konteks tersebut. Tolak path absolute dari payload, symlink/reparse point yang keluar dari root, dan handle yang berasal dari workspace lain.
- Pastikan rujukan proyek, tugas, hasil, dan versi dokumen lolos FK dan pemeriksaan service. Log dan event menyimpan ID yang diperlukan untuk audit. Penyimpanan file model boleh berbagi cache per profil OS karena tidak memuat prompt dan data workspace.
- Validasi UUID, enum, format grapheme judul, panjang string, JSON schema, limit halaman, dependensi DAG, ukuran transfer, ekstensi dan magic bytes. Impor awal menerima file teks UTF-8 hingga 5 MiB. Batas satu cuplikan 8.000 Unicode scalar dan maksimal delapan rujukan per run, tunduk pada batas token model. Judul maksimal 160 Unicode scalar. Teks tugas maksimal 16.000 Unicode scalar.
- Gunakan SQL parameterized. Perlakukan markdown, teks provider, dokumen, notifikasi, nilai kontrol aplikasi, dan pesan Telegram sebagai data yang tidak dipercaya. Render teks atau markdown dengan sanitasi, tangani link sebagai aksi eksplisit, dan gunakan skema keluaran bertipe. Isi masukan tidak berhak memberi izin atau mengubah tujuan aksi. [OWASP Prompt Injection Prevention](https://cheatsheetseries.owasp.org/cheatsheets/LLM_Prompt_Injection_Prevention_Cheat_Sheet.html)
- Ekspor dan restore dikerjakan oleh role yang tepat. Validasi manifest, ukuran, relasi, scope workspace, dan digest sebelum aktivasi. Permission file lokal dibuat untuk pengguna OS. Pengaturan koneksi hasil restore meminta pengisian kembali bila vault reference tidak dapat dipakai.

## Kredensial, jaringan, dan runtime GGUF

- Simpan credential cloud, akses Hugging Face, token bot, dan secret hasil pairing yang memerlukan persistensi di Keychain Services, Windows Credential Manager, atau Linux Secret Service. SQLite menyimpan reference opaque dan status saja. Jika vault tidak tersedia, pertahankan fitur offline dan tampilkan status koneksi.
- Input secret berpindah dari dialog native ke vault dengan handle sementara, tertaut workspace, jenis kredensial, dan operasi. Redaksi pesan error, telemetry, kredensial Telegram dalam path URL, body prompt, notifikasi, serta header. Pencadangan biasa tidak mengekspor secret. Gunakan rotasi atau alur putus koneksi saat secret perlu diganti. [OWASP Secrets Management](https://cheatsheetseries.owasp.org/cheatsheets/Secrets_Management_Cheat_Sheet.html) · [Keyring dan vault native](https://docs.rs/keyring/4.2.0/keyring/v1/)
- Terapkan `local_only` sebagai default pengiriman konteks ke model. Pengguna yang mengaktifkan cloud melihat vendor, region jika ada, sumber yang ikut dikirim, dan batas run. Unduhan Hugging Face dan laporan Telegram memerlukan konfigurasi dan tindakan khusus dengan kelas data terpisah. `AO_FORCE_OFFLINE` menutup egress eksternal pada semua integrasi.
- Gunakan HTTPS dengan verifikasi sertifikat, domain yang ditetapkan pada adapter, redirect terbatas, dan timeout. Koneksi Hugging Face mengikuti host unduhan yang diizinkan. URL bebas, kredensial pada query string, dan resolusi ke tujuan internal dibatasi oleh kebijakan adapter. Beri keputusan eksplisit saat provider gagal sebelum ada perubahan route.
- Verifikasi runtime dari manifest distribusi. Jalankan sebagai proses pengguna biasa, bind ke loopback, dan buat kredensial acak per proses dengan generator OS. Sediakan kredensial lewat file yang dibatasi ke profil OS via opsi key-file. Ikat client ke proses yang dikelola dan verifikasi readiness serta autentikasi. Bersihkan file saat child berhenti. Abaikan argumen lingkungan yang tidak termasuk daftar yang dipakai.
- Batasi GGUF pada format yang diterima, verifikasi ukuran, header, arsitektur, hash jika tersedia, serta konsistensi shard. Unduhan berada di staging sampai lolos verifikasi. Jalankan inference lokal dalam proses terpisah dengan resource cap yang didukung platform. Publikasi runtime terverifikasi memerlukan pengujian ulang dengan file yang korup atau terpotong. [llama-server dan opsi autentikasi](https://github.com/ggml-org/llama.cpp/blob/b13706/tools/server/README.md) · [Hugging Face gated models](https://huggingface.co/docs/hub/en/models-gated)

## Workflow perangkat dan persetujuan

Teknologi kontrol perangkat berjalan di bawah akun lokal yang sudah memberi izin OS. Target berasal dari daftar aplikasi terdaftar. Aksi diwakili oleh enum dan parameter yang disahkan schema. Scope rilis awal mencakup pembukaan aplikasi, fokus, inspeksi kontrol, pengisian, dan invoke pada kontrol teruji. Aksi yang melibatkan perubahan hak, panel autentikasi, eksekusi kode bebas, atau operasi yang tidak dapat dibatalkan berada di luar cakupan executor.

| Kelas | Contoh | Persetujuan |
| --- | --- | --- |
| Rutinitas lokal | Triase, menyiapkan draf, menyusun preview, aktivitas agen | Aturan lokal yang diaktifkan pemilik. Aksi berhenti pada draf atau usulan. |
| `read_only` | Membaca status dari aplikasi yang sudah terbuka dan kontrol yang disetujui | Approval untuk snapshot run. Desktop sebagai default. Telegram hanya setelah owner mengizinkan pairing yang sesuai. |
| `ui_write` | Membuka atau fokus aplikasi, mengisi field yang diizinkan, atau menekan tombol mutatif | Approval desktop per langkah setelah melihat target dan parameter. |
| `external_send` | Tindakan kerja yang menerbitkan atau mengirim data ke sistem luar | Approval desktop per langkah dengan tujuan dan data yang akan dikirim. Laporan Telegram metadata adalah kebijakan relay terpisah yang diaktifkan pemilik. |

Satu approval terikat pada principal, workspace, run, versi workflow, stable app ID, elemen target, nilai yang teredaksi di UI sesuai kebutuhan, kelas tindakan, scope digest, waktu kedaluwarsa, dan kanal keputusan. Default masa berlaku lima menit. Approval plan yang memuat aksi tulis mengizinkan antrean, dengan keputusan lokal per langkah sebelum efek. Periksa ulang role, izin, versi, target, dan status sesi segera sebelum efek. Tandai konsumsi secara atomik. Persetujuan baru diperlukan ketika parameter, target, rencana, izin, atau cakupan berubah.

Pembatalan, fokus yang berpindah, izin dicabut, atau **Hentikan otomasi** menghentikan sebelum langkah berikutnya. Efek yang mungkin sudah terjadi dicatat sebagai `needs_confirmation`. Pembatalan tidak dianggap membalik efek program lain. Hentikan otomasi dapat digunakan dari semua role yang aktif pada sesi OS. Tombol ini mempertahankan perintah stop saat aplikasi beralih layar hingga pengguna melepaskannya secara lokal.

## Notifikasi dan Telegram

- Aktifkan sumber notifikasi berdasarkan persetujuan pengguna dan akses resmi yang tersedia. Ambil metadata minimum. Default penyimpanan menggunakan identitas aplikasi, kategori, waktu, dan ringkasan teredaksi. Data autentikasi serta sumber sensitif dapat dikecualikan; tanda izin hilang menghentikan capture.
- Rule notifikasi menggunakan kategori, sumber, waktu, dan kriteria yang dibatasi. Terapkan dedupe, cooldown, dan kuota agar pengulangan notifikasi tidak menimbulkan spam atau trigger melingkar. Aksi rule terbatas ke triase, draf, atau relay metadata yang diizinkan. Teks notifikasi tidak dapat menjadi tindakan.
- Pairing dimulai di desktop dengan challenge acak satu kali dan masa berlaku singkat. Default tiga menit dengan batas percobaan. Desktop memperlihatkan kandidat chat privat dan pengguna sebelum owner mengonfirmasi. Simpan bot account ID, `chat_id`, `from.id`, principal, workspace, dan grant secara terikat.
- Terima command yang terdaftar saja. Validasi bot, chat privat, sender, status pairing, role, action, scope, dan usia update pada setiap request. Kunci callback keputusan merupakan nilai opaque dengan TTL dan penggunaan tunggal. Batasi laju per pairing. Revocation menghentikan akses dan menutup grant yang belum dipakai.
- Telegram tidak memegang kunci provider, file lokal, atau teks notifikasi lengkap. Kirim status singkat dan metadata yang sudah disetujui pemilik. Mapper bot menerjemahkan permintaan ke layanan aplikasi dan status pending approval, dengan log berisi ID, jenis tindakan, dan hasil. Long polling memiliki egress HTTPS terkontrol dan tidak menyediakan port kontrol masuk. [Telegram Bot API](https://core.telegram.org/bots/api)

## Verifikasi sebelum rilis

| Fokus | Verifikasi defensif |
| --- | --- |
| Scope dan role | Uji akses lintas workspace, principal dicabut saat antre, role downgrade, perubahan target app, dan last-owner invariant. |
| Token dan otoritas | Uji status ambient tidak memanggil gateway, pekerjaan aturan lokal 0 token, provider usage hilang diketahui, dan duplikasi usage/review tidak memberi hitung atau XP tambahan. |
| Izin perangkat | Uji izin hilang, sesi OS terkunci, target window berubah, jendela modal keamanan, stop, dan crash setelah aksi tanpa receipt. |
| Notifikasi | Masukan berisi URL, instruksi, tautan palsu, duplikat, dan data sensitif tetap diperlakukan sebagai data. Periksa batas retensi dan redaksi. |
| Telegram | Uji pairing gagal, chat grup, sender salah, expiry, update duplikat, revoke, rate limit, dan permintaan approval yang melampaui scope. |
| Jaringan dan file | Uji paksa offline, redirect keluar domain, symlink, ukuran berlebihan, artefak model rusak, dan startup dengan vault tidak tersedia. |
