# 14 · Fitur setara DeskDive, pengetahuan otomatis, dan connectors

Pemilik meminta pada 27 Desember 2026 agar COSMUS punya fitur yang sama dengan [DeskDive](https://github.com/lymvista/DeskDive) versi 0.5.2, ditambah dua hal: pekerjaan yang selesai langsung menjadi pengetahuan, dan connectors seperti di Claude chat. Dokumen ini memuat keputusannya, pemetaannya, dan urutan pengerjaannya. Kodenya ditulis sendiri. Tidak ada kode DeskDive yang disalin.

## Keputusan pemilik

| Hal | Keputusan | Batasnya |
| --- | --- | --- |
| Kendali oleh model | Satu persetujuan untuk satu tujuan di satu aplikasi. Klik, gulir, dan ketikan biasa berjalan sendiri | Mengirim tetap ditanya. Membayar, menghapus, dan login tetap ditolak. Berhenti saat orangnya menyentuh mouse atau papan ketik. Ada batas langkah dan waktu |
| Isi layar ke model cloud | Tulisan dan daftar kontrol, disetujui satu kali per tugas | Isinya bisa dilihat. Gambar tidak pernah keluar dari perangkat |
| Agen coding | Lewat MCP | COSMUS tidak menjalankan CLI mereka. Agen itu tidak bisa menyetujui permintaannya sendiri |
| Perintah suara | Dibuat | Dikenali di perangkat, tidak direkam, dan tidak pernah menjadi persetujuan |
| Pantau layar | Dibuat | Satu jendela, dengan syarat dan batas waktu yang ditulis orangnya |
| Alamat web, pintasan, dan tarik | Dibuat | Alamatnya ditulis orangnya atau ada di rencana yang disetujui |
| Rekam layar | Dibuat | Hanya saat dinyalakan orangnya. Videonya tetap di perangkat |
| Pengetahuan | Hasil yang disetujui langsung menjadi pengetahuan | Tetap terenkripsi di ruang kerjanya. Ke model cloud tetap lewat pratinjau |
| Connectors | Dibuat | Satu izin per connector dan per alat. Alat yang mengubah sesuatu ditanyakan |

Mode tanpa pertanyaan milik DeskDive (`reduced` dan `unattended`), gambar ke cloud, dan menjalankan CLI agen lain **tidak** dipilih.

## Pemetaan

| Fitur DeskDive | Di COSMUS | Fase |
| --- | --- | --- |
| Model lokal dan cloud, riwayat, pemakaian, daftar aplikasi, OCR, aksesibilitas | Sudah ada | — |
| Persetujuan per langkah (`step_confirm`) dan rencana tanpa efek (`dry_run`) | Sudah ada | — |
| Memori | Pengetahuan, diisi sendiri dari hasil yang disetujui | A |
| Jeda saat perangkat dipegang orangnya | Baru | B |
| Melihat, memilih langkah, bertindak, lalu memeriksa sampai selesai (`brain`) | Kendali AI | C |
| Panel melayang dan mode penunjuk (`Guide`) | Baru | D |
| `Watch` | Pantau layar | E |
| `open_url`, `key`, `drag` | Aksi baru | F |
| Suara masuk dan keluar | Baru | G |
| Rekaman operator | Baru | H |
| Server MCP dan `connect` | Baru, lewat gerbang yang sama | I |
| — | Connectors | J |
| Kecepatan gerak, frasa singkat, pemeriksaan kesiapan, aliran kejadian | Baru | K |

## A · Pengetahuan otomatis

Hasil yang disetujui orangnya menjadi satu dokumen di proyek yang sama, di transaksi yang sama dengan keputusannya. Judulnya judul tugas, dan isinya hasil itu utuh. Usulan langkah otomasi dan pembagian tugas tidak disimpan, karena keduanya belum mengerjakan apa pun. Menghapus tugasnya juga menghapus dokumennya.

Saat sebuah tugas model dimulai tanpa cuplikan yang dipilih, COSMUS mencari pengetahuan yang membahas hal yang sama dan menyertakan paling banyak tiga cuplikan. Pencariannya lokal, tanpa model. Aturannya:

- Paling sedikit dua kata penting di judul tugas, atau empat kata penting di judul dan instruksinya, juga ada di pengetahuan itu.
- Cuplikannya hanya mengisi ruang yang tersisa, sehingga tugas yang tadinya muat tidak menjadi terlalu panjang.
- Checklist, pemeriksaan oleh agen lain, laporan dari aplikasi, dan balasan percakapan tidak merujuknya. Isi balasan sampai ke orang lain, jadi hanya memuat yang ada di percakapannya dan yang diminta.
- Yang disertakan tampil di tugasnya, di pratinjau cloud, dan sebagai jumlah cuplikan di pertanyaan Telegram.
- Pemilik bisa mematikannya di halaman Pengetahuan. Hasil tetap disimpan.

## B · Jeda saat disentuh

Selama COSMUS menekan, mengetik, atau menggulir, orangnya selalu didahulukan. Yang membedakan masukannya dari masukan COSMUS adalah penghitung kejadian perangkat milik OS, dibaca tepat sebelum setiap kejadian yang dikirim COSMUS. Hanya jumlahnya yang dibaca.

| Keadaan | Yang terjadi |
| --- | --- |
| Perangkatnya masih dipakai saat langkahnya akan mulai | Menunggu sampai tidak dipakai selama satu detik |
| Dipakai selagi menggulir atau membuka percakapan untuk dibaca | Menunggu, lalu membaca percakapan itu dari awal. Paling lama 20 detik untuk seluruh langkah |
| Dipakai selagi mengisi kolom atau menulis balasan | Berhenti. Ketikan COSMUS ditarik lagi dan tidak ada yang dikirim |
| Masih dipakai sesudah batas waktunya | Berakhir dengan `person_active`. Yang sudah terbaca tetap diserahkan |

Aksi lewat aksesibilitas tidak memakai mouse atau papan ketik, jadi tidak terpengaruh.

## C · Kendali AI

1. Orangnya menulis tujuan, memilih satu aplikasi yang sudah diizinkan, dan modelnya. Layar persetujuan menyebut aplikasi, model, batas langkah, batas waktu, dan jenis isi yang dikirim.
2. Tiap putaran: baca jendelanya, kirim daftar bernomor ke model, terima paling banyak tiga langkah sebagai JSON, nilai dan lakukan satu per satu, lalu baca lagi untuk memeriksa akibatnya.
3. Penilaian dilakukan kode, bukan model:

| Golongan | Contoh | Yang terjadi |
| --- | --- | --- |
| Biasa | Membuka bagian, memilih tab, menggulir, mengetik di kolom biasa | Berjalan |
| Ditanya | Mengirim, menerbitkan, menyimpan perubahan yang dilihat orang lain | Satu pertanyaan untuk langkah itu |
| Ditolak | Membayar, menghapus, login, izin, kolom rahasia | Tidak pernah. Model diberi tahu, dan dua penolakan mengakhiri sesinya |

4. Batas bawaan 25 langkah dan 10 menit, paling banyak 60 langkah dan 30 menit. Langkah yang sama tiga kali tanpa perubahan layar mengakhiri sesinya.
5. Selesai bila model menyatakannya selesai dan layar terakhirnya masih terbaca. Hasilnya laporan yang ditinjau orangnya.

## D · Panel melayang dan mode penunjuk

- **Panel melayang** tampil di atas aplikasi lain selama sebuah sesi Kendali AI atau workflow berjalan. Isinya aplikasinya, langkahnya, sisa langkahnya, dan **Hentikan**. Saat ada yang ditanyakan ada **Tinjau**, yang membuka persetujuannya di jendela COSMUS. Tidak ada tombol setuju di panelnya.
- **Mode penunjuk** dipilih di kartu Kendali AI: **Tunjukkan saja, saya yang menekan**. Bingkai yang tidak bisa diklik menandai satu tempat setiap kali. Orangnya yang melakukannya, dan COSMUS melanjutkan sesudah layarnya berubah atau orangnya menekan **Lanjut**.
- Mode ini cukup dengan izin membaca aplikasinya, karena gerbangnya tidak pernah memberi izin menjalankan apa pun untuk sesi seperti ini.
- Bingkai dan sifat panel yang tetap tampil saat COSMUS disembunyikan baru ada di macOS. Tanpa bingkai, petunjuknya tetap terbaca di panel dan di halaman sesinya.

## E · Pantau layar

1. Orangnya memilih satu aplikasi yang sudah boleh dibaca, lalu satu jendela atau satu kolomnya, syaratnya, dan lamanya. Ia menyetujuinya satu kali dengan bukti kehadiran.
2. COSMUS melihat jendela itu setiap 15 detik lewat jalur membaca yang sama dengan workflow. Tidak ada yang diklik, digulir, atau dibawa ke depan, dan jendela yang tertutup aplikasi lain tetap terbaca.
3. Syaratnya dinilai kode, bukan model:

| Syarat | Terpenuhi bila |
| --- | --- |
| Muncul tulisan | Salah satu dari paling banyak tiga tulisan muncul. Baris yang sudah ada saat mulai tidak dihitung, dan baris yang hanya satu kali tidak terbaca bukan baris baru |
| Tulisan hilang | Tulisannya pernah terlihat, lalu tidak ada di dua kali melihat berturut-turut |
| Berhenti berubah | Isinya sama selama menit yang dipilih. Waktu ketika jendelanya tidak terlihat tidak dihitung |

4. Paling lama 8 jam, dan paling banyak tiga pantauan sekaligus. Pantauannya tetap berjalan saat COSMUS terkunci, dan menunggu selama layar komputernya terkunci atau jendelanya tidak terlihat.
5. Akhirnya menjadi pemberitahuan OS, satu notifikasi di Inbox, dan satu kabar di chat yang mengelola tim. Kabarnya hanya menyebut nama aplikasinya. Baris yang cocok hanya bisa dilihat di halaman pantauannya, dan dihapus sesudah tujuh hari.
6. Tidak ada yang dimulai oleh pantauan yang terpenuhi, tidak ada model yang dipanggil, dan isi lain jendelanya tidak disimpan.

COSMUS yang ditutup mengakhiri pantauannya, karena yang muncul selama tertutup tidak bisa diketahui.

## J · Connectors

Connector menghubungkan COSMUS ke satu layanan lewat Model Context Protocol (MCP), seperti di Claude chat. Hanya server jarak jauh dengan `https` yang didukung. COSMUS tidak menjalankan program server MCP di komputer ini.

1. **Menambah.** Orangnya menulis nama dan alamat servernya, lalu memilih cara masuknya: token yang ditempel, atau browser. Dengan browser, COSMUS mencoba tanpa masuk dulu dan memakai OAuth 2.1 dengan PKCE bila servernya meminta. Halamannya menyebut alamat halaman masuk itu sebelum browser dibuka. Tokennya disimpan di vault OS.
2. **Alatnya.** COSMUS membaca daftar alat dan menampilkan nama, keterangan, dan pengakuan servernya. Tiap alat punya satu pilihan:

| Pilihan | Yang terjadi |
| --- | --- |
| Mati | Modelnya tidak pernah melihatnya |
| Tanya | Setiap panggilan ditanyakan dengan isinya. Ini pilihan awal untuk daftar yang pertama kali dibaca |
| Jalan sendiri | Berjalan tanpa ditanya. Hanya bisa dipilih untuk alat yang menurut servernya hanya membaca dan namanya tidak menyebut pengiriman atau perubahan |

Alat yang membayar, menghapus, atau mengubah akses ditolak seperti di Kendali AI. Alat yang muncul sesudah daftar pertama, dan alat yang keterangan atau bentuk isiannya berubah, mati sampai orangnya memilih.

3. **Mengerjakan.** Orangnya menulis tujuan, memilih agen, model, dan paling banyak tiga connector, lalu menyetujuinya satu kali dengan bukti kehadiran. Tiap putaran model memilih alat bernomor dan isiannya. Kode memeriksa isiannya, menilai panggilannya, dan mengirimnya. Batas bawaannya 25 panggilan dan 10 menit.
4. **Lintas connector.** Sesudah isi dari satu connector dibaca, panggilan ke connector lain selalu ditanyakan, juga untuk alat yang boleh jalan sendiri. Dengan begitu isi satu layanan tidak pindah ke layanan lain tanpa terlihat.
5. **Hasilnya** menjadi laporan yang ditinjau, lalu pengetahuan, seperti pekerjaan lain.

Versi protokol yang didukung: `2026-07-28`, dan versi dengan `initialize` sampai `2025-03-26` untuk server yang belum pindah. Yang belum didukung: sumber daya, prompt, elicitation, gambar, berkas, dan server yang dijalankan di komputer ini. Pendaftaran klien memakai ID yang ditulis orangnya, atau pendaftaran otomatis bila servernya menyediakan.

## F · Alamat web dan seret

### `app.open_url`

Membuka satu alamat di satu browser yang sudah diizinkan. Alamatnya ditulis orangnya di langkah workflow. Model tidak pernah menulis atau memilihnya, dan hasil langkah lain tidak bisa disisipkan ke dalamnya.

1. **Bentuk alamat.** Hanya `https` dengan nama domain publik, tanpa nama pengguna atau sandi, paling panjang 2.000 karakter. Alamat IP, nama jaringan lokal, segmen `..`, karakter di luar ASCII, dan karakter yang dibaca berbeda oleh browser ditolak. Yang disimpan satu bentuk tunggal, sehingga yang tampil, yang disetujui, dan yang dibuka selalu sama.
2. **Izin.** Hanya bisa diizinkan pada browser. Aplikasi lain menolaknya, juga bila izinnya ditulis langsung ke database.
3. **Persetujuan.** Kelasnya selalu mengirim ke luar, karena membuka sebuah alamat bisa langsung menjalankan sesuatu di situsnya. Tiap langkah ditanyakan dengan alamat utuhnya, di desktop dan di Telegram. Kendali AI tidak bisa memilihnya.
4. **Pelaksanaan.** Penanda tangan browsernya diperiksa, lalu macOS diminta membuka alamat itu dengan browser tersebut. Browser yang belum berjalan ikut dibuka. COSMUS tidak merebut fokus dan tidak menghubungi situsnya sendiri.
5. **Bukti.** Selesai bila sebuah jendela browsernya menampilkan alamat itu, atau halaman lain di situs yang sama yang tadinya tidak tampil. Awalan `www.` dianggap situs yang sama. Selain itu, misalnya halaman masuk di situs lain, hasilnya **Perlu verifikasi**. Bingkai di dalam halaman lain tidak dihitung.

### `screen.drag`

Menarik dari satu tulisan ke tulisan lain di jendela yang sama, misalnya memindahkan kartu dari **Baru** ke **Selesai**.

1. **Tempatnya.** Dua tulisan yang berbeda di satu jendela, masing-masing harus tepat satu yang cocok. Menarik ke jendela atau aplikasi lain tidak ada.
2. **Yang ditolak.** Tulisan yang menyebut pembayaran, penghapusan, atau login, di awal maupun di akhir tarikannya, dan tempat sampah sebagai tujuannya. Browser juga tidak menerimanya.
3. **Persetujuan.** Kelasnya selalu mengirim ke luar, karena arti sebuah tarikan tidak bisa diketahui dari gambar. Kedua tulisannya dan tanda selesainya terikat pada persetujuannya. Kendali AI tidak bisa memilihnya.
4. **Pelaksanaan.** Seperti menekan lewat layar: jendelanya dilihat lagi, kedua tempatnya harus terlihat dan tidak tertutup, dan perangkatnya tidak sedang dipakai. Tombol mousenya selalu dilepas lagi. Bila orangnya menyentuh perangkatnya atau otomasi dihentikan di tengah tarikan, yang ditarik dibawa kembali ke tempat asalnya, dilepas di sana, dan hasilnya **Perlu verifikasi**.
5. **Bukti.** Selesai hanya bila tulisan yang disebut baru muncul sesudahnya. Tanpa itu hasilnya selalu **Perlu verifikasi**.

## I · Agen coding

Agen coding seperti Claude Code atau Codex bisa meminta COSMUS membaca atau bertindak di aplikasi yang sudah diizinkan orangnya. Agen itu hanya menggantikan model di Kendali AI: ia memilih langkah dari daftar bernomor, dan COSMUS yang menilai, bertanya, menjalankan, serta mencatatnya.

1. **Menghubungkan.** Owner atau admin menambah satu sambungan di desktop dan memberinya nama. COSMUS menampilkan satu perintah untuk ditempel orangnya di terminal atau konfigurasi agennya. COSMUS tidak menjalankan agen itu dan tidak menulis ke konfigurasinya. Sambungan bisa dicabut kapan saja, dan paling banyak lima yang aktif.
2. **Jalurnya.** Agen menjalankan `cosmus-mcp`, program kecil di dalam paket COSMUS yang berbicara MCP lewat stdin dan stdout. Program itu meneruskan permintaannya ke COSMUS yang sedang terbuka lewat soket di folder data, yang hanya bisa dibuka akun OS yang sama. Tidak ada port jaringan. Selama COSMUS tertutup atau terkunci, agennya diberi tahu dan tidak ada yang berjalan.
3. **Alatnya** enam, dan tidak ada yang menyetujui sesuatu:

| Alat | Yang terjadi |
| --- | --- |
| `list_apps` | Nama aplikasi yang sudah diizinkan, dan apa yang boleh dilakukan di sana |
| `start_session` | Meminta satu sesi: aplikasi, tujuan, batas langkah, dan batas waktu. Belum ada yang dibaca |
| `take_steps` | Memilih paling banyak tiga langkah bernomor, melaporkan selesai, atau menyatakan tidak bisa |
| `session_status` | Menunggu jawaban orangnya, atau mengambil lagi layar yang terakhir diserahkan |
| `session_events` | Menyebut langkah yang sudah terjadi di sesinya sendiri, tanpa nama kontrol dan tulisannya |
| `stop_session` | Mengakhiri sesinya atau menarik permintaannya |

4. **Persetujuan.** Tiap sesi disetujui orangnya di desktop dengan bukti kehadiran, sesudah melihat nama agennya, tujuan yang ditulis agen itu, aplikasinya, batasnya, dan isi pertama yang akan diserahkan. Sesudah itu semua aturan Kendali AI berlaku tanpa perbedaan: yang biasa berjalan, yang mengirim ditanyakan ke orangnya satu per satu, yang terlarang ditolak, dan sesinya berhenti saat orangnya memakai mouse atau papan ketik.
5. **Yang diserahkan** hanya tulisan dan daftar kontrol, tidak pernah gambar. Agennya bisa mengirim tulisan itu ke layanan modelnya sendiri, di luar kendali COSMUS, dan persetujuannya menyebut hal itu. Tiap penyerahan dicatat persis, sebelum diserahkan, dan bisa dibuka orangnya selama tujuh hari.
6. **Akhirnya.** Sesi milik satu sambungan yang sedang terbuka. Ia berakhir saat agennya melapor, berhenti, tertutup, atau diam selama lima menit, saat sambungannya dicabut, dan pada semua akhir Kendali AI yang lain. Laporannya menjadi hasil tugas yang diperiksa dan ditinjau seperti hasil lain.
7. **Tidak memaksa.** Satu sambungan punya paling banyak satu permintaan. Permintaan yang tidak dijawab berakhir sesudah lima menit, dan sesudah ditolak agennya harus menunggu 30 detik.

Protokolnya MCP `2026-07-28`, dan versi dengan `initialize` sampai `2025-03-26`. Didukung di macOS dan Linux. Di Windows belum.

## H · Rekam layar

1. **Menyalakan.** Sakelar **Rekam sesi Kendali AI** ada di kartu Kendali AI, mati di awal, dan berlaku untuk seluruh ruang kerja. Tiap persetujuan sesi menyebut apakah sesi itu direkam, dan bagian itu ikut disetujui. Sesi yang diminta agen coding mengikuti sakelar yang sama. Agennya tidak bisa meminta atau mematikannya.
2. **Yang direkam** hanya jendela terbesar milik aplikasi yang disetujui, satu gambar setiap dua detik, dan hanya bila berubah. Tidak pernah seluruh layar, jendela aplikasi lain, atau suara. Aplikasinya harus sudah boleh dilihat layarnya, dan izin Perekaman Layar macOS harus ada. Tanpa salah satunya, persetujuannya mengatakan bahwa sesinya tidak direkam.
3. **Kolom rahasia.** Selama jendela aplikasinya memuat kolom kata sandi, atau hal itu tidak bisa dipastikan, tidak ada gambar yang diambil.
4. **Tempatnya.** Tiap gambar disegel dengan kunci ruang kerjanya di folder data, di luar database. Tidak ikut cadangan dan salinan otomatis, tidak pernah dikirim ke model, Telegram, atau agen coding, dan tidak pernah menjadi pengetahuan.
5. **Menontonnya** hanya di halaman sesinya: putar, jeda, dan maju mundur satu gambar. Mengekspornya menjadi berkas video tidak disediakan, karena berkas itu tidak lagi terenkripsi.
6. **Batasnya** 900 gambar dan 64 MB untuk satu sesi. Rekaman yang gagal disimpan berhenti, dan sesinya tetap berjalan. Semuanya dihapus sesudah tujuh hari, saat tugasnya dihapus, atau saat orangnya menekan **Hapus rekaman**.

Workflow tidak direkam. Yang dijalankannya sudah tertulis langkah demi langkah di persetujuannya.

## G · Suara

Yang dipakai hanya kemampuan bawaan macOS. Pengenalnya `DictationTranscriber` (macOS 26 ke atas), karena `SFSpeechRecognizer` tidak mengenali bahasa Indonesia di perangkat. API itu hanya tersedia untuk Swift, jadi crate `voice` memuat satu berkas Swift. Ini satu-satunya kode Swift di proyek ini, dan hanya crate itu yang boleh memakai mikrofon.

1. **Percakapan.** **Bicara** ada di kepala jendela pada semua halaman, di menu COSMUS pada bilah menu, dan pada pintasan `⌃⌥⌘B` dari aplikasi mana pun. Orangnya mengucapkan tugas, misalnya "tulis promosi kopi untuk akhir pekan". COSMUS mengulangnya, lalu tugasnya dikerjakan tim: agen yang disebut namanya atau yang perannya cocok, dan lewat perencana, pelaksana, serta pemeriksa bila tim dikelola dari Telegram. Jawabannya dibacakan. Sesudah itu orangnya bisa langsung memberi catatan ("buat lebih pendek"), menjawab pertanyaan agennya, memberi tugas lain, atau berkata "cukup". "Berhenti" menghentikan tugasnya dan otomasi yang sedang berjalan. Jalannya tampil di bilah pada jendela COSMUS, atau di panel kecil di atas aplikasi lain.
2. **Yang menunggu tombol.** "Buka TextEdit lalu tulis surat izin" mengisi tujuan Kendali AI, dan persetujuannya dibuka dengan satu tombol. Tugas yang aplikasinya harus dibaca, atau yang tidak punya model di perangkat ini, menawarkan **Buka tugasnya**. Begitu disetujui, percakapannya menunggu dan membacakan jawabannya.
3. **Dikte ke kolom.** Tombol **Bicara** juga ada di bawah kolom yang menerima perintah: instruksi tugas, tujuan Kendali AI, tujuan connector, tujuan workflow, dan catatan revisi. Tulisannya muncul di kolom itu selagi orangnya bicara. Tidak ada yang dimulai: orangnya membaca, memperbaiki, lalu menekan tombol yang sama seperti biasa.
4. **Hanya selama diminta.** Satu tekanan memulai. Mendengarkan berakhir saat tombolnya ditekan lagi, COSMUS terkunci, tidak ada kata baru selama 8 detik, atau sesudah 2 menit. Kalimat di percakapan berakhir sesudah 2,5 detik diam. Dikte juga berakhir saat kolomnya diketik, halamannya berganti, atau jendela COSMUS tidak lagi di depan. Tidak ada kata pemicu, dan tidak ada yang mendengarkan di belakang.
5. **Di perangkat.** Suaranya dikenali macOS di Mac ini. Tidak ditulis ke disk, tidak dikirim, dan tidak ada jalur pengganti lewat server.
6. **Menyiapkan.** Bila belum siap, **Bicara** membuka bilah yang menyebut yang kurang, dengan tombol **Siapkan suara** di sana. Tombol yang sama ada di bagian **Suara** di Pengaturan. Tombol itu meminta izin Mikrofon, lalu meminta macOS mengambil paket bahasa Indonesia dari Apple satu kali. COSMUS sendiri tidak membuka sambungan untuk itu.
7. **Tidak pernah menyetujui.** "Setuju" dan "kirim" dijawab bahwa persetujuan hanya lewat tombol. Persetujuan, PIN, frasa sandi, dan nama yang diketik ulang untuk menghapus tidak punya jalan dari suara.
8. **Bacakan.** Hasil tugas punya tombol **Bacakan**, memakai suara bahasa Indonesia milik macOS. Pengaturan **Bacakan hasil tugas yang saya dikte** mati di awal. Bila dinyalakan, hasil tugas yang instruksinya didikte dibacakan begitu siap, selama COSMUS tidak terkunci. **Berhenti membaca** ada di semua halaman, dan kunci layar juga menghentikannya. Selama membacakan, mikrofonnya mati.

Bedanya dengan DeskDive: tidak ada kata pemicu dan tidak ada mikrofon yang terus menyala, karena pemilik memutuskan suaranya hanya didengar saat diminta. Tidak ada layanan suara di cloud.

Profil uji coba menahan bagian ini. Windows dan Linux tidak menampilkannya.

## K · Kecepatan, frasa singkat, kesiapan, dan kejadian

Empat hal kecil dari DeskDive. Tidak ada yang menambah aksi, tujuan jaringan, atau cara menyetujui.

1. **Kecepatan.** Pengaturan perangkat **Tenang sebelum bertindak**, mati di awal. Bila menyala, tempat setiap langkah yang mengubah sesuatu ditandai di layar selama dua detik sebelum dikerjakan, di Kendali AI dan di sesi agen coding. Selama itu orangnya bisa menghentikan atau mengambil alih. Tandanya hanya gambar: kontrolnya dibaca lagi dan dua belas gerbang tetap dilewati sesudah jedanya. Jeda itu ikut dihitung dalam batas waktu sesinya. Tidak ada pilihan yang lebih cepat dari biasa, karena yang biasa tidak punya jeda buatan.
2. **Frasa singkat.** Owner atau admin menyimpan sebuah frasa dan tulisan panjangnya, misalnya "laporan mingguan". Bila isi sebuah kolom perintah sama persis dengan frasa itu, tanpa membedakan huruf besar, spasi berlebih, dan tanda baca di akhir, tombol **Pakai frasa** muncul di bawahnya dan mengganti isinya. Di chat yang mengelola tim, pesan yang seluruhnya berupa frasa diperlakukan sebagai tulisan panjangnya, dan kartu tugasnya menampilkan perintah lengkapnya. Frasa hanya menjadi tulisan. Yang diawali garis miring tidak bisa disimpan, baik sebagai frasa maupun sebagai isinya, jadi frasa tidak pernah menjadi perintah seperti `/run`.
3. **Pemeriksaan kesiapan.** Bagian **Kesiapan** di Pengaturan memeriksa semua yang dibutuhkan COSMUS di perangkat ini sesudah **Periksa sekarang** ditekan: data dan catatan auditnya, ruang disk, izin dari macOS, pengenal tulisan, model lokal dan runtime-nya, suara, dan program untuk agen coding. Tiap baris menyebut **Siap**, **Perlu tindakan**, atau **Tidak dipakai**, dengan satu kalimat. Tidak ada jaringan yang dibuka dan tidak ada izin yang diminta. **Salin laporannya** menyalin nama bagian, keadaannya, versi COSMUS, dan versi macOS, tanpa nama orang, ruang kerja, aplikasi, alamat, atau ID.
4. **Kejadian.** Agen coding mendapat alat keenam, `session_events`, yang hanya membaca. Isinya langkah-langkah di sesinya sendiri: nomor, jenis aksi, keadaan, sebab, dan waktunya. Nama kontrol, tulisan, dan isi layar tidak ikut. Dengan itu agen yang kehilangan jawaban bisa tahu langkah mana yang sudah terjadi, tanpa mengulanginya.

DeskDive juga bisa mengubah frasa menjadi klik atau gulir tanpa model. Di COSMUS itu sudah menjadi workflow, yang disusun dan disetujui orangnya.

## Letaknya di layar

Sejak 28 Desember 2026 semuanya dimulai dari menu **Otomasi**. Kendali AI, Pantau layar, pekerjaan dengan connector, dan workflow masing-masing punya kartu di sana. Connectors, Agen coding, Suara, Frasa singkat, Kendali aplikasi, dan Kesiapan ada di Pengaturan dan bisa dituju dari daftar isinya.

## Status

| Fase | Keadaan |
| --- | --- |
| A | Selesai sampai halamannya, 27 Desember 2026, diuji dengan model tiruan. Sakelarnya ada di halaman Pengetahuan |
| B | Selesai, 28 Desember 2026. Ketikan orang menghentikan balasan yang sedang ditulis terbukti di jendela uji pada macOS 26. Dengan mouse dan papan ketik yang dipegang orang belum dijalankan |
| C | Selesai sampai halamannya, diuji dengan aplikasi dan model tiruan. Dengan aplikasi sungguhan belum dijalankan |
| D | Selesai sampai halamannya, diuji dengan aplikasi dan model tiruan. Bingkai dan panelnya di layar sungguhan belum dilihat |
| E | Selesai sampai halamannya, diuji dengan aplikasi tiruan. Dengan aplikasi sungguhan dan jendela yang tertutup jendela lain belum dijalankan |
| J | Selesai sampai halamannya, diuji terhadap server MCP, halaman masuk, dan penerbit token tiruan. Dengan layanan sungguhan belum dijalankan |
| F | Selesai sampai halamannya, diuji dengan browser dan aplikasi tiruan. Membuka alamat di Safari dan menarik kartu di jendela uji terbukti pada macOS 26. Chrome, Firefox, dan tarikan di aplikasi sungguhan belum dijalankan |
| I | Selesai sampai halamannya, diuji lewat program dan soketnya dengan agen serta aplikasi tiruan. Dengan Claude Code, Codex, dan aplikasi sungguhan belum dijalankan |
| H | Selesai sampai halamannya, diuji dengan aplikasi tiruan. Mengambil gambar jendela milik tes sendiri terbukti pada macOS 26. Merekam aplikasi sungguhan belum dijalankan |
| G | Dikte dan percakapan selesai sampai halamannya, 28 Desember 2026, diuji dengan mikrofon dan pembaca tiruan. Menu dan pintasannya terbukti di macOS. Pembaca suara milik macOS terbukti. Pengenal ucapan yang sungguhan menunggu paket bahasanya, dan izin Mikrofon belum dicoba |
| K | Selesai sampai halamannya, 28 Desember 2026, diuji dengan aplikasi dan chat tiruan. Tandanya di layar sungguhan belum dilihat. Batas biaya dikerjakan sebagai D2 di rencana remediasi |
