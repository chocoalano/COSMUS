# 05 · Design system

## Arah visual

Gunakan revisi kedua prototipe `konsep-uiux-workspace-gpui.html` sebagai acuan interaksi. Antarmuka desktop memakai panel gelap, tipografi rapat yang terbaca, dan aksen mint. Denah kantor pixel-art bernuansa hangat menjadi pusat perhatian. Planner biru, Coder hijau, QA kuning, Ruang Rapat ungu, dan Coffee Corner jingga tetap mudah dikenali dari label serta perabotnya.

Semua karakter merupakan agen yang dapat dipilih. Pada tampilan pertama, pengguna langsung melihat agen, status, aksi berikutnya, dan pemakaian token kerja. Desain memprioritaskan pekerjaan yang dapat dilakukan dan data yang perlu ditinjau.

## Token visual

| Token | Nilai | Pemakaian |
| --- | --- | --- |
| `color.canvas` | `#14191F` | Latar utama. |
| `color.rail` | `#11161B` | Navigasi samping. |
| `color.surface` | `#1C232A` | Kartu dan panel. |
| `color.raised` | `#222C34` | Input, menu, dan kartu terpilih. |
| `color.inset` | `#171D23` | Bidang yang ditanam pada panel. |
| `color.stroke` | `#303B46` | Pembatas halus. |
| `color.text` | `#EEF3F5` | Teks utama. |
| `color.text_muted` | `#A6B3BF` | Keterangan dan metadata. |
| `color.action` | `#A1EFC8` | Aksi utama, fokus, hasil berhasil. |
| `color.on_action` | `#11291F` | Teks di atas tombol mint. |
| `color.attention` | `#F2CA8B` | Menunggu tinjauan, izin, dan peringatan. |
| `color.info` | `#B5C7FE` | Informasi, rute cloud, dan state proses. |
| `color.danger` | `#FFACAB` | Efek tak pasti, pembatalan, dan penghentian. |
| `color.focus` | `#83E6B5` | Cincin fokus 2 dp dengan jarak 3 dp. |

Gunakan skala spacing 4, 8, 12, 16, 24, dan 32 dp. Radius tombol 7 dp, panel 12 dp, modal 13 dp. Gunakan elevasi lebih kuat pada modal approval. Surface dengan notifikasi butuh batas dan teks yang eksplisit.

Tipografi memakai font sistem dari masing-masing platform. Gunakan ukuran 34–42 dp pada judul layar, 18–22 dp pada panel utama, 14–15 dp untuk isi, dan 12–13 dp untuk metadata. Angka token, durasi, dan ID pendek memakai monospace dan angka tabular. Hindari pengunduhan font saat startup.

## Tata letak jendela

| Lebar jendela | Denah dan aksi |
| --- | --- |
| ≥ 1180 dp | Rail 72 dp, area denah proporsional 16:9, inspector sekitar 300 dp, aktivitas terbaru di bawahnya. Header menampilkan workspace, pilihan model dan token tugas. |
| 900–1179 dp | Rail ikon dengan tooltip. Kecilkan inspector dan prioritaskan denah. Kontrol daftar dan jeda selalu tersedia. |
| 720–899 dp | Tumpuk denah di atas inspector atau gunakan mode daftar. Buka approval dan ledger sebagai sheet sesuai ukuran jendela. |

Navigasi utama mencakup Kantor Virtual, Ruang Kerja, Agen, Pengetahuan, Model AI, dan Pengaturan. Tambahkan pintasan **Inbox** dan **Persetujuan** di header dengan jumlah item yang memerlukan tindakan, serta **Workflow** pada Ruang Kerja. Integrasi Telegram dikelola dari Pengaturan dan dapat dibuka melalui command palette.

## Komponen dan keadaan

| Komponen | Data yang ditampilkan | Aksi dan keadaan |
| --- | --- | --- |
| Denah kantor | Ruang, pintu, sprite, highlight agen aktif, dan bubble singkat | Klik atau fokus agen untuk membuka inspector. Agen bergerak otomatis. Jeda dan mode daftar dapat diakses dari toolbar. |
| Daftar agen | Nama, peran, ruang, aktivitas, dan status tugas | Setara dengan denah. Pilihan mengikuti fokus dan sinkron saat mode berubah. |
| Inspector agen | Nama, peran, aktivitas lokal atau kerja, tugas, Lvl/XP bila diaktifkan | Aksi utama sesuai state, seperti Jalankan tugas, Tinjau hasil, atau Lihat persetujuan. |
| Panel tugas | Model/rute, dependensi, versi hasil, sumber, dan error yang dapat ditindaklanjuti | Start, batal, revisi, persetujuan, dan akses ledger per run. Saat antre/run aktif, tampilkan status yang sesuai. |
| Penghitung dan ledger | Total input/output, jumlah panggilan belum diketahui, provider, task, call ID | Pilih tugas atau rentang waktu. Tampilkan `0 token` bagi aturan lokal, `Belum dilaporkan` saat receipt belum ada, dan label Simulasi untuk fixture. |
| Kartu model GGUF | Nama, varian quantisasi, revision, ukuran, license metadata, konteks, dan status kecocokan | Diagnostik menjelaskan faktor pembatas. Aksi impor, unduh, jeda, lanjut, pilih, dan uji load mengikuti status. |
| Koneksi cloud | Provider, model ID, region jika berlaku, status credential, dan kondisi egress | Hubungkan melalui dialog aman. Tampilkan cuplikan konteks dan tujuan saat pekerjaan akan dikirim. |
| Builder workflow | Aplikasi, urutan aksi, parameter, kondisi, dan risiko | Preview tanpa efek. Aktivasi versi dan run memperlihatkan perbedaan sebelum pengguna menyetujui. |
| Sheet persetujuan perangkat | Agen, sumber permintaan, aplikasi/jendela, aksi, parameter yang ditampilkan, ringkasan efek, masa berlaku | **Setujui**, **Tolak**, dan **Lihat rencana**. Aksi yang memerlukan desktop diberi label **Konfirmasi di perangkat**. Bila target berganti, tunjukkan perubahan dan minta keputusan baru. |
| Inbox notifikasi | Aplikasi sumber, ikon, waktu, kategori, alasan rule, dan status tangkapan | Buka draf, simpan sebagai tugas, abaikan, atau tinjau usulan. Jelaskan **Izin diperlukan** dan **Sumber belum didukung**. |
| Integrasi Telegram | Bot yang dipasangkan, workspace, chat privat, ruang lingkup, waktu update terakhir, status relay | Pasangkan dengan kode singkat, tinjau identitas dari desktop, kirim pesan uji, jeda laporan, dan cabut pairing. |
| Kontrol stop otomasi | Status otomasi perangkat, run aktif, dan langkah yang membutuhkan verifikasi | Tombol **Hentikan otomasi** selalu terlihat saat workflow perangkat aktif. Aksi yang belum pasti masuk **Perlu verifikasi** dengan instruksi memeriksa efek. |

## Denah dan gerak

- Pisahkan gambar denah, navgraph, sprite atlas, dan overlay antarmuka. Desain file denah tanpa karakter agar semua sprite bisa bergerak. Petakan anchor kaki, hitbox, waypoint, pintu, zona berhenti, furnitur yang menghalangi, dan layer occlusion.
- Gunakan kamera tetap 2D. Pakai interpolasi posisi antar-tick, dua sampai empat pose berjalan per arah, urutan gambar berdasarkan posisi Y, dan sprite yang dapat dipakai ulang antar agen. Hit target minimum rancangan 40×40 dp, dengan daftar sebagai alternatif.
- Bubble muncul untuk agen terpilih, agen yang sedang mengerjakan sesuatu, atau sebagian aktivitas ambient. Batasi banyaknya bubble terbuka agar denah bersih. Bubble memakai teks singkat seperti **Ke Ruang Rapat**, **Menulis naskah**, dan **Menunggu tinjauan**.
- Gunakan micro-interaction 120–180 ms pada navigasi, serta perayaan XP singkat setelah persetujuan. Kurangi animasi dengan memendekkan atau menghapus transisi posisi serta popover. Respect pengaturan OS dan aplikasi.
- Target awal denah WebP maksimal 350 KiB dan atlas terkompresi maksimal 600 KiB per kantor. Simpan resolusi asli dan lisensi aset di manifest. Optimasi aset tidak boleh menggeser koordinat navgraph. Muat grafis tambahan saat dibutuhkan.

## Status, aksesibilitas, dan urutan fokus

Gunakan label teks dan ikon untuk **Aktivitas kantor · 0 token**, **Pekerjaan lokal · 0 token**, **Panggilan model**, **Menunggu persetujuan**, dan **Perlu verifikasi**. Label pengguna membedakan jenis aktivitas dan biaya yang diketahui. Gunakan status area yang dapat dibaca teknologi bantu untuk perubahan tugas dan keputusan, dengan pembaruan ambient yang dikelompokkan.

- `Ctrl+K` atau `Cmd+K` membuka command palette. Tab memindahkan fokus ke tombol agen dan panel aksi. Panah menavigasi daftar atau grid. Enter mengaktifkan pilihan. Escape menutup sheet dan mengembalikan fokus ke pemicu.
- Modal mempertahankan fokus dan membaca judul, risiko, aplikasi, serta izin sebelum tombol persetujuan. Kontrol penghentian dapat dicapai dari toolbar dengan keyboard dan tetap terlihat selama pekerjaan perangkat berjalan.
- Target desain 4,5:1 untuk teks ukuran normal dan 3:1 untuk teks besar. Uji kontras label di atas setiap kondisi denah dan semua status pada panel. Uji skala tampilan 125%/150%, pengurangan animasi, dan pembesaran teks. [W3C memahami kontras minimum](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum)
