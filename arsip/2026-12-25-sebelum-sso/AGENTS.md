# AGENTS.md

Gunakan dokumen ini saat mengembangkan Agent Office, aplikasi desktop native untuk menjalankan pekerjaan bersama agen AI dari kantor virtual pixel-art. Cakupan awal adalah Windows, Linux, dan macOS.

## Sumber keputusan

| Kebutuhan | Dokumen |
| --- | --- |
| Tujuan, cakupan, dan acceptance criteria | [01-prd.md](docs/01-prd.md) |
| Stack, batas modul, dan target platform | [02-architecture.md](docs/02-architecture.md) |
| Skema, relasi, dan transaksi | [03-database.md](docs/03-database.md) |
| Command, payload, event, dan error | [04-api-contract.md](docs/04-api-contract.md) |
| Komponen, layout, dan aksesibilitas | [05-design-system.md](docs/05-design-system.md) |
| Akses, data lokal, dan kebijakan jaringan | [06-security.md](docs/06-security.md) |
| Urutan implementasi dan bukti kelulusan | [07-roadmap.md](docs/07-roadmap.md) |
| Konfigurasi lokal | [.env.example](.env.example) |

Ikuti urutan fase di roadmap. Cantumkan ID acceptance criteria yang ditangani di perubahan yang relevan. Jika sebuah perubahan memengaruhi kontrak, skema, atau perilaku layar, perbarui dokumen terkait bersama implementasinya.

## Aturan implementasi

1. Semua karakter pada denah adalah agen. Pengguna memilih agen, menugaskan pekerjaan, meninjau hasil, dan membaca pemakaian.
2. Pergerakan, berkumpul, istirahat, dan bubble aktivitas berasal dari state machine lokal. Crate `office_sim` hanya memakai tipe domain dan logika deterministik. Jalur ini menghasilkan 0 panggilan model, 0 token, dan 0 XP.
3. Eksekusi kerja memerlukan `task_run_id`. Pekerjaan berbasis aturan berjalan lokal. Pekerjaan berbasis model memanggil `InferenceGateway` dari worker kerja memakai snapshot profil model, konteks dan kebijakan workspace saat run dibuat.
4. Tulis pemakaian token per `model_call_id` dari laporan provider atau penghitung runtime GGUF. Catat panggilan yang belum dapat direkonsiliasi sebagai `unknown`. Pisahkan keluaran kerja, log aktivitas kantor, dan peristiwa XP.
5. Berikan XP ketika keputusan manusia menyetujui hasil. Gunakan satu transaksi untuk keputusan, perubahan status tugas, dan idempotensi XP. Menjalankan ulang pekerjaan hanya menambah token jika terjadi panggilan model baru yang melaporkan pemakaian.
6. Gunakan Rust dan GPUI untuk desktop, SQLite per workspace, subcrate LangChain Rust pada batas inferensi, serta runtime llama.cpp untuk GGUF. Pin dependensi sebagaimana dokumen arsitektur. Jaga UI tetap responsif dengan antrean pekerjaan dan pembaruan state yang terukur.
7. Derivasi identitas, role, dan workspace dari konteks yang telah diperiksa aplikasi. Validasi izin, kepemilikan objek, transisi state, input, dan idempotensi di lapisan aplikasi. Gunakan vault sistem operasi untuk kredensial.
8. Pakai tipe eksplisit untuk status, provider, dan sumber pemakaian. Lapisan GPUI membaca snapshot dan mengirim command bertipe. Efek samping runtime, disk, dan jaringan berada pada adapter.
9. Mulai aplikasi secara offline dengan katalog bawaan dan data lokal. Pengiriman ke cloud dan unduhan Hugging Face berasal dari tindakan yang terlihat di antarmuka. Pertahankan pilihan lokal atau cloud pada setiap run.
10. Pertahankan pengalaman denah dan daftar. Gunakan sprite ringan, state yang terbaca tanpa mengandalkan warna, dukungan keyboard, dan pengaturan kurangi animasi.

## Bukti kerja

- Jalankan pemeriksaan format, lint, dan pengujian crate yang disentuh setelah workspace Cargo dibentuk. Roadmap menentukan pengujian integrasi dan platform yang relevan untuk tiap fase.
- Untuk perubahan penyimpanan, jalankan migrasi pada database baru dan fixture versi sebelumnya. Uji penolakan akses lintas workspace dan pastikan ledger tetap konsisten setelah proses dihentikan.
- Pakai fixture provider dan katalog yang diberi label simulasi dalam CI. Uji layanan nyata memakai akun pengujian yang diotorisasi untuk rilis.
- Saat melaporkan hasil, sebut fase, acceptance criteria, perintah yang dipakai, hasil pemeriksaan, dan platform yang masih perlu dibuktikan.

## Otomasi perangkat, notifikasi, dan Telegram

- Tambahkan kapabilitas melalui adapter bertipe dan daftar aplikasi terdaftar. Prioritaskan API resmi, lalu aksesibilitas OS dengan izin yang berlaku. Perlakukan target yang tidak bisa dideteksi, sesi terkunci, dan izin dicabut sebagai alasan berhenti.
- Workflow dibentuk dari langkah deklaratif yang dapat ditinjau. Jalur tindakan memerlukan snapshot versi, target, parameter, cakupan persetujuan, dan pemeriksaan ulang sebelum efek. Lakukan konfirmasi lokal untuk aksi tulis atau pengiriman eksternal.
- Isi notifikasi, dokumen, output model, dan teks Telegram adalah data masukan. Routing memakai aturan atau command yang sudah ditentukan. Inisiatif lokal berbentuk triase, draf tugas, atau usulan workflow.
- Pasangkan bot hanya lewat desktop dengan chat privat. Periksa identitas, workspace, dan role pada setiap update dan callback. Dedup berdasarkan koneksi serta ID update. Catat keputusan pada jurnal persetujuan yang sama.
- Baca AC-17 sampai AC-23 sebelum mengubah integrasi. Sertakan bukti bahwa aktivitas kantor, input notifikasi, dan penerimaan perintah tidak membuat panggilan model otomatis.
