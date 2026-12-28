# 16 · Panduan mulai, tur menu, dan halaman Model AI

Pemilik menilai pada 28 Desember 2026 bahwa halaman Model AI tidak informatif, dan meminta dua hal lagi: tur yang jelas, dan persiapan yang wajib diselesaikan sebelum COSMUS dipakai bekerja.

## Keputusan pemilik

| Hal | Keputusan | Yang tidak dipilih |
| --- | --- | --- |
| Langkah wajib | Model AI, satu aplikasi yang boleh dibaca, izin Aksesibilitas, dan izin Perekaman Layar | Hanya model, atau semuanya termasuk Telegram dan cadangan |
| Selama belum selesai | Hanya panduannya yang terbuka | Menu tetap terbuka dengan pengingat |

## Yang dibangun

1. **Halaman Model AI.** Dibuka dengan keadaannya dan satu langkah berikutnya, lalu pilihan **Cloud** atau **Di Mac ini**. Model cloud pindah ke sini dari Pengaturan, sehingga semua tentang model ada di satu halaman.
2. **Panduan mulai.** Satu langkah setiap kali, dengan sebab, cara, dan satu tombol utama.
3. **Tur menu.** Satu kartu untuk tiap halaman, sesudah persiapan selesai.

## Batasnya

- Panduan tidak punya wewenang. Aplikasi tetap diizinkan dengan bukti kehadiran, izin macOS tetap diberikan di Pengaturan Sistem, dan izin cloud tetap diminta sendiri. Langkah aplikasi hanya mengizinkan membaca.
- Catatan bahwa panduan selesai hanya menentukan halaman yang ditampilkan. Mengubahnya di berkas data tidak membuka izin apa pun, karena tiap tindakan tetap melewati gerbangnya.
- Catatannya milik perangkat, di tabel `device_guide` pada registry. Perangkat yang langkah wajibnya sudah lengkap langsung dicatat selesai dan tidak melihat panduannya, hanya turnya.
- Pekerjaan lama tidak disandera. Ruang kerja yang sudah berisi tugas atau workflow bisa dibuka lewat **Buka pekerjaan yang sudah ada**, dan panduannya kembali saat COSMUS dibuka lagi.
- Di profil tanpa model cloud, perangkat yang tidak muat model apa pun mendapat **Lanjut tanpa model**. Tanpa itu orangnya tertahan di langkah yang tidak bisa diselesaikan.
- Sesudah panduan selesai, izin yang dicabut di macOS tidak memunculkannya lagi. Kartu **Siapkan tim Anda** di Kantor yang mengatakannya.

| Profil atau platform | Langkah wajib |
| --- | --- |
| macOS dengan SSO | Keempatnya |
| Uji coba macOS | Model AI |
| Windows dan Linux | Yang bisa diselesaikan di sana. Tanpa pembaca layar, langkah aplikasi dan izinnya tidak diminta |
| Peran lain | Hanya langkah yang menjadi wewenangnya. Bila tidak ada, panduannya tidak muncul |

## Yang belum diuji

Izin macOS yang sebenarnya diberikan orangnya di Pengaturan Sistem. Tes memakai desktop tiruan untuk langkah ketiga dan keempat.
