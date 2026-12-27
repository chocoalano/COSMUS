# Laporan dari isi aplikasi, lewat Telegram

Untuk pemilik ruang kerja yang ingin agen menulis laporan dari percakapan WhatsApp atau aplikasi lain, dan menerimanya di Telegram.

## Sekali di awal

Buka halaman **Kantor**. Kartu **Siapkan tim Anda** menampilkan yang masih kurang, masing-masing dengan satu tombol:

1. **Pasang model**, atau hubungkan model cloud di Pengaturan.
2. **Pilih aplikasi**. Pilih WhatsApp. Izin untuk membacanya sudah dipilihkan, jadi cukup tekan **Izinkan**.
3. **Minta izin** untuk Aksesibilitas, lalu untuk Perekaman Layar. Nyalakan COSMUS di Pengaturan Sistem. Buka ulang COSMUS bila macOS memintanya.
4. **Atur Telegram**. Hubungkan bot Anda, lalu nyalakan **Kelola tim dari chat ini**.

## Setiap kali COSMUS dibuka

Tekan **Izinkan berjalan** di bagian atas jendela. Otomasi selalu berhenti saat COSMUS baru dibuka atau terkunci, dan Telegram mengabarkannya.

Biarkan WhatsApp terbuka dengan daftar percakapannya terlihat. Hanya yang tampil di daftar itu yang dibaca, paling banyak 20. Untuk memuat lebih banyak grup, perbesar jendelanya atau tampilkan grup saja.

## Meminta laporan

1. Kirim di Telegram: `/task Raka Laporkan isi semua chat grup WhatsApp hari ini`. Ganti Raka dengan nama agen Anda. Daftarnya ada di `/agents`.
2. Bot menyebut percakapan yang akan dibuka. Tekan **Setujui**, lalu **Setujui** lagi untuk tiap langkah membacanya.
3. Agennya menulis laporan. Bila modelnya di cloud, bot menanyakan pengirimannya dulu.
4. Bot memberi tahu bahwa laporannya siap dan bahannya berasal dari aplikasi lain. Tekan **Kirim isi** untuk menerimanya.

Pesan yang dibuka bisa tercatat sudah dibaca, dan pengirimnya bisa melihatnya.

## Bila tugasnya tertahan

| Yang tampil | Yang dilakukan |
| --- | --- |
| **Bahan belum ada** | Tekan **Baca aplikasinya dan lanjutkan**. Tugas yang sama dikerjakan lagi sesudah aplikasinya dibaca. |
| **Butuh bantuan Anda** | Baca sebabnya, lalu balas dengan yang dibutuhkan: `/revise <kode> <keterangan>`. |
| Aplikasinya belum diizinkan, tidak terbuka, atau izin sistemnya kurang | Ikuti pesannya, lalu kirim tugasnya lagi. |
| COSMUS sedang terkunci | Buka kuncinya di komputer. Persetujuan tidak bisa dijawab selama terkunci. |

`/tasks` menampilkan semua tugas yang belum selesai beserta kodenya.
