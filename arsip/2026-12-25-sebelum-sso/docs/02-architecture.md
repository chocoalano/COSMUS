# 02 · Arsitektur

Versi desain 1.0 · 25 Desember 2026. Dokumen ini mengunci keputusan rancangan. Pembuktian kompatibilitas, ukuran paket, dan performa dilakukan pada fase M0 dan M6.

## Tech stack lock

| Lapisan | Pilihan |
| --- | --- |
| Toolchain | Rust `1.101.0`, edisi 2024, Cargo workspace resolver 3. Simpan versi pada `rust-toolchain.toml` dan commit `Cargo.lock` ketika workspace implementasi dibuat. |
| Desktop | `gpui` dan `gpui_platform` resmi, keduanya `=0.3.0`. Pilih fitur per target. macOS memakai `font-kit`, Linux memakai `wayland` dan `x11`, Windows memakai backend platform bawaan. |
| Simulasi | State machine Rust, jalur waypoint, seeded RNG untuk fixture, tick terpusat, dan atlas sprite. Renderer GPUI memakai satu denah statis dan overlay sprite berlapis. |
| Database | `rusqlite =0.44.0` dengan SQLite bundled dan fitur yang diperlukan untuk FTS5 serta Backup API. Profil OS punya satu registry. Tiap workspace punya SQLite sendiri. |
| AI | Ekosistem LangChain Rust dari `atliliw/langchainrust` lini `0.36.0`. Pin `lc-core` dan `lc-providers` pada `=0.36.0` di adapter. Gunakan subcrate yang sesuai kebutuhan agar UI dan simulasi tetap bebas dari dependensi model. |
| Inferensi lokal | `llama.cpp b13706` sebagai baseline runtime GGUF. Rilis mengunci artefak per target dengan checksum dan manifest. Mulai runtime atas permintaan dan hentikan saat tidak dipakai. |
| Jaringan dan pekerjaan latar | Adapter Rust async dengan Tokio dan klien HTTPS bertipe. Gunakan versi yang kompatibel dengan graf upstream, lalu kunci hasil resolusi dalam `Cargo.lock` di M0. Batasi fitur dan kanal yang aktif. |
| Kredensial | Adapter vault OS dengan `keyring =4.2.0`, fitur `v1` untuk baseline. Keychain Services, Credential Manager, atau Secret Service menurut platform. |
| Aset dan distribusi | Denah WebP terkompresi, atlas PNG dengan sampling nearest-neighbor, metadata layout dan navgraph JSON. Satu executable UI dan runtime GGUF per target menurut manifest. Bobot GGUF diunduh atau diimpor pengguna. |

GPUI menyediakan crate platform terpisah dan mengikuti Rust stable. Baseline proyek dipin agar konfigurasi bisa direproduksi. Jalankan smoke build Windows, Linux, dan macOS sebelum mengunci artefak distribusi. [Rust 1.101.0](https://blog.rust-lang.org/2026/12/24/Rust-1.101.0/) · [GPUI 0.3.0](https://docs.rs/crate/gpui/0.3.0) · [GPUI Platform 0.3.0](https://docs.rs/crate/gpui_platform/0.3.0) · [Instalasi GPUI](https://gpui.rs/docs/installation/)

Fasad LangChain Rust menyediakan lebih banyak modul daripada kebutuhan awal. Adapter menggunakan subcrate provider pada lini yang sama. Validasi protokol, streaming, dan pemakaian per provider dengan fixture dan smoke test. [LangChain Rust 0.36.0](https://docs.rs/crate/langchainrust/0.36.0) · [lc-providers 0.36.0](https://docs.rs/crate/lc-providers/0.36.0) · [rusqlite 0.44.0](https://docs.rs/crate/rusqlite/0.44.0) · [Keyring v1](https://docs.rs/keyring/4.2.0/keyring/v1/) · [llama.cpp b13706](https://github.com/ggml-org/llama.cpp/releases/tag/b13706)

## Target platform awal

| OS | Target Rust | Verifikasi rilis |
| --- | --- | --- |
| Windows 11 | `x86_64-pc-windows-msvc` | Instalasi per pengguna, backend native, Credential Manager, CPU dan backend akselerasi yang telah diuji. Distribusi awal installer Windows. |
| Linux desktop | `x86_64-unknown-linux-gnu` | Ubuntu 24.04 sebagai referensi kompatibilitas, masing-masing sesi Wayland dan X11, Secret Service, CPU dan akselerasi opsional. Distribusi awal AppImage dan paket direktori untuk QA. |
| macOS 14+ Apple Silicon | `aarch64-apple-darwin` | Bundle `.app`, Keychain, CPU dan Metal. Distribusi publik mengikuti signing dan notarization yang berlaku. |

Arsitektur perangkat di luar tabel masuk matriks kompatibilitas setelah rilis awal. Catat versi OS, GPU driver, CPU, RAM, dan manifest runtime pada laporan build. [Panduan platform GPUI](https://gpui.rs/docs/platforms/linux/)

## Workspace Cargo tujuan

```text
agent-office/
  Cargo.toml
  Cargo.lock
  rust-toolchain.toml
  crates/
    desktop/          # Entrypoint GPUI, view, dan komposisi layanan
    app_core/         # Use case, policy, command, dan kontrak adapter
    domain/           # ID, status, model domain, dan aturan transisi
    office_sim/       # Rutinitas, jalur, reservasi posisi, dan snapshot
    storage_sqlite/   # Registry, workspace DB, migrasi, dan audit
    ai_gateway/       # LangChain Rust, streaming, dan normalisasi pemakaian
    local_runtime/    # Lifecycle llama.cpp dan validasi kompatibilitas
    model_catalog/    # Manifest, profil perangkat, unduhan, dan impor
  assets/
    office/           # Denah, sprite, label, collision map, dan navgraph
    fixtures/         # Data sintetis dan manifest contoh
  packaging/
    linux/
    macos/
    windows/
```

`desktop` adalah composition root. `app_core` mendefinisikan port, seperti `TaskStore`, `CredentialVault`, `InferenceGateway`, dan `ModelFiles`. Adapter mengimplementasikan port. `office_sim` dan `domain` tetap dapat diuji tanpa GPUI, database, akses jaringan, atau runtime model.

```mermaid
flowchart TB
    UI["Desktop GPUI"] --> Core["Layanan aplikasi"]
    UI --> Sim["Simulasi kantor"]
    Core --> Store["SQLite dan vault"]
    Core --> Jobs["Worker pekerjaan"]
    Jobs --> Rules["Aturan lokal"]
    Jobs --> Model["Gateway model"]
    Model --> Upstream["Cloud atau llama.cpp"]
```

## Simulasi yang bebas inferensi

- Representasikan setiap agen dengan lokasi, pose, koridor tujuan, status rutinitas, deadline berikutnya, dan reservasi posisi. Perjalanan menggunakan waypoint yang lolos collision map. Seed dan clock dapat dikendalikan pada pengujian.
- Mesin rutinitas menerima snapshot status pekerjaan yang dipublikasikan layanan aplikasi. Ia dapat menampilkan animasi kerja, tetapi aktivitas ambient hanya mengubah state visual dan event lokal untuk inspector.
- Jadwalkan satu timer deadline untuk seluruh kantor. Lakukan simulasi hingga 10 Hz saat bergerak dan interpolasi presentasi hingga 30 fps. Saat diam, jadwalkan deadline berikutnya. Saat dijeda, daftar yang tidak perlu animasi, atau jendela tersembunyi, hentikan render berulang. Worker pekerjaan memiliki lifecycle sendiri.
- Simpan preferensi denah dan state stabil yang dibutuhkan. Gunakan ring buffer untuk aktivitas ambient terbaru. Posisi dan frame berjalan hidup di memori agar animasi tidak memicu I/O SQLite.
- Mode daftar merender agen yang sama dari snapshot yang sama. Aksi memilih agen tidak membuat run.

## Eksekusi kerja dan pemakaian

1. Command `StartRun` mengambil otoritas workspace, memvalidasi prasyarat, dan menyimpan snapshot route, konfigurasi model, batas token, dan sumber konteks dalam satu transaksi antrean. Kunci idempotensi melekat pada request.
2. Worker mengklaim run dengan pembaruan bersyarat. Batas awal proses adalah satu run GGUF lokal dan dua run cloud. Pekerjaan aturan menggunakan executor lokal. Pekerjaan model memperoleh izin membuat `model_call_id` untuk satu dispatch yang spesifik.
3. Gateway menyimpan identitas panggilan sebelum I/O. Snapshot menentukan provider, model, dan rute. Perubahan pengaturan setelah enqueue berpengaruh pada run berikutnya. Pemindahan dari model lokal ke cloud adalah tindakan eksplisit pengguna.
4. Gabungkan stream dan metadata pemakaian dari provider atau penghitung lokal. Simpan usage receipt secara idempoten per `model_call_id`. Pembatalan atau error bisa tetap memiliki pemakaian bila dilaporkan. Dispatch yang belum dapat dipastikan diberi status `unknown` dan diperiksa sebelum pengguna mengulang pekerjaan.
5. Simpan hasil final di database workspace. Status `review` membuka keputusan manusia. Persetujuan dan XP dicatat atomik. Hasil yang diminta revisi memiliki riwayat run sendiri.
6. Pada startup, jalankan pemulihan antrean. Run yang berhenti setelah dispatch menjadi `interrupted`. Run yang masih antre dapat dilanjutkan setelah validasi identitas, egress, dan profil. Aksi yang mempunyai efek eksternal memakai kebijakan manual dan berada di luar runner awal.

Event UI bersifat informatif. Command gateway dan jurnal transaksi merupakan otoritas perubahan status. Status akhir dan snapshot terbaru dapat dimuat ulang jika stream terputus.

## Provider dan konfigurasi model

| Jalur | Adapter | Batas konteks |
| --- | --- | --- |
| OpenAI/GPT | Adapter OpenAI dengan profil BYOK | Model ID, kemampuan, opsi, dan format usage disahkan melalui fixture. |
| Anthropic/Claude | Adapter Anthropic | Tangani perbedaan struktur pesan, cache dan usage pada batas adapter. |
| Gemini | Adapter Google Gemini | Route, penggunaan, dan dukungan streaming diuji per profil. |
| DeepSeek | Adapter DeepSeek dalam profil OpenAI-compatible yang ditentukan aplikasi | Validasi fitur model dan normalisasi usage vendor. |
| Qwen Cloud | Adapter Qwen dengan profil regional yang diizinkan | Portal dan region yang digunakan dipilih secara eksplisit. |
| GGUF | Adapter llama.cpp lokal | Model direferensikan oleh ID artefak, revisi atau digest, backend, dan konteks. |

Mulai dengan chat teks dan keluaran terstruktur yang divalidasi aplikasi ketika workflow memerlukannya. Catat capabilities dan kurangi fitur yang tidak didukung secara eksplisit. Retry, stream, dan bentuk token dikontrak di adapter. API chat vendor menggunakan HTTPS melalui konfigurasi bawaan, dan runtime lokal menggunakan port loopback privat.

## Katalog dan runtime model

Katalog bawaan menyimpan `repo_id`, commit revisi, identitas varian, nama shard, ukuran, license metadata, arsitektur, quantisasi, dan batas konteks referensi. Data katalog dapat disegarkan oleh pengguna. Dokumentasikan asal manifest dan tanggal verifikasi. Model gated mengikuti proses akses provider. [GGUF di Hugging Face](https://huggingface.co/docs/hub/en/gguf) · [Gated models](https://huggingface.co/docs/hub/en/models-gated) · [User access tokens](https://huggingface.co/docs/hub/en/security-tokens)

1. Profil perangkat membaca RAM total dan tersedia, kelas memori GPU, VRAM tersedia jika terdeteksi, backend runtime yang tersedia, serta ruang disk pada volume cache. Simpan sumber dan waktu profil. Perlakukan unified memory sebagai satu anggaran.
2. Estimasikan bobot yang dimuat, KV cache dari konteks, overhead runtime, dan ruang cadangan OS. Gunakan estimasi konservatif bila metadata kurang lengkap. Tampilkan `recommended`, `adjust`, `not_compatible`, atau `unknown` beserta alasan dan opsi konteks lebih kecil. Uji load singkat menjadi indikator terkuat yang disajikan.
3. Unduh ke file sementara per artefak dengan batas ruang disk. Jika Range dan validator objek cocok, barulah lanjutkan file parsial. Verifikasi ukuran, identitas konten, header GGUF, dan seluruh shard yang dibutuhkan, lalu promosikan secara atomik. Pengguna dapat membatalkan antrean.
4. Jalankan runtime yang cocok dari manifest rilis saat ada permintaan. Bind eksplisit ke `127.0.0.1`, port privat, dan kredensial proses. Uji readiness tanpa inferensi. Lepaskan model ketika idle sesuai pengaturan aplikasi dan ketika pengguna menutup runtime. Kegagalan binding atau autentikasi memicu pembersihan proses. [Opsi llama-server](https://github.com/ggml-org/llama.cpp/blob/b13706/tools/server/README.md)

## Data, pengukuran, dan konfigurasi

Gunakan database lokal dengan writer terkoordinasi per workspace. Migrasi dan restore lewat repositori penyimpanan. Event tugas dan audit ditulis saat state bisnis berubah. Retensi overlay kantor dibatasi di memori. Kerjakan kompresi aset, deteksi perangkat, model load, dan inferensi di luar thread UI.

- **Presentasi** Ukur p95 frame pada 1280×800 dengan denah, 10 agen, panel inspector, dan pembaruan status kerja.
- **Idle** Telemetri pengujian mengukur CPU rata-rata dan RSS desktop selama 60 detik setelah stabil. Catat proses runtime secara terpisah.
- **Antrean** Satu domain write menghasilkan satu snapshot yang di-coalesce untuk UI. Event token dan keputusan mengikuti commit storage.

Konfigurasi lokal memakai prioritas flag launcher pengembang, konfigurasi lingkungan, lalu default produk. Kebijakan egress workspace dan global paksa offline merupakan pembatas yang tetap berlaku. Nilai di bawah divalidasi saat startup.

| Variabel | Peran dan batas |
| --- | --- |
| `AO_LOG_LEVEL` | `error`, `warn`, `info`, `debug`, atau `trace`. Redaksi log berlaku pada semua level. |
| `AO_DATA_DIR`, `AO_MODEL_CACHE_DIR` | Direktori absolut yang dapat ditulis profil OS. Kosong memakai folder data dan cache bawaan sistem. Tolak path masuk ke workspace lain atau target symlink yang keluar dari lokasi yang ditetapkan. |
| `AO_FORCE_OFFLINE` | Boolean. `true` menutup seluruh egress eksternal, sambil mengizinkan penggunaan lokal. |
| `AO_OFFICE_SIM_HZ`, `AO_OFFICE_RENDER_FPS` | Batas 1–10 Hz dan 10–60 fps. Default 10 dan 30. Jeda dan reduce motion tetap berlaku. |
| `AO_MAX_LOCAL_RUNS`, `AO_MAX_CLOUD_RUNS`, `AO_MAX_DOWNLOADS` | Default 1, 2, 1. Batas rilis awal 1 run lokal, 1–4 run cloud, dan 1–2 unduhan. |
| `AO_MAX_CONTEXT_TOKENS` | Default 8192, rentang 256–32768. Ambil minimum dari batas aplikasi, profil kerja, dan batas model yang terverifikasi. |
| `AO_CONNECT_TIMEOUT_MS`, `AO_RUN_TIMEOUT_MS`, `AO_DB_BUSY_TIMEOUT_MS` | Default 10.000, 120.000, 5.000. Rentang masing-masing 1000–60000, 10000–600000, dan 100–15000. |

## Ekstensi workflow perangkat

Tambahkan `workflow_engine` untuk rencana bertipe, dependensi langkah, snapshot, approval gate, pembatalan, dan jurnal efek. Tambahkan `platform_bridge` dengan adapter per OS untuk discover aplikasi, launch, focus, membaca elemen yang dapat diakses, mengisi nilai, dan melakukan aksi pada kontrol terdaftar. Tambahkan `notifications` dan `telegram_bridge` sebagai sumber event serta adaptor presentasi yang memanggil layanan aplikasi.

```mermaid
flowchart TB
    Start["Desktop atau Telegram"] --> Run["Rencana versi tetap"]
    Notice["Notifikasi"] --> Rules["Aturan triase lokal"]
    Rules --> Run
    Run --> Gate["Persetujuan terikat rencana"]
    Gate --> Worker["Executor langkah"]
    Worker --> Bridge["Connector atau UI OS"]
    Worker --> Model["Run model opsional"]
    Bridge --> Check["Verifikasi dan jurnal"]
    Model --> Check
```

- Implementasikan event local inbox dan typed command. Notifikasi dapat menggunakan aturan untuk menciptakan draf atau saran. Persetujuan pribadi untuk menjalankan workflow datang dari desktop atau Telegram sesuai kelas risiko. Pemicu autentik, plan, dan idempotensi disimpan sebelum mengeksekusi.
- Workflow version menyimpan langkah terstruktur. Run menyimpan snapshot tindakan, permission grant, versi policy, stable app ID, target selector, kelas tindakan, dan digest parameter. Preview resolve target dan menampilkan postcondition tanpa mutasi.
- Worker perangkat memegang satu lease otomasi UI per desktop session. Resolusi ulang aplikasi, PID sesuai sesi, jendela, dan elemen dilakukan sebelum efek. Kemampuan yang berubah mengembalikan status yang dapat diperiksa pengguna. Model boleh menyarankan rencana, dan executor hanya menerima langkah allowlist yang sah.
- Senyapkan aktivitas UI latar saat sesi terkunci, fokus hilang tanpa rencana, atau pengguna menghentikan kerja. Simpan efek yang belum dapat dikonfirmasi sebagai `needs_confirmation`. Pemeriksaan postcondition membedakan hasil terverifikasi dari aksi yang baru dicoba.
- Status workflow lokal `draft` → `pending_approval` → `queued` → `running` → `succeeded`. Jalur terminal lain `blocked`, `failed`, `cancelled`, dan `needs_confirmation`. Langkah dari `running` dapat masuk `pending_approval` bila scope per langkah memerlukan keputusan baru. Verifikasi dan status semua langkah disimpan pada workspace yang sama.

## Cakupan integrasi menurut OS

| Platform | Otomasi perangkat | Notifikasi |
| --- | --- | --- |
| Windows | Microsoft UI Automation untuk kontrol yang mengekspos pola aksesibilitas. Jalankan pada sesi pengguna dengan integritas biasa. | `UserNotificationListener` dengan izin dan kapabilitas paket yang diperlukan. Uji package identity dan distribusi Windows, termasuk skenario MSIX, sebelum mengklaim dukungan. |
| macOS | `AXUIElement` dengan izin Accessibility untuk target yang dapat dikontrol. | `UNUserNotificationCenter` untuk notifikasi Agent Office sendiri. Notifikasi aplikasi lain masuk melalui connector dengan izin yang disediakan aplikasi sumber. |
| Linux | AT-SPI untuk widget yang mendukung. Portal desktop yang menampilkan dialog izin dapat dievaluasi bila operasi membutuhkan input tambahan. | Connector teruji per aplikasi atau desktop. Spesifikasi freedesktop menetapkan antarmuka layanan notifikasi, sehingga ketersediaan pembacaan notifikasi lintas aplikasi diperiksa per desktop. |

Dukungan bersifat kemampuan per aksi dan per aplikasi. Catat versi paket dan izin yang berhasil di matriks rilis. [Microsoft UI Automation](https://learn.microsoft.com/en-us/windows/win32/winauto/entry-uiauto-win32) · [Windows Notification Listener](https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/notification-listener) · [Apple AXUIElement](https://developer.apple.com/documentation/applicationservices/axuielement_h) · [Apple UNUserNotificationCenter](https://developer.apple.com/documentation/usernotifications/unusernotificationcenter/getdeliverednotifications(completionhandler:)) · [AT-SPI](https://gnome.pages.gitlab.gnome.org/at-spi2-core/libatspi/method.Action.do_action.html) · [Desktop Notifications Specification](https://specifications.freedesktop.org/notification/latest/) · [XDG Remote Desktop Portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.RemoteDesktop.html)

## Jaringan Telegram dan event notifikasi

Bot aktif melalui konfigurasi eksplisit. Long polling memakai satu worker per integrasi dan satu chat privat terotorisasi per pairing. Identifikasi koneksi dan chat ke workspace sebelum menerjemahkan update. Offset dilanjutkan setelah inbox update dan hasil routing durabel. Outbox ringkasan memakai dedupe key lokal dan status pengiriman. Bila hasil send belum pasti, tampilkan kondisi tersebut untuk diperiksa sebelum mengirim ulang.

Batasi update ke tipe yang didukung. Tombol callback mengarah ke keputusan yang terikat otoritas dan masa berlaku. Jalur ini memakai shared command service yang sama dengan desktop. Listener berhenti saat paksa offline aktif. Pilihan aktif ketika aplikasi berada di tray disimpan sebagai preferensi dengan indikator terlihat. [Telegram Bot API](https://core.telegram.org/bots/api) · [Telegram getUpdates dan webhook](https://core.telegram.org/bots/faq#how-do-i-get-updates)

Notifikasi disimpan melalui inbox teredaksi yang dapat dicari. Jalankan routing berdasarkan metadata dengan deduplikasi dan cooldown. Rule hanya boleh membuat draf, triase, atau menyampaikan ringkasan yang telah dikonfigurasi. Isi notifikasi tidak dapat mengubah definisi workflow.
