# 12 · Uji coba macOS tanpa SSO

Aturan profil uji coba. Dimulai 9 Januari 2027 WIB untuk pelanggan undangan, khusus macOS 14 ke atas di Apple Silicon. Bila dokumen lain menyebut akun hanya dari SSO-AUTH, dokumen ini adalah pengecualiannya, atas permintaan pemilik proyek pada 26 Desember 2026, dan hanya untuk profil ini. Aturan 1 di AGENTS.md menyebut pengecualian yang sama.

| Untuk | Baca |
| --- | --- |
| Pemilik produk: menerbitkan lisensi, menjawab peserta, menghentikan akses | [panduan/pemilik-produk.md](panduan/pemilik-produk.md) |
| Peserta: memasang, memulai, dan mengakhiri | [panduan/peserta.md](panduan/peserta.md) |
| Naskah legal, aliran data, dan insiden | [legal/](legal/) |
| Yang belum selesai | [13-backlog-rilis.md](13-backlog-rilis.md) |

## Pengecualian dari SSO

Diputuskan pengguna sebagai pemilik produk pada 26 Desember 2026: peserta uji coba memulai tanpa akun dan tanpa SSO.

- Pengecualiannya ada di fitur Cargo `pilot`. Build SSO dikompilasi tanpa fitur itu dan tidak memuat kodenya. `scripts/check.sh policy` menolak build SSO yang membawanya.
- Yang berubah hanya siapa yang membenarkan sesi: lisensi bertanda tangan, bukan ESAS. Semua perintah tetap melewati `Sessions::authorize`, peran, dan dua belas gerbang yang sama.
- Folder data, nama entri Keychain, dan ID aplikasinya berbeda (`COSMUS Pilot`, `id.cosmus.pilot`), sehingga data uji coba dan data build SSO tidak pernah bercampur.
- Buka kunci hanya lewat verifikasi macOS. PIN dan login ulang lewat browser tidak ada, karena keduanya bergantung pada akun SSO.

## Alur

```text
Mulai → identitas → syarat dan privasi → bukti PDF → menunggu konfirmasi → lisensi → Kantor
                         │                                                     │
                       menolak                                          masa aktif habis
                  (bisa ditinjau lagi)                        (ekspor, hapus data, lisensi baru)
```

| Tahap | Dianggap selesai bila | Setelah dibuka ulang |
| --- | --- | --- |
| Identitas | Nama, dan organisasi beserta kapasitas bila mewakilinya, tersimpan. ID peserta dari undangan, atau dibuat sekali dan tidak berubah | Lanjut di Syarat |
| Syarat | Keputusan, naskah yang tampil, dan PDF-nya tersimpan dalam satu transaksi. Bila penyimpanannya gagal, persetujuannya tidak dihitung | Lanjut di Bukti |
| Bukti | PDF disimpan peserta, lalu WhatsApp dibuka | Tetap **Menunggu konfirmasi** |
| Lisensi | Tanda tangan, peserta, bukti, cakupan, dan waktunya cocok, dan lisensinya tersimpan di Keychain | Diperiksa ulang sebelum apa pun terbuka |

Membuka WhatsApp tidak pernah dianggap terkirim. Satu-satunya tanda bukti diterima adalah lisensi yang memuat sidik jari PDF yang sama, karena lisensi itu hanya bisa dibuat dari PDF yang sampai ke pemilik produk.

## Bukti persetujuan

Bukti berisi ID bukti (`CSM-` dan delapan karakter), nama, organisasi dan kapasitas bila ada, waktu dalam WIB, versi serta tanggal berlaku kedua naskah, keputusannya, dan naskah syarat yang disetujui. Tidak ada kunci API, kode lisensi, tugas, dokumen, atau isi layar.

- Rekaman, naskah, dan PDF disimpan bersama di `pilot.db`, terenkripsi, dan trigger database menolak perubahan maupun penghapusannya.
- Ekspor ulang mengambil PDF yang sama byte demi byte, juga setelah aplikasi memuat naskah versi baru.
- Persetujuan tindakan agen tercatat terpisah di audit ruang kerja. Menyetujui syarat tidak menyetujui tindakan apa pun.

## Lisensi

Teks berawalan `COSMUS1`, bertanda tangan Ed25519. Aplikasi hanya memuat kunci publik penerbitnya. Isinya: ID lisensi, ID peserta, ID dan sidik jari bukti, cakupan `pilot.macos`, waktu mulai dan berakhir, waktu terbit, ID instalasi bila dibatasi per perangkat, dan sidik jari nilai referensi pemilik produk. Nilai referensinya sendiri tidak masuk ke lisensi, aplikasi, atau installer.

Kodenya hanya ada di Keychain. Database, log, PDF, dan cadangan hanya memuat ID dan statusnya.

| Kejadian | Yang dilakukan aplikasi |
| --- | --- |
| Dibuka | Lisensi diperiksa sebelum halaman pertama digambar |
| Setiap perintah, setiap putaran pekerja dan penjadwal | Diperiksa di `Sessions::authorize` |
| Setiap detik selama aplikasi hidup, dan setelah Mac bangun | Diperiksa. Setelah Mac tidur, aplikasi juga terkunci |
| Masa aktif habis | Akses dicabut, antrean dan run dihentikan ke keadaan yang tercatat, kode dihapus dari Keychain, lalu Keychain dibaca lagi untuk memastikannya kosong |
| Habis saat aplikasi tertutup | Langkah yang sama saat dibuka berikutnya, sebelum fitur mana pun terbuka |
| Penghapusan terputus | Diulang sampai Keychain terbukti kosong. Akses tetap tertutup |
| Jam Mac mundur | Akses ditahan tanpa menghapus lisensi, dan pulih setelah jamnya benar |
| Lisensi lama dimasukkan lagi, atau data lama dipulihkan | Ditolak. ID yang pernah berakhir di perangkat ini tidak bisa aktif lagi |

Data kerja tidak ikut terhapus. Layar **Masa uji coba berakhir** menawarkan bukti PDF, ekspor data kerja, penghapusan data kerja, kontak dukungan, dan lisensi baru.

Batasnya: lisensi diperiksa di perangkat, tanpa server. Pemilik produk tidak bisa mencabutnya dari jauh sebelum masa aktifnya habis. Orang yang mengganti binary-nya, atau menghapus seluruh data aplikasi beserta entri Keychain dan memundurkan jam, juga bisa melewatinya.

## Cakupan

| Bagian | Uji coba | Alasannya |
| --- | --- | --- |
| Kantor, agen, peran, tugas, pengetahuan, hasil, riwayat, pemakaian, cadangan | Aktif | Lulus tes, dan alurnya diuji di macOS |
| Aturan Kotak masuk dari ruang kerja sendiri: menandai, membuat draf tugas | Aktif | Hanya membaca data lokal, dan drafnya menunggu orang |
| Jadwal, tenggat, dan prioritas tugas | Aktif | Hanya membuat dan mengerjakan tugas di perangkat ini, berhenti saat lisensinya habis, dan hasilnya menunggu tinjauan. Menjadwalkan workflow aplikasi ikut ditahan |
| Model lokal | Aktif | Diunduh dari Hugging Face, diperiksa hash-nya, dan dijalankan sungguhan di sandbox |
| Membaca dan mengendalikan aplikasi lain, termasuk lewat layar | **Ditahan** | Klik dan ketikan ke aplikasi di proses lain belum pernah dibuktikan |
| Kalender dan Pengingat | **Ditahan** | Belum diuji terhadap izin dan data yang asli |
| Bot Telegram | **Ditahan** | Baru diuji terhadap Bot API tiruan |
| Model AI cloud | **Ditahan** | Baru diuji terhadap provider palsu |
| Connectors ke layanan lain | **Ditahan** | Baru diuji terhadap server MCP tiruan |
| Agen coding yang meminta sesi | **Ditahan** | Bertindak di aplikasi lain, dan baru diuji dengan agen tiruan. Programnya ikut di paket, tetapi tidak ada pintu yang bisa dibukanya |
| Bicara dan bacakan | **Ditahan** | Baru diuji dengan mikrofon tiruan. Paketnya juga tidak memuat keterangan izin Mikrofon, jadi macOS tidak akan pernah memintanya |

Yang ditahan tertutup di tiga tempat: tidak tampil di layar, ditolak inti aplikasi dengan `PART_HELD`, dan jalur keluarnya tidak punya adapter atau tidak mengambil pekerjaan. Mencabut dan memutuskan selalu boleh.

Cloud, Telegram, dan Kalender bisa dibuka pemilik produk lewat `PILOT_OPEN_PARTS` saat build, setelah pengujiannya terhadap layanan asli tercatat di [matriks platform](10-platform-matrix.md). Mengendalikan aplikasi lain, connectors, agen coding, dan suara tidak bisa dibuka lewat konfigurasi.

Tanpa pengawasan, aplikasi hanya membaca data lokal yang diizinkan, menyusun draf, dan membuat usulan.

## Konfigurasi

Nilainya privat. Saat pengembangan dibaca dari `.env.pilot`, yang tidak pernah dicatat git. Build rilis menanamnya saat dikompilasi dan mengabaikan lingkungan peserta. Contohnya ada di `.env.pilot.example`.

| Variabel | Dipakai untuk |
| --- | --- |
| `PILOT_OWNER_NAME`, `PILOT_OWNER_WHATSAPP` | Penerima bukti. Nomornya format internasional, misalnya `+62…`, dan keduanya tampil sebelum peserta mengirim |
| `PILOT_LICENSE_PUBLIC_KEY` | Kunci publik penerbit. Tanpa ini tidak ada lisensi yang diterima |
| `PILOT_ORGANIZER_NAME`, `_FORM`, `_ADDRESS` | Penyelenggara di naskah legal |
| `PILOT_SUPPORT_CONTACT`, `PILOT_PRIVACY_CONTACT` | Kontak di naskah dan di aplikasi. Kontak dukungan harus memuat nomor telepon |
| `PILOT_TRIAL_DAYS`, `PILOT_FEE`, `PILOT_DISPUTE_VENUE`, `PILOT_EVIDENCE_RETENTION` | Isi naskah legal |
| `PILOT_OPEN_PARTS` | Bagian yang dibuka dari daftar ditahan: `cloud`, `telegram`, `kalender` |
| `PILOT_LICENSE_REFERENCE` | Hanya untuk penerbit di komputer pemilik produk. Tidak dipakai saat build |

Bila ada nilai naskah yang kosong, aplikasi menyebutkannya di layar pertama dan tidak membiarkan peserta menyetujui naskah yang belum lengkap.

## Paket

`scripts/rilis-macos.sh uji-coba` merakit kandidat internal, `--contoh` merakit yang memakai isian contoh dengan kunci penerbit sekali pakai, `--tanpa-notarisasi` merakit paket untuk peserta dengan tanda tangan ad-hoc, dan `--distribusi` merakit paket dengan Developer ID dan notarisasi. Dua yang terakhir berhenti bila konfigurasinya belum lengkap, kontak dukungannya tidak memuat nomor telepon, atau versi naskahnya masih di bawah 1.0.

Pemilik produk memilih `--tanpa-notarisasi` untuk uji coba ini. Akibatnya macOS menahan paketnya saat pertama dibuka, dan peserta memastikan keasliannya sendiri dengan SHA-256 yang dikirim lewat kanal lain.

Migrasi database harus sudah final sebelum paket pertama dibagikan, karena nomor versinya mengikuti urutan migrasi.
