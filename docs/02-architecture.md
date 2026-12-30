# 02 · Arsitektur

Versi desain 2.0 · 25 Desember 2026. Dokumen ini mengunci keputusan rancangan. Pembuktian kompatibilitas dilakukan pada fase M0, ukuran paket dan performa pada fase M10.

## Tech stack lock

| Lapisan | Pilihan |
| --- | --- |
| Toolchain | Rust `1.101.0`, edisi 2024, Cargo workspace resolver 3. Simpan versi pada `rust-toolchain.toml` dan commit `Cargo.lock` ketika workspace implementasi dibuat. |
| Desktop | `gpui` dan `gpui_platform` resmi, keduanya `=0.3.0`. Pilih fitur per target. macOS memakai `font-kit`, Linux memakai `wayland` dan `x11`, Windows memakai backend platform bawaan. |
| Simulasi | State machine Rust, jalur waypoint, RNG dengan seed yang dapat ditentukan tes, dan satu timer untuk seluruh kantor. Renderer GPUI memakai satu denah statis dan overlay sprite berlapis. |
| Database | `rusqlite =0.44.0` dengan fitur `backup` dan `bundled-sqlcipher-vendored-openssl`, sehingga registry dan semua workspace terenkripsi. Profil OS punya satu registry. Tiap workspace punya file dan kunci sendiri. |
| Akun | OpenID Connect ke SSO-AUTH dengan `openidconnect =4.1.0` di atas klien HTTPS milik crate `egress`. Alurnya di [integrasi SSO](08-sso-integration.md). |
| Kriptografi | `chacha20poly1305 =0.11.0` untuk artefak, `argon2 =0.6.0` untuk PIN kunci aplikasi dan cadangan, `secrecy =0.10.3` dan `zeroize =1.9.2` untuk rahasia di memori. Tidak ada algoritma buatan sendiri. |
| AI | Adapter provider milik COSMUS di `ai_gateway`, di atas klien HTTPS `egress`. LangChain Rust tidak dipakai, alasannya di bawah tabel. |
| Inferensi lokal | `llama.cpp b13706` sebagai runtime GGUF, hanya dengan CPU. Artefaknya dikunci per target dengan manifest berisi SHA-256 tiap file. Runtime mulai saat tugas memerlukannya dan berhenti saat menganggur. Baru macOS Apple Silicon yang punya artefak. |
| Jaringan dan pekerjaan latar | Adapter Rust async dengan Tokio dan klien HTTPS bertipe. Gunakan versi yang kompatibel dengan graf upstream, lalu kunci hasil resolusi dalam `Cargo.lock` di M0. Batasi fitur dan kanal yang aktif. Klien HTTPS adalah `reqwest =0.13.5` dengan rustls, aws-lc-rs, dan verifikasi sertifikat lewat trust store OS. |
| Kredensial | Adapter vault OS dengan `keyring =4.2.0`, fitur `v1` untuk baseline. Keychain Services, Credential Manager, atau Secret Service menurut platform. |
| Dokumen | `miniz_oxide 0.9.1` dan `roxmltree 0.21.3` di crate `documents` untuk Word dan Excel, keduanya Rust tanpa kode `unsafe` milik COSMUS. PDF dibaca PDFKit milik macOS lewat `objc2-pdf-kit 0.3.2` di `platform_bridge`, dan halaman pindaiannya oleh Vision. Platform lain belum punya pembaca PDF. |
| Aset dan distribusi | Denah WebP terkompresi, sprite yang digambar kode dari kisi piksel, serta layout dan navgraph JSON. Semuanya ditanam di executable. Satu executable UI dan runtime GGUF per target menurut manifest. Bobot GGUF diunduh atau diimpor pengguna. |
| Pembaruan | Crate `updater` dengan `ed25519-dalek`, `sha2`, dan `miniz_oxide`, semuanya sudah dipakai crate lain. Kunci publik rilis ditanam saat merakit lewat `COSMUS_UPDATE_PUBLIC_KEY`. Aplikasinya ditukar dengan satu `renameat` bertanda `EXCHANGE` dari `rustix`. Tanpa pustaka pembaruan pihak ketiga dan tanpa tujuan jaringan baru. |
| Suara | `DictationTranscriber` (macOS 26 ke atas) untuk mengenali dan `AVSpeechSynthesizer` untuk membacakan, keduanya milik macOS. Yang pertama hanya tersedia untuk Swift, jadi crate `voice` mengompilasi satu berkas Swift dengan `swiftc` dari Xcode saat dibangun. Tidak ada pustaka atau model suara yang ikut di paket. Platform lain belum punya adapter. |

GPUI menyediakan crate platform terpisah dan mengikuti Rust stable. Baseline proyek dipin agar konfigurasi bisa direproduksi. Jalankan smoke build Windows, Linux, dan macOS sebelum mengunci artefak distribusi. Di macOS, build pengembangan mengompilasi shader Metal saat aplikasi dibuka. Paket rilis memakai `--no-default-features` agar shader sudah jadi di dalam binary, dan mesin build-nya membutuhkan Metal Toolchain dari Xcode. [Rust 1.101.0](https://blog.rust-lang.org/2026/12/24/Rust-1.101.0/) · [GPUI 0.3.0](https://docs.rs/crate/gpui/0.3.0) · [GPUI Platform 0.3.0](https://docs.rs/crate/gpui_platform/0.3.0) · [Instalasi GPUI](https://gpui.rs/docs/installation/)

M0 memeriksa kode `lc-core` dan `lc-providers` 0.36.0. Keduanya selalu membuat klien `reqwest` sendiri di dalam pustaka, tanpa cara memasukkan klien dari luar. Memakainya berarti ada jaringan yang tidak lewat `egress`, sehingga COSMUS menulis adapter sendiri untuk lima provider dan untuk layanan yang kompatibel dengan OpenAI. Validasi protokol, streaming, dan pemakaian per provider dengan fixture dan smoke test. [lc-providers 0.36.0](https://docs.rs/crate/lc-providers/0.36.0) · [rusqlite 0.44.0](https://docs.rs/crate/rusqlite/0.44.0) · [Keyring v1](https://docs.rs/keyring/4.2.0/keyring/v1/) · [openidconnect 4.1.0](https://docs.rs/crate/openidconnect/4.1.0) · [llama.cpp b13706](https://github.com/ggml-org/llama.cpp/releases/tag/b13706)

## Target platform awal

| OS | Target Rust | Verifikasi rilis |
| --- | --- | --- |
| Windows 11 | `x86_64-pc-windows-msvc` | Instalasi per pengguna, backend native, Credential Manager, CPU dan backend akselerasi yang telah diuji. Distribusi awal installer Windows. |
| Linux desktop | `x86_64-unknown-linux-gnu` | Ubuntu 24.04 sebagai referensi kompatibilitas, masing-masing sesi Wayland dan X11, Secret Service, CPU dan akselerasi opsional. Distribusi awal AppImage dan paket direktori untuk QA. |
| macOS 14+ Apple Silicon | `aarch64-apple-darwin` | Bundle `.app`, Keychain, CPU dan Metal. Distribusi publik mengikuti signing dan notarization yang berlaku. |

Arsitektur perangkat di luar tabel masuk matriks kompatibilitas setelah rilis awal. Catat versi OS, GPU driver, CPU, RAM, dan manifest runtime pada laporan build. [Panduan platform GPUI](https://gpui.rs/docs/platforms/linux/)

## Workspace Cargo tujuan

```text
cosmus/
  Cargo.toml
  Cargo.lock
  rust-toolchain.toml
  crates/
    desktop/          # Entrypoint GPUI, view, dan komposisi layanan
    app_core/         # Use case, policy, command, dan kontrak adapter
    domain/           # ID, status, model domain, dan aturan transisi
    office_sim/       # Rutinitas, jalur, reservasi posisi, dan snapshot
    approval/         # Dua belas gerbang, digest, dan ApprovedStep
    sso_client/       # Login OIDC, callback loopback, refresh, dan keadaan sesi
    secure_store/     # Vault OS, turunan kunci, artefak, dan cadangan terenkripsi
    egress/           # Satu-satunya klien jaringan, daftar tujuan, dan redaksi
    connectors/       # Bentuk pesan MCP, isian alat, dan jawaban yang boleh dibaca
    guest_door/       # Pintu agen coding: program `cosmus-mcp` dan soket lokalnya. Hanya meneruskan permintaan
    documents/        # Tulisan dari Word dan Excel, serta tabel ke CSV. Tanpa berkas, jaringan, atau OS
    presence/         # Touch ID, Windows Hello, dan login ulang SSO
    storage_sqlite/   # Registry, workspace DB, migrasi, dan audit
    ai_gateway/       # Adapter provider, streaming, dan normalisasi pemakaian
    local_runtime/    # Katalog, pembaca header GGUF, manifest, penjaga, dan sandbox llama.cpp
    workflow_engine/  # Rencana bertipe, snapshot, dan jurnal efek
    platform_bridge/  # Aksesibilitas per OS, hanya menerima ApprovedStep
    voice/            # Mikrofon dan pembaca suara lewat macOS. Tanpa dependency, berkas, jaringan, atau log
    notifications/    # Sumber, redaksi, dan aturan triase
    telegram_bridge/  # Update yang masuk, command, dan isi laporan
    updater/          # Berkas pembaruan: tanda tangan, isi, dan penukaran aplikasi. Tanpa jaringan
    release_tool/     # Alat penerbit yang merakit berkas pembaruan. Tidak ikut ke aplikasi
  assets/
    office/           # Denah siang dan malam, collision map, dan navgraph
    icons/            # Ikon Lucide dan lisensinya
    fixtures/         # Data sintetis dan manifest contoh
  packaging/
    linux/
    macos/
    windows/
```

`desktop` adalah composition root. `app_core` menyusun layanan dan memilih adapter. Port ditulis di crate yang mengimplementasikannya: `Vault` di `secure_store`, `InferenceGateway` di `ai_gateway`, dan `Clock` di `sso_client`. Sesi dan penyimpanan dipakai langsung dari `sso_client` dan `storage_sqlite`. `office_sim` dan `domain` tetap dapat diuji tanpa GPUI, database, akses jaringan, atau runtime model.

```mermaid
flowchart TB
    UI["Desktop GPUI"] --> Session["Sesi SSO"]
    Session --> Core["Layanan aplikasi"]
    UI --> Sim["Simulasi kantor"]
    Core --> Store["SQLite dan vault"]
    Core --> Jobs["Worker pekerjaan"]
    Jobs --> Rules["Aturan lokal"]
    Jobs --> Model["Gateway model"]
    Model --> Runtime["llama.cpp dalam sandbox"]
    Model --> Egress["Egress"]
    Session --> Egress
    Egress --> Upstream["ESAS, cloud, Hugging Face, Telegram"]
    Core --> Gate["Dua belas gerbang"]
    Gate --> Bridge["Platform bridge"]
```

## Batas keamanan yang dipaksakan struktur

| Aturan | Cara dipaksakan |
| --- | --- |
| Tidak ada command tanpa sesi yang diperiksa | Handler menerima `VerifiedSession`. Konstruktornya privat di `sso_client`. |
| Tidak ada efek perangkat tanpa persetujuan | `platform_bridge` hanya menerima `ApprovedStep`. Konstruktornya privat di `approval`. |
| Tidak ada pengiriman cloud tanpa persetujuan | `ProviderEgress::send` hanya menerima `EgressPermit`, menghabiskannya, dan menolak isi yang digest-nya berbeda. Konstruktornya privat di `approval`. |
| Tidak ada jaringan di luar daftar | Hanya `egress` yang bergantung pada klien HTTP. `deny.toml` menolak crate lain yang memakainya. Aturan yang sama menjaga `rusqlite` di `storage_sqlite` dan `keyring` di `secure_store`. |
| Agen coding hanya bisa meminta | Soket lokal hanya ada di `guest_door`, dan pesannya daftar tertutup tanpa persetujuan. `cosmus-mcp` tidak bergantung pada penyimpanan, vault, `egress`, atau `platform_bridge`. `scripts/check.sh policy` memeriksa keduanya. |
| Tidak ada proses bebas | `clippy.toml` melarang `std::process::Command` di luar `local_runtime` dan adapter peluncuran `platform_bridge`. |
| Tidak ada rahasia di log | Tipe rahasia tidak mengimplementasikan `Display` atau `Serialize`, dan `Debug`-nya disensor. |
| UI dan simulasi tidak punya wewenang | `office_sim` hanya bergantung pada `serde`, `serde_json`, dan `thiserror`. `scripts/check.sh policy` gagal bila daftar itu berubah. `domain` tidak bergantung pada `egress`, `approval`, atau `platform_bridge`. |
| `unsafe` terbatas | `unsafe_code = "forbid"` di semua crate kecuali `platform_bridge`, `presence`, dan `voice`. Di `voice`, `unsafe` hanya untuk memanggil jembatan Swift-nya. Di `platform_bridge`, `unsafe` untuk aksesibilitas, tanda tangan aplikasi, agenda, tombol berhenti, layar, dan klik macOS berada di berkas terpisah. `scripts/check.sh` memeriksa daftar berkas yang boleh memuat pengecualian. |
| Mikrofon hanya didengar di satu tempat | Hanya crate `voice` yang memakai mikrofon dan pembaca suara. Crate itu tidak punya dependency, dan kode Swift-nya tidak memuat cara menulis berkas, membuka jaringan, atau mencatat. `scripts/check.sh policy` gagal bila salah satunya berubah. |
| Layar hanya dilihat di satu tempat | Hanya `macos_screen.rs` yang menangkap layar, dan hanya `macos_hand.rs` yang mengirim klik serta ketikan. `scripts/check.sh policy` gagal bila berkas lain melakukannya, atau bila `macos_screen.rs` memuat cara menulis berkas atau gambar. Gambar untuk rekaman hanya dibuat `macos_film.rs`, di memori, dan hanya `storage_sqlite` yang menyimpannya, sesudah disegel. |

Bentuk izin satu langkah, diringkas dari `crates/approval/src/gates.rs` dan `crates/platform_bridge/src/lib.rs`. Rust mencegah izin dibuat di luar gerbang, dipakai dua kali, atau diperoleh dengan satu sumber jawaban yang terlupa.

```rust
/// Yang tercatat di database untuk satu langkah. Belum dipercaya sampai lolos gerbang.
pub struct Case { /* rencana, digest, persetujuan, bukti kehadiran, grant, dan epoch run */ }

/// Keadaan yang ditanyakan ke sumbernya tepat sebelum langkah berjalan. Semua metode wajib.
pub trait Live {
    fn now_ms(&self) -> i64;
    fn stop(&self) -> Stop;
    fn session(&self) -> Option<Session>;
    fn lock(&self) -> Lock;
    fn role_of(&self, principal_id: &str) -> Option<Role>;
    fn app(&self, app: &App) -> Option<SeenApp>;
    fn is_permitted(&self) -> bool;
    /// Izin Perekaman Layar, hanya ditanyakan untuk langkah lewat layar.
    fn can_see_screen(&self) -> bool;
    fn element(&self, action: &Action) -> Option<SeenElement>;
    fn other_runs(&self) -> usize;
    /// Terakhir: memakai persetujuannya dan menandai langkahnya `dispatching` dalam satu transaksi.
    fn consume(&self, scope: &StepScope) -> Result<(), Denied>;
}

/// Izin untuk satu langkah, beserta aplikasi, kontrol, dan nilainya. Field privat dan tanpa `Clone`.
pub struct ApprovedStep { scope: StepScope, spot: Option<Spot>, since: Instant }
impl ApprovedStep {
    /// Dipanggil sekali oleh adapter. `None` bila izinnya sudah lebih dari 5 detik.
    pub fn start(self, now: Instant) -> Option<StartedStep>;
}

/// Satu-satunya jalan untuk memperoleh `ApprovedStep`. Berhenti pada penolakan pertama.
pub fn authorize(case: Case, live: &dyn Live) -> Result<ApprovedStep, Denied>;

pub enum Outcome {
    /// Teks dari aplikasi lain. Data, bukan perintah.
    Read(String),
    /// Keadaan sesudahnya dibaca ulang dan sesuai dengan yang disetujui.
    Verified,
    /// Berhenti sebelum efeknya. Pasti tidak ada yang terjadi.
    NotDone(BridgeError),
    /// Efeknya mungkin terjadi. Tidak pernah diulang otomatis.
    Uncertain,
}

pub trait Desktop {
    /// Satu-satunya metode yang punya efek. Mengambil kepemilikan izinnya, sehingga izin hanya bisa dipakai sekali.
    fn perform(&self, step: ApprovedStep, may_go_on: &dyn Fn() -> bool) -> Outcome;
    // permission, screen_permission, session, running, app, element, controls, dan marks hanya membaca.
}
```

- `perform` tidak menerima target atau nilai terpisah. Semuanya ada di dalam izin, disusun dari rencana yang digest-nya baru saja dihitung ulang di gerbang 6.
- Izin harus mulai dipakai dalam 5 detik. Sesudah itu `StartedStep` membawa batas selesainya, yang dihitung dari jenis langkah dan panjang ketikannya, paling lama 40 detik. Adapter memeriksa umurnya, menanyakan `may_go_on`, dan memeriksa sesi OS, izin yang dibutuhkan, penanda tangan, serta kontrolnya sekali lagi tepat sebelum efek.
- `storage_sqlite` bergantung pada `approval` karena menyusun `Case` dan menjalankan gerbang 12. Ketergantungan itu tidak memberinya cara membuat `ApprovedStep`.

## Proses

| Proses | Hak | Catatan |
| --- | --- | --- |
| COSMUS | Pengguna biasa, vault, database, izin aksesibilitas, dan izin Perekaman Layar bila ada aplikasi yang dikerjakan lewat layar | Satu instance per profil OS, dijaga lock file eksklusif |
| Penjaga runtime | Pengguna biasa, tanpa vault, data, atau jendela | Binary COSMUS yang sama dengan argumen khusus. Memasang batas, memeriksa manifest, lalu mematikan runtime saat COSMUS berhenti |
| Runtime GGUF | Sandbox, baca satu model, tanpa jaringan IP dan GPU | Tidak menerima token, kunci provider, atau DEK |
| Browser sistem | Di luar COSMUS | Satu-satunya tempat pengguna mengetik kredensial SSO |

COSMUS menolak berjalan sebagai root atau Administrator, sebelum membaca konfigurasi dan sebelum membuka data. Core dump lalu dimatikan untuk prosesnya, di semua build. Tidak ada service sistem, helper berhak tinggi, atau port kontrol. COSMUS sendiri hanya membuka satu listener, yaitu callback login yang hidup paling lama 5 menit. Runtime GGUF tidak membuka port. Ia menerima permintaan lewat Unix socket di folder yang hanya bisa dibuka pengguna, dengan kredensial per proses. Windows juga punya Unix socket, jadi bentuknya sama di sana.

## Simulasi yang bebas inferensi

- Representasikan setiap agen dengan lokasi, pose, koridor tujuan, status rutinitas, deadline berikutnya, dan reservasi posisi. Perjalanan menggunakan waypoint yang lolos collision map. Seed dan clock dapat dikendalikan pada pengujian.
- Mesin rutinitas menerima snapshot status pekerjaan yang dipublikasikan layanan aplikasi. Ia dapat menampilkan animasi kerja, tetapi aktivitas ambient hanya mengubah state visual dan event lokal untuk inspector.
- Jadwalkan satu timer deadline untuk seluruh kantor. Posisi adalah fungsi waktu, jadi simulasi tidak punya tick sendiri dan hasilnya sama pada laju gambar berapa pun. Denah digambar paling banyak 30 kali per detik, hanya selama ada yang berjalan. Pada daftar dan saat gerakan dikurangi, jendela digambar ketika ada agen yang berangkat atau tiba. Saat dijeda, tersembunyi, atau halaman lain terbuka, timernya berhenti dan waktu yang terlewat tidak dikejar. Worker pekerjaan memiliki lifecycle sendiri.
- Simpan preferensi denah dan state stabil yang dibutuhkan. Gunakan ring buffer untuk aktivitas ambient terbaru. Posisi dan frame berjalan hidup di memori agar animasi tidak memicu I/O SQLite.
- Mode daftar merender agen yang sama dari snapshot yang sama. Aksi memilih agen tidak membuat run.

## Eksekusi kerja dan pemakaian

`ai_gateway` punya dua jalur. Jalur cloud ada di semua build dan hanya berjalan bila pemilik atau admin mengizinkan cloud dan menghubungkan kuncinya. Jalur lokal menjalankan model GGUF yang terpasang. Tanpa model terpasang dan tanpa koneksi cloud, hanya tugas checklist yang bisa dijalankan, karena tempat model diisi `NoModel`. Build pengembangan bisa memakai `Simulator` di tempat itu bila `COSMUS_DEV_SIMULATOR=true`. Simulator menjawab dengan contoh tetap dan angka token contoh. Setiap hasil dan baris pemakaiannya berlabel **Simulasi**. Build rilis mengabaikan variabel itu.

1. Command `StartRun` mengambil otoritas dari `VerifiedSession`, memvalidasi prasyarat, dan menyimpan snapshot route, konfigurasi model, batas token, batas panggilan, dan sumber konteks dalam satu transaksi antrean. Untuk rute cloud, persetujuan pengiriman dan digest isinya disimpan dalam transaksi yang sama. Kunci idempotensi melekat pada request.
2. Worker mengklaim run dengan pembaruan bersyarat. Batas awal proses adalah satu run GGUF lokal dan dua run cloud. Pekerjaan aturan menggunakan executor lokal. Pekerjaan model memperoleh izin membuat `model_call_id` untuk satu dispatch yang spesifik.
3. Gateway menyimpan identitas panggilan sebelum I/O. Snapshot menentukan provider, model, dan rute. Perubahan pengaturan setelah enqueue berpengaruh pada run berikutnya. Pemindahan dari model lokal ke cloud adalah tindakan eksplisit pengguna.
4. Gabungkan stream dan metadata pemakaian dari provider atau penghitung lokal. Simpan usage receipt secara idempoten per `model_call_id`. Error bisa tetap memiliki pemakaian bila dilaporkan. Pembatalan memutus koneksi saat itu juga, jadi pemakaiannya `unknown`. Laporan yang tidak cocok dengan jumlahnya sendiri, atau ID jawaban yang sudah pernah dipakai, juga menjadi `unknown`. Tidak ada run yang diulang otomatis.
5. Simpan hasil final di database workspace. Status `review` membuka keputusan manusia. Persetujuan dan XP dicatat atomik. Hasil yang diminta revisi memiliki riwayat run sendiri. Run berikutnya menyimpan ID run yang direvisi di snapshot, lalu worker menyertakan catatan peninjau dan hasil lamanya.
6. Pada startup, pemulihan antrean berjalan setelah sesi SSO diperiksa dan workspace terbuka. Run yang berhenti setelah dispatch menjadi `interrupted`. Run yang masih antre dapat dilanjutkan setelah validasi identitas, egress, dan profil. Run cloud hanya dilanjutkan selama orang yang menyetujuinya sedang masuk. Aksi yang mempunyai efek eksternal memakai kebijakan manual dan berada di luar runner awal.

Jawaban yang harus terstruktur, seperti usulan langkah, dikirim bersama skemanya bila adapternya mendukung. Semua jawaban tetap diperiksa oleh parser yang sama. Yang tidak lolos tidak menjadi workflow: tugasnya menampilkan bagian yang salah, dan **Minta diperbaiki** mengembalikannya sebagai catatan revisi, tanpa memanggil model sampai tugasnya dijalankan lagi. Setiap permintaan membawa petunjuk peran agennya, batas tugasnya, dan pernyataan bahwa model tidak punya alat.

### Jadwal dan kelanjutan

Pekerjaan `schedule` di `duties.rs` berjalan tiap detik selama workspace terbuka dan sesinya berlaku, juga di balik layar yang terkunci. Aturan waktunya ada di `domain/src/schedule.rs` dan ditulis dengan jam dinding di zonanya sendiri.

| Yang tiba | Yang dibuat |
| --- | --- |
| Jadwal workflow | Satu run `pending_approval`. Dilewati bila usulan sebelumnya belum diputuskan atau orang menghentikan otomasi |
| Jadwal tugas | Satu tugas yang langsung dikerjakan dengan aturan atau model lokal. Tanpa model lokal, tugasnya disiapkan dan menunggu orang |
| Prasyarat terakhir disetujui | Tugas yang ditandai **Mulai sendiri** masuk antrean lokal |

- Catatan bahwa satu saat sudah dipakai ditulis dalam transaksi yang sama dengan yang dibuatnya. Restart, tidur, dan jam yang mundur karena itu tidak menggandakan apa pun.
- Beberapa saat yang terlewat digabung menjadi satu. Yang terlambat lebih dari 24 jam tidak dikerjakan. Untuk jadwal tanpa **Susul bila terlewat**, batasnya lima menit.
- Jadwal bertindak atas nama pembuatnya, selama akun itu yang masuk dan role-nya masih mengizinkan.
- Tidak ada jalur dari sini ke model cloud, persetujuan, atau aplikasi lain. Trigger database menolaknya juga.

Event UI bersifat informatif. Command gateway dan jurnal transaksi merupakan otoritas perubahan status. Status akhir dan snapshot terbaru dapat dimuat ulang jika stream terputus.

### Pantau layar

Pekerjaan `vigil` di `duties.rs` berjalan tiap detik selama workspace terbuka, juga di balik COSMUS yang terkunci. Ia mengambil satu pantauan yang paling lama tidak dilihat dan sudah lewat 15 detik, mencari tempatnya, meminta izin ke `cosmus_approval::authorize_vigil`, lalu membacanya lewat jalur yang sama dengan langkah membaca workflow. Syaratnya dinilai di `app_core/src/vigils.rs` tanpa model. Yang diingat di antara dua kali melihat hanya ada di memori, jadi workspace yang ditutup mengakhiri pantauannya.

### Connectors

Satu pekerjaan dengan connector adalah run tugas biasa yang dikerjakan `worker.rs` lewat `app_core/src/missions.rs`. Percakapannya dengan model memakai `talk.rs`, yang menyimpan setiap putaran persis sebelum dikirim.

1. Daftar alat tiap connector dibaca lagi saat pekerjaannya mulai. Alat yang berubah sejak dipilih menjadi mati, dan model hanya melihat yang masih boleh, sebagai daftar bernomor.
2. Model menjawab dengan nomor alat dan isiannya. `cosmus_connectors` memeriksa isian itu terhadap bentuk yang disebut servernya.
3. `domain/src/connector.rs` menilai panggilannya: jalan sendiri, ditanya, atau ditolak. Yang ditanya menunggu di `connector_calls` sampai orangnya menjawab.
4. `cosmus_approval::authorize_call` memeriksa ulang semuanya dan mengeluarkan `CallPermit`, yang hanya bisa dibuat di sana dan habis saat dipakai.
5. `ConnectorEgress` mengirimnya ke alamat yang tertulis di izin itu. Pencatatan sebelum pengiriman membuat panggilan yang jawabannya hilang menjadi **Belum pasti**, bukan dikirim ulang.

`cosmus_connectors` tidak membuka jaringan dan tidak memutuskan izin. Token dibaca dari vault tepat sebelum dikirim, dan pembaruannya ditulis ke vault lebih dulu.

### Agen coding

Agennya menjalankan `cosmus-mcp <soket> <id sambungan>`, program kecil di samping aplikasinya. Program itu melayani MCP lewat stdin dan stdout, dan meneruskan enam jenis permintaan ke COSMUS lewat soket Unix, satu objek JSON di tiap baris.

1. Pekerjaan `guests` di `duties.rs` membuka soketnya selama ruang kerjanya terbuka dan ada agen yang terhubung, dan menutupnya bila tidak lagi. Agen yang tersambung lebih dulu tidak perlu menunggu: programnya baru menghubungi COSMUS saat alatnya dipakai.
2. `app_core/src/guests.rs` menyimpan siapa yang duduk, permintaannya, dan yang belum diambil di memori. Yang tertutup bersama COSMUS tidak dilanjutkan.
3. Permintaan yang disetujui menjadi run Kendali AI biasa dengan `Brain::Guest`. `worker.rs` tidak memanggil model. Ia menyerahkan putarannya ke agen itu dan menunggu langkahnya, lalu `workflow_engine` menilainya persis seperti jawaban model.
4. `Workspace::hand_over` mencatat tiap putaran sebelum diserahkan. Triggernya menolak yang sesinya sudah berakhir atau agennya sudah dicabut.

Program itu tidak mengingat apa pun, jadi agen yang dibuka ulang memulai dari permintaan baru. Panggilan yang dibatalkan agennya mengakhiri sesinya.

## Provider dan konfigurasi model

| Jalur | Adapter | Batas konteks |
| --- | --- | --- |
| OpenAI/GPT | Adapter OpenAI dengan profil BYOK | Model ID, kemampuan, opsi, dan format usage disahkan melalui fixture. |
| Anthropic/Claude | Adapter Anthropic | Tangani perbedaan struktur pesan, cache dan usage pada batas adapter. |
| Gemini | Adapter Google Gemini | Route, penggunaan, dan dukungan streaming diuji per profil. |
| DeepSeek | Adapter DeepSeek dalam profil OpenAI-compatible yang ditentukan aplikasi | Validasi fitur model dan normalisasi usage vendor. |
| Qwen Cloud | Adapter Qwen dengan profil regional yang diizinkan | Portal dan region yang digunakan dipilih secara eksplisit. |
| Kompatibel OpenAI | Adapter `chat/completions` yang sama, dengan alamat dasar dari pengguna | Model ID ditulis pengguna. Pemakaian yang tidak dilaporkan tercatat `unknown`. |
| GGUF | Adapter llama.cpp lokal | Model direferensikan oleh ID artefak, revisi atau digest, backend, dan konteks. |

Mulai dengan chat teks dan keluaran terstruktur yang divalidasi aplikasi ketika workflow memerlukannya. Stream dan bentuk token dikontrak di adapter. API chat vendor menggunakan HTTPS melalui alamat yang tertulis di `domain`, atau melalui alamat dasar koneksinya untuk layanan kompatibel. Runtime lokal menggunakan Unix socket.

### Adapter cloud

Diperiksa terhadap dokumentasi resmi pada 25 Desember 2026.

| Provider | Alamat dan permintaan | Kunci | Pemakaian yang dibaca |
| --- | --- | --- | --- |
| OpenAI | `api.openai.com`, `POST /v1/responses` dengan `store: false` | `Authorization: Bearer` | `response.completed` atau `response.incomplete`. Cache dan penalaran adalah bagian dari masukan dan keluaran. |
| Claude | `api.anthropic.com`, `POST /v1/messages`, `anthropic-version: 2026-10-21` | `x-api-key` | `message_delta` terakhir. Token cache ditambahkan ke masukan, karena `input_tokens` hanya berisi sisanya. |
| Gemini | `generativelanguage.googleapis.com`, `POST /v1beta/models/{model}:streamGenerateContent?alt=sse` | `x-goog-api-key` | Potongan yang memuat `finishReason`. Token penalaran ditambahkan ke keluaran. |
| DeepSeek | `api.deepseek.com`, `POST /chat/completions` | `Authorization: Bearer` | Potongan terakhir, dengan `include_usage` |
| Qwen Cloud | `{region}.maas.qwencloudapi.com`, `POST /compatible-mode/v1/chat/completions` | `Authorization: Bearer` | Potongan terakhir, dengan `include_usage` |
| Kompatibel OpenAI | `{alamat dasar}/chat/completions` dengan `max_tokens` | `Authorization: Bearer` | Potongan terakhir, dengan `include_usage`. Yang tidak melaporkannya tercatat `unknown`. |

- Satu persetujuan menghasilkan satu permintaan. Tidak ada pengulangan otomatis, model pengganti, atau penghitungan token lewat jaringan, karena ketiganya mengirim isi atau memakai biaya di luar yang disetujui. Parameter `fallbacks` milik Claude karena itu tidak dikirim.
- Jawaban dianggap selesai hanya bila provider mengirim peristiwa penutupnya. Jawaban yang terpotong batas token gagal dengan `OUTPUT_LIMIT`, dan pemakaiannya tetap dicatat.
- Batas satu run cloud: 131.072 token masukan, 8.192 token jawaban, satu panggilan, 300 detik, dan 16 MiB. Masukan diukur dalam byte UTF-8, yang tidak pernah lebih sedikit dari tokennya. Pratinjau karena itu menulis **paling banyak**.
- Alamat dasar adalah nilai yang sama dengan `OPENAI_API_BASE`, misalnya `https://layanan.example/v1`. Yang diterima hanya HTTPS, nama domain publik, port opsional, dan jalur berisi huruf, angka, serta `._~-`. Alamat IP, nama lokal seperti `localhost`, isian pengguna di alamat, query, dan provider yang sudah punya pilihannya sendiri ditolak. Satu ejaan dipakai untuk yang tampil, yang disimpan, dan yang dihubungi. Server model di perangkat sendiri atau jaringan kantor karena itu belum bisa dipakai. Model GGUF lokal melayani kebutuhan itu.
- **Periksa** membaca keterangan model lewat `GET` tanpa mengirim isi. Pada layanan kompatibel, yang dibaca adalah `{alamat dasar}/models`. Qwen Cloud tidak mendokumentasikan alamat untuk itu, jadi kuncinya baru teruji pada pengiriman pertama.
- Proxy dari environment atau OS tidak dipakai, dan VPN yang menjawab DNS dengan alamat `198.18.0.0/15` ditolak. Jaringan kantor yang mewajibkan proxy belum didukung untuk model cloud.
- OpenAI menyimpan log penyalahgunaan sampai 30 hari walaupun `store: false`. `claude-opus-5-6` mensyaratkan retensi data 30 hari. Kunci Gemini tingkat gratis mengizinkan Google memakai isinya untuk mengembangkan produk, dan layar memperingatkannya.

Sumber: OpenAI [streaming](https://developers.openai.com/api/docs/guides/streaming-responses), [penalaran](https://developers.openai.com/api/docs/guides/reasoning), [error](https://developers.openai.com/api/docs/guides/error-codes), [data](https://developers.openai.com/api/docs/guides/your-data) · Claude [streaming](https://platform.claude.com/docs/en/build-with-claude/streaming) · Gemini [generateContent](https://aistudio.google.com/api-reference/generate-content), [error](https://aistudio.google.com/docs/api-errors), [penalaran](https://aistudio.google.com/docs/thinking), [ketentuan](https://ai.google.dev/gemini-api/terms-archive/terms_10_07_25) · DeepSeek [chat](https://api-docs.deepseek.com/api/create-chat-completion), [error](https://api-docs.deepseek.com/quick_start/error_codes), [batas](https://api-docs.deepseek.com/quick_start/rate_limit) · Qwen Cloud [region](https://docs.qwencloud.com/developer-guides/getting-started/regions), [chat](https://www.alibabacloud.com/help/en/model-studio/qwen-api-via-openai-chat-completions), [error](https://www.alibabacloud.com/help/en/model-studio/error-code)

## Katalog dan runtime model

Katalog tertanam di aplikasi, di `crates/local_runtime/src/catalog.rs`. Tiap entri menyimpan repo, commit revisi, nama file, ukuran, SHA-256, lisensi, arsitektur, quantisasi, dan kebutuhan memorinya. Katalog hanya berubah bersama rilis dan tidak disegarkan dari jaringan, karena belum ada sumber bertanda tangan yang bisa dipercaya. Tanggal pemeriksaan terakhirnya tampil di layar. `cargo run -p cosmus-app-core --example katalog` mencocokkan semua entri dengan Hugging Face tanpa mengunduh bobotnya.

Hanya entri katalog yang bisa diunduh. Model lain masuk lewat impor file. COSMUS tidak menyimpan token Hugging Face, jadi model gated harus diunduh sendiri lalu diimpor. Satu model adalah satu file. GGUF yang terbagi menjadi beberapa file ditolak dengan alasannya. [GGUF di Hugging Face](https://huggingface.co/docs/hub/en/gguf) · [Gated models](https://huggingface.co/docs/hub/en/models-gated)

1. **Profil perangkat** dibaca ulang setiap kali diperlukan: RAM total dan tersedia, chip, memori yang dipakai bersama GPU, serta ruang disk di folder model. Nilainya tidak disimpan, karena cepat basi. Di Linux baru ruang disk yang terbaca.
2. **Perkiraan memori** adalah ukuran bobot, ditambah KV cache untuk konteks yang dipakai, ditambah 512 MiB untuk runtime. Model yang tidak menyebut angkanya dihitung dua kali ukuran file. Hasilnya `recommended`, `adjust`, `not_compatible`, atau `unknown`, selalu dengan alasan dan konteks yang disarankan. Bila konteks penuh tidak muat, konteks yang lebih kecil dicoba lebih dulu.
3. **Unduhan** masuk ke file sementara, satu per satu. Ukuran dan SHA-256 yang disebut Hugging Face dicocokkan dengan katalog sebelum isinya diambil. Unduhan yang terputus dilanjutkan bila server mengizinkan. SHA-256 seluruh file dan header GGUF diperiksa sebelum filenya dipindah ke folder model. Selalu tersisa 1 GiB ruang disk. Tidak ada percobaan ulang otomatis.
4. **Uji load** menghitung ulang SHA-256, memuat model, membaca konteks yang disediakan runtime, lalu meminta jawaban paling panjang 16 token untuk satu kalimat tetap. Model yang termuat tetapi tidak menulis apa pun dinyatakan tidak cocok. Model baru bisa dipilih untuk tugas setelah lulus dengan versi runtime yang sekarang.
5. **Runtime** hanya memegang satu model. Model dilepas setelah menganggur, saat workspace ditutup, saat filenya dihapus, atau saat pengguna memintanya. Waktu menganggur bawaannya 5 menit dan bisa diatur dari 1 sampai 60 menit. [Opsi llama-server](https://github.com/ggml-org/llama.cpp/blob/b13706/tools/server/README.md)

Di macOS urutan prosesnya COSMUS, penjaga, `sandbox-exec`, lalu `llama-server`. Kunci sekali pakai dikirim lewat pipa. macOS menolak batas memori dari `setrlimit`, sehingga penjaga membaca memori fisik runtime sepuluh kali per detik dan mematikannya bila melewati batas. Waktu CPU, ukuran file, dan jumlah file terbuka dibatasi oleh kernel.

Di Windows penjaga menjalankan `llama-server.exe` langsung di dalam AppContainer dan job object, lewat `platform_bridge::Cage`. Profil AppContainer didaftarkan saat start dan dihapus saat selesai. Kuncinya dikirim lewat pipa bernama satu arah yang hanya bisa dibaca container itu, dan penjaga memeriksa nomor proses pembacanya. Soketnya tetap Unix socket. `reqwest` tidak mengenalnya di Windows, jadi `egress` membuka sambungannya sendiri dan memakai `hyper` di atasnya. Windows membatasi memori, waktu CPU, dan jumlah prosesnya. Runtime-nya build CPU resmi dari rilis llama.cpp yang sama, ditambah tiga pustaka C++ milik Microsoft di dalam paket rilis. Linux belum punya sandbox, jadi runtime tidak dijalankan di sana.

Runtime tidak boleh hidup lebih lama dari pekerjaannya, dan ada tiga lapis yang menjaganya. Penjaga mematikan runtime saat pipa dari COSMUS tertutup atau saat OS memintanya berhenti. Bila penjaganya dimatikan paksa, COSMUS mematikan seluruh kelompok prosesnya. Bila COSMUS dan penjaga dimatikan paksa bersamaan di macOS, runtime tetap hidup tetapi melepas model dan isi pekerjaannya dari memori setelah 65 menit menganggur. Di Windows sistemnya sendiri yang mematikan runtime begitu penjaganya hilang.

**GPU tidak dipakai di macOS.** Metal membutuhkan tiga izin sandbox yang membuka driver GPU dan kompilator shader kepada file model dari luar. Pada pengukuran di Apple M2, CPU menghasilkan 61 sampai 66 token per detik dan Metal 96 sampai 102, dengan model 0,6B. Selisih itu belum sebanding dengan risikonya. Rinciannya di [matriks platform](10-platform-matrix.md#model-lokal).

## Data, pengukuran, dan konfigurasi

Gunakan database lokal dengan writer terkoordinasi per workspace. Migrasi dan restore lewat repositori penyimpanan. Event tugas dan audit ditulis saat state bisnis berubah. Retensi overlay kantor dibatasi di memori. Kerjakan kompresi aset, deteksi perangkat, model load, dan inferensi di luar thread UI.

- **Presentasi** Ukur p95 frame pada 1280×800 dengan denah, 10 agen, panel inspector, dan pembaruan status kerja.
- **Idle** Telemetri pengujian mengukur CPU rata-rata dan RSS desktop selama 60 detik setelah stabil. Catat proses runtime secara terpisah.
- **Antrean** Satu domain write menghasilkan satu snapshot yang di-coalesce untuk UI. Event token dan keputusan mengikuti commit storage.

Konfigurasi memakai default produk, lalu preferensi pengguna. Kebijakan egress workspace dan paksa offline global merupakan pembatas yang tetap berlaku. Nilai divalidasi saat startup.

Build rilis tidak membaca file `.env` dan hanya mengenali variabel bertanda **rilis** di bawah. Variabel itu hanya dapat memperketat perilaku atau mengatur kinerja. Tidak ada variabel yang dapat mengganti issuer SSO, melewati login, melonggarkan persetujuan, atau mengarahkan data ke folder lain. Build pengembangan membaca semua variabel lewat [.env.example](../.env.example).

| Variabel | Berlaku di | Peran dan batas |
| --- | --- | --- |
| `COSMUS_DEV_SSO_ISSUER`, `COSMUS_DEV_SSO_CLIENT_ID` | Pengembangan | Alamat ESAS dan client publik. `http` hanya untuk loopback, IP privat, dan alamat di baris berikut. |
| `COSMUS_DEV_SSO_PLAIN_HTTP` | Pengembangan | Satu alamat ESAS publik yang boleh memakai `http`, sama persis dengan issuer. Kosong di awal. Lihat [08-sso-integration.md](08-sso-integration.md#konfigurasi). |
| `COSMUS_DEV_DATA_DIR`, `COSMUS_DEV_MODEL_CACHE_DIR` | Pengembangan | Direktori absolut yang dapat ditulis. Tolak path di dalam workspace lain atau symlink yang keluar dari lokasi. Tanpa isian, model disimpan di folder `cache` di dalam folder data. |
| `COSMUS_DEV_RUNTIME_DIR` | Pengembangan | Folder runtime llama.cpp. Tanpa isian dipakai `runtime/macos-arm64` atau `runtime/windows-x64`, yang diisi `scripts/runtime.sh`. Isinya tetap harus sama dengan manifest. Build rilis hanya memakai runtime di dalam paketnya, di `Contents/Resources/runtime` pada macOS dan folder `runtime` di samping executable pada Windows. |
| `COSMUS_DEV_SIMULATOR` | Pengembangan | `true` menambahkan simulator ke pilihan model. Nilai lain berarti mati. Bawaannya mati, supaya jawaban contoh tidak mengisi tugas sungguhan. |
| `COSMUS_LOG_LEVEL` | Rilis | `error`, `warn`, `info`. `debug` dan `trace` hanya di build pengembangan. Redaksi berlaku pada semua level. |
| `COSMUS_FORCE_OFFLINE` | Rilis | Boolean. `true` menutup seluruh egress eksternal termasuk ESAS. Tidak memperpanjang masa tenggang. |
| `COSMUS_MAX_LOCAL_RUNS`, `COSMUS_MAX_CLOUD_RUNS`, `COSMUS_MAX_DOWNLOADS` | Rilis | Default 1, 2, 1. Batas rilis awal 1 run lokal, 1–4 run cloud, dan 1–2 unduhan. Belum dibaca: jumlahnya masih tetap di nilai default. |
| `COSMUS_MAX_CONTEXT_TOKENS` | Rilis | Default 8192, rentang 256–32768. Dipakai yang terkecil dari angka ini, batas model, dan hasil uji load. Hanya untuk model lokal. Nilai di luar rentang membuat COSMUS menolak mulai. |
| `OPENAI_API_KEY`, `OPENAI_API_BASE`, `OPENAI_BASE_URL` | Rilis | Hanya tawaran untuk mengisi kolom koneksi saat **Isi dari OPENAI_API_KEY** ditekan. Tidak menyambungkan, menyimpan, atau mengirim apa pun. Tanpa alamat, kuncinya ditawarkan untuk OpenAI. Aplikasi yang dibuka dari Dock tidak menerima environment terminal. Untuk itu `app_core/src/cli.rs` membaca nama yang sama dari satu file yang dipilih orangnya, misalnya `.zshrc`, `.env`, atau `auth.json` milik Codex. |
| `COSMUS_CONNECT_TIMEOUT_MS`, `COSMUS_RUN_TIMEOUT_MS`, `COSMUS_DB_BUSY_TIMEOUT_MS` | Rilis | Default 10.000, 120.000, 5.000. Rentang masing-masing 1000–60000, 10000–600000, dan 100–15000. Belum dibaca. Run cloud memakai 300 detik, dan run lokal memakai 600 detik ditambah paling lama 120 detik untuk memuat model. |

## Ekstensi workflow perangkat

Crate `workflow_engine` memegang definisi workflow, pertanyaan yang diisi saat run diajukan, dan penyusunan rencana dengan nilai literalnya. Persetujuan diperiksa crate `approval`. Run, jurnal, dan pembatalan disimpan `storage_sqlite`, dan pelaksananya ada di `app_core`. Crate `platform_bridge` berisi adapter per OS untuk menemukan aplikasi, membuka, memfokuskan jendela, membaca elemen, mengisi nilai, dan menekan kontrol terdaftar. Tombol berhenti di menu bar dan pintasan globalnya juga ada di sana. `notifications` dan `telegram_bridge` menjadi sumber event serta adaptor presentasi yang memanggil layanan aplikasi.

```mermaid
flowchart TB
    Start["Desktop atau Telegram"] --> Run["Rencana versi tetap"]
    Notice["Notifikasi"] --> Rules["Aturan triase lokal"]
    Rules --> Offer["Tanda, draf tugas, atau usulan"]
    Offer -->|diajukan orang| Run
    Clock["Jadwal"] -->|usulan| Run
    Run --> Gate["Persetujuan terikat rencana"]
    Gate --> Worker["Executor langkah"]
    Worker --> Bridge["Connector atau UI OS"]
    Worker --> Model["Run model opsional"]
    Bridge --> Check["Verifikasi dan jurnal"]
    Model --> Check
```

- Jadwal mengajukan run atas nama pembuatnya, dan run itu menunggu persetujuan seperti yang lain. Notifikasi paling jauh menjadi draf tugas atau usulan lewat aturan. Usulan baru menjadi run setelah seseorang mengajukannya. Persetujuan untuk menjalankan workflow datang dari desktop. Telegram dapat menyetujui kelas `read_only` bila pemilik mengaktifkannya, dan semua kelas bila chat-nya diizinkan mengelola tim. Untuk aplikasi yang boleh langsung dibaca, perintah orangnya dari chat itu menjadi persetujuan untuk run yang seluruhnya membaca. Pemicu autentik, plan, dan idempotensi disimpan sebelum mengeksekusi.
- Workflow version menyimpan langkah terstruktur. Run menyimpan snapshot tindakan, permission grant, versi policy, stable app ID, target selector, kelas tindakan, dan digest parameter. Preview resolve target dan menampilkan postcondition tanpa mutasi.
- Worker perangkat memegang satu lease otomasi UI per desktop session. Resolusi ulang aplikasi, penanda tangan binari, PID sesuai sesi, jendela, dan elemen dilakukan sebelum efek. Kemampuan yang berubah mengembalikan status yang dapat diperiksa pengguna. Model boleh menyarankan rencana, dan executor hanya menerima langkah allowlist yang sah.
- Senyapkan aktivitas UI latar saat sesi terkunci, fokus hilang tanpa rencana, atau pengguna menghentikan kerja. Simpan efek yang belum dapat dikonfirmasi sebagai `needs_confirmation`. Pemeriksaan postcondition membedakan hasil terverifikasi dari aksi yang baru dicoba.
- Pelaksana menjalankan paling banyak satu langkah pada satu waktu. Ia menunggu aplikasi atau kontrol yang belum muncul paling lama 5 detik, mencarinya lagi tiap 200 milidetik, lalu membaca ulang catatan run sebelum gerbang. Run yang dibatalkan selama menunggu tidak pernah dikirim.
- Yang tersedia sejak M6 adalah workflow yang disusun dan diajukan orang dari desktop, dengan adapter macOS. Sejak M7, usulan dari notifikasi bisa diajukan orang sebagai run. Sejak M8, workflow tanpa isian juga bisa diajukan dengan `/run` di Telegram. Sejak M9, langkahnya bisa disusun dari usulan model dan dijalankan lewat layar. Langkah `task.run_model` dan connector resmi untuk mengendalikan aplikasi belum ada. Di Windows dan Linux, `platform_bridge` menjawab tidak didukung dan tidak melakukan apa pun.
- Status workflow lokal `draft` → `pending_approval` → `queued` → `running` → `succeeded`. Jalur terminal lain `blocked`, `failed`, `cancelled`, dan `needs_confirmation`. Langkah dari `running` dapat masuk `pending_approval` bila scope per langkah memerlukan keputusan baru. Verifikasi dan status semua langkah disimpan pada workspace yang sama.

### Bekerja lewat layar

Untuk aplikasi yang tidak punya connector dan tidak menyebutkan kontrolnya lewat aksesibilitas. Tersedia di macOS sejak M9.

```mermaid
flowchart LR
    Shot["Tangkap satu jendela"] --> Read["Baca di perangkat"]
    Read --> Drop["Lepas gambarnya"]
    Drop --> List["Daftar tulisan bernomor"]
    List --> Plan["Usulan model atau orang"]
    Plan --> Review["Tinjau dan aktifkan"]
    Review --> Gate["Dua belas gerbang per langkah"]
    Gate --> Again["Baca ulang layar"]
    Again --> Act["Klik atau ketik"]
```

- **Tangkap.** `ScreenCaptureKit` mengambil satu jendela milik proses yang lolos pemeriksaan penanda tangan. Tidak ada tangkapan seluruh layar. Ini hanya terjadi setelah pengguna menekan **Periksa aplikasi** atau **Baca aplikasi dan siapkan tugas**, atau untuk langkah yang sudah disetujui.
- **Baca dan lepas.** `Vision` milik macOS mengenali tulisannya tanpa jaringan. Gambarnya hanya hidup di memori, di dalam tipe yang tidak bisa disalin, dan habis saat dibaca. Yang keluar dari `macos_screen.rs` hanya tulisan dan letaknya, kecuali lewat `Desktop::picture` untuk rekaman sesi Kendali AI yang disetujui.
- **Rencana.** Model menerima daftar bernomor dari kontrol dan tulisan yang terlihat, dan menjawab JSON berisi nomor dan aksi. Nomor yang tidak ada, aksi yang belum diizinkan, atau bentuk lain ditolak. Tombol terlarang dan tulisan yang kembar tidak ikut di daftar. Rencananya adalah tugas biasa: baru dijalankan saat pengguna menekan **Jalankan**, dan untuk model cloud tetap lewat pratinjau.
- **Bertindak.** Sebelum setiap efek, layarnya dibaca lagi dan harus ada tepat satu tulisan yang cocok. Bacaan yang lebih tua dari 2 detik tidak dipakai. Klik dikirim hanya bila OS membenarkan bahwa jendela teratas di titik itu adalah jendela yang dibaca. Ketikan dikirim ke PID yang sudah diperiksa, per 16 satuan UTF-16, dan berhenti begitu otomasi dihentikan atau kolom rahasia aktif.
- **Bukti.** Hasilnya `verified` hanya bila tulisan yang diharapkan baru muncul sesudahnya. Selain itu langkahnya `needs_confirmation`.
- Membaca layar memerlukan izin Perekaman Layar. Mengetik dan mengklik juga memerlukan izin Aksesibilitas.

[ScreenCaptureKit](https://developer.apple.com/documentation/screencapturekit/scscreenshotmanager) · [Vision](https://developer.apple.com/documentation/vision/vnrecognizetextrequest) · [Quartz Event Services](https://developer.apple.com/documentation/coregraphics/quartz-event-services)

## Cakupan integrasi menurut OS

| Platform | Otomasi perangkat | Notifikasi |
| --- | --- | --- |
| Windows | Microsoft UI Automation untuk kontrol yang mengekspos pola aksesibilitas. Jalankan pada sesi pengguna dengan integritas biasa. | `UserNotificationListener` dengan izin dan kapabilitas paket yang diperlukan. Uji package identity dan distribusi Windows, termasuk skenario MSIX, sebelum mengklaim dukungan. |
| macOS | `AXUIElement` dengan izin Accessibility untuk target yang dapat dikontrol. Selain itu lewat layar, dengan izin Perekaman Layar. | Kalender dan Pengingat lewat EventKit, dengan izin yang ditanyakan macOS. Notifikasi milik aplikasi lain tidak punya API resmi, jadi tidak dibaca. Spanduk notifikasi COSMUS sendiri lewat `UNUserNotificationCenter` belum ada. |
| Linux | AT-SPI untuk widget yang mendukung. Portal desktop yang menampilkan dialog izin dapat dievaluasi bila operasi membutuhkan input tambahan. | Connector teruji per aplikasi atau desktop. Spesifikasi freedesktop menetapkan antarmuka layanan notifikasi, sehingga ketersediaan pembacaan notifikasi lintas aplikasi diperiksa per desktop. |

Dukungan bersifat kemampuan per aksi dan per aplikasi. Catat versi paket dan izin yang berhasil di matriks rilis. [Microsoft UI Automation](https://learn.microsoft.com/en-us/windows/win32/winauto/entry-uiauto-win32) · [Windows Notification Listener](https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/notification-listener) · [Apple AXUIElement](https://developer.apple.com/documentation/applicationservices/axuielement_h) · [Apple UNUserNotificationCenter](https://developer.apple.com/documentation/usernotifications/unusernotificationcenter/getdeliverednotifications(completionhandler:)) · [AT-SPI](https://gnome.pages.gitlab.gnome.org/at-spi2-core/libatspi/method.Action.do_action.html) · [Desktop Notifications Specification](https://specifications.freedesktop.org/notification/latest/) · [XDG Remote Desktop Portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.RemoteDesktop.html)

## Jaringan Telegram dan event notifikasi

Satu ruang kerja memakai satu bot, dan satu bot melayani satu chat privat. Bagiannya tersebar di empat crate:

- `telegram_bridge` mengubah jawaban Bot API menjadi salah satu perintah yang dikenal, dan menyusun isi pesan yang boleh keluar. Crate ini tidak punya jaringan atau database.
- `egress` memanggil empat metode saja: `getMe`, `getUpdates`, `answerCallbackQuery`, dan `sendMessage`. Yang terakhir memerlukan `RelayPermit` dengan digest yang sama dengan pesannya.
- `approval` menerbitkan `RelayPermit` setelah sesinya diperiksa lagi dan pesannya tercatat sedang dikirim.
- `app_core` menjalankan dua putaran, satu membaca dan satu mengirim. Satu fungsi menentukan untuk siapa bot dibaca: sesi segar, ruang kerja terbuka, orang yang sama dengan yang dipasangkan, dan masih owner atau admin.

`getUpdates` menunggu 25 detik dan diputus paling lama 250 milidetik setelah syarat itu tidak terpenuhi lagi. Hasil perintah, jawabannya, dan letak baca ditulis dalam satu transaksi. Letak baca yang berumur lebih dari 6 hari tidak dipakai, karena Telegram bisa mengacak nomornya setelah seminggu.

Pesan ditandai sedang dikirim sebelum keluar. Yang pasti belum diterima dicoba lagi, paling banyak lima kali. Yang hasilnya tidak pasti menunggu orang. Pesan yang belum terkirim setelah 15 menit dibatalkan.

Untuk chat yang mengelola tim, `storage_sqlite` mengubah `event_journal` menjadi kabar yang hanya memuat ID. Teks dan tombolnya disusun tepat sebelum dikirim, sehingga yang sudah dihapus atau berubah tidak ikut keluar. `app_core` menanyakan run dan pengiriman cloud yang menunggu di putaran yang sama. Tugas yang menyebut sebuah aplikasi langsung dibuat bersama perintahnya di `chat_orders`. `app_core/src/orders.rs` melihat jendelanya di putaran otomasi, di luar kunci database, lalu mengajukan workflow biasa dengan laporan. Yang belum bisa dikerjakan dicoba lagi sampai 24 jam, dan izin yang ditunggunya tampil di halaman Kantor. Untuk aplikasi yang boleh langsung dibaca, putaran yang sama mencatat perintahnya sebagai persetujuan rencana dan langkahnya.

Hanya update `message` dan `callback_query` yang diminta. Pilihan **Tetap menyala** disimpan di registry perangkat dan mati secara bawaan. Bila menyala, menutup jendela hanya menyembunyikannya. Di macOS COSMUS tetap terlihat di Dock dan menu bar, sedangkan di Windows dan Linux jendelanya diperkecil ke bilah tugas. [Telegram Bot API](https://core.telegram.org/bots/api) · [Telegram getUpdates dan webhook](https://core.telegram.org/bots/faq#how-do-i-get-updates)

Notifikasi diproses di perangkat ini, tanpa model dan tanpa jaringan:

| Sumber | Yang diambil | Berjalan di |
| --- | --- | --- |
| Ruang kerja ini | Hasil siap ditinjau, tugas gagal, run yang menunggu persetujuan, run yang perlu verifikasi, run yang selesai, dan run yang gagal atau terhenti | Semua OS, tanpa izin perangkat |
| Kalender | Acara berjam yang dimulai dalam 10 menit | macOS |
| Pengingat | Pengingat yang jatuh tempo dalam 24 jam terakhir | macOS |
| Aplikasi lain | — | Belum didukung di OS mana pun |

- `platform_bridge` membaca Kalender dan Pengingat, dan hanya mengambil ID, judul, serta waktunya. `notifications` membuang yang sensitif dan menyamarkan yang pribadi. `storage_sqlite` menyimpan hasilnya dan menilai aturannya dalam satu transaksi. `app_core` mengatur waktu bacanya.
- Kejadian ruang kerja dibaca tiap detik dari jurnal, dan letak bacanya disimpan bersama notifikasinya. Agenda dibaca tiap 30 detik. Selama aplikasi terkunci, hanya kejadian ruang kerja itu sendiri yang dibaca, dan agenda menunggu kuncinya dibuka. Tidak ada pembacaan setelah sesinya berakhir atau ruang kerjanya ditutup.
- `app_core/src/attention.rs` menghitung yang menunggu dan yang baru terjadi dari jurnal yang sama, terlepas dari sumber Kotak masuk yang dinyalakan. `desktop/src/attention.rs` menjadikannya pemberitahuan OS dan angka di ikon Dock. Keduanya hanya menerima jumlah.
- Notifikasi yang sama hanya disimpan satu kali. Satu sumber menyimpan paling banyak 50 notifikasi per pembacaan dan 200 per hari. Satu aturan membuat paling banyak 20 draf dan usulan per hari.
- macOS memberikan izin kepada aplikasi yang bertanggung jawab atas prosesnya. Karena itu `scripts/jalankan.sh` merakit `target/debug/COSMUS.app` dan membukanya lewat `open`. Alasan izinnya ada di `crates/desktop/macos/Info.plist`. Tanpa bundel itu, COSMUS tidak pernah menampilkan dialog izin Kalender dan Pengingat.
