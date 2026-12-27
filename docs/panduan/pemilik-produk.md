# Panduan pemilik produk uji coba macOS

Untuk orang yang menerima bukti persetujuan, menerbitkan lisensi, dan menjawab peserta. Aturan aplikasinya ada di [12-pilot-macos.md](../12-pilot-macos.md).

## Sebelum peserta pertama

1. Buat kunci penerbit di Mac yang hanya Anda pakai:

   ```bash
   cargo run --release -p cosmus-pilot-issuer -- kunci-baru
   ```

   Kunci rahasianya masuk ke Keychain Anda dan tidak pernah dicetak. Yang tampil adalah kunci publik untuk `PILOT_LICENSE_PUBLIC_KEY`. Jalankan sekali saja: kunci baru membuat semua lisensi lama tidak berlaku.
2. Salin `.env.pilot.example` menjadi `.env.pilot`, lalu isi semuanya. `PILOT_LICENSE_REFERENCE` adalah nilai referensi milik Anda, dan hanya sidik jarinya yang masuk ke lisensi.
3. Baca sendiri naskah di `docs/legal/` dengan nilai yang sudah terisi. Peserta menyetujui persis naskah itu. Bila naskahnya berubah, naikkan `LEGAL_VERSION` di `crates/app_core/src/pilot/config.rs`.
4. Tentukan pemegang setiap peran di [prosedur insiden](../legal/prosedur-insiden.md), dan siapa yang memantau WhatsApp setiap hari, termasuk akhir pekan.
5. Simpan bukti di satu folder yang tidak tersinkron ke layanan cloud, di Mac dengan FileVault menyala. Matikan cadangan chat WhatsApp di ponsel Anda, atau nyalakan enkripsinya, supaya PDF-nya tidak ikut tersalin.
6. Beri setiap undangan satu ID, misalnya `UND-001`. Catat ID, nama, dan kontaknya di tempat yang terkunci.
7. Uji sekali dengan nomor Anda sendiri: jalankan alurnya, kirim PDF-nya ke nomor tujuan, dan terbitkan lisensi satu hari.

## Merakit dan membagikan paket

1. Pastikan `.env.pilot` terisi, lalu jalankan `scripts/rilis-macos.sh uji-coba --tanpa-notarisasi` di Mac Anda. Skripnya berhenti dan menyebut yang kurang bila ada yang belum terisi.
2. Kirim berkas `.dmg` langsung kepada setiap peserta. Jangan mengunggahnya ke GitHub atau tautan publik, karena nama, alamat, dan nomor Anda ada di dalamnya.
3. Kirim kode dari berkas `.sha256` lewat **kanal yang berbeda**. Bila berkasnya lewat email, kirim kodenya lewat WhatsApp. Tanpa notarisasi, itu satu-satunya cara peserta memastikan paketnya asli.
4. Kirim juga [panduan peserta](peserta.md), yang menjelaskan cara mengizinkan aplikasinya di macOS.

## Memperbarui peserta

Tanpa langkah ini, peserta memasang versi baru dari `.dmg` baru dengan cara yang sama seperti pertama kali. Dengan kunci rilis, mereka cukup memilih satu berkas di **Pengaturan > Pembaruan**, dan COSMUS memastikan sendiri bahwa berkasnya dari Anda.

1. Buat kunci rilis satu kali, di Mac yang sama dengan kunci penerbit:

   ```bash
   cargo run --release -p cosmus-release-tool -- kunci-baru
   ```

   Kunci rahasianya masuk ke Keychain Anda dengan nama **COSMUS Penerbit Rilis** dan tidak pernah dicetak. Buat sebelum paket pertama dibagikan. Paket yang dirakit tanpa kunci ini tidak bisa diperbarui dari dalam aplikasinya.
2. Rakit seperti biasa. `scripts/rilis-macos.sh` membaca kunci publiknya, menanamnya di aplikasi, lalu membuat `.cosmusupdate` di samping `.dmg`. Baris **Pembaruan dari dalam aplikasi: ya** muncul di akhirnya.
3. Untuk versi berikutnya, kirim berkas `.cosmusupdate` kepada peserta yang sudah memasang COSMUS, dan `.dmg` kepada peserta baru. Berkas pembaruan tidak perlu kode `.sha256`, tetapi tetap jangan diunggah ke tautan publik karena isinya sama dengan paketnya.
4. Coba sendiri lebih dulu di Mac yang memakai versi sebelumnya.

Bila versi barunya bermasalah, versi sebelumnya masih ada di folder data COSMUS, di `pembaruan/bundel`. Peserta menutup COSMUS, mengganti nama folder itu menjadi `COSMUS Pilot.app`, lalu menyeretnya ke folder Aplikasi. Bila susunan datanya sudah berubah, versi sebelumnya menolak membuka ruang kerjanya dan menawarkan salinan yang dibuat tepat sebelum pembaruan. Pekerjaan sesudah salinan itu tidak ikut kembali, tetapi datanya disimpan 30 hari. Ini tidak berlaku bila yang berubah adalah daftar ruang kerjanya sendiri. Dalam keadaan itu, tunggu perbaikan dari Anda.

Bila kunci rilis bocor, buat kunci baru, rakit `.dmg` baru, dan minta semua peserta memasangnya dari paket itu. COSMUS yang lama masih memercayai kunci yang bocor sampai diganti.

## Menerima bukti

Peserta mengirim pesan yang memuat ID bukti, misalnya `CSM-7KQ2M9XA`, dengan PDF terlampir. Aplikasi tidak bisa memastikan lampirannya terkirim, jadi peserta tetap melihat **Menunggu konfirmasi** sampai Anda menjawab.

1. Unduh PDF-nya ke Mac penerbit. Jangan meneruskannya ke orang lain.
2. Buka PDF-nya, lalu cocokkan nama dan ID pesertanya dengan daftar undangan.
3. Pastikan ID bukti di pesan sama dengan ID di halaman pertama PDF.
4. Bila ada yang tidak cocok, jangan terbitkan lisensi. Tanyakan lewat kontak yang ada di daftar undangan, bukan lewat nomor yang mengirim pesan itu.

## Menerbitkan lisensi

Ketik ID-nya dari pesan WhatsApp, bukan menyalinnya dari PDF. Alatnya membandingkan keduanya.

```bash
export PILOT_LICENSE_REFERENCE=$(sed -n 's/^PILOT_LICENSE_REFERENCE=//p' .env.pilot)
cargo run --release -p cosmus-pilot-issuer -- terbitkan \
  --bukti ~/Downloads/bukti.pdf --id CSM-7KQ2M9XA --mulai 2027-01-09 --hari 14 --keluar lisensi.txt
```

| Pilihan | Kapan |
| --- | --- |
| `--instalasi ID` | Lisensi hanya untuk satu Mac. Minta ID instalasi yang tampil di layar aktivasi peserta |
| `--ganti` | Peserta memerlukan lisensi baru untuk bukti yang sama, misalnya perpanjangan |

Kirim isi `lisensi.txt` kepada peserta, lalu hapus berkasnya. Siapa pun yang memegang kode itu bisa mengaktifkannya di Mac yang memuat bukti yang sama, jadi perlakukan seperti kata sandi.

Setiap penerbitan tercatat di `~/Library/Application Support/COSMUS Penerbit/catatan.jsonl`: ID lisensi, peserta, bukti, sidik jari PDF, dan masa aktifnya. Kodenya tidak dicatat. Lihat lewat `cosmus-lisensi daftar`, dan periksa satu berkas lisensi lewat `cosmus-lisensi periksa lisensi.txt`.

Catatan itu berisi data pribadi dan tidak terenkripsi. Simpan di Mac dengan FileVault menyala, dan hapus barisnya dengan penyunting teks bila masa simpannya habis.

## Mencocokkan kembali

Pakai ini saat ada pertanyaan tentang siapa yang menyetujui apa.

1. Cari ID bukti di keluaran `cosmus-lisensi daftar`.
2. Hitung sidik jari PDF yang Anda simpan: `shasum -a 256 bukti.pdf`.
3. Bandingkan dengan `evidence_sha256` di `catatan.jsonl`. Bila sama, itu PDF yang dipakai saat lisensinya diterbitkan.
4. Peserta bisa mengekspor ulang PDF yang sama dari Pengaturan. Sidik jarinya harus sama juga.

## Mengakhiri akses

| Keadaan | Yang Anda lakukan |
| --- | --- |
| Masa aktif habis | Tidak ada. Aplikasi menutup fiturnya dan menghapus lisensinya sendiri |
| Peserta ingin berhenti lebih awal | Minta peserta menghapus data kerjanya dari Pengaturan, lalu ikuti bagian "Mengakhiri" di [panduan peserta](peserta.md) |
| Anda harus menghentikan satu peserta | Hubungi lewat kontak resminya dan minta berhenti. **Lisensi yang sudah aktif tidak bisa dicabut dari jauh**, jadi tulis juga tanggal berakhirnya |
| Kunci penerbit bocor | Hentikan penerbitan, ikuti [prosedur insiden](../legal/prosedur-insiden.md), buat kunci baru, bagikan paket baru, dan terbitkan ulang semua lisensi |

Karena tidak ada pencabutan jarak jauh, terbitkan masa aktif yang pendek dan perpanjang dengan `--ganti`.

## Menjawab peserta

| Yang dikatakan peserta | Artinya | Jawaban |
| --- | --- | --- |
| "Naskah syarat uji coba belum lengkap" | Paketnya dibuat tanpa semua isian | Jangan lanjutkan. Bagikan paket yang benar |
| "Lisensi ini diterbitkan untuk bukti persetujuan lain" | PDF yang Anda terima bukan dari Mac itu | Minta PDF dari Mac yang dipakai, lalu terbitkan ulang |
| "Masa aktif lisensi ini belum dimulai" | Tanggal mulainya belum tiba | Sebutkan tanggal mulainya |
| "Jam perangkat mundur" | Jam Mac pernah lebih maju dari sekarang | Nyalakan "Setel waktu secara otomatis" di Pengaturan Sistem, lalu tekan Periksa lagi |
| "COSMUS terkunci" dan tidak bisa dibuka | Mac tidak punya kata sandi login atau Touch ID | Pasang kata sandi login di Pengaturan Sistem |
| Model tidak bisa dipasang | RAM atau disk kurang, atau unduhan terputus | Sarankan model terkecil yang bertanda cocok |

Catat setiap laporan dengan waktu WIB. Laporan yang menyangkut data yang terbuka, berubah, atau hilang langsung masuk ke prosedur insiden, karena tenggatnya 3 x 24 jam.
