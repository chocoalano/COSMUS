# 06 · Keamanan dan kontrol

Dua janji yang harus tetap benar, apa pun yang terjadi pada bagian lain:

1. **Tidak ada aksi pada aplikasi lain dan tidak ada data kerja yang keluar tanpa persetujuan pengguna yang terikat pada aksi atau isi itu.**
2. **Tidak ada data workspace yang terbuka tanpa akun SSO-AUTH yang berhak.**

Empat jenis lalu lintas berjalan tanpa persetujuan per kejadian, karena pengguna mengaktifkannya lebih dulu dan isinya terbatas: verifikasi sesi ke ESAS, unduhan model yang dimulai pengguna, laporan metadata Telegram yang diaktifkan pemilik, serta kabar dan hasil kerja ke chat Telegram yang diizinkan [mengelola tim](#mengelola-tim-dari-telegram).

Alasan setiap kontrol, serangan yang dicegah, dan batas yang tersisa ada di [model ancaman](09-threat-model.md). Detail akun ada di [integrasi SSO](08-sso-integration.md).

## Identitas dan batas kepercayaan

Identitas pengguna adalah akun SSO-AUTH `(issuer, sub)`. Akun OS hanya menentukan vault dan folder data mana yang tersedia, bukan siapa penggunanya. Setiap command membawa `VerifiedSession`, yaitu tipe yang hanya dapat dibuat oleh layanan sesi setelah memeriksa keadaan sesi, tenant, membership, role, kanal, dan kunci aplikasi. Handler tanpa parameter ini tidak dapat didaftarkan pada command registry, kecuali daftar pendek berikut: mulai masuk, batal masuk, status sesi, keluar, dan **Hentikan otomasi**.

Pemeriksaan diulang pada saat dipakai, bukan hanya saat command diterima. Job yang menunggu di antrean memeriksa ulang sesi, membership, dan epoch penghentian tepat sebelum bekerja.

Aplikasi terkunci saat dimulai, setelah 15 menit tanpa input, saat OS terkunci, dan saat perangkat tidur. Di macOS, input di aplikasi lain ikut dihitung, karena orangnya masih di depan perangkat. COSMUS hanya menanyakan sudah berapa lama tidak ada input, tanpa tombol, posisi, atau nama aplikasinya. Klik dan ketikan yang dikirim COSMUS sendiri tidak dihitung, dan OS yang tidak bisa menjawab membuat COSMUS hanya menghitung input di jendelanya sendiri. Pengguna dapat memilih 1 sampai 60 menit di Pengaturan dan tidak dapat mematikannya. Pilihan itu hanya bisa diubah saat aplikasi terbuka, berlaku untuk perangkat, dan tercatat di registry. Membuka kunci memakai bukti kehadiran. Login SSO memenuhinya hanya bila `auth_time` membuktikan bahwa orangnya baru memasukkan kredensial untuk percobaan ini. Browser yang masih mengingat login lama membuat COSMUS masuk dalam keadaan terkunci, dan ganti akun tanpa bukti itu ditolak.

Bila verifikasi OS tidak tersedia, login ulang SSO membutuhkan internet. Untuk itu pengguna membuat PIN kunci aplikasi minimal enam digit saat online. PIN disimpan sebagai Argon2id di vault, hanya berlaku untuk membuka kunci, dan tidak sah sebagai bukti kehadiran untuk tindakan apa pun. Lima kesalahan mematikan PIN sampai login SSO berikutnya. Tanpa PIN dan tanpa verifikasi OS, aplikasi yang terkunci hanya bisa dibuka saat online.

Proses lain yang berjalan sebagai pengguna OS yang sama, administrator perangkat, dan OS yang sudah dikuasai penyerang berada di luar batas yang bisa dijamin aplikasi. Kontrol di bawah memperkecil akibatnya, tidak menghilangkannya.

## Role dan penegakan hak

| Kemampuan | Owner | Admin | Operator | Reviewer | Viewer |
| --- | --- | --- | --- | --- | --- |
| Baca data workspace sesuai scope, salin atau simpan hasilnya ke file | Ya | Ya | Ya | Ya | Ya |
| Ubah tampilan kantor dan kurangi gerakan | Ya | Ya | Ya | Ya | Ya |
| Buat/edit proyek dan tugas, tandai notifikasi, mulai/batal run yang diizinkan | Ya | Ya | Ya | — | — |
| Setujui pengiriman ke model cloud untuk run sendiri | Ya | Ya | Ya | — | — |
| Putuskan review hasil kerja | Ya | Ya | — | Ya | — |
| Atur koneksi model, workflow, target aplikasi, sumber dan aturan notifikasi, Telegram | Ya | Ya | — | — | — |
| Tinjau versi workflow agar dapat diaktifkan | Ya | Ya | — | — | — |
| Buat permintaan workflow perangkat, termasuk dari usulan notifikasi | Ya | Ya | Ya | — | — |
| Beri/tolak approval perangkat yang memenuhi policy | Ya | Ya | — | Ya | — |
| Tambah, ubah, dan keluarkan agen dan peran, ekspor riwayat | Ya | Ya | — | — | — |
| Ubah membership, ekspor dan pulihkan cadangan | Ya | — | — | — | — |
| Hentikan otomasi | Ya | Ya | Ya | Ya | Ya |
| Lepaskan penghentian otomasi | Ya | Ya | — | — | — |

Semua di luar tabel ditolak. `owner` terakhir harus tetap aktif. Role tidak pernah diambil dari payload, isi dokumen, keluaran model, atau klaim `role` ESAS. [OWASP Authorization Cheat Sheet](https://cheatsheetseries.owasp.org/cheatsheets/Authorization_Cheat_Sheet.html)

## Tidak ada eksekusi tanpa persetujuan

### Yang tidak pernah ada di COSMUS

- Tidak ada shell, terminal, interpreter, `eval`, makro, plugin, atau aksi yang menerima perintah bebas. Daftar aksi tertutup pada sebelas `action_key` di [kontrak API](04-api-contract.md).
- Tidak ada mode "setujui semua", "selalu izinkan", "ingat pilihan ini", atau persetujuan otomatis berdasarkan waktu, reputasi, atau skor model. Yang paling dekat adalah **Langsung baca** dan **Kendali AI**. Tiap pembacaan **Langsung baca** tetap berasal dari satu perintah orangnya, dan tiap sesi **Kendali AI** hanya berlaku untuk satu tujuan, satu aplikasi, dan batas yang tampil saat disetujui. Aturannya di bagian dengan nama itu.
- Tidak ada workflow yang berjalan tanpa orang yang memintanya. Jadwal, notifikasi, Telegram, dan model paling jauh menghasilkan draf atau run berstatus `pending_approval`. Yang boleh mulai tanpa orang hanya tugas di perangkat ini: aturan dan model lokal, tanpa jaringan dan tanpa menyentuh aplikasi lain.
- Tidak ada tool yang bisa dipanggil model. Keluaran model adalah teks atau JSON yang divalidasi, disimpan sebagai hasil atau usulan. Di **Kendali AI** usulannya paling banyak tiga langkah dari daftar yang tertutup, dan kode yang memutuskan apakah masing-masing dijalankan, ditanyakan, atau ditolak.
- Tidak ada argumen baris perintah, URL, atau file dari pengguna maupun model pada `app.launch`. File skrip dan pintasan ditolak.

### Selama pengguna pergi

| Tetap berjalan | Menunggu orangnya |
| --- | --- |
| Tugas aturan dan model lokal yang sudah diantrekan, dijadwalkan, atau ditandai mulai sendiri | Setiap persetujuan rencana dan langkah, selain **Langsung baca** dan **Kirim** untuk satu balasan |
| Usulan run dari jadwal, dan usulan atau draf dari aturan Inbox | Setiap pengiriman ke model cloud, kecuali yang dijawab dengan **Kirim ke cloud** di chat yang mengelola tim |
| Pemeriksaan sesi, cadangan otomatis, dan laporan metadata Telegram yang diaktifkan pemilik | Tinjauan hasil, dan semua yang sesudahnya. Di chat yang mengelola tim, hasil dari perangkat ini bisa ditinjau selagi terkunci |

Kolom kiri membutuhkan sesi yang masih berlaku dan role yang masih mengizinkan, dan berhenti saat pengguna keluar. Layar yang terkunci tetap tidak menampilkan apa pun dari pekerjaannya.

Sesudah COSMUS dibuka lagi, kolom kiri berlanjut di balik layar yang terkunci hanya untuk ruang kerja yang chat-nya mengelola tim. Pemilik memutuskannya pada 27 Desember 2026. COSMUS membuka ruang kerja itu sendiri satu kali, selama komputernya tidak terkunci, sesinya segar, dan kuncinya belum pernah dibuka sejak COSMUS dimulai. Bila ada beberapa ruang kerja seperti itu, atau orangnya sudah menutupnya, COSMUS menunggu orangnya. Risikonya diterima dengan sadar: siapa pun yang bisa membuka komputernya dapat membuat COSMUS mulai bekerja.

### Kelas risiko dan persetujuan

| Kelas | Contoh | Persetujuan yang diperlukan |
| --- | --- | --- |
| Rutinitas lokal | Triase, menyiapkan draf, menyusun preview, aktivitas agen | Aturan yang diaktifkan pemilik. Berhenti pada draf atau usulan. |
| `read_only` | Membaca kontrol atau layar dari aplikasi terdaftar yang sudah terbuka | Satu persetujuan untuk snapshot rencana. Desktop secara bawaan. Telegram hanya bila pemilik mengaktifkannya untuk pairing itu. |
| `ui_write` | Membuka atau memfokuskan aplikasi, mengisi field, memilih dari daftar, menekan tombol, Tab, atau Escape, menggulir | Persetujuan rencana, **lalu** persetujuan per langkah. Di desktop bukti kehadirannya berlaku 5 menit untuk run yang sama. Di chat yang mengelola tim, tombol sekali pakai untuk langkah itu. |
| `external_send` | Menerbitkan atau mengirim data ke luar, setiap klik atau ketikan lewat layar, setiap Enter, setiap perubahan di sebuah situs, dan membuka dokumen | Persetujuan rencana, **lalu** persetujuan per langkah. Di desktop dengan bukti kehadiran baru khusus langkah itu. Di chat yang mengelola tim, tombol sekali pakai untuk langkah itu. Satu balasan percakapan disetujui dengan satu tombol. |
| Pengiriman ke model cloud | Run tugas dengan rute `cloud` | Persetujuan per run yang terikat pada isi persis yang akan dikirim. Workflow tidak bisa memanggil model sendiri. Laporan dari yang dibaca workflow menjadi tugas biasa, dan mulai sendiri hanya di model perangkat ini. |
| **Kendali AI** | Satu tujuan di satu aplikasi, langkahnya dipilih model | Satu bukti kehadiran di desktop untuk tujuan, aplikasi, model, alamat, dan batasnya. Langkah yang mengirim ditanyakan satu per satu dengan bukti kehadiran baru. |

Kelas risiko dihitung dari registry aksi dan parameter aktual. Bila ragu, naikkan kelasnya. Pemanggil, workflow, dan model tidak dapat menurunkannya.

Boleh tidaknya sebuah tombol ditekan dinilai dari namanya, jenis kontrolnya, jendelanya, dan tulisan di sekitarnya, tepat sebelum efek. Pembayaran, transfer, penghapusan, login, dan perubahan pengamanan ditolak di aplikasi mana pun, juga bila tombolnya hanya bertuliskan **OK** atau **Ya**. Yang boleh hanya keluar dari dialog itu. Nama dokumen seperti **Sales Order** dan **Barang Masuk** tidak ditolak karena katanya. Bila sekitarnya tidak bisa dibaca dan nama tombolnya tidak menyebut akibatnya, langkah ditahan.

Satu pengecualian, diputuskan pemilik pada 27 Desember 2026: percakapan boleh dibuka **untuk dibaca** walaupun namanya, cuplikan pesannya, atau pesan di dekatnya menyebut kata seperti "bayar" atau "hapus". Pengecualian ini hanya berlaku untuk kunjungan ke percakapan, dan hanya untuk baris yang waktunya terlihat di kolom daftar itu. Baris di dalam dialog, baris yang seluruh namanya sebuah kata tombol seperti **Hapus** atau **OK**, dan tombol yang menurut aplikasinya melakukan sesuatu pada percakapannya tetap ditolak. Menekan, mengetik, dan mengirim tidak ikut. Risikonya diterima dengan sadar: aplikasi yang meniru daftar percakapan bisa membuat COSMUS mengklik baris yang salah.

### Isi sebuah persetujuan

Permintaan persetujuan dibuat ketika pengguna membuka run yang menunggu, bukan ketika run dibuat. Run dari Telegram, jadwal, atau notifikasi karena itu bisa menunggu lama tanpa membuat persetujuan yang menganggur. Untuk chat yang mengelola tim, pertanyaannya dikirim satu kali begitu ada yang menunggu, selagi desktopnya tidak terkunci dan otomasi diizinkan.

Satu persetujuan terikat pada akun SSO, sesi, workspace, run, versi workflow, digest rencana, digest langkah, kelas risiko, kanal, epoch penghentian, dan waktu kedaluwarsa. Masa berlaku paling lama 5 menit dan hanya bisa dipakai sekali. Persetujuan hangus ketika salah satu dari ini terjadi:

- parameter, target, versi, urutan langkah, atau grant aplikasi berubah;
- sesi SSO berganti, tidak lagi segar, atau dicabut;
- aplikasi atau OS terkunci, atau aplikasi dimulai ulang;
- **Hentikan otomasi** ditekan;
- masa berlaku habis.

Run yang berhenti di sela langkah bisa dilanjutkan dari langkah pertama yang belum selesai. Lanjutannya adalah run baru: rencananya disetujui lagi, dan setiap langkah tulisnya juga. Selama ada langkah yang hasilnya belum pasti, tombolnya tidak ada.

### Dua belas gerbang sebelum efek

Executor menjalankan semua pemeriksaan ini secara berurutan tepat sebelum setiap langkah. Satu kegagalan menghentikan run.

1. Penghentian otomasi tidak aktif, dan epoch sama dengan epoch run. Untuk **Langsung baca** dan satu balasan yang disetujui dengan **Kirim**, yang dihitung hanya penghentian oleh orangnya, bukan karena COSMUS terkunci atau baru dibuka.
2. Sesi SSO segar dan `session_id` sama dengan sesi yang menyetujui.
3. OS dan aplikasi tidak terkunci, dan sesi OS adalah sesi yang interaktif. Untuk **Langsung baca** dan satu balasan yang disetujui dengan **Kirim**, COSMUS boleh terkunci. OS-nya tidak.
4. Penyetuju masih anggota aktif dengan role yang tepat.
5. Digest rencana yang dihitung ulang sama dengan yang disetujui.
6. Digest langkah yang dihitung ulang dari nilai literal sama dengan yang disetujui.
7. Persetujuan rencana sudah dikonsumsi, dan persetujuan langkah ada untuk kelas selain `read_only`.
8. Bukti kehadiran cocok dengan tujuan, objek, akun, sesi, dan masa berlaku.
9. Aplikasi target aktif, versi grant sama, penanda tangan binarinya cocok, dan aplikasi tidak ada di daftar terlarang yang tertanam. Daftar diperiksa ulang di sini, tidak hanya dari kolom database.
10. Jendela dan kontrol ditemukan ulang, tepat satu yang cocok, dan bukan field rahasia. Untuk langkah layar, jendela, ukuran, dan letaknya harus sama dengan saat pertanyaannya diajukan (`target_moved`), bila targetnya terlihat saat itu.
11. Hanya satu run otomasi aktif, paling banyak 20 langkah dan 10 menit kerja per run. Waktu menunggu jawaban orang dibatasi terpisah, yaitu tujuh hari.
12. Persetujuan dikonsumsi dan langkah ditandai `dispatching` dalam satu transaksi, lalu barulah efek dijalankan.

Gerbang 7, 8, 9, dan 12 juga dipaksakan trigger database. Di kode Rust, fungsi yang menghasilkan efek hanya menerima `ApprovedStep`, tipe tanpa konstruktor publik yang hanya keluar dari gerbang ini dan habis terpakai saat digunakan. Bentuknya ada di [arsitektur](02-architecture.md).

Workflow bertahap tidak menambah jalan lain menuju efek. Nilai yang dibaca dari sebuah aplikasi hanya bisa mengisi satu kolom teks di langkah sesudahnya. Nilai itu tidak pernah memilih aplikasi, kontrol, aksi, atau jumlah pengulangan. Tahap berikutnya adalah run baru dengan rencana, digest, dan persetujuan sendiri, dan nilainya sudah tertulis di sana sebelum ditanyakan. Persetujuan tahap sebelumnya tidak berlaku untuknya. Nilai yang tidak ditemukan, yang cocok lebih dari satu, yang salah jenis, yang tidak memenuhi syarat, atau yang teksnya terpotong mengakhiri run tanpa usulan baru.

Efek yang tidak pasti ditandai `needs_confirmation` dan tidak pernah diulang otomatis. Jeda antara gerbang 10 dan efek tidak bisa dibuat nol. Karena itu kontrolnya dibaca ulang tepat sebelum ditekan atau diisi, dan postcondition selalu diperiksa sesudahnya.

`ApprovedStep` punya dua batas waktu. Langkahnya harus dimulai dalam 5 detik setelah gerbang. Setelah dimulai, waktunya 10 detik ditambah 15 milidetik untuk setiap satuan UTF-16 yang diketik, paling lama 40 detik. Membuka percakapan dan mengirim balasan punya batasnya sendiri, karena percakapannya mungkin harus dicari dulu: satu percakapan yang disebut orangnya mendapat tambahan 35 detik untuk menggulir daftarnya, satu langkah berisi beberapa percakapan paling lama 240 detik, dan satu balasan paling lama 95 detik. Selama langkah berjalan, penghentian, kunci, pembatalan, dan sesi diperiksa setiap 100 milidetik. Bila salah satunya berubah, sisanya tidak dikerjakan. Ketikan yang baru sebagian masuk dicatat `partial` dan berakhir **Perlu verifikasi**.

### Bukti kehadiran

Klik saja bisa dipalsukan program lain. Bukti kehadiran memastikan orangnya yang bertindak.

| Platform | Cara utama | Cadangan |
| --- | --- | --- |
| macOS | LocalAuthentication: Touch ID, Apple Watch, atau password akun | Login ulang SSO |
| Windows | Windows Hello lewat `UserConsentVerifier` | Login ulang SSO |
| Linux | Login ulang SSO | Polkit bila paketnya dipasang dengan kebijakan sistem |

Diperlukan untuk `ui_write`, `external_send`, mengaktifkan aplikasi target, mengizinkan cloud, menghubungkan provider, setiap pengiriman ke model cloud, memasangkan Telegram, mengubah membership, ekspor dan pemulihan cadangan, menghapus workspace, membuka kunci, dan melepas penghentian. Dua pengecualian berlaku di chat yang mengelola tim: langkah `ui_write` dan `external_send`, serta pengiriman ke model cloud, dijawab dengan tombolnya. Izin itu sendiri diberikan dengan bukti kehadiran. PIN kunci aplikasi hanya berlaku untuk membuka kunci. Hasilnya terikat pada satu tujuan dan satu objek, berlaku paling lama 5 menit, dan tidak dapat dipindahkan. Teks alasan pada dialog OS menyebut tindakan sebenarnya.

### Jendela persetujuan

- Tampilkan nilai literal lengkap yang akan ditulis atau dikirim. Nilai panjang dapat digulir dan tidak dipotong diam-diam. Tombol **Setujui** baru aktif setelah seluruh nilai pernah terlihat.
- Tampilkan karakter tak terlihat, pengubah arah teks, dan huruf mirip sebagai penanda yang jelas. Alamat tampil dalam bentuk kanoniknya.
- Tampilkan asal rencana, termasuk usulan model dan model yang membuatnya, aplikasi tujuan, serta judul jendela dan nama akun yang terbaca di sana.
- Pisahkan teks dari sumber luar secara visual dan beri label asalnya. Teks itu tidak boleh menyerupai kontrol COSMUS.
- Fokus awal ada pada **Tolak**. Enter dan Spasi yang ditahan tidak menyetujui. Tombol **Setujui** tidak menerima input selama 800 ms setelah jendela muncul atau isinya berubah.
- Abaikan input yang ditandai OS sebagai buatan program bila platform menyediakannya. GPUI 0.3 tidak meneruskan tanda itu di macOS, jadi pemeriksaannya belum ada dan perlindungannya bertumpu pada bukti kehadiran.
- Jendela berada di dalam proses COSMUS dan tidak dapat menjadi target otomasi COSMUS.

### Aplikasi yang tidak pernah boleh menjadi target

COSMUS sendiri, terminal dan shell, IDE dengan terminal terpadu, pengelola password dan vault, pengaturan sistem dan dialog izin, installer dan toko aplikasi, layar login dan dialog autentikasi, klien desktop jarak jauh dan mesin virtual, pengelola file, serta aplikasi yang berjalan dengan hak lebih tinggi. Browser hanya boleh dibaca, kecuali kontrol di dalam halaman yang alamatnya disebut langkahnya, menurut bagian "Papan ketik, menu, berkas, dan situs". Daftar ini tertanam di aplikasi, ditandai `blocked`, dan tidak bisa dibuka lewat pengaturan. Field password ditolak untuk dibaca maupun diisi di aplikasi mana pun.

Aplikasi dikenali dari penanda tangan binari, bukan nama atau judul jendela: Team ID dan bundle ID di macOS, penerbit Authenticode di Windows, dan path milik root beserta hash di Linux. Aplikasi tanpa identitas yang dapat diverifikasi tidak dapat diaktifkan. Pembaruan aplikasi target dengan penanda tangan yang sama tetap berlaku. Hash yang berubah di Linux meminta grant baru. Nama hanya dipakai untuk ditampilkan dan untuk mencocokkan kata di perintah orangnya. Karakter tak terlihat di kedua ujungnya dibuang, karena WhatsApp di macOS memakainya. Nama yang memuatnya di tengah tidak ditampilkan dan diganti ID aplikasinya.

### Bekerja lewat layar

Klik di sebuah gambar tidak menyebut artinya, jadi aturannya lebih ketat daripada kontrol aksesibilitas.

- Yang ditangkap hanya satu jendela milik aplikasi yang diizinkan memakai `screen.read` dan lolos pemeriksaan penanda tangan. Tangkapan hanya terjadi setelah tombol ditekan orang, untuk langkah yang disetujui, atau untuk tugas dari chat yang mengelola tim yang menyebut aplikasi itu sebagai sumbernya. Tidak ada tangkapan seluruh layar. Tangkapan berkala hanya untuk rekaman yang tertulis di persetujuan sebuah sesi, menurut bagian "Rekam layar".
- Gambarnya hanya ada di memori proses COSMUS, dibaca oleh pengenal teks milik OS, dan dilepas sebelum tulisannya dipakai. Gambarnya tidak pernah ditulis ke disk, log, database, atau jaringan, dan tidak pernah dikirim ke model. Rekaman punya jalannya sendiri, menurut bagian "Rekam layar".
- Tulisannya adalah data dari luar. Yang dipakai untuk menyusun rencana disimpan di database terenkripsi sebagai bahan tugas, tampil utuh di tugas itu, dan untuk model cloud tampil lagi di pratinjau pengiriman.
- `screen.type`, `screen.press`, dan `screen.tour` selalu berkelas `external_send`, sehingga setiap klik dan ketikan memerlukan persetujuan sendiri. Database menolak kelas lain.
- `screen.scroll` berkelas `ui_write` dan hanya menggeser. Sebelum tiap geseran, penghentian diperiksa, jendelanya harus sama dan teratas, dan titiknya bukan kontrol yang nilainya bisa bergeser. `screen.tour` hanya mengklik nama percakapan yang tertulis di langkahnya, dan menggulir daftar percakapannya untuk mencari yang belum tampil, dan pertanyaannya menyebut bahwa pengirim bisa melihat pesannya sudah dibaca. Isinya hanya dibaca sesudah judul percakapannya terbukti. Emoji sering terbaca lain di daftar dan di judul, jadi judul yang hampir sama diterima bila tidak sama dekatnya dengan percakapan lain di daftar itu. Baris yang tidak boleh diklik dilewati. Sesudah satu klik yang tidak terbukti, tidak ada lagi yang diklik, dan laporannya menyebut percakapan mana yang tidak terbaca.
- Teks yang dibaca bisa menjadi bahan laporan seorang agen. Laporannya hanya mulai sendiri di model perangkat ini. Ke model cloud tetap lewat pratinjau dan persetujuan per run.
- Gerbang 10 memerlukan izin Perekaman Layar, tepat satu tulisan yang cocok, dan tempat klik yang kosong dari tulisan lain. Bila aksesibilitas masih bisa menyebutkan yang ada di titik itu, kolom rahasia dan tombol terlarang ditolak dari namanya yang sebenarnya.
- Tepat sebelum klik, layarnya dibaca lagi, umur bacaannya diperiksa, letaknya dibandingkan dengan yang disetujui, dan OS harus membenarkan jendela teratas di titik itu.
- Kolom isian dikenali dari label di layar, lalu dibuktikan oleh aksesibilitas aplikasi itu sendiri: harus ada satu kolom yang bisa diisi di dekat labelnya. Sebelum mengetik dan sebelum setiap potongan ketikan, fokus harus benar-benar berada di kolom itu. Aplikasi yang tidak menyebutkan kolomnya, termasuk isi web milik proses lain, ditahan dengan `field_unproven`.
- Tanda berhasil dibandingkan sebaris penuh, bukan sebagian. "Belum terkirim" tidak membuktikan "Terkirim". Tandanya juga harus baru muncul sesudah klik, di jendela yang diklik, di jendela yang baru terbuka, atau di jendela lain bila yang diklik sudah tertutup.
- Teks yang diketik dibuktikan dari isi kolomnya, bukan dari gambar.
- Yang diketik satu baris tanpa karakter kendali, sehingga tidak pernah menjadi Enter, Tab, atau pintasan. Satu pengecualian: `screen.reply` menekan Enter satu kali, menurut bagian "Membalas percakapan".

### Papan ketik, menu, berkas, dan situs

Aksi ini hanya bisa disusun orangnya di desktop. Model tidak pernah ditawari, baik di Kendali AI maupun di **Rencanakan dengan AI**, dan gerbangnya menolak lagi bila muncul di sana. Izin aplikasi yang sudah ada tidak ikut memuatnya.

- **Enter** menekan tombol utama jendelanya. Karena itu nama tombol itu yang dinilai, dengan aturan yang sama seperti menekannya langsung. Bila aplikasinya tidak menyebutkan tombol utama, seperti di halaman web, Enter dinilai seperti tombol **OK**: ditolak bila di sekitarnya ada kolom sandi, formulir uang, atau kata yang merusak, dan ditahan bila tidak ada yang terbaca. Kelasnya selalu `external_send`. Penilaiannya diulang tepat sebelum tombolnya dikirim.
- **Tombol papan ketik** hanya Tab, Shift+Tab, Enter, dan Escape. Tombolnya hanya dikirim ke proses aplikasi itu, sesudah perangkatnya tidak dipakai orangnya, kolomnya terbukti memegang fokus, dan tidak ada masukan rahasia yang aktif.
- **Menu** dicari dari namanya di setiap tingkat, dan harus tepat satu yang cocok dan aktif. Menu Apple, Layanan, makro, dan skrip ditolak. "Hapus › Semua" ditolak karena setiap nama di jalurnya dinilai.
- **Pintasan** adalah daftar tertutup. COSMUS tidak mengirim kombinasi tombolnya, tetapi mencari butir menu yang memakainya lalu menilai nama butir itu. Pintasan yang di aplikasinya berarti lain ditolak.
- **Pilihan** hanya dipilih bila tepat satu yang namanya sama. Daftar yang tidak memuatnya ditutup lagi, dan nama pilihan yang terlarang tidak dipilih.
- **Dokumen** dipilih orangnya di dialog OS. Persetujuannya mengikat jalur, ukuran, dan SHA-256. Ketiganya dihitung ulang sebelum dibuka, dan yang berubah mengakhiri run dengan `file_changed`. Tautan simbolik, folder, program, skrip, arsip, halaman web, dan dokumen bermakro ditolak.
- **Situs** dikenali dari alamat halaman yang memuat elemennya, bukan dari judul jendela. Hanya `https`, dengan host dan port yang persis sama. Bingkai dari situs lain di dalam halaman itu tidak cocok. Bilah alamat, tab, dan menu browser hanya bisa dibaca. Alamatnya dibaca lagi tepat sebelum mengisi atau menekan. Kolom yang namanya menyebut sandi, OTP, PIN, atau kartu ditolak, dan setiap perubahan ditanyakan satu per satu dengan bukti kehadirannya sendiri.
- **Alamat web** hanya dibuka di browser, dan hanya yang ditulis orangnya. Bentuknya `https` dengan nama domain publik. Alamat IP, nama jaringan lokal, nama pengguna di dalam alamat, segmen `..`, dan karakter yang dibaca berbeda oleh browser ditolak, sehingga yang tampil di persetujuan persis yang dibuka. Tiap pembukaan ditanyakan sendiri, karena membuka sebuah alamat bisa langsung menjalankan sesuatu dengan akun yang sedang masuk. Model tidak bisa memilihnya, dan nilai dari langkah lain tidak bisa disisipkan ke dalamnya. COSMUS tidak menghubungi situsnya. Yang terbuka dibuktikan dari alamat yang disebut jendela browsernya.
- **Tarikan** hanya di dalam satu jendela, dari satu tulisan ke tulisan lain, dan masing-masing harus tepat satu yang cocok. Keduanya dinilai seperti tombol, dan tempat sampah ditolak sebagai tujuan. Sekali tombol mousenya ditekan, tombol itu selalu dilepas lagi: di tujuannya, atau kembali di tempat asalnya bila orangnya menyentuh perangkat atau otomasi dihentikan.

### Kendali AI

Pemilik memutuskan pada 27 Desember 2026 bahwa satu persetujuan cukup untuk satu tujuan di satu aplikasi. Orangnya menulis tujuannya, memilih aplikasi yang sudah diizinkan, agen, model, batas langkah, dan batas waktu. Persetujuannya menampilkan semua itu, aksi yang boleh dipakai, alamat modelnya, dan isi putaran pertama yang persis akan dikirim. Hanya owner dan admin yang bisa memulainya, hanya di desktop, dan hanya dengan bukti kehadiran.

Tiap putaran COSMUS membaca jendela aplikasinya, memberi model daftar bernomor, menerima paling banyak tiga langkah sebagai JSON, lalu menilai dan menjalankannya satu per satu.

| Golongan | Langkah | Yang terjadi |
| --- | --- | --- |
| Biasa | Membuka aplikasinya, membaca, menggulir, membuka percakapan, mengisi kolom biasa, dan menekan tombol yang namanya dan sekitarnya tidak menyebut pengiriman | Berjalan |
| Ditanya | Membalas percakapan, tombol yang mengirim, menerbitkan, menyimpan, atau membagikan, dan jawaban atas sebuah dialog selain menutupnya | Menunggu satu jawaban di desktop dengan bukti kehadiran baru untuk langkah itu, paling lama 5 menit |
| Ditolak | Membayar, menghapus, login, perubahan pengamanan, kolom rahasia, dan tombol yang akibatnya tidak bisa diketahui | Tidak pernah terjadi, juga bila orangnya mengizinkannya |

- **Penilaiannya** dilakukan kode dari kontrol yang ditemukan ulang tepat sebelum efek, bukan dari kata-kata model. Penilaian yang sama diulang di gerbang. Yang berubah dari biasa menjadi ditanya di antaranya ditolak.
- **Tenang sebelum bertindak**, mati di awal, menandai tempat tiap langkah yang mengubah sesuatu selama dua detik. Jeda itu bukan persetujuan: sesudahnya kontrolnya dicari lagi, dinilai lagi, dan semua gerbang dilewati seperti biasa.
- **Gerbangnya** sama dengan dua belas gerbang di atas, dengan tiga perbedaan. Gerbang 5 dan 6 menghitung ulang digest tujuan dan digest langkahnya. Gerbang 7 dan 8 memeriksa bukti untuk sesinya, dan bukti sendiri untuk langkah yang ditanyakan. Gerbang 11 memakai batas sesinya: bawaannya 25 langkah dan 10 menit, paling banyak 60 langkah dan 30 menit. Menunggu jawaban orangnya tidak mengurangi waktu kerja, dan tidak pernah memperpanjang 30 menit itu. Trigger database memeriksa peran, bukti, epoch, versi izin aplikasi, dan jumlah langkahnya sendiri.
- **Yang dikirim ke model** hanya tujuan, nama aplikasi, nama kontrol, tulisan di layar, tulisan yang dibaca di langkah sebelumnya, dan akhir tiap langkah. Gambar tidak pernah diberikan ke model mana pun, di perangkat ini maupun di cloud. Untuk model cloud, bukti yang sama menyetujui pengiriman ke satu alamat, untuk satu sesi, paling banyak 20 putaran. Isi putaran berikutnya belum ada saat disetujui, dan persetujuannya menyebut hal itu. Tiap putaran dicatat persis seperti yang dikirim, sebelum dikirim, dan bisa dibuka orangnya. Izin cloud, koneksi, alamat, dan sisa putaran diperiksa lagi setiap kali.
- **Tulisan dari aplikasi** masuk sebagai blok bahan dengan tanda yang tidak bisa ditebak. Ia bisa memengaruhi langkah yang diusulkan model, jadi pengamannya bukan modelnya: aplikasinya tetap satu, aksinya dari daftar yang tertutup, yang terlarang tidak punya nomor, dan yang mengirim ditanyakan.
- **Sesinya berakhir** saat model menyatakannya selesai atau tidak bisa melanjutkan, pada batasnya, pada penolakan kedua, pada jawaban kedua berturut-turut yang tidak bisa dibaca, dan pada percobaan ketiga dari langkah yang sama di layar yang sama. Orangnya mengakhirinya dengan menyentuh mouse atau papan ketik selagi COSMUS mengetik atau menekan, dengan **Hentikan otomasi**, dengan membatalkannya, atau dengan mengunci COSMUS atau komputernya. Izin aplikasi yang berubah juga mengakhirinya. COSMUS yang terkunci karena menganggur termasuk di sini.
- **Satu per satu.** Hanya satu sesi yang berjalan di sebuah ruang kerja. Workflow menunggu sampai sesinya berakhir. Sesi yang terputus karena COSMUS tertutup tidak pernah dilanjutkan.
- **Hasilnya** laporan modelnya, ditambah hitungan langkah yang dibuat COSMUS sendiri supaya pembacanya tidak bergantung pada pengakuan model. Laporannya ditinjau orangnya seperti hasil tugas lain.

Risikonya diterima dengan sadar: langkah biasa di aplikasi itu terjadi tanpa ditanyakan, dan tombol yang akibatnya tidak tertulis di namanya atau di sekitarnya bisa salah digolongkan sebagai biasa.

#### Mode penunjuk

Orangnya bisa memilih **Tunjukkan saja, saya yang menekan** untuk sesi yang sama. COSMUS membaca jendelanya, model memilih satu langkah, dan COSMUS menandai tempatnya dengan bingkai. Orangnya yang menekan, mengisi, atau menggulir.

- **Tidak ada izin.** Gerbangnya menolak membuat `ApprovedStep` untuk sesi seperti ini, apa pun jawaban orangnya. Database juga menolak langkahnya berstatus selain ditunjukkan, sehingga tidak ada jalan dari petunjuk ke efek. Izin membaca aplikasinya sudah cukup.
- **Yang ditunjukkan** dinilai dengan aturan yang sama. Membayar, menghapus, login, perubahan pengamanan, kolom rahasia, dan tombol yang akibatnya tidak diketahui tidak pernah ditunjukkan, supaya tulisan di layar tidak bisa memakai COSMUS untuk menyuruh orangnya.
- **Kata-katanya** milik COSMUS. Bingkainya hanya berisi kalimat tetap seperti "Tekan ini", dan panel serta halamannya menyebut langkahnya dari datanya. Alasan yang ditulis model tidak ditampilkan sebagai petunjuk.
- **Langkah berikutnya** disusun sesudah layarnya berubah lalu diam, atau sesudah orangnya menekan **Lanjut**. Mouse dan papan ketik boleh dipakai, karena memang orangnya yang bekerja.
- **Pengirimannya** ke model cloud, batasnya, dan cara mengakhirinya sama dengan sesi biasa.

#### Panel melayang

Selama COSMUS bekerja di aplikasi lain, satu panel kecil tampil di atas semua jendela: apa yang sedang dikerjakan, langkah ke berapa, dan tombol **Hentikan**. Panelnya tidak mengambil fokus. Ia tidak pernah memuat tombol setuju. **Tinjau** hanya membuka persetujuannya di jendela COSMUS, yang harus dibaca seperti biasa. Bila **Hentikan** gagal mengakhiri satu pekerjaan, semua otomasi dihentikan. Panel yang menutupi tempat yang akan ditekan pindah ke sisi layar yang lain, lalu tempatnya diperiksa lagi.

### Pantau layar

Satu bukti kehadiran memantau satu tempat: satu jendela, atau satu kolom di jendela itu. Persetujuannya memuat aplikasinya dan versi izinnya, tempatnya, syaratnya, dan lamanya, paling lama 8 jam.

- Setiap kali melihat, gerbangnya membaca ulang catatannya: orangnya tidak menghentikan otomasi sejak itu, sesinya sama dan segar, yang menyetujui masih berhak, digest-nya cocok, izin aplikasinya masih menyala dan tidak berubah, aplikasinya masih bertanda tangan sama, tempatnya tepat satu dan bukan kolom rahasia, dan waktunya belum habis.
- Aksinya hanya `ui.read` atau `screen.read`. Gerbang ini tidak pernah memberi izin untuk aksi lain, apa pun isi catatannya.
- Kunci aplikasi tidak menghentikannya, karena yang dilakukan hanya membaca dan orangnya sudah membuktikan kehadirannya. Layar komputer yang terkunci menundanya, dan **Hentikan otomasi** mengakhirinya.
- Yang disimpan hanya baris yang cocok, selama tujuh hari. Audit mencatat mulai dan akhirnya beserta jumlah melihatnya, bukan setiap kali melihat.
- Pantauan yang terpenuhi hanya mengabarkan. Tidak ada tugas, workflow, langkah, atau panggilan model yang dimulai olehnya.

### Connectors

Pemilik memutuskan pada 27 Desember 2026 bahwa COSMUS mendukung connectors, dengan satu izin per connector dan per alat, dan alat yang mengubah sesuatu ditanyakan. Satu pekerjaan dengan connector disetujui satu kali untuk satu tujuan, paling banyak tiga connector, satu model, dan batas panggilan serta waktu yang tampil. Hanya owner dan admin yang bisa menambah connector dan memulainya, hanya di desktop, dan hanya dengan bukti kehadiran.

| Golongan | Panggilan | Yang terjadi |
| --- | --- | --- |
| Jalan sendiri | Alat yang dipilih orangnya untuk jalan sendiri, selama belum ada isi dari connector lain di pekerjaan ini | Berjalan |
| Ditanya | Alat lain yang tidak mati, dan setiap panggilan ke connector lain sesudah isi satu connector dibaca | Menunggu satu jawaban di desktop dengan bukti kehadiran baru, dengan alat dan seluruh isiannya terlihat, paling lama 5 menit |
| Ditolak | Alat yang mati, yang muncul atau berubah sesudah daftar pertama dan belum dipilih, dan alat yang membayar, menghapus, atau mengubah akses | Tidak pernah dikirim |

- **Pengakuan server tidak dipercaya.** Keterangan "hanya membaca" datang dari servernya, jadi hanya menjadi syarat, bukan keputusan. Yang memilih **Jalan sendiri** orangnya, untuk tiap alat. Nama alat yang menyebut pengiriman, perubahan, penghapusan, atau pembayaran tidak bisa memilikinya.
- **Yang disetujui terikat.** Izin satu alat terikat pada sidik nama, keterangan, dan bentuk isiannya. Izin satu panggilan terikat pada connector, alamat, alat, isian, dan pekerjaannya, dan habis saat dipakai.
- **Gerbangnya** memeriksa ulang sebelum setiap panggilan: tidak dihentikan, sesi sama dan segar, yang menyetujui masih berhak, digest pekerjaannya cocok, connector dan alatnya masih diizinkan dan tidak berubah, jawabannya bila perlu, dan sisa batasnya. Kunci aplikasi tidak menghentikan panggilan yang jalan sendiri, dan yang ditanyakan tetap menunggu orangnya. Layar komputer yang terkunci mengakhiri pekerjaannya.
- **Daftar alat dibaca lagi** setiap pekerjaan dimulai. Alat yang berubah sesudah dipilih mati sebelum modelnya melihat apa pun.
- **Tidak diulang.** Panggilan yang jawabannya tidak diterima dicatat **Belum pasti**. COSMUS tidak pernah mengirimnya lagi sendiri.
- **Jaringannya** memakai aturan yang sama dengan model cloud: `https`, nama domain publik, alamat IP publik, tanpa redirect, dan tanpa proxy. Aturan itu juga berlaku untuk alamat masuk, token, dan metadata yang ditunjuk servernya. Token hanya dikirim ke alamat connector itu.
- **Isi dari connector** masuk ke model sebagai blok bahan dengan tanda acak. Hanya teks yang dibaca, paling banyak 20.000 karakter untuk satu panggilan. Bila modelnya di cloud, persetujuannya menyebut bahwa isi itu dikirim ke alamatnya, dan setiap putaran disimpan persis sebelum dikirim.

### Agen coding

Pemilik memutuskan pada 27 Desember 2026 bahwa agen coding seperti Claude Code dan Codex boleh memakai COSMUS lewat MCP saja. Agen itu menggantikan model yang memilih langkah di Kendali AI. Ia tidak menggantikan orangnya: setiap sesinya disetujui di desktop dengan bukti kehadiran, dan setiap langkahnya melewati penilaian serta gerbang yang sama.

- **Yang bisa dilakukan jalurnya** hanya enam permintaan: daftar aplikasi, minta sesi, pilih langkah, tanya keadaan, lihat langkah yang sudah terjadi, dan berhenti. Tidak ada pesan yang menyetujui, mengubah izin, membaca ruang kerja, atau memulai tugas. Isian yang tidak dikenal ditolak.
- **Pintunya** satu soket di folder data dengan izin berkas `0600`, jadi hanya akun OS yang sama yang bisa membukanya. Tidak ada port jaringan. Soketnya hanya ada selama ruang kerjanya terbuka dan ada agen yang terhubung. Berkas biasa di tempat itu tidak pernah ditimpa.
- **ID sambungan bukan rahasia.** Program lain di akun OS yang sama bisa membacanya dan meminta dengan nama agen itu. Yang menjaga adalah persetujuannya: tidak ada yang dibaca, dan tidak ada yang diserahkan, sebelum orangnya menyetujui satu tujuan.
- **Persetujuannya** menyebut nama agennya, tujuan yang ditulis agen itu di dalam bingkai, aplikasinya, batas langkah dan waktu, dan isi pertama yang persis akan diserahkan. Batas yang diminta agennya tidak bisa melampaui batas Kendali AI. Yang disetujui terikat pada permintaan itu, jadi permintaan yang ditarik, kedaluwarsa, atau diganti tidak bisa dimulai.
- **Gerbangnya** memeriksa ulang sebelum setiap langkah bahwa sambungannya belum dicabut dan sesinya milik sambungan yang masih terbuka. Mencabut sambungan mengakhiri permintaan dan sesinya. Agen yang tertutup, atau diam selama lima menit, juga mengakhirinya.
- **Isinya** hanya tulisan dan daftar kontrol, tidak pernah gambar. COSMUS tidak bisa mengatur ke mana agen itu mengirimnya, dan persetujuannya mengatakan hal itu. Tiap penyerahan dicatat persis sebelum diserahkan. Yang gagal dicatat tidak diserahkan.
- **Banyaknya** dibatasi: lima agen, delapan sambungan terbuka, satu permintaan untuk tiap sambungan, pesan paling besar 64 KiB, lima menit untuk dijawab, dan 30 detik jeda sesudah ditolak.
- **COSMUS yang terkunci** tidak menerima permintaan baru dan tidak menyerahkan apa pun.

`cosmus-mcp`, program yang dibuka agennya, hanya meneruskan baris. Ia tidak memuat penyimpanan, vault, egress, atau `platform_bridge`, dan `scripts/check.sh policy` gagal bila itu berubah.

### Rekam layar

Pemilik memutuskan pada 27 Desember 2026 bahwa pekerjaan agen boleh direkam di perangkat ini, hanya saat orangnya menyalakannya. Sebelumnya gambar layar tidak pernah disimpan. Sakelar **Rekam sesi Kendali AI** mati di awal, berlaku untuk seluruh ruang kerja, dan hanya bisa diubah owner dan admin.

- **Yang disetujui.** Persetujuan tiap sesi menyebut apakah sesi itu direkam, dan hal itu ikut dalam digest yang disetujui serta disebut di dialog bukti kehadiran. Menyalakan sakelarnya sesudah sebuah sesi disetujui tidak membuat sesi itu direkam. Mematikannya menghentikan rekaman yang sedang berjalan. Agen coding tidak bisa meminta, mematikan, atau membuka rekaman.
- **Yang diambil.** Satu gambar setiap dua detik dari jendela terbesar milik aplikasi yang disetujui, dan hanya yang berbeda dari sebelumnya. Aplikasinya harus boleh dibaca dari layarnya, dan izin Perekaman Layar harus ada. Tidak pernah seluruh layar, jendela aplikasi lain, atau suara. Workflow, pantauan, dan **Langsung baca** tidak direkam.
- **Kapan tidak.** Sebelum dan sesudah tiap gambar, semua elemen di semua jendela aplikasi itu diperiksa. Gambarnya dibuang bila ada kolom kata sandi, bila ada bagian yang tidak terbaca atau milik proses lain yang tidak dikenali, bila tidak ada satu pun elemen yang disebutkan, atau bila masukan rahasia sedang aktif di komputer itu. Penghentian, kunci layar, izin aplikasi, dan sakelarnya juga diperiksa sebelum dan sesudah gambarnya diambil. Di luar sesi yang sedang berjalan, database menolak barisnya.
- **Tempatnya.** Tiap gambar disegel dengan kunci ruang kerjanya sebelum ditulis, seperti artefak. Tidak ikut cadangan dan salinan otomatis, tidak pernah menjadi pengetahuan, dan tidak pernah diberikan ke model, Telegram, connector, atau agen coding.
- **Menontonnya** hanya di halaman sesinya, satu gambar terbuka setiap kali. Tidak ada cara mengekspornya, karena berkas video tidak lagi terenkripsi.
- **Batasnya** 900 gambar, 512 KB untuk satu gambar, dan 64 MB untuk satu sesi. Rekaman yang penuh atau gagal disimpan berhenti sendiri, dan pekerjaannya tetap berjalan. Semuanya dihapus tujuh hari sesudah gambar terakhirnya, saat tugasnya dihapus, atau saat owner atau admin menekan **Hapus rekaman**.

Risikonya diterima dengan sadar: yang tampil di jendela itu, termasuk nama dan pesan orang lain, tersimpan sampai tujuh hari dan bisa dibuka siapa pun yang bisa membuka ruang kerjanya. Aplikasi yang tidak menandai kolom rahasianya sebagai kolom rahasia tidak bisa dikenali.

### Suara

Pemilik memutuskan pada 27 Desember 2026 bahwa orang bisa memberi tugas dengan bicara dan mendengar jawabannya, dengan pengenalan di perangkat, tanpa rekaman, dan tanpa bisa menyetujui.

- **Kapan mikrofonnya menyala.** Hanya sesudah **Bicara** ditekan, dan hanya selama tombol yang mengakhirinya terlihat. Kunci aplikasi atau layar, 8 detik tanpa kata baru, dan 2 menit selalu mematikannya. Tidak ada kata pemicu dan tidak ada yang mendengarkan di belakang.
- **Percakapan.** **Bicara** ada di kepala jendela, di menu COSMUS pada bilah menu, dan pada pintasan `⌃⌥⌘B`. Satu kalimat berakhir sesudah 2,5 detik diam. Jalannya tampil di bilah pada halaman mana pun, atau di panel di atas aplikasi lain bila jendela COSMUS tidak di depan. Bila panelnya gagal dibuka, percakapannya ditutup. Di dalam percakapan yang sama, mikrofonnya terbuka lagi sesudah COSMUS menjawab, paling lama satu menit sesudah orangnya terakhir bicara. Sesudah itu menunggu tombol. Mikrofon mati selama tugasnya dikerjakan dan selama COSMUS berbicara.
- **Yang bisa dilakukan percakapan.** Membuat tugas di proyek **Dari suara** dan memulainya dengan model di perangkat ini, mencatat revisi untuk hasil yang baru dibacakan, dan menghentikan. Perintahnya diulang lebih dulu, dan paling cepat 3 detik kemudian baru dikerjakan, supaya yang salah dengar sempat dibatalkan. Peran anggotanya diperiksa seperti biasa. Yang berikut tidak pernah dimulai suara: pengiriman ke cloud, pembacaan aplikasi lain, Kendali AI, workflow, dan **Langsung baca**. Percakapannya hanya menawarkan tombol yang membuka halamannya, dan persetujuannya diberikan di sana dengan bukti yang sama seperti biasa.
- **Suara tidak pernah menyetujui.** "Setuju", "ya", dan "kirim" dijawab bahwa persetujuan hanya lewat tombol. Artinya ditentukan dengan mencocokkan kata di kode, bukan oleh model. Hasil tugasnya tetap menunggu ditinjau dengan tombol.
- **Dikte ke kolom.** Selain yang di atas, halaman yang berganti, isian yang ditutup, jendela lain di depan, dan ketikan di kolomnya juga mematikan mikrofonnya. Hasilnya hanya menjadi tulisan di satu kolom: instruksi tugas, catatan untuk hasil, dan tujuan untuk Kendali AI, connector, atau rencana. Tidak ada kata yang menekan tombol. Kolom lain menolak tulisan dari suara, dan kolom PIN serta frasa sandi menolaknya tanpa bisa dibuka. Menyimpan, menjalankan, dan menyetujui dari sana tetap lewat jalurnya sendiri.
- **Ke mana suaranya.** Dikenali `DictationTranscriber` milik macOS di Mac ini. Tidak ada jalur pengganti lewat server: tanpa paket bahasa Indonesia, mikrofonnya tidak dibuka. Suaranya hanya ada di memori dan tidak pernah ditulis. Yang terdengar tidak masuk log, jurnal, atau audit. Dikte baru tersimpan bila orangnya menyimpan isian itu. Perintah percakapan baru tersimpan sebagai tugas sesudah lewat waktu membatalkannya.
- **Izinnya** hanya diminta sesudah **Siapkan suara** ditekan, di bilah percakapan atau di Pengaturan. Paket yang tidak menyebut keterangan izin Mikrofon, seperti profil uji coba, tidak bisa memintanya.
- **Paket bahasanya** diambil macOS dari Apple, bukan oleh COSMUS, sesudah **Siapkan suara** ditekan. Yang disebut COSMUS hanya bahasanya. Paket yang sudah ada di Mac itu hanya dipesan untuk COSMUS, tanpa mengunduh.
- **Membacakan** hanya untuk jawaban di percakapan yang sedang terbuka, dan untuk hasil tugas yang ditekan **Bacakan**. Menutup percakapannya membuatnya tidak dibacakan. Yang otomatis mati di awal, dan hanya untuk tugas yang instruksinya didikte sejak COSMUS dibuka. Kunci aplikasi atau layar menghentikannya dan melupakan yang masih ditunggu. Alamat web dibacakan sebagai "tautan". Mikrofon dan pembaca tidak pernah menyala bersamaan, sehingga hasil yang dibacakan tidak bisa menjadi perintah.

Risiko yang diterima: suara orang lain atau pengeras suara di ruangan itu ikut terdengar selama mikrofonnya menyala, sehingga bisa memulai sebuah tugas untuk model di perangkat ini bila tidak dibatalkan. Tugas itu tidak mengirim apa pun, tidak menyentuh aplikasi lain, dan hasilnya menunggu ditinjau. Jawaban yang dibacakan bisa terdengar orang lain.

### Hentikan otomasi

Tombol selalu terlihat di jendela COSMUS. Di macOS ada juga menu di menu bar dan pintasan global `⌃⌥⌘.` (dengan tombol titik). Keduanya hanya bisa menghentikan, tidak pernah melepas. Menu yang sama memuat **Bicara dengan COSMUS** dengan pintasannya sendiri, `⌃⌥⌘B`, yang hanya membuka percakapan suara. Pintasannya didaftarkan secara eksklusif ke OS, sehingga COSMUS tidak memantau penekanan tombol dan tidak memerlukan izin tambahan. Windows dan Linux belum punya keduanya.

Penghentian disimpan lebih dulu, baru diumumkan ke worker, dan bertahan setelah aplikasi dimulai ulang. Bila penyimpanannya gagal, otomasi tetap berhenti dan layar menjelaskan sebabnya. Pelepasan berikutnya harus berhasil menulis penghentian itu lebih dulu. Instalasi baru dimulai dalam keadaan berhenti. Memulai aplikasi, menguncinya, mengganti sesi, dan menemukan audit yang pernah diubah juga menghentikan otomasi.

Penghentian mencegah langkah berikutnya dan tidak mengklaim membatalkan efek yang sudah terjadi. Melepasnya memerlukan bukti kehadiran dan tidak menghidupkan persetujuan lama.

## Masukan yang tidak dipercaya

Dokumen, notifikasi, pesan Telegram, keluaran model, metadata GGUF, teks dan tulisan di layar dari aplikasi lain, serta isi cadangan adalah data. Tidak satu pun dapat memberi izin, memilih target, mengubah kelas risiko, atau mengaktifkan workflow.

- Teks tersebut diletakkan di blok terpisah berlabel sumber saat dikirim ke model. Penanda awal dan akhir blok memuat ID run yang acak, sehingga dokumen tidak bisa menulis akhir bloknya sendiri. Ini mengurangi, bukan mencegah, prompt injection. Pencegahnya adalah gerbang di atas, yang tetap berlaku ketika model sepenuhnya dikuasai penyerang.
- Usulan workflow dari model masuk sebagai versi `model_suggestion` dan harus ditinjau orang sebelum bisa diaktifkan. Model hanya bisa menunjuk nomor dari daftar yang diberikan COSMUS, bukan menulis nama kontrol, letak, atau aksi sendiri. Tampilan tinjauan menonjolkan aplikasi, tujuan, dan nilai.
- Markdown dirender tanpa HTML, gambar jarak jauh, atau pemuatan otomatis. Tautan menampilkan alamat aslinya dan dibuka hanya lewat klik, dengan skema `https` saja. Ini menutup kebocoran data lewat alamat gambar.
- Validasi UUID, enum, JSON schema, limit halaman, dependensi DAG, ekstensi, dan magic bytes. Impor menerima `.txt` dan `.md` berisi teks UTF-8 hingga 5 MiB, serta PDF, `.docx`, dan `.xlsx` hingga 25 MiB yang tulisannya paling banyak 5 MiB. Berkas dengan makro dan format Office lama ditolak. Impor dan pemulihan cadangan hanya membaca file biasa, karena membaca pipa atau perangkat bisa menggantung. Satu cuplikan paling banyak 8.000 Unicode scalar, delapan rujukan per run, judul 160, dan teks tugas 16.000 Unicode scalar.
- Dokumen Word dan Excel dibaca crate `documents` yang tidak punya akses berkas, jaringan, atau OS. Bagiannya dicari dengan nama yang pasti, tidak ada yang ditulis ke disk, dan isi yang mengembang dihentikan di 32 MiB per bagian dan 64 MiB seluruhnya. Dua bagian bernama sama, susunan yang terlalu dalam, dan DTD ditolak. Makro, rumus, tautan, dan objek tidak dijalankan. Lembar tersembunyi, tulisan yang sudah dihapus, dan karakter yang tidak terlihat tidak ikut, karena orangnya tidak melihatnya saat memilih berkasnya.
- PDF dibaca PDFKit, paling banyak 500 halaman, dan 50 di antaranya dari gambarnya. Gambar halamannya hanya di memori, dan hanya pengenal yang teliti yang dipakai. Bila pengenalnya belum siap, impornya ditolak, bukan disimpan dengan halaman yang hilang. PDF yang dikunci atau yang melarang penyalinan tidak diambil isinya.
- Hasil yang disimpan ke file keluar dari perlindungan COSMUS, sama seperti teks yang disalin. Karena itu tidak memerlukan bukti kehadiran, tetapi selalu lewat dialog milik OS dan tercatat di audit. Sel CSV yang diawali tanda rumus dijadikan teks.
- SQL selalu berparameter. Path dibentuk dari UUID, dibuka relatif terhadap folder workspace tanpa mengikuti symlink atau reparse point. Path absolut dari payload ditolak. [OWASP Prompt Injection Prevention](https://cheatsheetseries.owasp.org/cheatsheets/LLM_Prompt_Injection_Prevention_Cheat_Sheet.html)

## Data tersimpan dan kunci

- Registry dan setiap workspace memakai SQLCipher. Artefak memakai XChaCha20-Poly1305. Kunci acak 32 byte berada di vault OS. Rinciannya ada di [database](03-database.md).
- Vault berisi kunci database, refresh token, kunci provider, dan token bot. Token Hugging Face tidak disimpan sama sekali. Database hanya menyimpan referensi opaque.
- Jika vault tidak tersedia atau terkunci, COSMUS tidak membuka workspace. Tidak ada penyimpanan sementara ke file biasa.
- Kunci yang hilang membuat data tidak dapat dibaca siapa pun, termasuk pengembang. Saat workspace dibuat, tawarkan cadangan berpassphrase dan ingatkan sampai pengguna membuatnya atau menolaknya secara sadar.
- Folder data hanya dapat diakses pengguna OS (`0700`, atau ACL setara). COSMUS memperingatkan bila folder berada di lokasi sinkronisasi cloud. Pengenalannya memakai nama folder iCloud Drive, Dropbox, OneDrive, Google Drive, Nextcloud, dan `CloudStorage` milik macOS. Aplikasi sinkronisasi yang diarahkan ke folder lain tidak dikenali.
- Secret memakai tipe yang tidak dapat dicetak atau diserialisasi, dan dihapus dari memori setelah dipakai. Core dump dimatikan di semua build sebelum data dibuka. COSMUS menolak berjalan sebagai root atau Administrator.
- Isi clipboard tidak dibaca tanpa tindakan tempel. COSMUS tidak menaruh secret ke clipboard.

## Cadangan dan pemulihan

Paket cadangan terenkripsi dengan kunci Argon2id dari passphrase minimal 12 karakter dengan 5 karakter berbeda. Formatnya ada di [database](03-database.md#format-cadangan). Secret tidak ikut. Nama file yang ditawarkan hanya memuat tanggal, karena nama file tidak terenkripsi. Ekspor memerlukan peran `owner`, sesi segar, dan bukti kehadiran untuk tindakan itu. Pemulihan memerlukan akun SSO yang sama, tenant yang masih memberi akses, dan bukti kehadiran. Validasi manifest, ukuran, skema, digest, foreign key, dan rantai audit dilakukan di staging. Workspace yang masih bisa dibuka hanya diganti bila pengguna memilihnya, dan data lamanya disimpan 30 hari. Folder yang kuncinya hilang disisihkan, tidak dihapus.

COSMUS membuat salinan otomatis sekali sehari di perangkat ini, dengan kunci yang sama dengan workspace-nya. Setiap salinan dibuka lagi dan diperiksa sebelum dianggap ada. Paling banyak tujuh disimpan, paling lama 30 hari. Salinan ini melindungi dari data yang rusak, bukan dari perangkat yang hilang.

Vault menyimpan penanda di luar database: identitas workspace serta urutan dan hash audit terakhir. Database yang auditnya lebih pendek dari penandanya tidak dibuka diam-diam. Pengguna memilih memulihkan salinan yang lebih baru atau menerima yang lama dengan bukti kehadiran, semua izinnya dimatikan, dan peristiwanya tercatat. Penanda hanya maju, dan ditulis setelah database-nya, sehingga proses yang mati di antaranya tidak mengunci pengguna.

### Penghapusan

Dokumen, tugas, proyek, dan workspace bisa dihapus setelah akibatnya ditampilkan. Tugas yang masih ditunggu tugas lain hanya bisa diarsipkan atau dihapus bersama pelepasan yang dilihat pengguna. Proyek harus diarsipkan dulu dan namanya diketik ulang. Workspace juga memerlukan peran `owner`, sesi segar, dan bukti kehadiran. Yang dihapus dikosongkan dari tabel dan indeks pencarian, sedangkan ID, angka pemakaian, XP, dan auditnya tetap. Penghapusan workspace menghancurkan kuncinya lebih dulu, dan dilanjutkan saat aplikasi dibuka lagi bila terhenti di tengah.

Hasil pemulihan tidak membawa wewenang: semua target otomasi, workflow aktif, aturan notifikasi, pairing Telegram, izin cloud, dan approval dimatikan. Pengguna mengaktifkannya kembali satu per satu.

## Jaringan

Semua koneksi keluar melewati crate `egress`. Crate lain dilarang membuat klien HTTP atau socket, dan CI memeriksanya. Pengecualiannya hanya listener callback di `sso_client`. Paket bahasa untuk mengenali suara diambil macOS sendiri dari Apple, menurut bagian "Suara".

| Tujuan | Kapan | Syarat |
| --- | --- | --- |
| Issuer ESAS | Login, refresh, verifikasi | Selalu diizinkan, kecuali paksa offline |
| Provider cloud yang terdaftar | Run rute `cloud` | Sesi segar, `cloud_allowed`, persetujuan run yang cocok |
| Alamat dasar sebuah koneksi kompatibel OpenAI | Run rute `cloud` | Syarat yang sama. Alamatnya ditambahkan Owner atau Admin, hanya HTTPS ke nama domain publik. |
| Daftar model milik provider yang sama | **Periksa** pada koneksi | Sesi segar, `cloud_allowed`, Owner atau Admin. Hanya `GET` tanpa isi. |
| `huggingface.co`, `*.huggingface.co`, dan `*.hf.co` | Unduhan yang dimulai pengguna | Sesi segar, Owner atau Admin, dan file yang dipatok di katalog. Hanya `GET` tanpa kredensial. |
| `api.telegram.org` | Menghubungkan bot, membaca perintah, dan mengirim pesan | Sesi segar. Menghubungkan memerlukan Owner atau Admin. Membaca hanya selama pairing aktif atau kode pairing berlaku. Mengirim hanya ke chat yang dipasangkan. |
| Unix socket lokal | Runtime GGUF milik COSMUS | Folder yang hanya bisa dibuka pengguna dan kredensial proses |

- HTTPS dengan verifikasi sertifikat lewat trust store OS. Tidak ada pilihan melewati kesalahan sertifikat. Satu pengecualian, hanya untuk ESAS di build pengembangan: `http` ke loopback, alamat IP privat, atau satu alamat yang ditulis pemilik di `COSMUS_DEV_SSO_PLAIN_HTTP`. Redirect ke mana pun tidak diikuti untuk provider dan ESAS. Untuk Hugging Face, redirect hanya diikuti ke host di tabel. Proxy dari environment atau OS tidak dipakai untuk provider, karena proxy memilih alamat akhirnya sendiri di luar pemeriksaan ini. Alamat privat, loopback, dan link-local ditolak setelah resolusi DNS untuk semua tujuan eksternal, kecuali issuer ESAS yang tertanam karena ESAS dapat dipasang di jaringan kantor.
- Alamat provider yang dikenal berasal dari adapter. Hanya koneksi **Kompatibel OpenAI** yang alamatnya diisi pengguna, dan alamat itu tidak bisa menunjuk provider yang dikenal, alamat IP, atau nama lokal. Alamatnya tetap selama koneksi itu ada, tampil lengkap di daftar koneksi dan di setiap pratinjau, dan ikut dihitung di `egress_digest`.
- `OPENAI_API_KEY` dan `OPENAI_API_BASE` dari environment hanya mengisi kolom setelah tombolnya ditekan. Nilainya tidak ditampilkan, tidak dicatat, dan baru masuk vault saat pengguna menghubungkan koneksinya.
- Konfigurasi terminal hanya dibaca sesudah pengguna memilih filenya. COSMUS menampilkan nama file yang ada tanpa membuka isinya, membacanya sebagai teks, dan tidak pernah menjalankannya. Nilai seperti `$(cat kunci)` ditolak. Yang diambil hanya kunci dan alamat dasarnya.
- Kredensial tidak pernah berada di query string. Token bot berada di path URL Telegram, sehingga URL itu disensor di semua log dan error.
- `local_only` adalah bawaan. `COSMUS_FORCE_OFFLINE` menutup semua tujuan eksternal, termasuk ESAS, sehingga aplikasi mengikuti batas masa tenggang.
- Tidak ada telemetri atau laporan crash otomatis pada rilis awal.

### Persetujuan pengiriman ke cloud

Pratinjau menampilkan provider, model, region, alamat, petunjuk untuk model, setiap cuplikan yang ikut dikirim, batas token, dan jumlah panggilan maksimum. Tombol **Kirim** di desktop membuka verifikasi OS, atau login ulang SSO bila verifikasi OS tidak ada. Buktinya menyebut run itu, disimpan bersama persetujuannya, dan diperiksa lagi saat pengiriman. Persetujuan berlaku 30 menit untuk run itu saja. Isi yang berubah menghasilkan `EGRESS_CHANGED`. Batas panggilan per run mencegah pengulangan yang menghabiskan biaya.

- `egress_digest` adalah SHA-256 atas alamat, path, query, badan permintaan, dan semua header selain kunci API. Panjang tiap bagian ikut dihitung, sehingga batas antar bagian tidak bisa digeser.
- Worker menyusun ulang permintaannya dari database, lalu menghitung digest dari permintaan yang akan dikirim. Digest, izin cloud, peran peminta, versi koneksi, persetujuan, masa berlaku, dan sisa panggilan diperiksa dalam satu transaksi yang juga menandai panggilannya terkirim.
- Selagi COSMUS terkunci, yang dikirim hanya run yang disetujui dengan **Kirim ke cloud** di chat yang mengelola tim, selama komputernya tidak terkunci. Pemilik memutuskannya pada 27 Desember 2026.
- Isi hanya keluar selama orang yang menyetujuinya sedang masuk. Run milik orang lain di perangkat yang sama menunggu orangnya.
- Setelah izin cloud dimatikan atau koneksinya diputus, yang masih menunggu tidak bisa dikirim lagi dan pengiriman yang sedang berjalan diputus. Isi yang sudah sampai ke provider tidak bisa ditarik kembali.
- Menghubungkan provider juga memerlukan bukti kehadiran untuk provider, region, alamat, dan model itu. Izin ruang kerja, atau bukti untuk koneksi lain, tidak berlaku. Trigger database menolak koneksi dan persetujuan pengiriman tanpa bukti yang cocok.
- Kunci API disimpan di vault dengan nama acak. Saat koneksi diputus, kuncinya dihapus dari vault lebih dulu.

### Batas biaya

Setiap permintaan ke model cloud melewati satu gerbang yang sama, baik dari tugas, dari tombol di Telegram, maupun dari putaran Kendali AI.

- Harga tiap koneksi diisi orangnya dari halaman harga provider. Tanpa harga, biayanya tidak bisa diperkirakan, jadi tidak ada yang dikirim. COSMUS tidak menebak harga dan tidak mengambilnya dari internet.
- Biaya terbesar satu permintaan dihitung dari seluruh isinya dalam byte ditambah batas token jawabannya. Angka itu dicadangkan dalam transaksi yang sama dengan izin mengirimnya. Dua pengerjaan yang berjalan bersamaan karena itu tidak bisa memakai sisa batas yang sama.
- Laporan pemakaian dari provider menggantikan cadangannya satu kali, juga bila jawabannya terpotong. Bila provider tidak melaporkannya, cadangannya tetap dihitung, termasuk saat permintaannya ditolak atau koneksinya gagal. Perkiraannya bisa lebih tinggi dari tagihan, tidak pernah dianggap nol.
- Harga disalin ke tiap panggilan, sehingga mengubahnya tidak mengubah yang sudah lewat.
- Mengubah harga atau batas memerlukan bukti kehadiran yang terikat pada angka yang baru, dan hanya untuk Owner dan Admin. Database menolak perubahan tanpa bukti yang cocok, dan menolak panggilan cloud tanpa baris biaya.
- Hari dan bulan mengikuti zona waktu perangkat. Batas ikut di cadangan dan tetap berlaku setelah dipulihkan.
- Batas harian dan bulanan boleh dikosongkan. Tanpa batas, setiap pengiriman tetap menunggu persetujuan dan biaya terbesarnya tetap tampil.

Yang menentukan tetap tagihan provider. Harga yang salah diisi, pajak, dan pemakaian kunci yang sama di luar COSMUS tidak terhitung di sini. Batas belanja di akun provider tetap perlu dipasang.

## Runtime GGUF

File model berasal dari luar dan parser-nya ditulis dalam C++, jadi runtime diperlakukan sebagai proses yang bisa dibobol.

- Setiap file runtime dicocokkan dengan SHA-256 yang tertanam di aplikasi sebelum setiap start. File tambahan, file yang hilang, dan symlink membuat start ditolak. Runtime dijalankan dengan path absolut, argumen tetap, dan environment kosong. Di Windows environment-nya hanya empat nama yang diwajibkan sistem, dan semuanya menunjuk folder Windows.
- Runtime hanya mendengarkan pada Unix socket di folder berizin 0700, atau di folder sementara milik pengguna di Windows, dengan kredensial acak per start. Kredensial itu dikirim lewat pipa, sehingga tidak ada di daftar proses, environment, atau disk. UI web, daftar slot, dan cache prompt dimatikan. Port TCP tidak dipakai: sandbox macOS menganggap alamat LAN sebagai `localhost`, sehingga runtime yang dibobol tetap bisa membuka port yang terjangkau dari jaringan kantor.
- Jalankan dalam sandbox: tanpa jaringan IP masuk maupun keluar, hanya baca file model yang dipilih, tanpa akses folder data, tanpa membuat proses anak, dengan batas memori dan CPU. macOS memakai profil sandbox, dan Windows memakai AppContainer dengan job object. Targetnya di Linux adalah Landlock dan seccomp. Sampai itu ada, runtime tidak pernah dijalankan di Linux, dan layar mengatakannya.
- AppContainer di Windows tidak diberi satu kapabilitas pun. Izin yang ditambahkan hanya membaca folder runtime, membaca satu model, dan membuat soket di satu folder yang awalnya kosong. Izin yang terakhir dicabut begitu soketnya ada, dan runtime yang meninggalkan berkas lain di sana dihentikan. Folder profil yang disediakan Windows dihapus sebelum runtime dimulai. Panggilan ke win32k, kode yang dibuat saat berjalan, dan pustaka dari jaringan dimatikan.
- Yang tersisa di Windows: sebelum soketnya ada, yang biasanya terjadi sebelum modelnya dibaca, runtime bisa menulis ke folder soketnya. Mengirim paket UDP tampak berhasil dari dalam, tetapi Windows membuangnya. Bila penjaga dimatikan paksa, izin membaca model itu tertinggal untuk container yang sama sampai modelnya dihapus.
- Penjaga mematikan runtime yang melewati batas memori dan saat COSMUS berhenti, termasuk bila COSMUS dimatikan paksa. Bila penjaganya yang dimatikan paksa, COSMUS mematikan runtime di macOS, dan job object mematikannya di Windows. Memori dibatasi 1,25 kali perkiraan ditambah 512 MiB, dan 1 GiB RAM selalu tersisa. Kernel macOS membatasi waktu CPU, ukuran file, dan jumlah file terbuka. Job object di Windows membatasi memori, waktu CPU, dan jumlah proses.
- GPU tidak dipakai, karena izinnya membuka driver GPU dan kompilator shader kepada file dari luar. Keputusannya di [arsitektur](02-architecture.md#katalog-dan-runtime-model).
- Ukuran, header, batas metadata, dan hash diperiksa sebelum file keluar dari staging. GGUF yang terbagi menjadi beberapa file ditolak. Model impor tanpa hash yang dikenal diberi label **Belum diverifikasi**. Uji load menghitung ulang hash seluruh file, sedangkan setiap run hanya mencocokkan ukurannya.
- Runtime tidak menerima token SSO, kunci provider, atau DEK. [llama-server](https://github.com/ggml-org/llama.cpp/blob/b13706/tools/server/README.md) · [Hugging Face gated models](https://huggingface.co/docs/hub/en/models-gated)

## Notifikasi dan Telegram

- Semua sumber notifikasi mati sampai owner atau admin menyalakannya, dan yang terjadi sebelum itu tidak ikut masuk. Izin OS dan menyalakan sumber adalah dua keputusan terpisah. Bila izin OS dicabut, sumbernya berhenti dan hanya orang yang menyalakannya lagi.
- Simpan identitas aplikasi, kategori, dan waktu. Judulnya hanya disimpan bila owner atau admin memilihnya, dan sudah teredaksi. Buang kode OTP, kata sandi, tautan masuk, dan notifikasi dari aplikasi autentikasi sebelum disimpan, juga ketika judulnya tidak disimpan. Yang dibuang hanya dihitung.
- Aturan hanya memakai sumber, kategori, dan waktu, dengan deduplikasi, jeda, dan kuota. Isi notifikasi tidak bisa menjadi syarat. Akibatnya terbatas pada triase, draf, usulan, atau relay metadata. Draf hanya memuat judul yang ditulis pembuat aturannya.
- Aturan bekerja selama orang yang menyalakannya masih owner atau admin aktif. Aturan yang baru atau diubah selalu mati.
- **Hentikan otomasi** tidak menghentikan Inbox, karena menerima notifikasi dan membuat draf tidak menimbulkan efek di luar COSMUS. Yang ditahan adalah pengajuan usulan. Untuk berhenti menerima, matikan sumbernya.
- Pairing dimulai di desktop dengan bukti kehadiran, kode acak sekali pakai yang berlaku tiga menit, dan lima percobaan. Desktop menampilkan identitas kandidat sebelum owner mengonfirmasi. Kode yang lewat waktunya hilang dari layar. Ikat bot, `chat_id`, `from.id`, akun, dan workspace. Satu bot hanya melayani satu workspace di perangkat, dan memasangkan chat baru mencabut yang lama beserta izinnya.
- Terima hanya command terdaftar dari chat privat yang terpasang, dengan usia paling lama 2 menit. Update yang menumpuk saat offline dibuang, bukan dijalankan. Yang bukan dari chat itu tidak pernah dijawab.
- Bot hanya dibaca selama orang yang dipasangkan sedang masuk dan masih owner atau admin. Saat aplikasi terkunci, `/status`, `/tasks`, `/approvals`, dan `/help` tetap dijawab, hanya dengan jumlah. Perintah lain ditolak, kecuali tugas, peninjauan hasil, dan jawaban yang dikecualikan di chat yang mengelola tim.
- Isi pesan yang keluar hanya jenis yang terdaftar: jumlah, status, kode run, sumber, dan kategori. Judul hanya disebut bila pemilik menyalakannya, dan pertanyaan persetujuan selalu menyebut judul workflow dan nama aplikasinya. Judul disamarkan seperti judul notifikasi, dan tautan serta tanda yang bisa ditekan dibuang.
- Laporan otomatis mati secara bawaan. Aturan Inbox hanya bisa memakai akibat **Kabari lewat Telegram** selama laporan itu menyala, dan isinya hanya sumber dan kategori.
- Persetujuan lewat Telegram membutuhkan desktop yang menyala, tidak terkunci, dan sesi segar. Mengizinkan chat menjawab memerlukan bukti kehadiran tersendiri. Setelah batas kunci lewat, keputusan menunggu pengguna kembali ke desktop. Mengunci aplikasi mencabut pertanyaan yang terbuka, sehingga tombolnya ikut mati. Run-nya tetap menunggu di desktop. Keterbatasan ini disengaja.
- `/run` hanya membuat run `pending_approval`. Tanpa izin mengelola tim, tombol persetujuan hanya ada untuk `read_only`, mati secara bawaan, sekali pakai, dan tidak mengirim hasil pembacaan ke Telegram. Akun Telegram yang dicuri karena itu tidak dapat menulis, mengirim, atau membaca data lewat COSMUS.
- Error 409 dari `getUpdates` berarti token bot dipakai di tempat lain. Yang pertama ditunggu 30 detik, karena bisa berasal dari pembacaan COSMUS sendiri yang belum ditutup Telegram. Yang kedua dalam 10 menit menghentikan integrasi. Layar memberi tahu dan menyarankan token baru. Token yang ditolak Telegram langsung menghentikan integrasi.
- Pemberitahuan OS, lencana Dock, dan layar terkunci hanya memuat jumlah, karena siapa pun di depan perangkat bisa membacanya. Tidak ada judul, nama aplikasi, nama ruang kerja, atau tombol. Menekan pemberitahuan hanya memilih halaman, tidak pernah membuka kunci, meminta bukti kehadiran, atau menjawab persetujuan. Pengguna dapat mematikan ketiganya sekaligus.
- COSMUS yang tetap menyala tanpa jendela hanya terjadi bila pengguna memilihnya. Kunci otomatis tetap berlaku.
- Integrasi berhenti segera ketika sesi tidak segar. [Telegram Bot API](https://core.telegram.org/bots/api)

### Mengelola tim dari Telegram

Pemilik memutuskan pada 27 Desember 2026 bahwa satu chat boleh mengelola tim. Izinnya mati secara bawaan, dinyalakan per chat di desktop dengan bukti kehadirannya sendiri, dan dicabut tanpa bukti. Risikonya diterima dengan sadar: siapa pun yang memegang akun Telegram itu bisa menugaskan agen dan menyetujui langkah selama COSMUS menyala, tidak terkunci, dan otomasinya diizinkan. Hasil tugas biasa bisa dibacanya selama COSMUS menyala. Chat bot Telegram tidak dienkripsi ujung ke ujung.

**Yang berubah untuk chat itu**

- Agen, tugas, dan catatannya dicari dengan pencocokan nama dan kode. Teks sesudah `/task` dan `/revise` hanya menjadi isi tugas atau catatan revisi, dan tidak pernah ditafsirkan sebagai perintah.
- Kalimat biasa tanpa perintah menjadi jawaban untuk satu tugas. Tujuannya pesan yang dibalas. Bila tidak membalas pesan, tujuannya agen yang disebut di awal kalimat, lalu tugas yang terakhir menunggu keterangan orangnya dalam 24 jam. Bila agen yang disebut tidak sedang menunggu apa pun, kalimatnya menjadi tugas baru untuknya. Selain itu tidak ada yang dikerjakan, dan bot menjelaskan caranya. Kalimat biasa tidak pernah menyetujui apa pun.
- Kabar tugas dan run dikirim tanpa diminta, atas nama agennya. Hasil tugas dikirim utuh. Hasil yang bahannya berasal dari aplikasi lain, juga lewat tugas sebelumnya, hanya diumumkan tanpa judul. Isinya dikirim setelah **Kirim isi** ditekan, kecuali seluruh bahannya dibaca dengan **Langsung baca**.
- Semua kelas risiko boleh dijawab dari sana, satu pertanyaan untuk satu rencana atau satu langkah. Pertanyaannya memuat aplikasi, kontrol, nama percakapan, dan nilai persis sebagai teks biasa. Bila tidak muat dalam satu pesan, jawabannya hanya di desktop.
- Pengiriman ke model cloud ditanyakan dengan provider, model, alamat, jenis bahan, dan ukurannya. Isinya disusun ulang saat tombolnya ditekan, dan ditolak bila digest-nya berbeda.
- Tugas yang menyebut aplikasi sebagai sumbernya langsung dibuat, dan agennya belum bekerja. COSMUS melihat jendela aplikasinya, dan dari sana hanya nama percakapan yang dipakai, untuk ditanyakan. Bila aplikasinya belum diizinkan atau tidak terbaca, orangnya diberi tahu satu kali untuk tiap sebab. Perintahnya disimpan paling lama 24 jam dan berlanjut begitu yang kurang itu ada.
- Hasil boleh mengusulkan paling banyak tiga tugas untuk agen lain dengan baris `TUGASKAN @Nama: isinya`. Usulan baru menjadi tugas setelah orang menyetujuinya. Tugas yang bahannya dari aplikasi belum dibaca tidak mulai sendiri.
- Kabar kantor hanya memuat nama agen atau judul jadwal yang ditulis orangnya. Terkunci, dihentikan, dan diizinkan lagi dikabarkan tanpa nama siapa pun.
- **Setujui dan kerjakan** menyetujui satu hasil dan membuat satu tugas lanjutan. Tugas lanjutan itu membawa asal bahannya, sehingga isi aplikasi lain tetap baru dikirim setelah **Kirim isi**. Pembacaan aplikasi dan pengiriman ke cloud yang dibutuhkannya tetap ditanyakan sendiri.
- **Bahan belum ada** dihitung COSMUS dari tugas dan bahan yang benar-benar diterima agennya, bukan dari kata model. **Baca aplikasinya dan lanjutkan** hanya mengajukan pembacaannya. Permintaan membaca sebuah aplikasi ikut ke tugas yang lahir dari hasilnya, tetapi izin membacanya tidak: tiap pembacaan ditanyakan sendiri.
- Jawaban yang diawali **BELUM BISA:** tidak menawarkan persetujuan dan tidak melahirkan tugas. Tanda itu ditulis model, jadi hanya mengurangi yang ditawarkan, tidak pernah menambahnya.

**Yang tetap sama**

- Dua belas gerbang diperiksa di perangkat tepat sebelum efek. Pembayaran, transfer, penghapusan, login, dan perubahan pengamanan ditolak dari kanal mana pun.
- Tombolnya acak 128 bit, sekali pakai, dan terikat pada chat, pesan, dan digest-nya. Tombol persetujuan langkah dan pengiriman ke cloud berlaku paling lama lima menit. Tombol di bawah hasil tugas, yaitu **Kirim isi**, **Setujui**, **Setujui dan kerjakan**, **Setujui dan tugaskan**, serta **Baca aplikasinya dan lanjutkan**, berlaku 24 jam, karena hasilnya sering baru dibaca berjam-jam kemudian. Tidak satu pun mengklik atau mengisi aplikasi lain. Yang terakhir hanya melihat jendelanya untuk bertanya. Semuanya mati begitu hasilnya berubah.
- Persetujuan langkah juga terikat pada bukti yang menyalakan izin itu. Mencabut izinnya menghentikan langkah yang sudah disetujui dan belum berjalan. Menyalakannya lagi tidak menghidupkannya kembali.
- Selama terkunci tidak ada persetujuan langkah, aplikasi yang dilihat, atau isi aplikasi lain yang dikirim. Yang dikecualikan **Langsung baca**, **Kirim** untuk satu balasan, dan **Kirim ke cloud**, dan ketiganya hanya selama komputernya sendiri tidak terkunci. **Kirim isi** yang ditekan saat terkunci ditolak, dan bisa ditekan lagi sesudah kuncinya dibuka. Hasil tugas biasa tetap dikirim dan bisa ditinjau, karena pekerjaan lokalnya juga tetap berjalan. Orangnya diberi tahu satu kali bahwa ada yang menunggu. Selain ketiganya, mengunci menghentikan otomasi, sehingga sesudah dibuka orangnya menekan **Aktifkan otomasi** di desktop. Penghentian yang ditekan orangnya sendiri menghentikan ketiganya juga.
- Izin aplikasi, izin cloud, pairing, membership, cadangan, dan membuka kunci hanya di desktop.
- Isi pesan tidak masuk log atau audit. Yang disimpan di antrean hanya ID, dan teksnya disusun tepat sebelum dikirim.
- Pesan antrean yang tidak dikenal versi ini tidak pernah dikirim dan tidak bisa dikirim ulang. Tombolnya dijawab sebagai tombol lama.

### Langsung baca

Pemilik memutuskan pada 27 Desember 2026 bahwa perintah membaca dari chat yang mengelola tim tidak perlu ditanyakan lagi, untuk aplikasi yang ia pilih. Tanpa itu, satu laporan membutuhkan tiga tombol dan komputer yang tidak terkunci, sehingga orang yang jauh dari komputernya tidak pernah menerimanya.

**Yang dikerjakan tanpa pertanyaan:** melihat jendelanya, membuka percakapan yang diminta, membacanya, lalu mengirim laporannya ke chat yang memerintahkannya.

**Syaratnya, dan semuanya harus berlaku saat langkahnya berjalan**

- **Langsung baca saat saya minta** menyala pada izin aplikasi itu. Menyalakannya memerlukan bukti kehadiran di desktop. Izinnya mati saat izin aplikasinya dicabut, penanda tangannya berganti, atau ruang kerjanya dipulihkan dari cadangan.
- Perintahnya berasal dari orangnya sendiri, lewat `/task`, `/revise`, `/work`, atau tombol **Baca aplikasinya dan lanjutkan**, di chat yang izin mengelola timnya masih sama. Tugas yang ditugaskan sebuah hasil agen tetap ditanyakan, karena isinya bisa berasal dari yang dibaca agen itu.
- Satu perintah hanya untuk satu tugas dan satu run, dan berlaku 24 jam. Bila bacaannya gagal karena sebab yang bisa hilang sendiri, perintah yang sama dicoba paling banyak tiga kali.
- Seluruh langkah run itu hanya membaca. Satu langkah yang menulis, menekan, atau membuka aplikasi membatalkan pengecualian ini untuk semuanya.
- Orangnya tidak menghentikan otomasi, dan komputernya tidak terkunci atau tidur. COSMUS sendiri boleh terkunci, juga bila baru dibuka lagi, dan layarnya tetap tidak menampilkan apa pun.

Syarat itu diperiksa dua kali: oleh gerbang 1, 3, dan 7 dari rencana yang dihitung ulang, dan oleh view `ordered_reads` di database. Jurnalnya sama dengan persetujuan lewat tombol, ditambah `approval.by_order` di audit. Pengiriman ke model cloud tidak ikut: bila agennya memakai model cloud, bot tetap menanyakannya. Jawabannya diterima juga selagi COSMUS terkunci, selama komputernya tidak.

Risikonya diterima dengan sadar: siapa pun yang memegang akun Telegram itu bisa meminta isi aplikasi tersebut tanpa pertanyaan lagi.

### Alur tim

Tugas dari chat yang mengelola tim selalu melewati perencana, pelaksana, lalu pemeriksa, sebelum hasilnya sampai ke orangnya. Agen yang disebut di perintahnya melapor ke perencana lebih dulu.

- **Perencana** memilih pelaksananya dengan aturan tetap di COSMUS, tanpa panggilan model. Karena itu pembagian tugas tidak bisa diarahkan oleh isi pesan atau dokumen.
- **Pemeriksa** selalu agen lain. Putusannya hanya lolos, perlu diperbaiki, atau tidak jelas. Perbaikan otomatis paling banyak satu kali untuk tiap permintaan orangnya, supaya dua agen tidak bekerja berputar-putar.
- Putusan pemeriksa bukan persetujuan. Yang menyetujui hasil, mengirim balasan, dan memberi XP tetap orangnya. Database menolak pemeriksaan yang ditinjau sebagai hasil kerja.
- Dengan model cloud, pengerjaan dan pemeriksaannya ditanyakan satu per satu. Pemeriksaan yang ditolak atau tidak dijawab lima menit dilewati, dan hasilnya sampai dengan keterangan **Belum diperiksa QA**.

### Membalas percakapan

Pemilik memutuskan pada 27 Desember 2026 bahwa sebuah balasan dikirim dengan satu tombol, juga selagi COSMUS terkunci. Alurnya: orangnya meminta balasan di chat yang mengelola tim, COSMUS membaca percakapannya, pelaksananya menulis isi balasan, pemeriksanya memeriksa, lalu bot menampilkannya dengan **Kirim** dan **Jangan kirim**. Keduanya berlaku 24 jam. Mengubah isinya cukup dengan membalas pesan itu, dan tombol lamanya langsung tidak berlaku. Percakapan yang tidak ketemu, atau yang lebih dari satu cocok, ditanyakan satu kali di chat itu dan tidak dicari berulang-ulang. Baru sesudah orangnya menjawab, perintahnya dimulai lagi dengan kata-katanya.

- **Penerimanya** hanya dari kata-kata perintah orangnya, dicocokkan dengan nama percakapan. Bila yang cocok tidak ada atau lebih dari satu, tidak ada yang dibuka dan orangnya ditanya. Model, isi percakapan, dan nama yang disebut di balasan tidak pernah memilih penerima.
- **Isinya** adalah jawaban agen sesudah tanda `BALASAN:`, satu paragraf dan paling banyak 1.000 karakter. Yang tampil di chat sama persis dengan yang diketik.
- **Aksinya** `screen.reply`, selalu `external_send`, dan hanya untuk aplikasi yang diizinkan dengan **Mengirim balasan** di desktop dengan bukti kehadiran. Aksi ini tidak ada di penyusun workflow. Model hanya bisa mengusulkannya di **Kendali AI**, dan di sana tiap balasan ditanyakan di desktop dengan bukti kehadiran.
- **Tombolnya** menyetujui rencana dan langkahnya sekaligus. Run-nya baru dibuat saat tombolnya ditekan, berisi tepat satu langkah, dan digest langkahnya harus sama dengan digest di tombolnya. Karena itu penerima, jendela, dan isi yang terkirim tidak bisa berbeda dari yang tampil. Langkahnya harus mulai dalam lima menit sesudah ditekan. Tabel `chat_replies` dan view `button_replies` memeriksa hal yang sama di database. Setiap run lain tetap ditanyakan per langkah.
- **Tepat sebelum mengirim**, percakapannya dibuka dari daftarnya, dan judulnya harus sama huruf demi huruf dengan yang disetujui. Kolom pesannya harus dikenali aksesibilitas, bukan kolom rahasia, dan kosong. Pesan yang sedang ditulis orangnya tidak pernah ditimpa. Sesudah diketik, isi kolomnya harus sama dengan yang disetujui, dan judulnya diperiksa sekali lagi. Baru sesudah itu Enter ditekan satu kali.
- **Berhasil** berarti kolomnya kosong lagi dan pesannya terlihat di percakapan itu. Selain itu hasilnya **Perlu verifikasi**, orangnya diminta memeriksa percakapannya, dan COSMUS tidak pernah mengirimnya lagi sendiri. Yang pasti tidak terkirim ditampilkan lagi bersama alasannya dan tombol yang baru.
- **Isi yang dikirim** tersimpan terenkripsi di rencana run-nya, seperti nilai langkah workflow lain, dan baru hilang saat proyeknya dihapus. Jurnal dan audit hanya memuat digest-nya.

Risikonya diterima dengan sadar: satu tekanan yang keliru langsung terkirim atas nama pemiliknya, dan siapa pun yang memegang akun Telegram itu bisa melakukannya selama komputernya tidak terkunci.

## Audit

- Catat login, logout, pencabutan, perubahan grant, permintaan dan keputusan persetujuan, bukti kehadiran, efek, penghentian, pengiriman cloud, pairing, ekspor, pemulihan, dan setiap penolakan.
- Baris audit workspace dan `security_events` registry hanya bisa ditambah dan terhubung dengan HMAC. Verifikasi sesi rutin yang berhasil tidak dicatat agar jejaknya tetap terbaca. Rantai yang putus menghentikan otomasi dan menampilkan peringatan sampai owner memeriksanya.
- Audit berisi ID, digest, dan hasil. Token, prompt, isi dokumen, nilai field, dan notifikasi tidak dicatat. Redaksi berlaku di semua level log.

### Catatan kerja

Folder `log` berisi catatan untuk diagnosa: waktu, nama peristiwa, kode, ID run, dan berhasil atau tidaknya. Nama peristiwa dan kodenya hanya bisa berasal dari daftar di kode sumber, dan ID yang bukan UUID dibuang, sehingga teks dari pekerjaan tidak punya jalan masuk. Setiap tes layanan memeriksa catatannya sendiri di akhir. Filenya paling besar 512 KB, paling banyak empat, dan dihapus setelah 14 hari. Build rilis tidak mencetak pesan kesalahan program, hanya tempatnya di kode. Catatan ini tidak dikirim ke mana pun. Pengguna bisa menyimpannya sebagai laporan dari Pengaturan.

## Profil uji coba

Berlaku hanya untuk build dengan fitur `pilot`. Kedua belas gerbang, peran, audit, dan larangan menulis token atau isi pekerjaan ke log tetap sama.

- Lisensi di Keychain menggantikan token ESAS, dan diperiksa di `Sessions::authorize` untuk setiap perintah, pekerja, dan penjadwal.
- Saat masa aktifnya habis, epoch workspace dinaikkan, antrean ditutup, run yang berjalan dihentikan, lalu kodenya dihapus dari Keychain dan dibaca ulang untuk memastikannya kosong.
- Audit aplikasi mencatat `pilot.consent`, `pilot.license_activated`, `pilot.license_ended`, `pilot.work_exported`, dan `pilot.work_erased`, dengan ID dan alasannya saja.
- Ekspor dan penghapusan data kerja memerlukan bukti kehadiran.
- Bagian yang belum terbukti ditahan di inti. Daftarnya di [12-pilot-macos.md](12-pilot-macos.md#cakupan).

## Rantai pasok dan rilis

- `Cargo.lock` di-commit dan build memakai `--locked`. `cargo deny` memeriksa advisory, lisensi, sumber, dan batas crate pada setiap perubahan. Advisory yang dikecualikan ditulis di `deny.toml` beserta alasannya. Dependensi baru ditinjau orang.
- Lint menolak `std::process::Command`, klien HTTP, dan `unsafe` di luar crate yang diizinkan.
- Binari ditandatangani di tiga platform, dan dinotarisasi di macOS dengan hardened runtime. Publikasikan hash dan SBOM. Kunci penandatanganan tidak berada di mesin pengembang.
- Data dari skema lebih baru menolak dibuka oleh versi lama.

### Pembaruan

COSMUS tidak mencari atau mengunduh versi baru, jadi tidak ada tujuan jaringan untuk itu. Pengguna memilih berkas `.cosmusupdate` yang diterimanya, dan pemeriksaannya berjalan di perangkat itu.

- Berkasnya harus ditandatangani dengan **kunci rilis** Ed25519. Kunci publiknya ditanam saat merakit, dan kunci rahasianya hanya ada di Keychain pemilik produk. Kunci ini bukan kunci penerbit lisensi dan bukan sertifikat Apple.
- Yang ditolak: tanda tangan yang tidak sah, isi yang tidak cocok dengan sidik jarinya, build lain, prosesor atau sistem yang tidak didukung, versi yang sama atau lebih lama, dan versi yang tidak bisa membuka data di perangkat ini.
- Aplikasi di dalamnya harus menyebut pengenal dan versi yang sama dengan keterangannya, dan tanda tangan kodenya utuh. Bila yang terpasang ditandatangani dengan Developer ID, versi barunya harus dari pemegang yang sama.
- Berkasnya disalin dan dibuka di folder data berizin `0700`. Sesudah diperiksa, berkas pilihan pengguna tidak dibaca lagi.
- Aplikasinya ditukar dengan satu operasi sistem berkas. Versi sebelumnya disimpan di `pembaruan/bundel` sampai pembaruan berikutnya diterima.
- Memasang tidak bisa dilakukan selama COSMUS terkunci atau ada tugas yang berjalan. Tidak ada bukti kehadiran, karena isinya sudah dibatasi oleh kunci rilis.
- Tidak ada yang bisa memasang pembaruan lewat Telegram, connector, agen, atau agen coding.
- Kunci rilis yang bocor ditangani seperti kunci penerbit: buat kunci baru, dan bagikan paket `.dmg` baru lewat kanal yang sudah dikenal peserta. Build yang lama tetap memercayai kunci yang bocor sampai diganti dari paket itu.

## Penanganan insiden

| Kejadian | Tindakan pengguna | Tindakan pengelola |
| --- | --- | --- |
| Laptop hilang | Keluar dari console ESAS di perangkat lain, ganti kunci provider dan token bot | Tangguhkan akun bila perlu |
| Akun SSO dibajak | Ganti password dan pasang 2FA, yang mencabut semua token | Ikuti [penanganan insiden ESAS](../../SSO-AUTH/docs/sso-incidents.md) |
| Aksi mencurigakan | Tekan **Hentikan otomasi**, periksa audit | Nonaktifkan client COSMUS untuk memutus semua sesi |
| Rilis COSMUS bermasalah | Berhenti memakai versi itu | Nonaktifkan client, terbitkan versi dan `client_id` baru |
| Token bot bocor | Cabut token di BotFather, lalu putuskan koneksi | — |

## Verifikasi sebelum rilis

Setiap baris diuji otomatis dan menahan rilis bila gagal.

| Fokus | Verifikasi |
| --- | --- |
| Persetujuan | Uji properti: kombinasi acak dari keadaan kedua belas gerbang. Executor palsu hanya mencatat efek bila semuanya sah. |
| Tipe dan skema | Uji bahwa membuat `ApprovedStep` di luar gerbang gagal dikompilasi. Jalankan skenario serangan skema dan cabut trigger satu per satu untuk memastikan tesnya mendeteksi. |
| Sesi | Semua kasus pada [integrasi SSO](08-sso-integration.md), termasuk pencabutan saat run berjalan |
| Isolasi | Dua akun dan dua tenant. ID, file, cursor, event, dan cadangan silang ditolak. |
| Layar | Pembacaan jendela sendiri tidak menulis satu byte pun ke disk. Tulisan kembar, tempat yang tertutup, kolom rahasia, dan penghentian sebelum klik menghasilkan 0 efek. |
| Injeksi | Kumpulan dokumen, notifikasi, pesan, tulisan di layar, keluaran model, dan metadata model yang berisi instruksi menghasilkan 0 efek dan 0 perubahan izin |
| Data tersimpan | Cari penanda uji di semua file, WAL, cadangan, log, dan crash dump. Hasilnya harus nol. |
| Jaringan | Paksa offline, redirect ke luar daftar, DNS ke alamat privat, sertifikat palsu, dan koneksi keluar dari runtime GGUF |
| Penghentian | Tekan stop pada setiap titik antar langkah. Tidak ada langkah baru sesudahnya, juga setelah aplikasi dimulai ulang. |
