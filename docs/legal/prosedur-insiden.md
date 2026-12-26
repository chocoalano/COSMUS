# Prosedur insiden uji coba COSMUS

> **Status: draf, belum ditinjau penasihat hukum.** Versi naskah {{VERSI}}. Disusun 26 Desember 2026. Berlaku untuk uji coba macOS yang dimulai 9 Januari 2027 WIB.

Prosedur ini memenuhi syarat prosedur internal di PP 33/2026 Pasal 117: pembagian peran, analisis, klasifikasi, prioritas, pemantauan, penanganan, dokumentasi, pelaporan, dan peninjauan berkala. Rujukannya ada di [dasar-hukum.md](dasar-hukum.md).

## Tenggat

| Kewajiban | Tenggat | Dasar |
| --- | --- | --- |
| Memberi tahu subjek data **dan** lembaga secara tertulis | 3 x 24 jam | UU PDP Pasal 46 ayat (1), PP 33/2026 Pasal 114 |
| Memberi tahu masyarakat | Bila mengganggu layanan publik atau berdampak serius bagi masyarakat | UU PDP Pasal 46 ayat (3), PP 33/2026 Pasal 115 |
| Melapor ke penegak hukum dan kementerian bila gangguan serius disebabkan pihak lain | Segera, pada kesempatan pertama | PP 71/2019 Pasal 24 ayat (3) |

Menurut PP 33/2026, waktunya dihitung sejak kegagalan "diketahui secara pasti, patut, dan wajar". **Aturan internal kami lebih ketat: jam dihitung sejak laporan pertama yang masuk akal diterima**, supaya tidak ada perdebatan tentang kapan kepastian itu didapat. Tiga hari itu termasuk akhir pekan dan hari libur.

Permenkominfo 20/2016 Pasal 28 menyebut paling lambat 14 hari. Kami memakai 3 x 24 jam karena UU PDP lebih tinggi dan lebih ketat.

## Peran

Satu orang boleh memegang beberapa peran, tetapi setiap peran harus punya nama dan pengganti sebelum lisensi pertama terbit. Simpan daftar namanya bersama prosedur ini.

| Peran | Tugas | Pemegang |
| --- | --- | --- |
| **Penanggung jawab insiden** | Memutuskan klasifikasi, menyetujui pemberitahuan, menghentikan penerbitan lisensi | Pemilik produk, mewakili {{PENYELENGGARA_NAMA}} |
| **Narahubung privasi** | Menerima laporan, menghubungi peserta dan lembaga, menjawab permintaan hak | {{KONTAK_PRIVASI}} |
| **Penanggung jawab teknis** | Mengamankan bukti, mencari sebab, menutup celah, menyiapkan build perbaikan | Ditunjuk pemilik produk |
| **Pencatat** | Mengisi catatan insiden dengan waktu WIB sejak menit pertama | Ditunjuk pemilik produk |
| **Penasihat hukum** | Meninjau klasifikasi dan isi pemberitahuan. Ketidakhadirannya tidak menunda tenggat | Ditunjuk pemilik produk |

## Yang termasuk insiden

Kegagalan pelindungan data pribadi adalah kegagalan menjaga kerahasiaan, keutuhan, **atau** ketersediaan data, disengaja maupun tidak. Untuk pilot ini, contohnya:

| Kejadian | Data yang terdampak | Tindakan pertama |
| --- | --- | --- |
| PDF bukti terkirim ke nomor yang salah atau diteruskan | Identitas peserta, organisasi, keputusan | Minta penerima menghapus dan menegaskannya secara tertulis, catat, nilai risikonya |
| Ponsel atau komputer pemilik hilang atau diretas | Semua bukti, chat, dan catatan lisensi | Kunci dari jauh, keluarkan perangkat tertaut WhatsApp, ganti kredensial |
| Kunci penerbit lisensi bocor | Lisensi palsu. Bukan data pribadi secara langsung | Hentikan penerbitan, buat kunci baru, rilis build dengan kunci publik baru, terbitkan ulang semua lisensi |
| Celah di aplikasi membuka data workspace peserta | Data di perangkat peserta | Minta peserta berhenti memakai fitur itu, kirim langkah pengamanan, siapkan perbaikan |
| Aplikasi mengirim isi ke layanan luar tanpa persetujuan | Isi workspace, mungkin data orang lain | Minta peserta mencabut kunci API, simpan log audit, hubungi provider |
| Kebocoran di provider AI, WhatsApp, atau Telegram | Isi yang pernah dikirim peserta | Teruskan informasinya kepada peserta, bantu mencabut kunci atau token |
| Bukti atau catatan lisensi hilang tanpa salinan | Bukti persetujuan | Pulihkan dari salinan peserta. Kehilangan ketersediaan juga termasuk kegagalan |

Aplikasi tidak mengirim telemetri. **Insiden di perangkat peserta hanya diketahui bila peserta melapor atau celahnya ditemukan sendiri.** Kanal pelaporan karena itu harus dipantau setiap hari selama pilot, termasuk akhir pekan.

## Klasifikasi

| Tingkat | Ciri | Pemberitahuan |
| --- | --- | --- |
| **Tinggi** | Identitas atau isi workspace terbuka bagi pihak tak berwenang, kunci penerbit bocor, atau celah berlaku untuk semua peserta | Semua peserta terdampak dan lembaga, secepatnya dan paling lambat 3 x 24 jam |
| **Sedang** | Satu peserta terdampak dan datanya terbatas | Peserta itu dan lembaga, paling lambat 3 x 24 jam |
| **Rendah** | Tidak ada data pribadi yang terungkap, berubah, atau hilang | Dicatat beserta alasannya. Tidak ada pemberitahuan wajib |

UU PDP tidak menyebut ambang risiko yang membebaskan pemberitahuan. Bila ragu antara sedang dan rendah, pakai **sedang**.

## Langkah

### 0 sampai 4 jam: terima dan amankan

1. Pencatat membuka catatan insiden dan menulis waktu laporan pertama. Tenggatnya langsung dihitung.
2. Narahubung privasi membalas pelapor dan meminta ID bukti, waktu kejadian, dan versi aplikasi. Jangan meminta kunci API, frasa sandi, atau isi dokumen.
3. Penanggung jawab teknis membatasi kerusakan dan menyimpan bukti sebelum mengubah apa pun.
4. Penanggung jawab insiden memutuskan apakah penerbitan lisensi dihentikan sementara.

### 4 sampai 24 jam: nilai

1. Tentukan data, jumlah peserta, waktu, cara kejadian, dan akibat yang mungkin.
2. Tetapkan tingkatnya dan tulis alasannya.
3. Bila pelakunya pihak lain dan gangguannya serius, lapor ke penegak hukum dan kementerian.
4. Siapkan daftar peserta terdampak dari bukti dan percakapan yang diterima.

### 24 sampai 48 jam: siapkan pemberitahuan

1. Isi templat di bawah. Fakta yang belum diketahui ditulis "belum diketahui", bukan ditebak.
2. Penasihat hukum meninjau bila tersedia.
3. Penanggung jawab insiden menyetujui isinya.

### Paling lambat 72 jam: beri tahu

1. Kirim pemberitahuan tertulis kepada tiap peserta terdampak, satu per satu, lewat kanal yang dipakai peserta. Jangan memakai grup, karena grup membuka identitas peserta lain.
2. Kirim pemberitahuan kepada lembaga dan simpan bukti pengirimannya.
3. Bila penyelidikan belum selesai, kirim yang sudah diketahui, lalu susulkan sisanya.

### Setelahnya: pulihkan dan tinjau

1. Rilis perbaikan. Tidak ada pembaruan paksa atau pencabutan lisensi dari jauh, jadi peserta harus dihubungi untuk memasang versi baru.
2. Lengkapi dokumentasi dan sampaikan kepada lembaga (PP 33/2026 Pasal 116).
3. Tinjau sebabnya dalam 14 hari. Perbarui [peta-aliran-data.md](peta-aliran-data.md), model ancaman, dan prosedur ini.
4. Tangani permintaan ganti rugi. Jawab secara tertulis, dan sebutkan alasannya bila ditolak (PP 33/2026 Pasal 105 sampai 108).

## Penerima laporan

Per 26 Desember 2026, pembentukan lembaga pelindungan data pribadi **belum dapat dipastikan**. Pengawasannya dijalankan Kementerian Komunikasi dan Digital, Direktorat Jenderal Pengawasan Ruang Digital. Sebuah perusahaan melaporkan kebocoran data langsung ke Komdigi pada 28 Oktober 2026 ([CNBC Indonesia](https://www.cnbcindonesia.com/tech/20261105084917-37-782483/fore-lapor-data-pelanggan-bocor-ke-komdigi-begini-sanksinya)).

**Alamat atau formulir resmi untuk laporan kegagalan pelindungan data belum dipastikan.** Sebelum 9 Januari 2027, tanyakan ke Komdigi, tulis alamatnya di bagian ini, dan periksa lagi apakah Perpres lembaganya sudah terbit.

## Templat pemberitahuan kepada peserta

Isi minimumnya mengikuti UU PDP Pasal 46 ayat (2) dan PP 33/2026 Pasal 114.

> Perihal: Pemberitahuan kegagalan pelindungan data pribadi
>
> Kami memberitahukan kejadian yang menyangkut data Anda dalam uji coba COSMUS.
>
> - Data yang terungkap: ...
> - Kapan terjadi dan kapan kami mengetahuinya (WIB): ...
> - Bagaimana terjadi: ...
> - Akibat yang mungkin bagi Anda: ...
> - Yang sudah dan akan kami lakukan: ...
> - Yang sebaiknya Anda lakukan sekarang: ...
> - Hak Anda: meminta penjelasan, akses, penghapusan, dan ganti rugi.
>
> Narahubung: {{KONTAK_PRIVASI}}
> {{PENYELENGGARA_NAMA}}, {{PENYELENGGARA_ALAMAT}}

Laporan kepada lembaga memuat isi yang sama, ditambah identitas Penyelenggara, jumlah subjek data, jenis data, hasil klasifikasi, dan waktu pemberitahuan kepada peserta. Jangan melampirkan PDF bukti atau daftar nama kecuali diminta secara resmi.

## Catatan insiden

Setiap kejadian dicatat, termasuk yang rendah dan yang nyaris terjadi.

| Kolom | Isi |
| --- | --- |
| Nomor dan waktu | Nomor urut, waktu laporan pertama, waktu diketahui pasti, tenggat 72 jam |
| Pelapor | ID bukti atau sumber, tanpa data yang tidak perlu |
| Data dan subjek | Jenis data, jumlah peserta, ada tidaknya data orang lain |
| Deskripsi dan dampak | Kronologi, sebab, akibat |
| Keputusan | Tingkat, alasan, nama pemutus |
| Pemberitahuan | Kepada siapa, kapan, bukti pengiriman |
| Penanganan | Tindakan, build perbaikan, tanggal selesai |

Catatan disimpan terenkripsi, dengan akses terbatas pada pemegang peran di atas. Masa simpannya mengikuti kebijakan retensi dan tidak lebih pendek dari {{RETENSI_BUKTI}}.

## Kesiapan sebelum lisensi pertama terbit

- [ ] Nama dan pengganti untuk setiap peran sudah ditulis.
- [ ] {{KONTAK_PRIVASI}} dan {{KONTAK_DUKUNGAN}} sudah diuji dan dipantau setiap hari.
- [ ] Kanal laporan Komdigi atau lembaga sudah dipastikan.
- [ ] FileVault aktif di komputer pemilik, kunci layar dan verifikasi dua langkah aktif di WhatsApp.
- [ ] Kunci penerbit punya cadangan aman, dan langkah menggantinya sudah dicoba.
- [ ] Satu latihan meja sudah dilakukan dengan skenario ponsel pemilik hilang.
- [ ] Prosedur ditinjau lagi setelah setiap insiden, dan paling lama setiap enam bulan.
