# Laporan dari isi aplikasi, lewat Telegram

Untuk pemilik ruang kerja yang ingin agen menulis laporan dari percakapan WhatsApp atau aplikasi lain, dan menerimanya di Telegram.

## Sekali di awal

Di perangkat yang baru, panduan **Siapkan COSMUS** menuntun langkah 1 sampai 3, dan menu lainnya terbuka sesudah semuanya selesai. Sesudah itu, kartu **Siapkan tim Anda** di halaman **Kantor** menampilkan yang masih kurang, masing-masing dengan satu tombol:

1. **Siapkan model**. Di halaman **Model AI**, pilih **Cloud** atau **Di Mac ini**. Untuk cloud, isi juga harganya dari halaman harga layanannya. Batas biaya harian dan bulanan bisa dipasang di bagian yang sama sesudah modelnya terhubung.
2. **Pilih aplikasi**. Pilih WhatsApp, lalu tekan **Izinkan**. Izin untuk membacanya dan **Langsung baca saat saya minta** sudah dipilihkan.
3. **Minta izin** untuk Aksesibilitas, lalu untuk Perekaman Layar. Nyalakan COSMUS di Pengaturan Sistem. Buka ulang COSMUS bila macOS memintanya.
4. **Atur Telegram**. Hubungkan bot Anda, lalu nyalakan **Kelola tim dari chat ini**.

Dengan **Langsung baca**, permintaan Anda dari Telegram dikerjakan tanpa pertanyaan lagi. Siapa pun yang memegang Telegram Anda juga bisa meminta isi WhatsApp. Bila Anda lebih suka ditanya setiap kali, matikan pilihan itu sebelum menekan **Izinkan**.

## Supaya bisa dibaca kapan saja

- Biarkan COSMUS dan WhatsApp terbuka, dengan daftar percakapannya terlihat. Hanya yang tampil di daftar itu yang dibaca, paling banyak 20. Untuk memuat lebih banyak grup, perbesar jendelanya atau tampilkan grup saja.
- Layar COSMUS boleh terkunci. Mac-nya sendiri jangan terkunci atau tidur.
- Sesudah COSMUS diperbarui atau dibuka lagi, permintaan dari Telegram langsung dilayani tanpa Touch ID. Bila Anda punya beberapa ruang kerja yang masing-masing terhubung ke Telegram, buka dulu yang mau dipakai.
- Grup yang namanya **Hapus**, **Bayar**, atau kata tombol lain saja tidak dibuka. Laporannya menyebut grup itu. Nama seperti **Grup Order** tidak masalah.

## Meminta laporan

Kirim di Telegram: `/task Raka Laporkan isi semua chat grup WhatsApp hari ini`. Ganti Raka dengan nama agen Anda. Daftarnya ada di `/agents`.

Agennya mengabari saat menerima, mulai membaca, dan selesai. Laporannya datang sebagai pesan berikutnya. Percakapan yang tidak terbaca disebut di akhir laporan itu beserta sebabnya. Selama membaca, jendela WhatsApp tampil ke depan dan percakapannya dibuka satu per satu, jadi jangan dipakai dulu. Pesan yang dibuka bisa tercatat sudah dibaca, dan pengirimnya bisa melihatnya.

Bila agennya memakai model cloud, bot menanyakan pengirimannya dulu. Tekan **Kirim ke cloud** selagi COSMUS tidak terkunci. Bila COSMUS terkunci, pertanyaannya datang begitu kuncinya dibuka.

## Bila tugasnya tertahan

| Yang tampil di Telegram | Yang dilakukan |
| --- | --- |
| **Menyimpan** tugasnya, karena aplikasi atau izinnya belum ada | Di komputer, buka Kantor. Di kartu **Menunggu izin Anda**, tekan **Izinkan**, lalu **Izinkan dan kerjakan**. Bila izin macOS belum ada, kartunya menampilkan **Minta izin**. Pekerjaannya dilanjutkan sendiri, jadi tidak perlu dikirim ulang. |
| **Menyimpan** tugasnya, karena aplikasinya tidak terbuka atau daftarnya tidak terbaca | Buka aplikasinya dan tampilkan daftar percakapannya. Pekerjaannya dilanjutkan dalam sekitar satu menit. |
| **Menyimpan** tugasnya, karena aplikasinya baru diperbarui atau diganti | Tutup aplikasinya di komputer, lalu buka lagi. Pekerjaannya dilanjutkan sendiri. Bila tetap begitu, izinkan lagi di halaman Otomasi, bagian Izin. |
| **Menyimpan** tugasnya, karena pembaca layar milik sistem sedang tidak bekerja | Tunggu sampai sepuluh menit. COSMUS mencobanya lagi sendiri. Bila belum ada kabar, kosongkan ruang disk, lalu tutup dan buka lagi COSMUS. |
| **Bahan belum bisa disiapkan** | COSMUS mencobanya lagi sendiri. Sebabnya ada di Pengaturan, bagian **Catatan kerja**. |
| **Setujui rencana** | **Langsung baca** belum menyala, atau tugasnya diberikan oleh agen lain. Tekan **Setujui**. |
| **Bahan belum ada** | Tekan **Baca aplikasinya dan lanjutkan**. |
| **Belum bisa mengerjakan** | Baca sebabnya, lalu balas dengan yang dibutuhkan: `/revise <kode> <keterangan>`. |

Tugas yang tersimpan menunggu paling lama 24 jam.

`/tasks` menampilkan semua tugas yang belum selesai beserta kodenya.
