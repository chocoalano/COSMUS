# 05 · Design system

## Arah visual

Gunakan prototipe `konsep-uiux-workspace-gpui.html` sebagai acuan susunan layar dan interaksi. Warnanya tidak diambil dari sana. Tema gelap memakai palet SSO-AUTH dengan hijau zamrud sebagai aksi utama. Area kerja yang terang memakai mint dan biru pucat dengan aksen hijau kebiruan `#0F6B60`, dipilih pengguna pada 27 Desember 2026 bersama rancangan halaman Kantor. Denah kantor pixel-art bernuansa hangat menjadi pusat perhatian. Planner biru, Coder hijau, QA kuning, Ruang Rapat ungu, dan Coffee Corner jingga tetap mudah dikenali dari label serta perabotnya.

Permukaannya memakai kaca bergaya macOS: desktop di belakang jendela terlihat buram di latar, dan bilah atas serta sidebar mengambang di atasnya sebagai lapisan putih tipis. Aturannya di bagian Kaca. Perkenalan sistem adalah satu-satunya layar dengan warna sendiri.

Semua karakter merupakan agen yang dapat dipilih. Pada tampilan pertama setelah masuk, pengguna langsung melihat agen, status, aksi berikutnya, dan pemakaian token kerja. Desain memprioritaskan pekerjaan yang dapat dilakukan dan data yang perlu ditinjau.

## Token visual

Sumbernya `SSO-AUTH/resources/css/app.css`. Nama dan nilai token ditulis sama di `crates/desktop/src/theme.rs`, sebagai `LIGHT` dan `DARK`. Area kerja yang terang memakai `SOLID_LIGHT`, turunannya di tabel kedua. Bila palet SSO-AUTH berubah, tes ini gagal dan menyebut token yang berbeda:

```bash
cargo test -p cosmus-desktop --test tema -- --ignored
```

| Token | Terang | Gelap | Pemakaian |
| --- | --- | --- | --- |
| `background` | `oklch(1 0 0)` | `oklch(0.145 0 0)` | Latar halaman dan tombol kedua. |
| `foreground` | `oklch(0.145 0 0)` | `oklch(0.985 0 0)` | Teks utama. |
| `card` | `oklch(1 0 0)` | `oklch(0.205 0 0)` | Kartu, panel, dan balon. |
| `sidebar` | `oklch(0.985 0 0)` | `oklch(0.205 0 0)` | Rail dan header. |
| `muted` | `oklch(0.97 0 0)` | `oklch(0.269 0 0)` | Pilihan yang berlaku, baris terpilih, dan pesan. |
| `muted-foreground` | `oklch(0.556 0 0)` | `oklch(0.708 0 0)` | Keterangan dan metadata. |
| `primary` | `oklch(0.508 0.118 165.612)` | `oklch(0.432 0.095 166.913)` | Aksi utama. |
| `primary-foreground` | `oklch(0.979 0.021 166.113)` | sama | Teks di atas aksi utama. |
| `destructive` | `oklch(0.577 0.245 27.325)` | `oklch(0.704 0.191 22.216)` | Kesalahan, efek tak pasti, dan penghentian. |
| `border` | `oklch(0.922 0 0)` | `oklch(1 0 0 / 10%)` | Pembatas halus. |
| `input` | `oklch(0.922 0 0)` | `oklch(1 0 0 / 15%)` | Batas tombol dan kolom isian. |
| `sidebar-primary` | `oklch(0.596 0.145 163.225)` | `oklch(0.696 0.17 162.48)` | Cincin fokus 2 dp dengan jarak 3 dp, dan penanda pilihan. |
| `amber-600`, `amber-500` | `oklch(0.666 0.179 58.318)` | `oklch(0.769 0.188 70.08)` | Menunggu tinjauan, izin, dan peringatan. |

Dua pemakaian berbeda dari SSO-AUTH karena keterbacaan. Fokus memakai `sidebar-primary`, sebab `ring` terlalu pucat sebagai satu-satunya penanda. Tombol utama yang disentuh memakai `chart-5` di tema terang dan `chart-4` di tema gelap, sebab `primary/80` menurunkan kontras teksnya.

Area kerja yang terang mengganti token berikut. Yang tidak disebut tetap milik SSO-AUTH.

| Token | Nilai | Pemakaian |
| --- | --- | --- |
| `primary`, `focus` | `#0F6B60` | Aksi utama, cincin fokus, tautan, dan merek. |
| `sidebar` ke `page` | `#E4F2EC` ke `#EDF2FA` | Latar jendela, memudar menyerong dari mint ke biru pucat. |
| `bar` | `#F8FCFB` | Bilah atas, sidebar, dan kontrol segmen. |
| `tint` | `#CFEBE0` | Menu yang terbuka, baris terpilih, dan latar status yang baik. |
| `caution` | `#FEF6E2` | Latar yang menunggu keputusan pengguna. |
| `muted` | `#F0F5F4` | Ringkasan agen dan strip COSMUS di Monitoring. |
| `muted-foreground` | `#4A5A57` | Keterangan dan metadata. |
| `success`, `warning` | `#0B7F62`, `#B45309` | Penanda baik dan perhatian. |

Tema bawaan mengikuti OS. Pengguna dapat memilih **Terang**, **Gelap**, atau **Ikuti sistem** di Pengaturan. Pilihannya berlaku untuk perangkat, termasuk layar masuk dan layar terkunci.

### Kaca

Desktop hanya terlihat bila OS menyediakan efek buram di belakang jendela dan pengguna tidak mengaktifkan **Kurangi transparansi**. Selain itu semua permukaan solid dengan warna di tabel atas. Saat ini baru macOS yang memakainya. Windows dan Linux solid sampai efeknya dibuktikan di sana. Perubahan pilihan OS diikuti tanpa membuka ulang COSMUS.

Kacanya berlapis. Makin dekat ke teks panjang, makin pekat.

| Lapis | Kepekatan di terang | Dipakai untuk |
| --- | --- | --- |
| Latar jendela, `sidebar` ke `page` | 80% | Semua layar. Di gelap 84%. |
| Bilah, `bar` | Putih 78% di atas latar | Bilah atas, sidebar, dan kontrol **Denah / Daftar**, dengan garis cahaya `rim` di tepi atasnya. |
| Kartu, `card` | Putih 92% di atas latar | Antrean, Monitoring, aktivitas, denah, dan panel lain yang harus dibaca. |
| Melayang, `raised` | Tidak tembus | Menu ruang kerja, panel akun, nama agen, balon, dan cincin fokus. |

- Kepekatan hanya berlaku pada latar. Teks dan ikon tidak pernah ikut memudar.
- Kontras teks minimal 4,5:1 dan penanda minimal 3:1 di atas wallpaper hitam maupun putih, dua batas untuk semua wallpaper. `tests/tema.rs` menghitungnya untuk setiap lapis.
- Karena itu `muted-foreground`, `destructive`, `success`, `warning`, dan `focus` di atas kaca satu tingkat lebih kuat dari tabel di atas. `foreground`, `primary`, dan `primary-foreground` tidak berubah.
- **Sheet persetujuan, pratinjau pengiriman, dan halaman tinjauannya selalu solid.** Isi yang akan disetujui tidak boleh bercampur dengan apa pun di belakangnya. `theme::solidly` menjaganya, dan ada tes yang gagal bila dilepas.
- GPUI hanya bisa memburamkan yang ada di belakang jendela, bukan yang ada di belakang sebuah elemen. Jadi yang melayang di atas isi COSMUS dibuat solid atau hampir solid, bukan kaca.

Gunakan skala spacing 4, 8, 12, 16, 24, dan 32 dp. Radius mengikuti SSO-AUTH: tombol dan kolom isian 12 dp, pesan 14 dp, kartu dan modal 18 dp. Bilah atas dan sidebar 20 dp. Gunakan elevasi lebih kuat pada modal approval. Surface dengan notifikasi butuh batas dan teks yang eksplisit. Ikon memakai Lucide, sama seperti SSO-AUTH, dan artinya selalu tertulis di sebelahnya.

Tipografi memakai font sistem dari masing-masing platform. Gunakan ukuran 30–42 dp pada judul layar, 18–22 dp pada panel utama, 14–15 dp untuk isi, dan 12–13 dp untuk metadata. Durasi dan ID pendek memakai monospace. Angka di Monitoring memakai digit selebar sama (`tnum`), supaya tidak bergeser saat diperbarui. Hindari pengunduhan font saat startup.

### Palet uji coba

Profil uji coba memakai warna perkenalan sistem di semua halaman, bukan palet SSO-AUTH: `PILOT_DARK` sebagai bawaan dan `PILOT_LIGHT` untuk pilihan terang. Hijaunya sama dengan perkenalan, bidangnya pekat, dan sudut serta kartunya mengikuti layar perkenalan. `tests/tema.rs` memeriksa kontras teks paling rendah 4,5 dan fokus paling rendah 3 di setiap bidang. Acuannya `crates/desktop/src/intro.rs` dan `theme::NEON`.

## Tata letak jendela

Ukuran jendela terkecil 720×560 dp. Bilah atas dan sidebar mengambang 10 dp dari tepi jendela.

| Lebar jendela | Sidebar | Kantor |
| --- | --- | --- |
| ≥ 1200 dp | 152 dp, ikon dan label sebaris | Dua kolom: denah dua pertiga, lalu antrean, Monitoring, dan aktivitas di sisanya. |
| 978–1199 dp | 76 dp, label kecil di bawah ikon | Dua kolom. Kolom kanan paling sempit 320 dp. |
| 720–977 dp | 76 dp | Satu kolom. Antrean naik ke atas denah selama ada yang menunggu. |

Kedua kolom Kantor bertumpuk sendiri-sendiri dengan jarak 16 dp, jadi aktivitas tidak menunggu denahnya selesai. Monitoring yang dilipat menyisakan judulnya, dan aktivitas naik mengisi tempatnya. Halaman tidak pernah bergulir ke samping.

Di macOS header menyatu dengan bilah judul. Ketiga tombol jendela berada di dalam bilah atas, ruang selebar 84 dp disisihkan untuknya, dan bagian header yang kosong bisa dipakai menggeser jendela. Di bawah lebar 1120 dp, label **Pengembangan** disingkat **Dev** supaya semua kontrol tetap muat. OS lain memakai bilah judulnya sendiri.

Halaman Tugas, Kotak masuk, dan Pengetahuan memakai dua kolom mulai lebar 900 dp, dan satu kolom di bawahnya.

Navigasi utama mencakup Kantor, Agen, Tugas, Kotak masuk, Pengetahuan, Riwayat, Pemakaian, Model AI, dan Pengaturan. Yang terbuka ditandai bidang mint dan huruf yang lebih tebal. Nama ruang kerja dan peran pengguna tampil di bawah judul **Kantor**. Menekannya membuka menu dengan **Tutup ruang kerja**. Halaman tugas tidak dinamai Ruang Kerja, karena nama itu dipakai untuk wadah proyek dan datanya. Agen dibuka dari denah dan daftar di Kantor. Menu muncul bersama halamannya. Tugas, Pengetahuan, dan Pemakaian ada sejak M3, Model AI sejak M5, dan Kotak masuk sejak M7. Kelimanya hanya tampil saat sebuah ruang kerja terbuka. Menu Kotak masuk membawa jumlah yang belum dibaca, dan teknologi bantu membacanya sebagai **Kotak masuk, 2 belum dibaca**. Halaman **Workflow dan jadwal** dibuka dari Tugas. Tombol **Persetujuan · 2** muncul di header selama ada run yang menunggu jawaban, dan angkanya adalah jumlah run itu. Di Kantor tombol itu tidak diulang, karena antreannya sendiri yang memuatnya. Bot Telegram dikelola di Pengaturan. Bila bot berhenti sendiri, Kantor menampilkan peringatannya dengan tombol **Buka Pengaturan**. Header menampilkan akun, organisasi, dan status sesi. Tombol **Hentikan otomasi** berada di header selama otomasi belum berhenti, dan **Aktifkan otomasi** menggantikannya sesudah berhenti. Di sampingnya tertulis keadaannya: **Otomasi berhenti**, **Izin otomasi kurang**, **Siap tanpa layar**, **Menyiapkan otomasi**, **Pembaca layar gagal**, atau **Otomasi siap**. Yang terakhir hanya tampil setelah semua izin ada dan pembaca layarnya lolos pemeriksaan. Halaman **Workflow dan jadwal** menjelaskan yang kurang dan membedakan otomasi yang dihentikan orang dari yang berhenti karena COSMUS terkunci. Pada layar tanpa header, seperti layar masuk dan layar terkunci, tombolnya di pojok kanan atas selama otomasi belum berhenti. Di bawah lebar 1120 dp, header memendekkan nama akun. Di bawah 920 dp tombolnya menjadi **Hentikan** atau **Aktifkan**, dan keadaannya cukup dibaca dari tombol itu. Nama lengkapnya tetap dibaca teknologi bantu.

## Komponen dan keadaan

| Komponen | Data yang ditampilkan | Aksi dan keadaan |
| --- | --- | --- |
| Perkenalan sistem | Pembuka dan tiga babak: kantor agen, persetujuan, dan data | Tampil satu kali sebelum layar masuk pertama. **Lewati** dan Escape selalu tersedia. Diputar ulang lewat **Lihat perkenalan sistem** di layar masuk atau **Putar perkenalan** di Pengaturan. Rinciannya di bagian Perkenalan sistem. |
| Layar masuk | Nama produk, alamat ESAS yang dituju, status koneksi, dan versi | Tombol utama **Masuk dengan akun SSO** dan tombol kedua **Pakai akun lain**. Tidak ada kolom email atau password. Tanpa internet, jelaskan bahwa login pertama perlu koneksi. |
| Menunggu browser | Sisa waktu dan petunjuk bila browser tidak kembali | **Buka browser lagi** dan **Batal**. Setelah satu menit, tampilkan petunjuk pemasangan 2FA. |
| Pemilih organisasi | Nama organisasi yang memberi akses | Satu organisasi dipilih otomatis. Tidak ada organisasi menampilkan cara meminta akses ke admin. |
| Status sesi | **Terverifikasi**, **Offline · sisa 6 hari**, **Perlu masuk ulang**, atau **Akses dicabut** | Buka panel akun berisi rincian, verifikasi sekarang, PIN, kunci, ganti akun, dan keluar. Pada mode offline, fitur yang tidak tersedia tetap terlihat dengan alasannya. |
| Layar terkunci | Akun, alasan terkunci, dan status otomasi | **Buka kunci**, **Buka kunci lewat browser**, dan **Ganti akun**. Kolom PIN hanya muncul bila verifikasi OS tidak tersedia. Tampilkan sisa percobaan. Mengunci aplikasi menghentikan otomasi, jadi biasanya yang tampil hanya **Otomasi: Berhenti**. **Hentikan otomasi** muncul bila keadaannya tidak terbaca atau belum berhenti. **Menunggu Anda** menyebut berapa keputusan dan hasil yang menunggu, selama pemberitahuan menyala. Judul workspace, nama tugas, dan isi notifikasi tidak ditampilkan. |
| Pemberitahuan OS dan lencana Dock | Jumlah yang menunggu keputusan, selesai, atau gagal | Paling banyak satu pemberitahuan untuk tiap jenis, dan yang baru menggantikan yang lama. Muncul hanya bila jendela COSMUS tidak aktif, terkunci, atau perangkatnya tidak dipakai lebih dari satu menit. Tidak ada tombol. Menekannya membuka Otomasi, Tugas, atau Riwayat. Selama terkunci, halamannya baru terbuka setelah pengguna membuka kunci. Kembali ke jendela COSMUS menarik semuanya, sedangkan lencananya tetap sampai tidak ada yang menunggu. |
| Pengaturan | Tema, kurangi gerakan, waktu kunci otomatis, pemberitahuan, server SSO, dan versi | Waktu kunci 1, 5, 10, 15, 30, atau 60 menit, tanpa pilihan mematikannya. Pemberitahuan menyala dan suaranya mati secara bawaan. **Kirim contoh** memunculkan dialog izin macOS saat pengguna siap menjawabnya. Bila folder data ikut disinkronkan ke cloud, peringatannya tampil di sini dan di daftar ruang kerja. Bila OS meminta gerakan dikurangi, pilihannya terkunci aktif dengan alasannya. Untuk ruang kerja yang terbuka ada pilihan menampilkan XP, model cloud, cadangan, dan riwayat keamanan. |
| Siapkan tim Anda | Yang belum siap, masing-masing dengan alasannya dalam satu kalimat, dan yang sudah siap dalam satu baris | Di atas denah, di kolom kiri Kantor. Satu tombol untuk tiap yang belum siap: **Pasang model**, **Pilih aplikasi**, **Minta izin**, **Atur Telegram**, dan **Aktifkan otomasi**. Hanya yang pertama yang memakai warna utama. Tampil hanya untuk yang boleh dilakukan perannya, hilang sendiri setelah lengkap, dan **Nanti saja** menyembunyikannya sampai COSMUS dibuka lagi. Di jendela yang sempit hanya satu langkah berikutnya yang tampil, supaya denahnya tetap terlihat. Bila yang kurang hanya izin berjalan, tombolnya cukup di bagian atas jendela. |
| Menunggu izin Anda | Agen yang menunggu, aplikasinya, dan izin yang kurang | Menggantikan kartu **Siapkan tim Anda** selama ada perintah dari Telegram yang tertahan sebuah izin. Satu baris untuk tiap izin, dengan **Izinkan** atau **Minta izin**. **Izinkan** mendaftarkan aplikasinya bila belum. Sesudah itu baris yang sama menampilkan identitas dan penanda tangannya, akibat **Langsung baca**, lalu **Izinkan dan kerjakan** dan **Atur sendiri**. Yang pertama hanya mengizinkan aksi membaca dan meminta bukti kehadiran. Yang kedua membuka halaman izinnya dengan pilihan yang sama. Izin aplikasi disebut sebelum penghentian dan kunci, supaya kartunya tidak hilang selagi aplikasinya belum diizinkan. Tidak bisa disembunyikan, dan hilang sendiri begitu pekerjaannya berlanjut. |
| Tawaran cadangan | **Cadangan belum dibuat** dan akibatnya dalam satu kalimat | Banner tipis di bawah judul Kantor dengan **Buat cadangan** dan **Tanpa cadangan**. Yang kedua adalah keputusan yang disimpan, jadi labelnya tidak menjanjikan pengingat. Tampil bagi pemilik sampai salah satunya dipilih. |
| Antrean persetujuan | Judul tindakan, agen atau peminta, aplikasi yang disentuh, dan waktunya | Paling atas di kolom kanan. **Tinjau tindakan** membuka sheet persetujuan, dan **Tinjau hasil** membuka hasil di Tugas. Keduanya hanya membuka rincian. Paling banyak tiga baris, lalu jumlah sisanya. Kosong berarti satu kalimat, tanpa tempat kosong. |
| Monitoring | CPU, RAM, dan disk tersedia di perangkat ini, bagian COSMUS, eksekusi ruang kerja, pekerja latar, dan token kerja sejak ruang kerja dibuat | Setiap angka menyebut cakupannya. Yang belum terbaca tertulis **Data belum tersedia**, bukan nol, dan CPU menulis **Mengukur…** sampai cuplikan kedua. Cuplikan yang tertinggal menampilkan **Data lama** beserta usianya. Panah di judulnya melipat panel, dan selama terlipat bebannya tidak diukur untuk layar ini. |
| Aktivitas terbaru | Lima yang terakhir: pelaku, tindakan, hasil, tugas atau run-nya, dan usianya | Pekerjaan agen disebut atas nama agennya, dan keputusan orang atas nama orangnya. Baris yang punya tugas atau run membukanya. **Lihat semua** membuka Riwayat. |
| Pulihkan cadangan | Kolom frasa sandi dan pemilih file di daftar ruang kerja | Frasa sandi yang salah dan file yang rusak memakai pesan yang sama. |
| Denah kantor | Ruang, pintu, sprite, nama agen, dan bubble singkat | Klik atau fokus agen untuk memilihnya. Nama agen terpilih berlatar warna utama dengan cincin di kakinya. Nama agen yang permintaannya menunggu berbingkai jingga dengan ikon segitiga. **Denah / Daftar** adalah satu kontrol segmen, dan **Jeda animasi** hanya menghentikan gerak karakter. Bingkai luar gambarnya dipotong saat digambar, tanpa mengubah asetnya. |
| Daftar agen | Nama, peran, ruang, aktivitas, dan status tugas | Setara dengan denah. Pilihan mengikuti fokus dan sinkron saat mode berubah. |
| Ringkasan agen | Nama, peran, status, dan judul tugas sampai dua baris | **Lihat agen** membuka profilnya, tempat tingkat dan XP. **Buka tugas** atau **Beri tugas** tampil kecuali permintaannya sudah ada di antrean. |
| Panel tugas | Model/rute, dependensi, versi hasil, sumber, dan error yang dapat ditindaklanjuti | Model lokal terpilih lebih dulu, dan bila ada beberapa, pilihannya tampil bersama model cloud. Nama model lokal diikuti **di perangkat ini**. Model cloud harus dipilih sendiri, dan tombolnya berubah menjadi **Tinjau pengiriman**. Start, batal, revisi, persetujuan, dan akses ledger per run. Saat antre/run aktif, tampilkan status yang sesuai. Di bawah hasil, **Setujui hasil** menutup tugasnya dan **Setujui dan kerjakan** juga membuat tugas lanjutannya. Kalimat di bawahnya menyebut bedanya. Hasil yang sudah disetujui masih punya **Kerjakan isinya**. **Bahan belum ada** tampil sebelum tombol kerja bila tugasnya meminta isi aplikasi yang belum dibaca, dengan satu aksi berikutnya. Yang menghalangi didahulukan: **Izinkan [aplikasi]**, **Lengkapi izin [aplikasi]**, **Minta izin Aksesibilitas**, **Minta izin Perekaman Layar**, lalu **Aktifkan otomasi**. Sesudah itu **Baca [aplikasi] dan lanjutkan** atau **Lihat pembacaannya**. Jawaban yang diawali **BELUM BISA:** ditandai belum selesai. Tombol setujunya tidak ada, dan catatan revisinya dikirim lewat **Kirim dan kerjakan lagi**. |
| Daftar tugas | Status, tenggat, dan prioritas yang bukan bawaan | Yang belum disetujui diurutkan menurut prioritas, lalu tenggat, lalu waktu dibuat. **Cari tugas** mencocokkan semua kata dengan judul dan instruksi, dan jumlahnya tertulis. Tenggat yang lewat memakai kalimat **Lewat tenggat**, bukan warna saja. |
| Isian tugas | Judul, jenis, instruksi, agen, prasyarat, prioritas, dan tenggat | **Mulai sendiri setelah prasyaratnya disetujui** hanya muncul bila ada yang ditunggu, dan menyebut bahwa pekerjaannya tetap di perangkat ini. **Baca [aplikasi] dulu** muncul bila tugas umum menyebut aplikasi terdaftar sebagai sumbernya. Bila aplikasi percakapannya belum diizinkan, isiannya mengatakan bahwa agen tidak bisa melihat isinya. |
| Penghitung dan ledger | Total input/output, jumlah panggilan belum diketahui, provider, task, call ID | Pilih tugas atau rentang waktu. Tampilkan `0 token` bagi aturan lokal, `Belum dilaporkan` saat receipt belum ada, dan label Simulasi untuk fixture. |
| Halaman Model AI | Perangkat, **Pemasangan**, **Terpasang**, **Di memori**, dan **Katalog** | Tombol unduh menyebut ukurannya, dan mati bila perangkat tidak cukup, sesi tidak segar, atau ada pemindahan yang sama. Model impor ditandai **Belum diverifikasi**, kecuali isinya sama dengan katalog. Selain pemilik dan admin hanya melihat. Operator masih bisa melepas model dari memori. |
| Kartu model GGUF | Nama, varian quantisasi, revision, ukuran, license metadata, konteks, dan status kecocokan | Status selalu disertai alasannya. Aksi impor, unduh, jeda, lanjut, dan uji load mengikuti status. Menghapus model dan membatalkan pemasangan meminta klik kedua. Model dipilih di panel tugas. |
| Koneksi cloud | Provider, model ID, region jika berlaku, status credential, dan kondisi egress | Bagian **Model cloud** di Pengaturan. **Kompatibel OpenAI** meminta alamat dasarnya, dan sejak itu layanannya disebut dengan nama hostnya di mana pun. Bila `OPENAI_API_KEY` ada di environment, **Isi dari OPENAI_API_KEY** mengisi kolomnya dan pengguna tetap harus menghubungkan sendiri. Provider tidak dipilihkan, supaya kunci tidak terkirim ke provider yang salah. Kunci tidak pernah tampil lagi setelah disimpan. **Putuskan** meminta klik kedua. Selain pemilik dan admin hanya melihat daftarnya. |
| Workflow dan jadwal | Workflow, jadwal, aplikasi terdaftar, riwayat run, dan panduan singkat | **Aktifkan otomasi** melepas penghentian dengan bukti kehadiran. **Tambah aplikasi** menampilkan aplikasi yang sedang berjalan. Run yang belum selesai tampil paling atas. Alasan run berhenti ditulis sebagai kalimat, dan teks yang dibaca dari aplikasi lain selalu berbingkai dengan nama asalnya. |
| Jadwal | Aturan waktunya dalam satu kalimat dengan zonanya, saat berikutnya, yang dibuatnya, dan lima hasil terakhir | **Jadwalkan** ada di workflow yang aktif dan di rincian tugas. Isiannya menampilkan saat berikutnya selama diketik. Yang tidak dikerjakan menyebut alasannya, dan yang menghasilkan sesuatu punya **Lihat run** atau **Buka tugas**. **Hapus** meminta klik kedua. Isian yang belum disimpan tidak hilang saat halaman lain dibuka. |
| Izin aplikasi | Identitas, penanda tangan, dan aksi yang boleh dipakai | Aksinya dibagi dua: **Membaca isinya**, dan **Membuka, mengisi, dan menekan**. Untuk aplikasi baru, yang diperlukan untuk membaca sudah dipilihkan, termasuk percakapan bila itu aplikasi chat. Yang mengubah sesuatu tidak pernah dipilihkan. **Langsung baca saat saya minta** berdiri sendiri di bawah judul **Bila diminta dari Telegram**, menyebut akibatnya sebelum disimpan, dan sudah dipilihkan untuk aplikasi chat yang baru. Bila ada tugas yang menunggu aplikasi itu, **Kembali ke tugas yang menunggu** muncul sesudah diizinkan. **Izinkan** dan **Simpan izin** meminta bukti kehadiran. Browser hanya menawarkan **Membaca kontrol** dan **Membaca dari layar**. Bila izin Perekaman Layar belum ada, penjelasannya dan **Minta izin** hanya muncul selama ada aplikasi yang memakai aksi lewat layar. |
| Rencanakan dengan AI | Kolom tujuan dan penjelasan bahwa hasilnya hanya usulan | Di halaman aplikasi yang boleh dibaca. **Baca aplikasi dan siapkan tugas** membaca satu kali, lalu membuka tugasnya di Tugas. Di sana **Yang terlihat di [aplikasi]** menampilkan persis daftar yang akan diterima model. Setelah model menjawab, **Jadikan workflow** membuka versinya untuk ditinjau. |
| Builder workflow | Aplikasi, urutan aksi, nilai atau pertanyaan, dan tanda selesai | Menyusun dan menyimpan tidak menjalankan apa pun. **Periksa aplikasi** membaca nama kontrol dan tulisan di layar satu kali saat ditekan. Untuk mengetik lewat layar, pengguna memilih tulisan acuannya lalu letak kolomnya: **Tepat di tulisannya**, **Di kanannya**, atau **Di bawahnya**. **Membaca sambil menggulir** meminta bagian jendela, arah, dan jumlah layarnya. **Membuka dan membaca percakapan** meminta nama percakapan satu per baris. **Laporan** memilih agen yang menulisnya dan apa yang diminta, dan hanya berlaku bila ada langkah membaca. Langkah bisa dinaikkan, diturunkan, dan dihapus. Versi baru tampil dengan perbedaan **Baru**, **Dihapus**, atau **Tetap** sebelum bisa diaktifkan. Versi usulan model diberi label **Usulan model · belum ditinjau**. |
| Sheet persetujuan perangkat | Aplikasi, penanda tangan, jendela, kontrol, nilai persis, akibatnya, sumber permintaan, risiko, dan sisa waktu | **Tolak**, **Setujui rencana** atau **Setujui langkah ini**, dan **Lihat rencana** atau **Tutup**. Rinciannya di bagian Sheet persetujuan. Bila target berganti, run berhenti dengan alasannya dan harus diajukan lagi. |
| Pratinjau pengiriman cloud | Tugas, provider, region, model, alamat, batas, lalu seluruh isi yang dikirim | Satu halaman penuh di Tugas. **Batal**, **Lanjut membaca**, dan **Kirim ke [provider]**. Nama tujuan selalu tertulis pada tombol. Aturannya sama dengan sheet persetujuan di bawah. |
| Kotak masuk, bagian Notifikasi | Kategori, sumber, waktu, prioritas, judul bila disimpan, lalu aturan yang cocok beserta alasan dan hasilnya | Membuka notifikasi menandainya dibaca. **Buka tugas** atau **Buka run**, **Simpan sebagai tugas**, **Abaikan**, **Buka draf**, dan **Ajukan usulan**. **Simpan sebagai tugas** hanya mengisi judul di isian tugas, dan orangnya yang menyimpan. Judul dari luar berbingkai dengan nama asalnya. |
| Kotak masuk, bagian Sumber | Keadaan tiap sumber, yang diambilnya, dan jumlah yang tersimpan | Dua langkah terpisah: **Minta izin** memanggil dialog OS, lalu **Nyalakan**. **Izin diperlukan** dan **Sumber belum didukung** disertai penjelasan. Sumber yang izinnya sempat dicabut hanya menyala lagi oleh orang. **Hapus yang tersimpan** meminta klik kedua. Selain pemilik dan admin hanya melihat. |
| Kotak masuk, bagian Aturan | Syarat, akibat, jeda, dan siapa yang menyalakannya | Isian aturan menampilkan berapa notifikasi tersimpan yang akan cocok. Aturan yang baru atau diubah tetap mati sampai dinyalakan. Bila sumbernya mati atau tujuannya sudah tidak ada, panelnya mengatakan itu. |
| Bot Telegram | Nama bot, keadaannya, chat yang dipasangkan beserta nomor akunnya, dan sepuluh pesan terakhir | Bagian **Telegram** di Pengaturan. **Pasangkan chat** meminta bukti kehadiran, lalu menampilkan kode `/start` dan batas waktunya. Setelah ada yang mengirim kodenya, layar menampilkan nama dan nomor akun itu dengan **Ya, ini akun saya** dan **Bukan saya**. **Kelola tim dari chat ini** paling atas, mati di awal, punya bukti kehadirannya sendiri, dan menyebut akibatnya bagi siapa pun yang memegang akun Telegram itu. Di bawahnya **Laporan otomatis**, **Sebutkan judul**, dan **Jawab run baca-saja dari chat**, tiga sakelar terpisah yang juga mati di awal. Yang terakhir disembunyikan selama chat itu mengelola tim, karena sudah tercakup. **Lepas chat** dan **Putuskan bot** meminta klik kedua. Pesan yang belum pasti sampai punya tombol **Kirim ulang**. Selain pemilik dan admin hanya melihat. |
| Saat jendela ditutup | Pilihan **Tetap menyala** dan tempat COSMUS terlihat | Mati di awal, sehingga menutup jendela menutup COSMUS. Bila menyala, tombol **Tutup COSMUS** muncul di bagian yang sama. |
| Perintah chat di halaman workflow | `/run` beserta kode workflow itu | Hanya tampil untuk workflow aktif tanpa isian. Yang lain menyebut bahwa workflow itu diajukan dari komputer. |
| Kontrol stop otomasi | Status otomasi perangkat, run aktif, dan langkah yang membutuhkan verifikasi | Tombol **Hentikan otomasi** terlihat selama otomasi belum berhenti atau keadaannya tidak terbaca. Sesudah berhenti, **Aktifkan otomasi** menempati tempat yang sama. Klik kedua dari klik ganda diabaikan, supaya berhenti yang ditekan tergesa tidak meminta izin berjalan. Mengaktifkannya selalu meminta bukti kehadiran. Aksi yang belum pasti masuk **Perlu verifikasi** dengan pilihan **Sudah terjadi** dan **Tidak terjadi**. Di macOS ada juga menu **COSMUS** di menu bar dan pintasan `⌃⌥⌘.` yang berlaku dari aplikasi mana pun. Keduanya hanya bisa menghentikan. Bila pintasannya sudah dipakai aplikasi lain, panduannya menyebut menu bar saja. |

## Perkenalan sistem

Perkenalan menjelaskan COSMUS sebelum orang diminta masuk. Isinya hanya menjelaskan: tidak membaca data, tidak mengirim apa pun, dan tidak punya tombol yang menyetujui sesuatu. Agennya memakai simulasi kantor yang sama, sehingga tetap 0 panggilan model dan 0 token.

| Bagian | Isi | Gerak |
| --- | --- | --- |
| Pembuka | Judul, ajakan, **> Initialize System**, dan teknologi yang dipakai | Bilah atas turun dalam 0,8 detik. Judul, ajakan, tombol, dan baris teknologi naik bergantian mulai 0,2, 0,4, 0,6, dan 0,8 detik. |
| 1 · Kantor | Denah dengan agen yang berpindah ruang | Garis pemindai turun tiap lima detik. |
| 2 · Persetujuan | Dua belas gerbang dari [06-security.md](06-security.md) | Gerbang terbuka satu per satu, lalu selalu berhenti di **Jawaban Anda**. |
| 3 · Data | Contoh isi yang berubah menjadi sandi, dan tempat kuncinya | Tersandi, lalu terbuka lagi, tiap delapan detik. |

- Warnanya hanya untuk layar ini: latar `#050505`, neon `#00ff41`, dan teks redup `#a0d2ab`. Sesudahnya warna kembali ke palet SSO-AUTH.
- Hujan digital di belakangnya dihitung dari waktu, tanpa keadaan dan tanpa angka acak. Hujannya memudar mulai 60% tinggi layar dan diredupkan di belakang teks. Kecepatannya kira-kira 30 gambar per detik, dan 60 selama babaknya baru masuk.
- Bila gerakan dikurangi, semuanya langsung di tempat dan diam. Isi dan urutannya sama. Jendela yang tidak terlihat tidak digambar.
- Enter melanjutkan, panah kiri dan kanan berpindah babak, dan Escape melewati. Panah kanan di babak terakhir tidak menutup perkenalan.
- Mengunci aplikasi, atau sesi yang berganti, langsung menutupnya. Bila ada otomasi yang berjalan saat perkenalan diputar ulang, **Hentikan otomasi** tetap tampil.
- Pernyataan di dalamnya harus benar. Bila jumlah gerbang, masa offline, atau tempat kunci berubah, teksnya ikut diubah.

## Sheet persetujuan

Persetujuan adalah kontrol keamanan, sehingga susunannya tetap dan tidak dapat diubah tema.

1. **Apa yang akan terjadi**, satu kalimat dengan kata kerja: "Mengisi kolom Judul di Editor kerja".
2. **Di mana**: ikon dan nama aplikasi, penanda tangan, jendela, dan kontrol.
3. **Nilai persis** yang akan ditulis atau dikirim, dalam monospace, utuh, dan dapat digulir.
4. **Siapa yang meminta**: pengguna, notifikasi, Telegram, atau usulan model. Teks dari luar memakai bingkai dan label **Dari [sumber]**.
5. **Risiko dan sisa waktu** sebagai teks, bukan warna saja.
6. Tombol **Tolak**, **Lihat rencana**, dan **Setujui langkah ini**. Pada persetujuan rencana, tombolnya **Tolak**, **Tutup**, dan **Setujui rencana**.

Bagian 2 dan 3 berada di satu area yang bisa digulir. Bagian 1, 4, 5, dan 6 selalu terlihat. **Tutup** dan **Lihat rencana** tidak menjawab apa pun.

| Aturan | Nilai |
| --- | --- |
| Fokus awal | **Tolak** |
| Tombol **Setujui** aktif | Setelah 800 ms dan setelah seluruh nilai pernah terlihat. Hitungan diulang bila isi berubah. |
| Keyboard | Enter pada **Setujui** hanya berlaku untuk penekanan baru setelah fokus dipindahkan ke sana. Penekanan yang ditahan diabaikan. |
| Karakter tak terlihat dan pengubah arah | Tampil sebagai penanda seperti `[U+202E]` |
| Nilai lebih dari satu layar | Tampilkan jumlah karakter dan posisi gulir |
| Aksi tulis dan kirim | Setelah **Setujui**, dialog bukti kehadiran milik OS atau browser muncul |
| Beberapa langkah | Satu sheet per langkah tulis atau kirim. Tidak ada "Setujui semua". |

Kalimat pada sheet disusun dari data langkah oleh COSMUS. Ringkasan buatan model tidak ditampilkan di sini.

Pratinjau pengiriman cloud memakai aturan yang sama dengan tiga ketentuan sendiri:

- Fokus awal di **Batal**. **Kirim** aktif setelah 800 ms dan setelah seluruh isi pernah terlihat tanpa celah dari atas. Bagian yang dilompati tidak dihitung, dan jendela yang diubah lebarnya memulai bacaan dari awal karena barisnya bergeser.
- Klik yang sekaligus mengaktifkan jendela diabaikan, karena ditujukan ke jendelanya.
- Pratinjau tertutup saat pengguna menekan Escape, pindah halaman, atau aplikasi terkunci. Pengiriman yang ditolak juga menutupnya dan menjelaskan sebabnya, sehingga persetujuan selalu dimulai dari isi yang baru disusun.

## Denah dan gerak

- Pisahkan gambar denah, navgraph, sprite, dan overlay antarmuka. File denah tidak memuat karakter agar semua sprite bisa bergerak. `studio.json` memetakan badan agen, waypoint, pintu, tempat berdiri, dan furnitur yang menghalangi. Denah ditolak saat dibaca bila ada jalur yang menembus furnitur, tempat yang tidak terjangkau, atau dua pintu berurutan. Agen tidak pernah berdiri di belakang furnitur, jadi layer occlusion tidak diperlukan.
- Gunakan kamera tetap 2D. Posisi dihitung langsung dari waktu, dengan empat pose berjalan per arah dan urutan gambar berdasarkan posisi Y. Sprite digambar dari kisi 24×32 di `crates/desktop/src/sprites.rs`, tanpa file atlas, sehingga tajam di semua skala layar dan dapat dipakai ulang antar agen. Hit target minimum rancangan 40×40 dp, dengan daftar sebagai alternatif.
- Bubble muncul untuk agen terpilih, yang juga memegang fokus, dan paling banyak tiga agen lain yang permintaannya menunggu. Bubble memakai teks singkat seperti **Ke Ruang Rapat**, **Menulis naskah**, dan **Menunggu tinjauan**.
- Gunakan micro-interaction 150–200 ms pada navigasi. Halaman yang dibuka memudar masuk selama 180 ms tanpa bergeser, supaya fokus dan target klik tidak berpindah. Halaman dengan tinjauan terbuka langsung tampil. Gunakan juga perayaan XP singkat setelah persetujuan. Kurangi animasi dengan memendekkan atau menghapus transisi posisi serta popover. Respect pengaturan OS dan aplikasi.
- Denah punya dua gambar dengan susunan yang sama: siang untuk tema terang, malam untuk tema gelap. Papan nama ruang tidak ikut digelapkan supaya tetap terbaca. Keduanya dibuat `scripts/denah.sh`. Target WebP maksimal 350 KiB per gambar. Denah pertama 222 KiB dan 169 KiB. Resolusi asli, asal, dan lisensi aset dicatat di [manifest aset](../assets/README.md). Optimasi aset tidak boleh menggeser koordinat navgraph. Muat grafis tambahan saat dibutuhkan.

## Status, aksesibilitas, dan urutan fokus

Gunakan label teks dan ikon untuk **animasi 0 token**, **Pekerjaan lokal · 0 token**, **Panggilan model**, **Menunggu persetujuan**, dan **Perlu verifikasi**. Label pengguna membedakan jenis aktivitas dan biaya yang diketahui. Gunakan status area yang dapat dibaca teknologi bantu untuk perubahan tugas dan keputusan, dengan pembaruan ambient yang dikelompokkan.

- Kontrol yang menerima fokus dari keyboard selalu digulir ke area yang terlihat. Pesan hasil tindakan tampil di jalur tetap di atas isi halaman, sehingga tetap terbaca di posisi gulir mana pun.
- Kolom frasa sandi dan PIN dikosongkan saat layar berganti atau aplikasi terkunci. Isinya tidak masuk ke pohon aksesibilitas.
- `Ctrl+.` atau `Cmd+.` menghentikan otomasi dari layar mana pun di COSMUS. Di macOS, `⌃⌥⌘.` melakukan hal yang sama dari aplikasi lain.
- `Ctrl+K` atau `Cmd+K` membuka command palette. Tab memindahkan fokus ke kelompok agen lalu ke panel aksi, dan hanya singgah di agen terpilih. Panah, Home, dan End berpindah di antara agen, sama di denah dan di daftar. Enter mengaktifkan pilihan, kecuali pada sheet persetujuan yang punya aturan sendiri. Escape menutup sheet dan mengembalikan fokus ke pemicu.
- Modal mempertahankan fokus dan membaca judul, risiko, aplikasi, serta izin sebelum tombol persetujuan. Kontrol penghentian dapat dicapai dari toolbar dengan keyboard dan tetap terlihat selama pekerjaan perangkat berjalan.
- Target desain 4,5:1 untuk teks ukuran normal dan 3:1 untuk teks besar. Uji kontras label di atas setiap kondisi denah dan semua status pada panel. Uji skala tampilan 125%/150%, pengurangan animasi, dan pembesaran teks. [W3C memahami kontras minimum](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum)
