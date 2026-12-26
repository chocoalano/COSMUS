# 13 · Backlog rilis uji coba macOS

Yang belum selesai pada 26 Desember 2026. Temuan audit dicatat di [11-remediasi-audit.md](11-remediasi-audit.md), dan dokumen ini hanya menyebut dampaknya untuk uji coba.

- **Menahan**: tidak ada paket yang dibagikan kepada peserta sebelum selesai.
- **Ditahan di aplikasi**: fiturnya tertutup, jadi tidak menahan uji coba.
- **Setelah mulai**: boleh dikerjakan selama uji coba.

## Menahan

| ID | Yang belum ada | Pemilik | Selesai bila |
| --- | --- | --- | --- |
| R1 | Sertifikat Developer ID Application dan akses notarisasi. Mac ini hanya punya sertifikat Apple Development | Pemilik akun Apple Developer | `scripts/rilis-macos.sh uji-coba --distribusi` lulus, termasuk `spctl` |
| R2 | Isi `.env.pilot`: nama badan usaha, nomor WhatsApp, durasi, biaya, kontak, domisili sengketa, masa simpan | Pemilik produk | Skripnya tidak menyebut nilai yang kosong |
| R3 | Tinjauan penasihat hukum Indonesia atas naskah versi 0.9 | Pemilik produk | Tinjauannya tertulis dan versinya dinaikkan ke 1.0 |
| R4 | PDF yang benar-benar diterima di nomor uji yang diotorisasi | Pemilik produk | Tangkapan layar chat, dan sidik jari PDF yang diterima sama dengan yang dikirim |
| R5 | Uji pemasangan di Mac kedua yang bersih: dari unduhan, dibuka dari Dock, sampai lisensi berakhir | Pemilik produk dan penguji | Daftar periksa di bawah terisi |
| R6 | Dialog Touch ID atau kata sandi macOS yang disetujui orang | Pemilik Mac | Buka kunci berhasil pada paket rilis |
| R7 | Peran insiden dan orang yang memantau laporan setiap hari | Pemilik produk | Nama dan penggantinya terisi di [prosedur insiden](legal/prosedur-insiden.md) |
| R8 | Kepastian kewajiban pendaftaran PSE | Penasihat hukum | Jawaban tertulis, dan pendaftarannya bila wajib |
| R9 | Urutan migrasi database yang final | Pengembang | Sesi audit selesai menambah migrasi, dan `skema.rs` lulus |

## Ditahan di aplikasi

| ID | Bagian | Dibuka bila |
| --- | --- | --- |
| R20 | Mengendalikan aplikasi lain, lewat aksesibilitas dan layar | Klik, ketikan, dan OCR terbukti pada aplikasi uji di proses terpisah (E1), temuan A2 dan A3 lulus di jendela asli, dan kodenya diubah |
| R21 | Kalender dan Pengingat | Izin dan pembacaannya terbukti di paket bertanda tangan |
| R22 | Bot Telegram | Alurnya terbukti dengan bot asli milik pemilik produk |
| R23 | Model AI cloud | Satu pengiriman terbukti untuk setiap provider yang dibuka |

## Setelah mulai

| ID | Yang belum ada | Dampaknya |
| --- | --- | --- |
| R40 | Pencabutan lisensi dari jauh | Akses satu peserta tidak bisa ditutup sebelum masa aktifnya habis. Pakai masa aktif yang pendek |
| R41 | Penghapusan baris dan enkripsi untuk catatan penerbit | Catatannya teks biasa di Mac pemilik produk. Pakai FileVault dan hapus dengan penyunting teks |
| R42 | Pengiriman bukti lewat WhatsApp Business Platform | Peserta melampirkan PDF sendiri |
| R43 | Pembaruan otomatis | Versi baru dipasang peserta dari paket baru |
| R44 | Kebijakan retensi, analisis kepentingan yang sah, dan DPIA sebagai dokumen tersendiri | Diperlukan sebelum uji coba diperluas. Minta pendapat penasihat hukum apakah juga menahan yang ini |
| R45 | Uji penetrasi oleh orang lain | Risiko yang belum diketahui |
| R46 | Paket Windows dan Linux | Skrip dan alur CI-nya ada, tetapi belum pernah dijalankan karena repositorinya belum ada di GitHub. Belum pernah dibuka di perangkat sungguhan, dan runtime model lokalnya belum ada |
| R47 | Pengujian dengan pembaca layar oleh penggunanya | Pohon aksesibilitasnya dites, pengalamannya belum |

## Daftar periksa Mac bersih

Isi dengan tanggal, nama penguji, versi paket, dan hasilnya.

- [ ] Unduh, cocokkan SHA-256, pasang, dan buka dari Dock tanpa peringatan macOS.
- [ ] Isi identitas, setujui syarat, simpan PDF, lalu baca PDF-nya.
- [ ] Kirim PDF ke nomor uji, dan terbitkan lisensi satu hari dari PDF yang diterima.
- [ ] Impor lisensi, masuk ke Kantor, tutup, lalu buka lagi dengan Touch ID.
- [ ] Unduh satu model, jalankan satu tugas tanpa internet, dan setujui hasilnya.
- [ ] Tambah agen dengan peran baru, lalu keluarkan agen yang punya riwayat.
- [ ] Ekspor cadangan, hapus data kerja, lalu pulihkan cadangannya.
- [ ] Tidurkan Mac melewati waktu berakhir. Setelah bangun, layar **Masa uji coba berakhir** tampil.
- [ ] Ulangi dengan aplikasi tertutup saat waktunya berakhir.
- [ ] Buka Akses Rantai Kunci, dan pastikan entri `pilot/lisensi` milik `COSMUS Pilot` sudah tidak ada.
- [ ] Masukkan lagi lisensi lama. Aplikasi menolaknya.
- [ ] Ekspor data kerja dan bukti dari layar berakhir, lalu aktifkan lisensi baru.
