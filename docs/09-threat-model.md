# 09 · Model ancaman

Dokumen ini menjelaskan siapa yang bisa menyerang COSMUS, apa yang menghentikannya, dan apa yang tetap mungkin terjadi. Perbarui setiap kali ada masukan baru, tujuan jaringan baru, aksi baru, atau jenis kredensial baru.

## Yang dilindungi

| Aset | Akibat bila jatuh |
| --- | --- |
| Kemampuan bertindak di aplikasi pengguna | Penyerang mengirim, mengubah, atau membaca data sebagai pengguna |
| Data workspace dan artefak | Kebocoran dokumen dan hasil kerja perusahaan |
| Sesi SSO | Penyamaran sebagai pengguna pada COSMUS |
| Kunci provider cloud dan token bot | Biaya, kebocoran, dan pesan palsu |
| Catatan audit dan persetujuan | Tindakan tidak dapat dibuktikan |

## Penyerang

| ID | Penyerang | Kemampuan |
| --- | --- | --- |
| P1 | Pembuat konten | Mengendalikan isi dokumen, notifikasi, pesan, halaman, atau file model yang masuk |
| P2 | Model yang dikuasai | Mengeluarkan teks apa pun, karena injeksi atau provider yang bermasalah |
| P3 | Penyerang jaringan | Membaca, memblokir, atau mengubah lalu lintas |
| P4 | Situs web di browser pengguna | Mengirim permintaan ke `127.0.0.1` |
| P5 | Pencuri akun | Memiliki akun Telegram, token bot, atau kredensial SSO korban |
| P6 | Pencuri perangkat | Memegang disk atau laptop yang mati atau terkunci |
| P7 | Orang dalam | Karyawan yang aksesnya dicabut, atau rekan yang memakai laptop yang sama |
| P8 | Program biasa sebagai pengguna yang sama | Menjalankan proses, membaca file pengguna, membuka browser, mengirim input palsu |
| P9 | Rantai pasok | Mengubah dependensi, runtime, atau paket rilis |

## Ancaman dan kontrol

| ID | Ancaman | Dari | Kontrol utama | Bukti |
| --- | --- | --- | --- | --- |
| T01 | Isi dokumen, notifikasi, atau pesan menyuruh COSMUS menjalankan aksi | P1 | Isi hanya data, tidak ada tool untuk model, dua belas gerbang | AC-19, AC-35 |
| T02 | Model mengusulkan workflow berbahaya yang tampak wajar | P2 | Tinjauan versi oleh orang, nilai literal tampil penuh, persetujuan per langkah | AC-32, AC-35 |
| T03 | Rencana diubah setelah disetujui | P2, P8 | Digest rencana dan langkah, snapshot immutable, persetujuan sekali pakai | AC-33 |
| T04 | Jendela target ditukar tepat sebelum aksi | P8 | Penanda tangan binari, pencarian ulang, tepat satu kecocokan, postcondition | AC-17, AC-33 |
| T05 | COSMUS disuruh menekan tombol persetujuannya sendiri | P1, P2 | COSMUS dan dialog autentikasi selalu `blocked` | AC-36 |
| T06 | Program lain memalsukan klik atau tombol **Setujui** | P8 | Bukti kehadiran untuk semua aksi tulis dan kirim | AC-34 |
| T07 | Jendela persetujuan muncul saat pengguna sedang mengetik | P1, P2 | Jeda 800 ms, fokus awal **Tolak**, tombol yang ditahan diabaikan | AC-34 |
| T08 | Nilai berbahaya disembunyikan dengan karakter tak terlihat atau teks panjang | P1, P2 | Penanda karakter, nilai penuh wajib terlihat | AC-34 |
| T09 | Aksi ganda setelah crash | — | `needs_confirmation`, trigger anti-ulang | AC-21, AC-33 |
| T10 | Data bocor lewat gambar atau tautan di keluaran model | P1, P2 | Tidak ada muatan jarak jauh, tautan tampil apa adanya | AC-35 |
| T11 | Isi lain dikirim ke cloud daripada yang disetujui | P2 | `egress_digest`, batas panggilan, trigger dispatch | AC-37 |
| T12 | Callback login dipalsukan situs web | P4 | `state`, `Host`, `iss`, satu percobaan, umur 5 menit | AC-25 |
| T13 | Kode login dicuri program yang menempati port | P8 | PKCE, bind eksklusif | AC-25 |
| T14 | ID token palsu | P3 | RS256 dipaksa, JWKS lewat TLS, `aud`, `nonce`, `sub` | AC-26 |
| T15 | Login diarahkan ke server palsu | P8, P3 | Issuer tertanam, environment dan `.env` diabaikan di rilis | AC-41 |
| T16 | Refresh token dicuri dari file atau log | P6, P8 | Vault, redaksi, rotasi sekali pakai yang mendeteksi pemakaian ganda | AC-24, AC-29 |
| T17 | Karyawan yang dicabut tetap memakai aplikasi | P7 | Verifikasi 60 detik, tenggang 7 hari, aksi luar butuh sesi segar | AC-27, AC-28 |
| T28 | Orang lain memakai COSMUS di laptop yang ditinggal terbuka, juga lewat browser yang masih masuk ke ESAS | P7 | Kunci otomatis, terkunci saat dimulai, PIN terbatas lima percobaan. Login yang tidak terbukti baru dari `auth_time` tidak membuka kunci dan tidak mengganti akun | AC-28, AC-34 |
| T18 | ESAS diblokir agar pencabutan tidak diketahui | P7 | Tidak ada aksi keluar saat offline, tenggang terbatas, deteksi jam mundur | AC-28 |
| T19 | Data tenant atau akun lain terbuka | P7 | Database per workspace, FK grant, ikatan `workspace_meta`, `(issuer, sub)` | AC-12, AC-30 |
| T20 | Disk atau cadangan dibaca | P6 | SQLCipher, artefak terenkripsi, Argon2id untuk cadangan, core dump dimatikan, peringatan folder yang disinkronkan ke cloud | AC-31, AC-42 |
| T21 | Akun Telegram atau token bot dicuri | P5 | Tidak ada persetujuan tulis, hasil tidak dikirim, deteksi 409 | AC-20 |
| T22 | File GGUF menguasai runtime | P1 | Proses terpisah, sandbox, tanpa jaringan, tanpa secret | AC-39 |
| T23 | Situs web memakai runtime GGUF lokal | P4 | Unix socket yang tidak terjangkau browser, kredensial proses | AC-39 |
| T29 | Runtime GGUF yang dibobol membuka port bagi orang di jaringan kantor | P1, P3 | Sandbox tanpa jaringan IP, hanya satu Unix socket | AC-39 |
| T24 | Cadangan yang dimodifikasi membawa workflow aktif | P1 | Semua wewenang dimatikan setelah pemulihan | AC-42 |
| T25 | Jejak dihapus | P7 | Audit hanya-tambah dengan rantai HMAC | AC-40 |
| T26 | Dependensi atau paket rilis disisipi | P9 | Lockfile, `cargo deny`, tanda tangan, SBOM | AC-41 |
| T30 | Hasil simulasi dikira pekerjaan model sungguhan | — | Simulator hanya ada di build pengembangan. Hasil, profil, dan baris pemakaiannya berlabel **Simulasi** | AC-06 |
| T31 | File impor atau cadangan yang sangat besar, biner, atau berupa pipa menghabiskan memori atau menggantung aplikasi | P1 | Hanya file biasa, UTF-8, batas 5 MiB untuk impor dan 16 MiB untuk kepala cadangan, ukuran dicocokkan sebelum ditulis | AC-15, AC-42 |
| T32 | Dokumen memalsukan akhir bloknya agar sisanya terbaca sebagai instruksi | P1 | Penanda blok memuat ID run, model tidak punya tool, hasil selalu ditinjau orang | AC-35 |
| T33 | Cadangan yang diubah, atau milik akun dan organisasi lain, dipulihkan | P1, P7 | Kepala terkunci, SHA-256 per file, skema dan rantai audit diperiksa di staging, akun, grant, dan peran `owner` dicocokkan | AC-42 |
| T34 | Frasa sandi cadangan ditebak dari salinan file | P6 | Argon2id 64 MiB tiga putaran, salt acak, syarat panjang dan ragam karakter | AC-42 |
| T35 | Frasa sandi yang sudah diketik dipakai orang lain setelah laptop terkunci | P7 | Kolom rahasia dikosongkan saat terkunci dan saat layar berganti | AC-42 |
| T36 | Kunci API provider dicuri dari database, log, cadangan, atau layar | P6, P7, P8 | Kunci hanya di vault OS dengan nama acak, database menyimpan rujukannya, tidak pernah tampil lagi setelah disimpan, dan dihapus dari vault saat koneksi diputus | AC-12 |
| T37 | Isi atau kunci dikirim ke alamat lain lewat DNS, redirect, proxy, atau region yang keliru | P3, P8 | Alamat hanya dari daftar di `egress`, HTTPS, alamat privat ditolak setelah DNS, redirect dan proxy tidak diikuti, region Qwen dipilih terang-terangan | AC-07, AC-37 |
| T38 | Jawaban provider tidak pernah selesai, sangat besar, rusak, atau terputus di tengah | P3 | Batas waktu, batas ukuran, hanya peristiwa penutup yang dianggap selesai, pemakaian tanpa laporan berstatus `unknown` | AC-07, AC-11 |
| T39 | Provider atau COSMUS diam-diam memakai model lain, atau mengulang kiriman yang berbayar | P3 | Tanpa parameter model pengganti, tanpa pengulangan otomatis, satu panggilan per persetujuan | AC-37 |
| T40 | Run yang sudah disetujui baru terkirim setelah hak, koneksi, izin cloud, atau isinya berubah | P7 | Semua syarat diperiksa lagi dan panggilan ditandai terkirim dalam satu transaksi tepat sebelum pengiriman | AC-37 |
| T41 | Pemeriksaan sambungan dipakai untuk mengirim isi tanpa persetujuan | P7 | Pemeriksaan hanya `GET` tanpa isi ke alamat daftar model, dan tetap membutuhkan izin cloud | AC-37 |
| T42 | File model di Hugging Face diganti, atau unduhannya rusak di tengah | P9 | Revisi, ukuran, dan SHA-256 tertanam di aplikasi. Dicocokkan sebelum unduhan dimulai dan dihitung ulang dari seluruh file sebelum keluar dari staging | AC-09 |
| T43 | Unduhan model dialihkan ke alamat lain atau ke jaringan lokal | P3 | HTTPS, redirect hanya ke `huggingface.co` dan `hf.co`, alamat privat ditolak setelah DNS, tanpa proxy, tanpa kredensial, dan hanya `GET` | AC-09 |
| T44 | Header GGUF membuat COSMUS macet, kehabisan memori, atau menampilkan teks yang menyesatkan | P1 | Pembaca header sendiri dengan batas jumlah, panjang, dan ukuran. Teks dari file hanya ditampilkan sebagai data | AC-35, AC-39 |
| T45 | Impor menunjuk pipa, perangkat, file yang berubah saat dibaca, atau file yang memenuhi disk | P1, P7 | Hanya file biasa. File disalin ke staging, lalu hash dan header dibaca dari salinannya. Ruang disk diperiksa sebelum dan selama menyalin | AC-09 |
| T46 | Model menghabiskan memori atau CPU perangkat | P1 | Perkiraan memori sebelum load, penjaga yang mematikan runtime bila melewati batas memori, batas waktu CPU, dan jumlah utas terbatas | AC-08, AC-39 |
| T47 | Runtime tetap hidup dengan isi pekerjaan di memorinya setelah COSMUS mati atau workspace ditutup | P7 | Proses penjaga mematikan runtime saat pipa dari COSMUS tertutup atau saat OS memintanya berhenti. COSMUS mematikan runtime bila penjaganya mati paksa. Runtime dilepas saat diam dan saat workspace ditutup. Sisanya: bila COSMUS dan penjaga dimatikan paksa bersamaan, runtime baru melepas isi memorinya setelah 65 menit menganggur | AC-39 |
| T48 | Binary runtime diganti, atau library lain ditaruh di foldernya | P9 | SHA-256 setiap file dicocokkan sebelum tiap start. File yang tidak tercatat di manifest membuat start ditolak | AC-39 |
| T49 | Kredensial runtime terbaca proses lain | P4 | Kunci acak per start, dikirim lewat pipa. Tidak ada di argumen, environment, log, atau disk | AC-39 |
| T50 | Pemeriksaan aplikasi dipakai untuk mengintip isinya | P7 | Hanya setelah tombol ditekan, hanya nama dan jenis kontrol, tanpa isi kolom. Yang tersimpan di audit hanya jumlahnya | AC-18, AC-23 |
| T51 | Aplikasi yang diizinkan diganti atau ditandatangani ulang | P8, P9 | Tim penanda tangan dicocokkan dari kode yang sedang berjalan, tepat sebelum setiap aksi. Aplikasi tanpa penanda tangan atau bertanda tangan pengembangan ditolak | AC-17, AC-33 |
| T52 | Panel dari proses lain, misalnya dialog simpan milik OS, dianggap bagian dari aplikasi target | P1, P8 | Elemen yang ID prosesnya berbeda dilewati | AC-17 |
| T53 | Teks lama di layar dianggap bukti bahwa sebuah tombol berhasil | — | Tanda selesai harus belum ada sebelum tombol ditekan. Bila sudah ada, hasilnya `needs_confirmation` | AC-21, AC-33 |
| T54 | Membuka aplikasi dimanfaatkan untuk menjalankan program lain | P8 | Hanya aplikasi yang sudah diizinkan, lewat OS, tanpa argumen, file, atau penggantinya. Tanda tangan diperiksa sebelum dan sesudah dibuka | AC-17, AC-36 |
| T55 | Aksi yang sudah disetujui baru berjalan setelah keadaan berubah | P7, P8 | Izin berlaku sebentar dan sekali pakai. Penghentian, sesi OS, izin aksesibilitas, penanda tangan, dan targetnya diperiksa lagi tepat sebelum efek | AC-23, AC-33, AC-38 |
| T56 | Teks yang dibaca dari aplikasi lain menyamar sebagai tampilan COSMUS | P1 | Selalu berbingkai dengan nama asalnya, karakter tersembunyi dieja, panjangnya dibatasi, dan tidak pernah menjadi masukan langkah lain | AC-18, AC-35 |
| T57 | Menu berhenti dan pintasan global dipakai program lain untuk menekan COSMUS | P7, P8 | Keduanya hanya bisa menghentikan, tidak pernah melepas atau menyetujui. Pintasannya didaftarkan ke OS secara eksklusif, tanpa memantau penekanan tombol. Bila sudah dipakai aplikasi lain, pendaftarannya gagal dan panduan di layar mengatakannya | AC-38 |
| T58 | Disk penuh atau database rusak membuat penghentian tidak tersimpan | P7, P8 | Penghentian berlaku di memori lebih dulu dan tidak dilepas oleh kegagalan menulis. Aplikasi menolak mulai bila tidak bisa menuliskan penghentian awalnya | AC-38 |
| T59 | Kode OTP, kata sandi, atau tautan masuk di dalam notifikasi ikut tersimpan | P6, P7 | Dibuang sebelum disimpan, bersama notifikasi dari aplikasi autentikasi. Tautan, email, dan angka panjang disamarkan. Teksnya hanya disimpan bila pengguna memilihnya | AC-19 |
| T60 | Isi notifikasi atau judul acara menyuruh COSMUS melakukan sesuatu | P1 | Aturan hanya melihat sumber, kategori, dan waktu. Teksnya tidak pernah masuk ke draf, aturan, atau rencana workflow. Orang bisa memakainya sebagai judul tugas lewat isian yang ia baca dan simpan sendiri | AC-19, AC-35 |
| T61 | Banjir notifikasi atau undangan memenuhi inbox dan membuat ratusan draf | P1 | Deduplikasi, batas per pembacaan dan per hari untuk tiap sumber, jeda dan kuota untuk tiap aturan, serta masa simpan | AC-19 |
| T62 | Aturan tetap bekerja setelah pemiliknya kehilangan hak, atau hidup lagi dari cadangan | P7 | Setiap kali dinilai, orang yang menyalakannya harus masih owner atau admin aktif. Pemulihan mematikan semua sumber dan aturan | AC-19, AC-42 |
| T63 | Usulan dari notifikasi berubah menjadi run tanpa seorang pun memintanya | P1 | Usulan bukan run. Run baru ada setelah orang mengajukannya, dan tetap menunggu persetujuan. Database menolak run dari notifikasi yang tidak punya pengaju atau usulan | AC-19, AC-33 |
| T64 | Kalender atau Pengingat dibaca lebih banyak dari yang diperlukan | P7 | Hanya setelah izin OS dari pengguna, hanya baca, dan hanya ID, judul, serta waktu. Catatan, peserta, lokasi, dan tautan rapat tidak diambil | AC-19, AC-22 |
| T65 | Sumber tetap dibaca setelah dimatikan atau izin OS-nya dicabut | P7 | Izin OS ditanya sebelum tiap pembacaan. Keadaan sumber diperiksa lagi di transaksi yang menyimpan notifikasinya, dan oleh trigger | AC-19, AC-22 |
| T66 | Token bot dicuri dari disk, log, pesan error, atau alamat permintaan | P5, P6, P8 | Token hanya di vault OS dan memori yang dihapus. Database menyimpan nama acaknya di vault. Token hanya masuk ke path saat permintaan dikirim, dan error jaringan tidak pernah membawa alamat | AC-20, AC-36 |
| T67 | Orang asing, grup, channel, bot lain, atau pesan terusan memberi perintah | P1, P5 | Hanya chat privat yang dipasangkan, dengan ID akun dan ID chat yang sama. Pesan terusan, pesan lewat bot lain, dan pesan bisnis diabaikan. Yang tidak dikenal tidak pernah dijawab | AC-20, AC-35 |
| T68 | Kode pairing ditebak, dicuri, atau dipakai orang lain lebih dulu | P1, P5 | Kode acak 40 bit, tiga menit, lima percobaan, sekali pakai, dan hanya di memori. Tombol **Buka Telegram** membawanya ke browser dan `t.me`, jadi kode itu sendiri tidak cukup. Pemilik memeriksa nama akun dan mengonfirmasinya di desktop sebelum pairing berlaku | AC-20 |
| T69 | Perintah lama atau update berulang dijalankan setelah komputer kembali online | P3, P5 | Setiap ID update hanya diproses sekali per koneksi. Perintah yang lebih tua dari dua menit dibuang. Hasil ditulis sebelum offset naik | AC-20 |
| T70 | Tombol persetujuan ditebak, dipakai dua kali, atau ditekan dari chat lain | P5 | ID acak 128 bit yang disimpan sebagai hash, terikat pada pairing, persetujuan, dan keputusan, sekali pakai, dan paling lama lima menit. Database menolak kelas selain `read_only` dan pairing tanpa izin | AC-20, AC-33 |
| T71 | Laporan membocorkan isi pekerjaan, atau isinya meniru pesan COSMUS | P1, P5 | Laporan disusun dari jenis, jumlah, dan waktu. Judul hanya ada pada balasan perintah bila pemilik menyalakannya, sesudah disamarkan, sebagai teks biasa tanpa pratinjau tautan. Hasil pembacaan aplikasi tidak punya jenis pesan | AC-20, AC-23 |
| T72 | Jawaban palsu, redirect, DNS, atau jawaban raksasa mengendalikan listener | P3 | Satu host lewat TLS, tanpa redirect dan proxy, alamat publik saja, batas ukuran dan waktu, serta parser bertipe. Jawaban yang tidak dikenal menghentikan putaran tanpa menaikkan offset | AC-20, AC-35 |
| T73 | Pesan terkirim dua kali, atau dianggap terkirim padahal belum | — | Setiap pesan melewati antrean dan ditandai sebelum dikirim. Hasil yang tidak pasti menjadi **Tidak pasti** dan tidak dikirim ulang tanpa perintah pengguna | AC-20 |
| T74 | Bot yang sama dipakai dua ruang kerja atau proses lain, termasuk oleh pencuri token | P5, P7 | Satu bot terikat ke satu ruang kerja di perangkat. Konflik pembacaan menghentikan integrasi, dan layar menyarankan token baru dari BotFather | AC-20 |
| T75 | Banjir perintah memenuhi antrean, jurnal, atau layar persetujuan | P1, P5 | Batas perintah per menit, batas run yang menunggu, batas ukuran pesan, dan masa simpan update | AC-20, AC-35 |
| T76 | Bot tetap menjawab setelah akses dicabut, sesi tidak segar, atau orang lain masuk | P5, P7 | Listener hanya hidup selama sesi segar dan ruang kerjanya terbuka. Orang yang masuk harus sama dengan yang dipasangkan dan masih punya haknya. Perintah dan persetujuan ditolak saat aplikasi terkunci | AC-20, AC-27, AC-28 |
| T77 | COSMUS terus melayani perintah tanpa jendela, sementara pemiliknya mengira sudah tertutup | P5, P6 | **Tetap menyala** mati secara bawaan. Bila dipilih, COSMUS tetap terlihat di Dock dan menu bar atau di bilah tugas, dan kunci otomatis tetap berjalan. Aplikasi yang terkunci hanya menjawab laporan | AC-20, AC-28 |
| T78 | Alamat dasar yang mirip layanan asli menampung kunci dan isi pekerjaan | P1, P3 | Hanya Owner atau Admin yang menambah alamat. Host dan jalurnya tampil lengkap di daftar koneksi dan di setiap pratinjau, huruf di luar ASCII ditolak, dan setiap pengiriman tetap menunggu persetujuan. Alamat provider yang sudah dikenal harus memakai pilihan providernya sendiri. Nilai dari environment hanya mengisi formulir setelah tombolnya ditekan, dan tidak menyambungkan apa pun | AC-07, AC-37 |
| T79 | Alamat dasar dipakai untuk menjangkau perangkat ini atau jaringan kantor | P2, P3 | Hanya HTTPS dan nama domain, bukan alamat IP atau nama lokal. Setiap hasil DNS harus alamat publik, tanpa redirect dan proxy | AC-07, AC-37 |
| T80 | Alamat koneksi diganti sesudah disetujui, atau kunci lama dikirim ke alamat baru | P7, P8 | Alamat koneksi tidak bisa diubah, dan database menolaknya. Alamat baru berarti koneksi baru dengan kuncinya sendiri. Host dan jalur ikut dihitung di `egress_digest` | AC-07, AC-37 |
| T81 | Tangkapan layar tertinggal di disk, log, atau database, atau ikut terkirim | P3, P7 | Yang ditangkap hanya jendela aplikasi yang diizinkan, hanya di memori, dan dibaca oleh OS di perangkat ini. Gambarnya dilepas sebelum tulisannya dipakai. Tipe gambarnya tidak bisa disalin, dicetak, atau diserahkan ke crate lain | AC-17, AC-35 |
| T82 | Tulisan di layar berpura-pura menjadi perintah untuk model atau COSMUS | P1, P2 | Tulisannya masuk sebagai bahan bertanda. Jawaban model hanya bisa menunjuk nomor yang tadi dibaca dan aksi yang diizinkan. Hasilnya `model_suggestion` yang harus ditinjau orang, lalu tetap melewati dua belas gerbang | AC-18, AC-33, AC-35 |
| T83 | Klik mengenai tombol lain karena tampilannya berubah, tertutup jendela lain, atau tulisannya kembar | P1, P8 | Layar dibaca ulang tepat sebelum efek dan harus ada tepat satu tulisan yang cocok. Bacaan yang lebih tua dari dua detik tidak dipakai. Dialog yang muncul di atasnya dinilai lagi, sehingga tombol umum pada dialog penghapusan ditolak. Jendela, ukuran, dan letaknya harus sama dengan saat pertanyaannya diajukan. Klik hanya dikirim bila OS membenarkan bahwa titik itu milik jendela yang dibaca. Ketikan hanya dikirim selama fokus ada di kolom yang dibuktikan aksesibilitas | AC-17, AC-33 |
| T84 | Klik lewat layar dianggap ringan padahal mengirim sesuatu | P1, P2 | COSMUS tidak tahu arti tombol di sebuah gambar. Karena itu setiap klik dan ketikan lewat layar berkelas `external_send`, juga di database | AC-18, AC-34 |
| T85 | Huruf yang mirip meloloskan tombol terlarang, misalnya "Hapus" dengan huruf lain atau yang salah terbaca | P1 | Huruf yang mirip disamakan sebelum dibandingkan dengan daftar larangan, juga untuk label dari aksesibilitas | AC-18, AC-34 |
| T86 | Teks diketik ke kolom kata sandi, atau ketikannya menjadi Enter atau pintasan | P2 | Ditolak saat OS melaporkan masukan rahasia, sebelum dan sesudah klik. Isinya satu baris tanpa karakter kendali, dan dikirim tanpa tombol pengubah. Label seperti "Kata sandi" ditolak | AC-17, AC-34 |
| T87 | Izin Perekaman Layar dipakai untuk melihat aplikasi lain atau mengintip terus-menerus | P7 | Tidak ada tangkapan seluruh layar. Jendelanya harus milik proses yang lolos pemeriksaan penanda tangan dan izin `screen.read`. Tangkapan hanya terjadi setelah tombol ditekan atau untuk langkah yang disetujui | AC-17, AC-23 |
| T88 | Isi layar ikut terkirim ke cloud tanpa disadari | P2, P3 | Hanya tulisannya yang bisa menjadi bahan tugas, tampil utuh di pratinjau, dan setiap run cloud tetap menunggu persetujuan | AC-07, AC-37 |
| T89 | Tanda berhasil yang salah, misalnya "Belum terkirim" dianggap "Terkirim", atau tanda lama dari pengiriman sebelumnya | P1, P8 | Tandanya harus sebaris penuh dan baru muncul sesudah klik di jendela yang benar. Selain itu hasilnya **Perlu verifikasi** | AC-17, AC-33 |
| T90 | Program lain mengeklik **Hubungkan** atau **Kirim** untuk mengalihkan isi ke tujuannya sendiri | P1, P3 | Kedua tindakan memerlukan bukti kehadiran yang menyebut tujuan atau run itu. Dialog OS menyebut model dan hostnya. Database menolak baris tanpa bukti yang cocok | AC-07, AC-37 |
| T91 | Pekerjaan dihapus tanpa disengaja, atau oleh orang lain di depan layar yang terbuka | P1, P7 | Dampaknya ditampilkan lebih dulu dan diperiksa lagi saat dihapus. Proyek harus diarsipkan dan namanya diketik ulang. Ruang kerja membutuhkan role `owner` dan bukti kehadiran. Cadangan otomatis menyimpan isinya sampai 30 hari | AC-40 |
| T92 | Isi yang sudah dihapus masih bisa dibaca dari file | P6 | Isinya dikosongkan di database dan indeks pencarian, dengan halaman yang ditimpa. Kunci ruang kerja dihapus sebelum filenya. Batas cadangan disebut di layar | AC-40 |
| T93 | Sebuah jadwal menjalankan sesuatu yang tidak pernah disetujui, atau atas nama orang yang sudah tidak berhak | P1, P2 | Jadwal hanya membuat usulan run yang menunggu persetujuan, atau tugas aturan dan model lokal. Database menolak run cloud, run yang sudah dimulai, dan pergantian pemilik jadwal. Hak pembuatnya diperiksa setiap kali waktunya tiba | AC-17, AC-43 |
| T94 | Pekerjaan terjadwal berulang karena restart, perangkat tidur, atau jam yang mundur, atau menumpuk selama pengguna pergi | P1, P8 | Satu saat hanya bisa dipakai satu kali, dan catatannya ditulis dalam transaksi yang sama dengan yang dibuatnya. Saat yang terlewat digabung menjadi satu. Selama usulan sebelumnya belum diputuskan, tidak ada yang ditambahkan | AC-43 |
| T95 | Lisensi uji coba dipalsukan atau diubah masa aktifnya | P7 | Tanda tangan Ed25519, dan aplikasi hanya memuat kunci publiknya. Peserta, bukti, cakupan, dan waktunya ikut ditandatangani | Pilot |
| T96 | Lisensi uji coba dipakai orang lain | P1, P7 | Terikat pada peserta dan sidik jari PDF di perangkat itu, dan pada ID instalasi bila dibatasi. Kodenya hanya di Keychain, tidak di log, PDF, cadangan, atau installer | Pilot |
| T97 | Uji coba diperpanjang dengan memundurkan jam, mengembalikan file lama, atau memasukkan lisensi yang sudah berakhir | P7 | Penanda waktu di Keychain menahan akses saat jam mundur. ID yang pernah berakhir ditolak, juga setelah file dikembalikan. Menghapus file dan Keychain sekaligus tetap bisa melewatinya | Pilot |
| T98 | Jalur masuk uji coba terbawa ke build SSO | P9 | Fitur Cargo terpisah, dan `scripts/check.sh policy` memeriksa pohon dependensi build SSO | Pilot |
| T99 | Bukti persetujuan dipalsukan, atau PDF-nya diganti di perjalanan | P1, P7 | Penerbit mencocokkan ID dari pesan dengan ID di PDF, dan lisensinya memuat sidik jari PDF itu. PDF yang berbeda menghasilkan lisensi yang ditolak aplikasi | Pilot |
| T100 | Bukti terkirim ke nomor yang salah | — | Nama dan nomor penerima tertanam saat build dan tampil sebelum WhatsApp dibuka. Isinya hanya identitas minimum, keputusan, dan naskah | Pilot |
| T101 | Fitur yang belum terbukti dipakai peserta | — | Ditolak di inti dengan `PART_HELD`, tanpa adapter dan tanpa pekerja. Mengendalikan aplikasi lain tidak bisa dibuka lewat konfigurasi | Pilot |
| T102 | Instruksi peran buatan pengguna memberi agen wewenang | P2 | Instruksinya hanya teks yang ikut ke model. Hak alat, data, dan tindakan tetap dari kebijakan aplikasi | AC-17 |
| T27 | Otomasi tidak bisa dihentikan | — | Penghentian tersimpan dengan epoch, dan selalu aktif setelah mulai ulang. Tombolnya ada di semua layar. Pada macOS juga di menu bar dan lewat pintasan global | AC-38 |

## Risiko yang tersisa

Hal berikut tidak dapat dihilangkan oleh aplikasi desktop. Jangan menjanjikan sebaliknya kepada pengguna.

1. **Malware yang berjalan sebagai pengguna yang sama.** Ia bisa membaca vault di Windows dan Linux, membaca memori proses, merekam layar, atau langsung mengendalikan aplikasi target tanpa COSMUS. Penandatanganan dan keychain macOS mempersulitnya. Perlindungan sebenarnya adalah OS yang bersih dan akun tanpa hak administrator.
2. **Karyawan yang dicabut dan ahli secara teknis.** Selama ia pernah berhak dan memegang perangkat, ia bisa mengambil kunci dari vault miliknya atau sudah menyalin datanya. Menutup celah ini membutuhkan kunci yang dipegang server atau perangkat yang dikelola perusahaan. Keduanya di luar rilis awal.
3. **Pengguna yang menyetujui sesuatu tanpa membaca.** Kontrol tampilan mengurangi kemungkinan ini, tetapi persetujuan yang sah tetap dijalankan.
4. **Kendali aksesibilitas punya jeda.** Aplikasi target dapat berubah dalam milidetik antara pemeriksaan dan aksi. Postcondition mendeteksi akibatnya, tidak mencegahnya. Tombol tanpa tanda selesai selalu berakhir **Perlu verifikasi**.
5. **Login ulang SSO sekuat akun ESAS-nya.** Akun yang masuk lewat Google atau Apple mengikuti aturan mereka, yang bisa saja tidak meminta password lagi. Wajibkan 2FA ESAS untuk tenant yang memakai otomasi.
6. **ESAS yang dikuasai penyerang** dapat menerbitkan identitas palsu. Ia tetap tidak dapat membuka data yang ada, karena kuncinya di vault perangkat, tetapi dapat mengunci semua pengguna.
7. **Isi yang sudah dikirim ke provider cloud** mengikuti kebijakan provider tersebut.
8. **Cadangan yang sudah beredar tidak bisa dicabut.** Siapa pun yang memegang file dan frasa sandinya dapat membaca isinya dengan alat sendiri. Pemeriksaan akun dan organisasi hanya berlaku di dalam COSMUS.
9. **Penyaring notifikasi mengenali pola, bukan makna.** Rahasia yang ditulis dengan cara yang tidak dikenal bisa lolos ke judul yang disimpan. Karena itu judul tidak disimpan kecuali owner atau admin memilihnya, dan masa simpannya dibatasi.
10. **Chat bot Telegram tidak terenkripsi ujung ke ujung.** Telegram dapat membaca perintah dan laporan yang lewat, dan siapa pun yang memegang ponsel yang terbuka dapat membacanya juga. Karena itu isinya dibatasi pada metadata, dan judul mati secara bawaan. Orang yang memegang token bot dapat menulis kepada pengguna sebagai bot itu sampai tokennya diganti.
11. **Layar bisa menampilkan hal yang tidak dimaksudkan.** Tulisan pribadi yang sedang terbuka di jendela aplikasi yang diizinkan ikut terbaca, dan ikut tersimpan bila dipakai untuk menyusun rencana. Aplikasi yang tidak menyebutkan kontrolnya juga tidak bisa menyebutkan bahwa sebuah kolom rahasia. Dalam keadaan itu COSMUS bergantung pada laporan masukan rahasia dari OS, tulisan di sekitarnya, dan orang yang menyetujui.
12. **Layanan kompatibel OpenAI tidak diperiksa COSMUS.** Siapa pun yang mengelola alamat itu menerima kunci dan isi yang disetujui, dan dapat menjawab apa saja. Jawabannya tetap diperlakukan sebagai data.
13. **Lisensi uji coba diperiksa tanpa server.** Pemilik produk tidak bisa mencabutnya dari jauh, dan orang yang mengganti binary atau menghapus semua jejak aplikasi bisa melewatinya. Karena itu masa aktifnya dibuat pendek.

## Aturan perubahan

Perubahan pada salah satu hal berikut wajib menambah baris ancaman, kontrol, dan tes sebelum digabung: `action_key` baru, tujuan jaringan baru, tipe masukan baru, kanal persetujuan baru, penyimpanan kredensial baru, atau pengurangan salah satu dari dua belas gerbang.
