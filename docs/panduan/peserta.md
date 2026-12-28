# Panduan peserta uji coba COSMUS

Untuk pelanggan undangan yang memakai COSMUS di Mac.

## Yang Anda perlukan

- Mac dengan chip Apple (M1 atau lebih baru) dan macOS 14 ke atas.
- Kata sandi login atau Touch ID di Mac itu. COSMUS memakainya untuk membuka kunci.
- Ruang disk untuk model AI yang Anda pilih. Ukurannya tampil sebelum diunduh.
- Internet untuk mengirim bukti dan mengunduh model. Sesudah itu COSMUS bisa bekerja tanpa internet.

## Memasang

1. Simpan berkas `.dmg` yang kami kirim. Belum perlu dibuka.
2. **Pastikan berkasnya asli.** Paket ini belum dinotarisasi Apple, jadi macOS tidak bisa memastikannya untuk Anda. Buka Terminal, lalu jalankan perintah ini dengan nama berkas yang Anda terima:

   ```bash
   shasum -a 256 ~/Downloads/COSMUS-Pilot-0.1.0-tanpa-notarisasi-macos-arm64.dmg
   ```

   Bandingkan semua hurufnya dengan kode yang kami kirim di pesan terpisah. Bila berbeda satu huruf saja, jangan dibuka. Hapus berkasnya dan hubungi kami.
3. Buka berkas `.dmg`, seret **COSMUS Pilot** ke folder Applications, lalu buka dari sana. macOS menahannya dan memberi tahu bahwa aplikasinya tidak bisa diperiksa. Pilih **Selesai**, jangan pindahkan ke Tong Sampah.
4. Buka **Pengaturan Sistem > Privasi & Keamanan**, gulir ke bagian Keamanan, lalu pilih **Tetap Buka** di sebelah COSMUS Pilot. Masukkan kata sandi Mac Anda. Langkah ini hanya sekali.

Lakukan ini hanya untuk berkas yang kodenya cocok, dan jangan mematikan perlindungan macOS untuk aplikasi lain. Bila tombolnya tidak ada, biasanya Mac itu dikelola kantor. Tanyakan kepada pengelolanya, jangan mencari jalan lain.

## Memulai

1. Pilih **Mulai Uji Coba**, lalu isi nama Anda. Bila Anda mewakili organisasi, isi juga nama organisasi dan kapasitas Anda. Isi ID undangan bila kami memberikannya.
2. Baca Syarat dan Ketentuan Uji Coba dan Pemberitahuan Privasi. Pilih **Setuju** atau **Tidak setuju**. Bila menolak, Anda masih bisa meninjaunya lagi nanti.
3. Pilih **Simpan PDF**, lalu periksa isinya.
4. Pilih **Buka WhatsApp**. Penerima dan nomornya tampil lebih dulu. Lampirkan PDF tadi di chat yang terbuka, lalu kirim. COSMUS tidak bisa melampirkannya untuk Anda.
5. Setelah kami mencocokkan bukti Anda, kami mengirim lisensi. Tempel kodenya atau impor berkasnya sekali, dan Kantor terbuka.

Anda boleh menutup COSMUS di antara langkah-langkah itu. Yang sudah selesai tetap tersimpan.

## Bekerja

- Sesudah lisensinya aktif, layar **Siapkan COSMUS** meminta satu model AI. Tekan **Unduh dan pasang** pada model yang disarankan, dan biarkan COSMUS terbuka sampai selesai. Menu lain terbuka sesudah modelnya siap, lalu tur singkat menjelaskan tiap menu.
- Bila tidak ada model yang muat di Mac Anda, tekan **Lanjut tanpa model**. Agen tetap bisa menjalankan checklist, dan panduannya muncul lagi saat COSMUS dibuka berikutnya.
- Buat proyek dan tugas, pilih agennya, lalu jalankan. Hasilnya berupa draf yang menunggu Anda setujui.
- Untuk pekerjaan yang berulang, buka tugasnya lalu pilih **Jadwalkan**. Tugas baru dibuat dan dikerjakan sendiri selama COSMUS terbuka, juga saat layarnya terkunci, dan hasilnya menunggu Anda tinjau.
- Periksa setiap hasil. Model bisa salah walaupun kalimatnya meyakinkan.
- Mengendalikan aplikasi lain, Kalender, Telegram, dan model AI cloud ditahan selama uji coba.
- Buat cadangan dari Pengaturan bila datanya penting. Frasa sandinya tidak bisa kami pulihkan.

Tanggal berakhirnya selalu tampil di atas halaman.

## Memperbarui

Bila kami mengirim berkas berakhiran `.cosmusupdate`, buka **Pengaturan > Pembaruan**, pilih berkasnya, lalu pilih **Pasang dan buka ulang**. COSMUS memastikan berkasnya dari kami, dan menyalin ruang kerja Anda dulu bila susunan datanya berubah. Bila bagian itu mengatakan COSMUS ini tidak bisa diperbarui dari dalam aplikasinya, pasang `.dmg` baru seperti pertama kali. Pekerjaan Anda tetap ada.

macOS mungkin menanyakan lagi izin atau akses Keychain sesudah pembaruan.

## Mengakhiri

Saat masa aktif habis, agen berhenti, fiturnya tertutup, dan lisensinya dihapus dari Mac Anda. Pekerjaan Anda tetap ada. Dari layar itu Anda bisa:

- menyimpan lagi bukti persetujuan Anda;
- mengekspor data kerja ke berkas yang bisa dibaca aplikasi lain. Berkas itu tidak terenkripsi, jadi simpan dengan hati-hati;
- menghapus data kerja dari Mac ini;
- memasukkan lisensi baru dari kami.

Untuk menghapus semuanya, termasuk bukti di Mac Anda, simpan dulu PDF-nya. Lalu tutup COSMUS, hapus **COSMUS Pilot** dari Applications, hapus folder `~/Library/Application Support/COSMUS Pilot`, dan hapus entri bernama **COSMUS Pilot** di aplikasi Akses Rantai Kunci.

## Meminta bantuan

Kontak dukungan tampil di Pengaturan, bagian **Uji coba**. Sebutkan ID bukti Anda dan apa yang tampil di layar. Jangan pernah mengirim kode lisensi, kunci API, atau frasa sandi cadangan kepada siapa pun, termasuk kepada kami.

Bila Anda menduga data Anda terbuka bagi orang lain, beri tahu kami saat itu juga, termasuk di akhir pekan.
