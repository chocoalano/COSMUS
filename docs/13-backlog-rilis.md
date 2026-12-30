# 13 · Backlog rilis uji coba macOS

Yang belum selesai pada 26 Desember 2026. Temuan audit dicatat di [11-remediasi-audit.md](11-remediasi-audit.md), dan dokumen ini hanya menyebut dampaknya untuk uji coba.

- **Menahan**: tidak ada paket yang dibagikan kepada peserta sebelum selesai.
- **Ditahan di aplikasi**: fiturnya tertutup, jadi tidak menahan uji coba.
- **Setelah mulai**: boleh dikerjakan selama uji coba.

## Menahan

| ID | Yang belum ada | Pemilik | Selesai bila |
| --- | --- | --- | --- |
| R2 | Isi `.env.pilot`: nama, alamat, nomor WhatsApp, kontak, kota pengadilan, dan kunci publik penerbit | Pemilik produk | `scripts/rilis-macos.sh uji-coba --tanpa-notarisasi` selesai |
| R4 | PDF yang benar-benar diterima di nomor pemilik produk | Pemilik produk | Sidik jari PDF yang diterima sama dengan yang dikirim |
| R5 | Uji pemasangan di Mac lain: dari unduhan, diizinkan manual, dibuka dari Dock, sampai lisensi berakhir | Pemilik produk | Daftar periksa di bawah terisi |
| R6 | Dialog Touch ID atau kata sandi macOS yang disetujui orang | Pemilik produk | Buka kunci berhasil pada paket yang akan dibagikan |
| R9 | Kode COMUS yang stabil dan urutan migrasi yang final | Pengembang | Sesi audit selesai, `scripts/check.sh pilot` lulus, dan paketnya dirakit dari kode itu |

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
| R1 | Developer ID dan notarisasi | Peserta harus mengizinkan paketnya sendiri. Diperlukan sebelum uji coba diperluas |
| R3 | Tinjauan penasihat hukum, termasuk pendaftaran PSE | Diperlukan sebelum ada peserta berbayar atau uji coba diperluas |
| R40 | Pencabutan lisensi dari jauh | Akses satu peserta tidak bisa ditutup sebelum masa aktifnya habis. Pakai masa aktif yang pendek |
| R41 | Penghapusan baris dan enkripsi untuk catatan penerbit | Catatannya teks biasa di Mac pemilik produk. Pakai FileVault dan hapus dengan penyunting teks |
| R42 | Pengiriman bukti lewat WhatsApp Business Platform | Peserta melampirkan PDF sendiri |
| R43 | Kunci rilis untuk pembaruan dari dalam aplikasi | Tanpa kunci itu, versi baru dipasang peserta dari paket baru. Membuatnya dijelaskan di [panduan pemilik produk](panduan/pemilik-produk.md#memperbarui-peserta). Build yang dirakit sebelum kuncinya ada tetap harus diganti lewat paket baru |
| R44 | Kebijakan retensi, analisis kepentingan yang sah, dan DPIA sebagai dokumen tersendiri | Diperlukan sebelum uji coba diperluas. Minta pendapat penasihat hukum apakah juga menahan yang ini |
| R45 | Uji penetrasi oleh orang lain | Risiko yang belum diketahui |
| R46 | Paket Windows dan Linux | Lint, tes, dan perakitan paketnya lulus di CI. Belum pernah diuji di perangkat sungguhan, dan paketnya tidak ditandatangani. Model lokal sudah ada di Windows sejak 30 Desember 2026, dan belum ada di Linux |
| R47 | Perbaikan `zbus` 5 untuk celah RUSTSEC-2026-0724, hanya di Linux | Program lain di sesi yang sama bisa memutus COSMUS dari D-Bus sampai dibuka lagi. Tidak ada data yang terbaca. Pemilik menerimanya pada 28 Desember 2026. Tinjau tiap kali GPUI atau `keyring` naik versi, lalu hapus pengecualiannya di `deny.toml` |
| R47 | Pengujian dengan pembaca layar oleh penggunanya | Pohon aksesibilitasnya dites, pengalamannya belum |

## Daftar periksa Mac bersih

Isi dengan tanggal, nama penguji, versi paket, dan hasilnya.

- [ ] Unduh, cocokkan SHA-256, pasang, izinkan lewat Privasi & Keamanan, lalu buka dari Dock. Bukaan kedua tidak menampilkan peringatan lagi.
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
