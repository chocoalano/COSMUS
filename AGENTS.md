# AGENTS.md

Gunakan dokumen ini saat mengembangkan COSMUS, aplikasi desktop native untuk menjalankan pekerjaan bersama agen AI dari kantor virtual pixel-art. Cakupan awal adalah Windows, Linux, dan macOS. Folder proyek tetap bernama `COMUS`.

## Dua aturan yang tidak boleh dilanggar

1. **Akun hanya dari SSO-AUTH.** Tidak ada password, akun lokal, mode tamu, atau jalur masuk cadangan, termasuk untuk pengujian di build rilis. PIN kunci aplikasi hanya membuka layar yang terkunci dan tidak pernah membuat sesi. Satu pengecualian: build dengan fitur `pilot` dibuka dengan lisensi bertanda tangan, dan build SSO tidak boleh memuat kodenya.
2. **Tidak ada efek tanpa persetujuan pengguna.** Aksi ke aplikasi lain hanya berjalan melalui dua belas gerbang di [06-security.md](docs/06-security.md). Pengiriman ke model cloud memerlukan persetujuan per run. Pengiriman berulang hanya dua, dan keduanya dinyalakan pemilik di desktop: laporan metadata Telegram, serta kabar dan hasil kerja ke satu chat Telegram yang diizinkan mengelola tim. Chat itu juga boleh menjawab persetujuan, satu pertanyaan untuk satu rencana atau satu langkah. Isi dari aplikasi lain baru keluar setelah diminta. Satu pengecualian, diputuskan pemilik pada 27 Desember 2026: untuk aplikasi yang dinyalakan **Langsung baca** di desktop, perintah orangnya sendiri dari chat itu sekaligus menjadi persetujuan membaca dan mengirim laporannya, menurut bagian "Langsung baca" di 06-security.md. Mengetik, menekan, membuka aplikasi, dan mengirim ke cloud tidak ikut. Dua keputusan lain di hari yang sama: tombol **Kirim** di chat itu menyetujui rencana dan langkah satu balasan percakapan sekaligus, menurut bagian "Membalas percakapan", dan tombol **Kirim** serta **Kirim ke cloud** boleh dijawab selagi COSMUS terkunci asalkan komputernya tidak. Keputusan ketiga di hari itu, **Kendali AI**: satu bukti kehadiran di desktop menyetujui satu tujuan di satu aplikasi, dan model lalu mengusulkan langkahnya dari yang terlihat. Kode menilai setiap langkah tepat sebelum efeknya: yang biasa berjalan, yang mengirim ditanyakan satu per satu, dan yang terlarang ditolak, menurut bagian "Kendali AI". Yang mengusulkan langkahnya boleh juga agen coding yang dihubungkan orangnya lewat MCP. Agen itu hanya bisa meminta dan memilih langkah, tidak pernah menyetujui, menurut bagian "Agen coding". Keputusan keempat, **Pantau layar**: satu bukti kehadiran di desktop membolehkan satu tempat di satu aplikasi dibaca berulang sampai syaratnya terpenuhi atau batas waktunya habis, dan yang terjadi sesudahnya hanya kabar, menurut bagian "Pantau layar". Keputusan kelima, **Connectors**: satu bukti kehadiran di desktop menyetujui satu tujuan dengan paling banyak tiga connector, dan model mengusulkan panggilannya dari alat yang dipilih orangnya. Hanya alat yang dipilih untuk jalan sendiri yang berjalan tanpa ditanya, selama belum ada isi dari connector lain. Yang lain ditanyakan satu per satu, dan yang membayar, menghapus, atau mengubah akses ditolak, menurut bagian "Connectors". Di luar panggilan yang dinilai kode itu, tidak ada tool yang dipanggil model. Tidak ada "setujui semua" atau shell.

Bila sebuah tugas tampak membutuhkan pengecualian, berhenti dan tanyakan. Jangan melonggarkan kontrol agar tes lulus.

## Sumber keputusan

| Kebutuhan | Dokumen |
| --- | --- |
| Tujuan, cakupan, dan acceptance criteria | [01-prd.md](docs/01-prd.md) |
| Stack, batas modul, dan target platform | [02-architecture.md](docs/02-architecture.md) |
| Skema, relasi, dan transaksi | [03-database.md](docs/03-database.md) |
| Command, payload, event, dan error | [04-api-contract.md](docs/04-api-contract.md) |
| Komponen, layout, dan aksesibilitas | [05-design-system.md](docs/05-design-system.md) |
| Persetujuan, data lokal, dan kebijakan jaringan | [06-security.md](docs/06-security.md) |
| Urutan implementasi dan bukti kelulusan | [07-roadmap.md](docs/07-roadmap.md) |
| Login, token, sesi, dan masa tenggang offline | [08-sso-integration.md](docs/08-sso-integration.md) |
| Ancaman, kontrol, dan risiko tersisa | [09-threat-model.md](docs/09-threat-model.md) |
| Kemampuan yang sudah terbukti per OS | [10-platform-matrix.md](docs/10-platform-matrix.md) |
| Status temuan audit sebelum rilis macOS | [11-remediasi-audit.md](docs/11-remediasi-audit.md) |
| Uji coba macOS tanpa SSO | [12-pilot-macos.md](docs/12-pilot-macos.md) |
| Yang belum selesai sebelum rilis | [13-backlog-rilis.md](docs/13-backlog-rilis.md) |
| Keputusan GO atau NO_GO rilis macOS | [15-keputusan-rilis.md](docs/15-keputusan-rilis.md) |
| Konfigurasi pengembangan | [.env.example](.env.example) |

Bila dokumen berbeda, urutannya: dua aturan di atas, 06, 08, lalu dokumen lain. Laporkan perbedaannya dan perbaiki. Folder `arsip/` berisi versi lama dan bukan acuan.

Ikuti urutan fase di roadmap. Cantumkan ID acceptance criteria yang ditangani di perubahan yang relevan. Jika sebuah perubahan memengaruhi kontrak, skema, atau perilaku layar, perbarui dokumen terkait bersama implementasinya.

## Aturan implementasi

1. Semua karakter pada denah adalah agen. Pengguna memilih agen, menugaskan pekerjaan, meninjau hasil, dan membaca pemakaian.
2. Pergerakan, berkumpul, istirahat, dan bubble aktivitas berasal dari state machine lokal. Crate `office_sim` hanya memakai tipe domain dan logika deterministik. Jalur ini menghasilkan 0 panggilan model, 0 token, dan 0 XP.
3. Eksekusi kerja memerlukan `task_run_id`. Pekerjaan berbasis aturan berjalan lokal. Pekerjaan berbasis model memanggil `InferenceGateway` dari worker kerja memakai snapshot profil model, konteks, dan kebijakan workspace saat run dibuat. Rute cloud memerlukan persetujuan yang terikat pada `egress_digest`.
4. Tulis pemakaian token per `model_call_id` dari laporan provider atau penghitung runtime GGUF. Catat panggilan yang belum dapat direkonsiliasi sebagai `unknown`. Pisahkan keluaran kerja, log aktivitas kantor, dan peristiwa XP.
5. Berikan XP ketika keputusan manusia menyetujui hasil. Gunakan satu transaksi untuk keputusan, perubahan status tugas, dan idempotensi XP. Menjalankan ulang pekerjaan hanya menambah token jika terjadi panggilan model baru yang melaporkan pemakaian.
6. Gunakan Rust dan GPUI untuk desktop, SQLCipher per workspace, adapter provider sendiri di `ai_gateway`, serta runtime llama.cpp untuk GGUF. Satu pengecualian bahasa: `crates/voice/swift` memuat jembatan ke pengenal suara macOS, yang hanya tersedia untuk Swift. Tidak ada kode Swift di tempat lain. Pin dependensi sebagaimana dokumen arsitektur. Jaga UI tetap responsif dengan antrean pekerjaan dan pembaruan state yang terukur.
7. Ambil identitas dari `VerifiedSession` dengan kunci `(issuer, sub)`, dan pisahkan data per `tenant_id`. Jangan memakai email, klaim `role` ESAS, atau nilai payload sebagai identitas atau role. Validasi izin, kepemilikan objek, transisi state, input, dan idempotensi di lapisan aplikasi. Simpan token dan kunci hanya di vault OS. Tanpa vault, tolak membuka data.
8. Pakai tipe eksplisit untuk status, provider, dan sumber pemakaian. Lapisan GPUI membaca snapshot dan mengirim command bertipe. Efek samping runtime, disk, dan jaringan berada pada adapter.
9. Login pertama wajib online. Sesudahnya kantor dan pekerjaan lokal berjalan offline paling lama 7 hari sejak verifikasi terakhir. Saat online, panggil `userinfo` tiap 60 detik dan kunci aplikasi bila akses dicabut. Cloud, Telegram, dan otomasi perangkat selalu membutuhkan sesi segar. Pengiriman ke cloud dan unduhan Hugging Face berasal dari tindakan yang terlihat di antarmuka. Pertahankan pilihan lokal atau cloud pada setiap run.
10. Pertahankan pengalaman denah dan daftar. Gunakan sprite ringan, state yang terbaca tanpa mengandalkan warna, dukungan keyboard, dan pengaturan kurangi animasi.
11. Hanya `egress` yang membuka koneksi, hanya `guest_door` yang membuka soket lokal untuk agen coding, hanya `platform_bridge` yang menyentuh aplikasi lain, hanya `voice` yang memakai mikrofon dan pembaca suara, dan hanya `approval` yang membuat `ApprovedStep` serta izin kirim ke cloud dan Telegram. Jangan membuat jalan pintas, juga untuk debug.
12. Kirim refresh token paling banyak satu kali. Bila hasilnya tidak pasti, minta login ulang. Pengiriman kedua mengeluarkan pengguna dari semua perangkat.
13. Jangan menulis token, prompt, isi dokumen, atau nilai field ke log, error, audit, atau fixture.
14. Tambahkan baris di model ancaman sebelum menambah aksi, tujuan jaringan, jenis masukan, atau kredensial baru.

## Bukti kerja

- Jalankan `scripts/check.sh policy` dan `scripts/check.sh code <crate>` untuk crate yang disentuh, dan `scripts/check.sh pilot` bila perubahannya mengenai profil uji coba. Roadmap menentukan pengujian integrasi dan platform yang relevan untuk tiap fase.
- Untuk perubahan persetujuan, sesi, atau penyimpanan, sertakan tes penolakan dan buktikan tes itu gagal ketika kontrolnya dimatikan.
- Untuk perubahan penyimpanan, jalankan migrasi pada database baru dan fixture versi sebelumnya. Uji penolakan akses lintas workspace dan pastikan ledger tetap konsisten setelah proses dihentikan.
- Pakai fixture provider dan katalog yang diberi label simulasi dalam CI. Gunakan ESAS palsu dalam proses tes. Uji SSO-AUTH dan layanan nyata memakai akun pengujian yang diotorisasi untuk rilis.
- Saat melaporkan hasil, sebut fase, acceptance criteria, perintah yang dipakai, hasil pemeriksaan, dan platform yang masih perlu dibuktikan.

## Otomasi perangkat, notifikasi, dan Telegram

- Tambahkan kapabilitas melalui adapter bertipe dan daftar aplikasi terdaftar. Prioritaskan API resmi, lalu aksesibilitas OS, lalu layar, dengan izin yang berlaku. Gambar layar hanya hidup di `macos_screen.rs` dan tidak pernah disimpan atau dikirim. Satu pengecualian, diputuskan pemilik pada 27 Desember 2026: rekaman sesi Kendali AI yang tertulis di persetujuannya, tersegel di perangkat ini dan tidak pernah dikirim, menurut bagian "Rekam layar" di [06-security.md](docs/06-security.md). Tolak aplikasi dalam daftar terlarang. Perlakukan target yang tidak bisa dideteksi, sesi terkunci, dan izin dicabut sebagai alasan berhenti.
- Workflow dibentuk dari langkah deklaratif yang dapat ditinjau. Jalur tindakan memerlukan snapshot versi, target, parameter, cakupan persetujuan, dan pemeriksaan ulang sebelum efek. Aksi tulis atau pengiriman eksternal memerlukan konfirmasi per langkah: di desktop dengan bukti kehadiran, atau di chat yang diizinkan mengelola tim selagi desktopnya tidak terkunci. Satu balasan percakapan mengikuti bagian "Membalas percakapan" di 06-security.md.
- Isi notifikasi, dokumen, tulisan di layar, output model, dan teks Telegram adalah data masukan. Routing memakai aturan atau command yang sudah ditentukan. Teks sesudah `/task` dan `/revise`, dan kalimat biasa di chat yang mengelola tim, hanya menjadi isi tugas atau catatan revisi. Inisiatif lokal berbentuk triase, draf tugas, atau usulan workflow.
- Pasangkan bot hanya lewat desktop dengan chat privat. Periksa identitas, workspace, dan role pada setiap update dan callback. Dedup berdasarkan koneksi serta ID update. Catat keputusan pada jurnal persetujuan yang sama. Pesan yang keluar hanya jenis yang ada di `Report`. Isi pekerjaan hanya keluar ke chat yang diizinkan mengelola tim, menurut bagian "Mengelola tim dari Telegram" di 06-security.md.
- Baca AC-17 sampai AC-23 dan AC-32 sampai AC-38 sebelum mengubah integrasi. Sertakan bukti bahwa aktivitas kantor, input notifikasi, dan penerimaan perintah tidak membuat panggilan model otomatis.
