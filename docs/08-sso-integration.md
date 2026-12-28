# 08 · Integrasi akun SSO-AUTH

SSO-AUTH (ESAS) adalah satu-satunya sumber akun COSMUS. COSMUS tidak menyimpan password, tidak membuat akun lokal, dan tidak punya jalur masuk cadangan. Dokumen ini mengikuti perilaku server pada 25 Desember 2026. Panduan servernya ada di [sso-integration.md](../../SSO-AUTH/docs/sso-integration.md).

## Keputusan

| Hal | Keputusan |
| --- | --- |
| Protokol | OpenID Connect, authorization code dengan PKCE `S256`, lewat browser sistem (RFC 8252) |
| Jenis client | Publik, tanpa secret. Secret di dalam aplikasi desktop selalu bisa diekstrak. |
| Kunci akun | `(issuer, sub)`. Email hanya untuk tampilan karena bisa diganti pemiliknya. |
| Pemisah data | `tenants[].id` dari `userinfo`. Satu workspace terikat ke satu tenant selamanya. |
| Kode katalog | `COSMUS`, sama dengan nama produknya |
| Hak masuk | Izin `cosmus.access` pada tenant workspace tersebut. ESAS menurunkan nama izin ini dari kode katalog. |
| Role di dalam aplikasi | Diatur COSMUS. Klaim `role` ESAS adalah peran console dan tidak dipakai. |
| Offline | Paling lama 7 hari sejak verifikasi terakhir, dengan kemampuan terbatas |
| Keluar dari COSMUS | Mencabut token COSMUS di perangkat ini saja |
| Keluar dari ESAS atau aplikasi lain | COSMUS ikut keluar. Ini perilaku server dan diterima apa adanya. |

## Yang disiapkan di server

Dikerjakan pengelola ESAS, satu kali per lingkungan. Tidak ada perubahan kode SSO-AUTH yang diwajibkan untuk mulai.

1. Tambahkan aplikasi berkode `COSMUS` di katalog lewat panel superadmin, tanpa prasyarat aplikasi lain. Kode katalog terdiri dari 2 sampai 10 huruf besar atau angka.
2. Daftarkan client:

   ```sh
   cargo run -- sso:client "COSMUS" --public --app cosmus \
     --redirect http://127.0.0.1:17811/callback \
     --redirect http://127.0.0.1:23811/callback \
     --redirect http://127.0.0.1:29811/callback
   ```

3. Simpan `client_id` sebagai konfigurasi build. Nilai ini bukan rahasia.
4. Admin tenant mengaktifkan COSMUS dan memberi akses anggota dari console. Sebelum langkah ini, semua login ditolak.

Keempat langkah sudah dikerjakan di database pengembangan pada 25 Desember 2026. COSMUS aktif untuk satu organisasi, dan pemiliknya mendapat role `cosmus.admin`. Anggota yang undangannya belum diterima baru bisa diberi akses setelah menerimanya. Kode katalog ikut membentuk nama izin. Bila kelak diganti, `ACCESS_PERMISSION` di `crates/sso_client/src/tokens.rs` harus ikut diubah, dan tenant yang sudah aktif perlu memberi izin barunya.

Tanpa `--app cosmus`, semua akun terverifikasi bisa masuk dan `userinfo` tidak memuat `tenants`. COSMUS memperlakukan jawaban tanpa `tenants` sebagai salah konfigurasi dan menolak masuk.

Tiga port dipilih di bawah 32768 agar tidak bertabrakan dengan port sementara di Linux, macOS, dan Windows, dan dibuat berjauhan agar satu rentang yang dipesan sistem tidak menutup semuanya. Port acak tidak bisa dipakai karena ESAS mencocokkan `redirect_uri` sama persis, termasuk port.

Firewall di depan SSO-AUTH harus meloloskan `redirect_uri` yang berisi alamat loopback di `GET /oauth/authorize` dan `POST /api/oauth/token`. Aturan bawaan yang menolak `http://` diikuti alamat IP menghentikan login dengan 403 sebelum sampai ke SSO-AUTH. Pengecualiannya cukup untuk isian itu di dua rute itu, karena SSO-AUTH sendiri hanya menerima alamat yang terdaftar sama persis.

Jika COSMUS diberi harga di ESAS, tenant yang lewat masa tenggang tidak lagi muncul di `userinfo` dan penggunanya terkunci. Client publik tidak bisa memakai halaman tagihan maupun API tagihan. Untuk rilis awal, daftarkan COSMUS tanpa harga.

## Alur masuk

```mermaid
sequenceDiagram
    participant U as Pengguna
    participant C as COSMUS
    participant B as Browser sistem
    participant E as ESAS
    U->>C: Masuk dengan akun SSO
    C->>C: Buat state, nonce, verifier. Buka 127.0.0.1:port
    C->>B: Buka /oauth/authorize
    B->>E: Login, 2FA, passkey
    E->>B: Redirect ke 127.0.0.1:port/callback
    B->>C: code, state, iss
    C->>C: Periksa Host, state, iss
    C->>E: POST /api/oauth/token + verifier
    E->>C: access, refresh, id_token
    C->>E: GET /.well-known/jwks.json, /api/oauth/userinfo
    C->>C: Periksa ID token, sub, aud, tenant
    C->>U: Pilih tenant dan workspace
```

1. **Siapkan percobaan.** Buat `state`, `nonce`, dan `code_verifier` masing-masing dari 32 byte CSPRNG OS, dikodekan base64url. Simpan di memori saja. Hanya satu percobaan login aktif. Percobaan baru membatalkan yang lama.
2. **Buka listener.** Coba port 17811, 23811, lalu 29811, hanya pada `127.0.0.1`. Di Windows pakai `SO_EXCLUSIVEADDRUSE`. Jika semuanya terpakai, tampilkan `CALLBACK_PORT_BUSY` beserta tindakan yang bisa dilakukan. Jangan pernah bind ke `0.0.0.0` atau `localhost`.
3. **Buka browser.** Alamat dirakit dari issuer yang tertanam di build. Kirim `scope=openid profile email`, `state`, `nonce`, dan `code_challenge` S256.
4. **Terima callback.** Terima hanya `GET /callback` dengan header `Host` sama persis dengan alamat listener. Batasi 8 KiB per permintaan, 20 permintaan per percobaan, dan 5 detik per koneksi. Bandingkan `state` dalam waktu konstan dan cocokkan `iss`. Permintaan yang tidak cocok dijawab 400 dan percobaan yang sah tetap menunggu.
5. **Jawab browser.** Kirim halaman statis tanpa skrip berisi "Kembali ke COSMUS", dengan `Content-Security-Policy: default-src 'none'`, `Referrer-Policy: no-referrer`, dan `Cache-Control: no-store`. Tutup listener segera setelah callback sah.
6. **Tukar kode.** Kode berlaku 60 detik dan sekali pakai. Kirim satu kali. Jika hasilnya tidak pasti, ulangi login dari awal, karena kode yang dikirim dua kali membuat ESAS mencabut semua token COSMUS milik akun itu.
7. **Periksa ID token**, lihat tabel di bawah. Lalu ambil `userinfo` dan cocokkan `sub` serta `aud`.
8. **Simpan.** Tulis refresh token ke vault, lalu principal, tenant, dan sesi dalam satu transaksi registry. Access token hanya di memori.

Bila langkah 7 atau 8 gagal, cabut token yang sudah telanjur diterbitkan. Login yang ditolak tidak boleh meninggalkan token hidup di server.

**Ganti akun** memakai alur yang sama dengan `prompt=login`. Tanpa parameter itu, browser yang masih masuk ke ESAS langsung mengembalikan akun yang sama. Sesi lama baru ditutup setelah login baru berhasil, sehingga pembatalan tidak mengeluarkan siapa pun. ESAS dapat mengabaikan `prompt=login`, jadi COSMUS memeriksa hasilnya: `auth_time` harus ada dan tidak lebih lama dari awal percobaan ini, dengan toleransi 60 detik. Bila tidak terbukti, ganti akun ditolak dan sesi lama tetap.

Listener ditutup setelah 5 menit. Batas waktu ini wajib karena sebagian kegagalan tidak pernah kembali ke aplikasi. Contohnya, `client_id` atau redirect yang salah menampilkan halaman error ESAS, dan admin yang wajib 2FA tetapi belum memasangnya diarahkan ke `/account`. Layar menunggu menampilkan tombol **Batal**, **Buka browser lagi**, dan petunjuk untuk kasus 2FA.

### Pemeriksaan ID token

| Bagian | Aturan |
| --- | --- |
| Algoritma | Hanya `RS256`. Nilai `alg` dari token tidak menentukan cara verifikasi. |
| Kunci | `kid` ada di JWKS ESAS. Simpan paling lama 5 menit. `kid` tidak dikenal memicu satu pengambilan ulang, paling sering tiap 10 detik. |
| `iss`, `aud` | Sama persis dengan issuer build dan `client_id` COSMUS |
| `exp`, `iat` | Toleransi 60 detik |
| `nonce` | Sama dengan percobaan ini. Hanya ID token pertama yang membawanya. |
| `sub` | Ada dan sama dengan `sub` di `userinfo` |
| `auth_time` | Wajib ada dan baru untuk bukti kehadiran dan ganti akun, dengan toleransi 60 detik dari awal percobaan. Untuk masuk biasa, login lama tetap diterima, tetapi aplikasi dibuka dalam keadaan terkunci. Akun yang baru pertama kali masuk di perangkat ini langsung terbuka, karena belum ada datanya. |

## Token dan refresh

| Token | Umur di server | Tempat di COSMUS |
| --- | --- | --- |
| Access token | 15 menit | Memori, tipe yang tidak bisa dicetak, dihapus saat tidak dipakai |
| Refresh token | 30 hari, sekali pakai | Vault OS, satu entri per sesi |
| ID token | 15 menit | Tidak disimpan setelah klaimnya diperiksa |

ESAS menganggap refresh token yang dikirim dua kali sebagai kebocoran dan mencabut **semua** token COSMUS milik akun itu, termasuk di laptop lain. Karena itu:

- Hanya satu proses COSMUS per profil OS, dijaga lock file eksklusif. Proses kedua memfokuskan jendela yang ada lalu keluar.
- Semua refresh melewati satu tugas. Pemanggil lain menunggu hasil yang sama.
- Panggil `userinfo` lebih dulu, juga saat belum ada access token. Refresh token hanya dikirim setelah ESAS terbukti menjawab, sehingga jaringan yang putus tidak menghabiskan token sekali pakai.
- Sebelum mengirim, tulis `refresh_state=in_flight`. Sesudah menerima, simpan token baru ke vault, lalu ubah ke `ready`, baru kemudian token baru boleh dipakai.
- Koneksi yang gagal sebelum permintaan terkirim boleh diulang.
- Jika permintaan sudah terkirim tetapi jawabannya hilang, atau aplikasi berhenti saat `in_flight`, tandai `lost`. **Jangan mengirim token lama lagi.** Minta pengguna masuk ulang di perangkat ini. Perangkat lain tidak terganggu, dan masa tenggang offline tetap berlaku.

## Keadaan sesi

```mermaid
stateDiagram-v2
    [*] --> signed_out
    signed_out --> online: login sah
    online --> offline_grace: 90 detik tanpa verifikasi
    offline_grace --> online: userinfo sah
    offline_grace --> expired: lewat 7 hari atau jam mundur
    online --> revoked: ditolak ESAS
    offline_grace --> revoked: ditolak ESAS
    online --> signed_out: pengguna keluar
    offline_grace --> signed_out: pengguna keluar
    expired --> signed_out: masuk ulang
    revoked --> signed_out: masuk ulang
```

COSMUS memanggil `userinfo` saat mulai, tiap 60 detik selama proses hidup termasuk di tray, saat perangkat bangun dari tidur, dan tepat sebelum aksi perangkat pertama dalam sebuah run. Selama sesi tidak segar, jaraknya menjadi 15 detik agar jaringan yang pulih cepat dikenali. COSMUS tidak memantau perubahan jaringan dari OS. Jarak antar panggilan paling sedikit 10 detik. Sesi disebut **segar** bila verifikasi terakhir berhasil paling lama 90 detik lalu.

Sesi `expired` tidak dilanjutkan meskipun refresh token mungkin masih berlaku. Pengguna masuk ulang lewat browser, lalu refresh token lama dicabut. Aturan ini membuat batas 7 hari tidak bergantung pada umur token di server.

### Mengartikan jawaban server

| Jawaban | Arti | Tindakan |
| --- | --- | --- |
| `userinfo` 200, tenant workspace ada | Akses sah | Perbarui waktu verifikasi dan daftar tenant |
| `userinfo` 200, tenant workspace hilang | Akses ke satu tenant dicabut | Kunci workspace tenant itu saja |
| `userinfo` 200, `sub` atau `aud` berbeda | Token tertukar atau server salah | Tutup sesi, catat peristiwa keamanan |
| `userinfo` 401 | Access token habis atau akses dicabut | Refresh satu kali, lalu ulangi `userinfo` satu kali |
| `userinfo` 401 setelah refresh | Tidak ada tenant yang memberi akses | `revoked` |
| Token 400 `invalid_grant` | Logout, ganti password, akun ditangguhkan, atau token dipakai ulang | `revoked` |
| Token 401 `invalid_client` | Client dinonaktifkan pengelola | `revoked` dengan pesan khusus |
| 429 | Terlalu sering | Tunggu sesuai `Retry-After`, minimal 60 detik |
| 5xx, timeout, DNS, TLS gagal | Tidak ada keputusan dari ESAS | Tetap di jalur `offline_grace`. Kegagalan TLS tidak boleh dilewati pengguna. |

ESAS tidak memberi tahu alasan pencabutan kepada COSMUS, dan desktop tidak dapat menerima back-channel logout karena tidak punya alamat publik. Akibatnya COSMUS tidak bisa membedakan logout biasa dari akun yang dihapus. Data karena itu dikunci, tidak dihapus.

### Yang boleh dilakukan per keadaan

| Kelas perintah | Segar | `offline_grace` | Aplikasi terkunci | `expired`, `revoked`, `signed_out` |
| --- | --- | --- | --- | --- |
| Baca workspace, denah, daftar | Ya | Ya | Tidak | Tidak |
| Menulis tugas dan jadwal, tinjauan hasil | Ya | Ya | Tidak | Tidak |
| Aturan lokal dan GGUF yang sudah diantrekan, dijadwalkan, atau ditandai mulai sendiri | Ya | Ya | Ya, tanpa menampilkan apa pun | Tidak |
| Usulan run dari jadwal | Ya | Ya | Ya, dan menunggu persetujuan | Tidak |
| Model cloud, unduhan model | Ya | Tidak | Run yang sudah terkirim boleh selesai, yang masih antre menunggu dibuka | Tidak |
| Workflow perangkat dan persetujuannya | Ya | Tidak | Tidak | Tidak |
| Laporan Telegram berisi metadata | Ya | Tidak | Ya | Tidak |
| Kabar dan hasil kerja ke chat yang mengelola tim, dan meninjaunya dari sana | Ya | Tidak | Ya | Tidak |
| `/run`, membaca aplikasi, dan persetujuan lewat Telegram | Ya | Tidak | Tidak | Tidak |
| Grant aplikasi, izin cloud, pairing, membership, ekspor dan pemulihan cadangan | Ya, dengan bukti kehadiran | Tidak | Tidak | Tidak |
| **Hentikan otomasi**, keluar | Ya | Ya | Ya | Ya |
| Perkenalan sistem, dan mencatat bahwa sudah dilihat | Ya | Ya | Tidak | Ya |
| Panduan mulai dan tur menu, dan mencatat bahwa sudah selesai | Ya | Ya | Tidak | Tidak |

Penyerang yang memblokir ESAS tetapi membiarkan internet lain hanya memperoleh kemampuan kolom `offline_grace`. Tidak ada aksi keluar perangkat pada kolom itu.

### Saat sesi ditutup

Urutannya tetap, dan setiap langkah dijalankan meski langkah sebelumnya gagal:

1. Tolak perintah baru dan naikkan epoch penghentian.
2. Cabut semua approval yang tertunda atau belum dipakai.
3. Hentikan antrean, runtime model, listener Telegram, dan unduhan.
4. Hapus access token dan kunci database dari memori, tutup semua database.
5. Hapus refresh token dari vault. Untuk logout oleh pengguna, panggil dulu `POST /api/oauth/revoke` dengan `client_id` dan `token`. Jika offline, simpan permintaan pencabutan di registry dan kirim saat online.
6. Tampilkan layar masuk. Data dan DEK tetap ada, sehingga akun yang sama dapat melanjutkan.

Jangan memanggil `/oauth/logout`. Alamat itu mengeluarkan pengguna dari semua aplikasi. Untuk laptop yang hilang, pengguna keluar dari console ESAS, yang mencabut token di semua perangkat.

### Jam perangkat

Masa tenggang dihitung dari `last_verified_at_ms`. Catat jam tertinggi yang pernah terlihat pada `clock_high_water_ms`, paling jarang tiap 5 menit. Bila jam sistem mundur lebih dari 5 menit dari catatan itu, masa tenggang berakhir dan verifikasi online diperlukan. Selama proses hidup gunakan jam monotonik.

## Akun, tenant, dan workspace

- `principals.id` adalah UUIDv5 dari issuer dan `sub`, sehingga sama di semua perangkat.
- Akun yang membuat workspace menjadi owner. Tenant dipilih saat pembuatan dan tidak dapat dipindahkan.
- Akun lain yang masuk di profil OS yang sama tidak melihat workspace tersebut, bahkan judulnya. Untuk pemisahan yang kuat antar orang, gunakan akun OS berbeda.
- `app_role=admin` ditampilkan sebagai informasi. Klaim itu tidak otomatis memberi role di workspace milik orang lain.
- Rilis awal tidak menyinkronkan workspace antar perangkat. Role selain owner sudah ada di skema, tetapi baru berguna setelah ada sinkronisasi.

## Bukti kehadiran lewat login ulang

Dipakai bila verifikasi OS (Touch ID, password macOS, atau Windows Hello) tidak tersedia, termasuk baseline Linux. Cara ini membutuhkan internet. Semua tindakan yang memerlukannya memang hanya tersedia saat sesi segar, kecuali membuka kunci. Untuk membuka kunci saat offline tersedia [PIN kunci aplikasi](06-security.md#identitas-dan-batas-kepercayaan).

1. Buka alur masuk dengan `prompt=login`, `state` dan `nonce` baru, untuk satu tujuan dan satu objek.
2. ESAS meminta pengguna membuktikan diri lagi, lalu menerbitkan kode baru.
3. Terima hanya bila `sub` sama dengan sesi aktif dan `auth_time` tidak lebih lama dari saat tantangan dibuat, dengan toleransi 60 detik.

Pemeriksaan `auth_time` wajib dilakukan COSMUS. Tanpa itu, parameter `prompt` yang dibuang di tengah jalan tidak akan ketahuan. Setelah berhasil, cabut token hasil login ulang ini. Sesi utama tidak berubah.

## Konfigurasi

| Nilai | Rilis | Build pengembangan |
| --- | --- | --- |
| Issuer | Tertanam saat build, wajib `https` | `COSMUS_DEV_SSO_ISSUER`, sama persis dengan `APP_URL` SSO-AUTH. `http` hanya untuk loopback, alamat IP privat, dan alamat yang disebut `COSMUS_DEV_SSO_PLAIN_HTTP`. |
| `client_id` | Tertanam saat build | `COSMUS_DEV_SSO_CLIENT_ID` |
| Port callback | Tertanam | Sama |

`COSMUS_DEV_SSO_PLAIN_HTTP` adalah pengecualian yang diputuskan pemilik pada 28 Desember 2026, selama server ESAS-nya belum punya HTTPS. Isinya satu alamat yang harus sama persis dengan issuer. Alamat lain tetap ditolak, dan build rilis menolak `http` walau alamatnya tertanam. Selama dipakai, sandi, token, dan kunci penanda tangan lewat internet tanpa enkripsi, sehingga orang di jalurnya bisa membaca atau memalsukannya. Alamat servernya hanya ditulis di `.env`, tidak di kode atau dokumen. Kosongkan lagi begitu server punya HTTPS.

Akun dan workspace terikat pada issuer. Mengganti alamat berarti akun baru tanpa workspace lama, dan cadangan lama tidak bisa dipulihkan ke akun itu. Data lama tetap ada dan terbuka lagi bila alamatnya dikembalikan.

Build rilis mengabaikan variabel tersebut dan tidak membaca file `.env`. Tanpa aturan ini, siapa pun yang bisa menaruh satu file dapat mengarahkan login ke server palsu. Build pengembangan memakai nama aplikasi, folder data, dan entri vault yang terpisah, serta menampilkan label **Pengembangan** di semua layar.

## Profil uji coba tanpa SSO

Build dengan fitur `pilot` tidak menghubungi ESAS. `Sessions` menerima satu `Entitlement`, yaitu lisensi yang tersimpan di vault, dan menanyakannya setiap kali `authorize` dipanggil. Lisensi yang tidak berlaku menghasilkan `SignedOut`, sama seperti token yang dicabut. Issuer-nya `https://pilot.cosmus.invalid`, sehingga akunnya tidak pernah sama dengan akun ESAS. Login, refresh, `userinfo`, masa tenggang, dan bukti kehadiran lewat browser tidak ada di profil ini. Aturannya di [12-pilot-macos.md](12-pilot-macos.md).

## Usulan untuk SSO-AUTH

Tidak dikerjakan dari proyek ini. Nomor S1 disarankan selesai sebelum rilis publik.

| ID | Temuan | Usulan |
| --- | --- | --- |
| S1 | `/oauth/authorize` menerbitkan kode tanpa layar persetujuan. Bila browser masih masuk ke ESAS, program lokal lain dapat memakai `client_id` COSMUS dan menerima token atas nama pengguna. Token itu membuka nama, email, dan daftar tenant, bukan data COSMUS. | Untuk client publik, tampilkan "Masuk ke COSMUS di perangkat ini?" sebelum kode diterbitkan, sesuai RFC 8252 bagian 8.6. |
| S2 | Admin yang wajib 2FA diarahkan ke `/account` dan permintaan loginnya hilang. | Simpan permintaan semula dan lanjutkan setelah 2FA terpasang. |
| S3 | Pengguna tidak bisa mencabut satu perangkat saja. | Tampilkan daftar sesi per aplikasi di halaman akun. |

## Pengujian

`scripts/uji_sso.py` menjalankan 19 skenario terhadap SSO-AUTH asli dalam sekitar 75 detik. Skrip itu menyalakan salinan server dengan database, port, dan kunci sendiri, lalu menghapus semuanya. Server pengembangan yang sedang dipakai tidak disentuh.

Gunakan server ESAS palsu di dalam proses tes untuk semua kasus tabel di atas, lalu satu uji asap terhadap SSO-AUTH lokal per OS. Minimal: `state`, `iss`, `Host`, `nonce`, `aud`, `kid`, dan `alg` yang salah, callback ganda, semua port terpakai, refresh bersamaan dari 50 pemanggil, jawaban refresh hilang, proses dimatikan pada setiap langkah refresh, pencabutan saat run berjalan, dua tenant dengan satu dicabut, jam mundur, serta tidur dan bangun setelah lebih dari 7 hari.
