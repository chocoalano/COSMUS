# Peta aliran data uji coba COSMUS

> **Status: draf, belum ditinjau penasihat hukum.** Versi naskah {{VERSI}}. Disusun 26 Desember 2026 dari kode `crates/pilot`, `crates/pilot_issuer`, `crates/storage_sqlite/src/pilot.rs`, dan `docs/02`, `03`, `06`, `09`. Aliran yang antarmukanya belum dibangun ditandai "rencana".

Dokumen ini menjadi bahan perekaman kegiatan pemrosesan (PP 33/2026 Pasal 74) dan kebijakan masa retensi (Pasal 75). Dasar hukumnya dirinci di [dasar-hukum.md](dasar-hukum.md).

## Peran

| Pihak | Peran untuk data apa | Catatan |
| --- | --- | --- |
| {{PENYELENGGARA_NAMA}} | Pengendali untuk bukti persetujuan, percakapan, dan catatan lisensi | Menentukan tujuan dan cara memprosesnya |
| Peserta atau organisasinya | Kemungkinan pengendali untuk isi workspace dan isi yang dikirim ke layanan luar | Penyelenggara tidak menerima datanya. Perlu ditegaskan penasihat hukum |
| WhatsApp, provider AI, Telegram, Hugging Face | Pihak ketiga dengan ketentuannya sendiri | Dipakai lewat akun atau kunci milik peserta |
| Peserta perorangan untuk keperluan pribadi | Dapat berada di luar lingkup UU PDP (Pasal 2 ayat (2)) | Tidak berlaku untuk pemakaian profesional atau komersial |

Singkatan kolom dasar: **P** pelaksanaan perjanjian, **KH** kewajiban hukum, **KS** kepentingan yang sah, **S** persetujuan. Semuanya merujuk Pasal 20 ayat (2) UU PDP.

## A. Data yang diterima Penyelenggara

| Data | Asal | Tujuan/penerima | Lokasi | Tujuan pemrosesan | Dasar | Retensi | Lintas batas |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **Bukti PDF, salinan Penyelenggara**: ID bukti, nama, organisasi dan kapasitas, ID peserta, waktu WIB, keputusan, versi dokumen dan aplikasi, naskah S&K, sidik jari | Peserta, dikirim sendiri | Penyelenggara dan petugas yang ditunjuk | Komputer pemilik produk. Folder dan enkripsinya **belum ditetapkan** | Mencocokkan bukti dan menerbitkan lisensi, lalu membuktikan perjanjian | P selama uji coba. KS sesudahnya, dengan analisis keseimbangan tertulis | {{RETENSI_BUKTI}} | Tidak, kecuali folder itu disinkronkan ke layanan cloud |
| **WhatsApp**: pesan berisi ID bukti, lampiran PDF, nomor, profil, percakapan, dan metadata | Peserta. Aplikasi hanya membuka `wa.me` | {{WHATSAPP_PEMILIK}}, lewat WhatsApp LLC | Ponsel kedua pihak dan infrastruktur Meta. Cadangan chat ikut layanan cloud ponsel bila aktif | Mengirim bukti dan memberi dukungan | P. Peserta memilih kanal ini, dan harus ada kanal lain | Chat di ponsel pemilik: {{RETENSI_BUKTI}}, harus dihapus manual. Di WhatsApp: pesan terkirim dihapus dari server, pesan tertunda paling lama 30 hari. Metadata menurut kebijakan WhatsApp | **Ya**, Amerika Serikat dan negara lain |
| **Catatan penerbitan lisensi**: ID lisensi, peserta, dan bukti, sidik jari PDF, waktu mulai, berakhir, dan terbit, nilai referensi | Alat `cosmus-lisensi` | Penyelenggara | `COSMUS Penerbit/catatan.jsonl` di komputer pemilik. Izin berkas 0600, **isinya teks biasa** | Mencegah lisensi ganda dan menjawab pengaduan | P, lalu KS | {{RETENSI_BUKTI}}. Alat belum punya perintah hapus | Tidak, kecuali foldernya disinkronkan |
| **ID instalasi**, hanya bila lisensi dibatasi per perangkat | Layar aktivasi, dikirim peserta | Penyelenggara | Percakapan dan isi kode lisensi. Tidak masuk catatan penerbitan | Membatasi lisensi ke satu perangkat | P | Mengikuti percakapan | Sama dengan kanal pengirimannya |
| **Dukungan, pengaduan, dan permintaan hak** | Peserta | {{KONTAK_DUKUNGAN}}, {{KONTAK_PRIVASI}} | Bergantung pada kanal yang ditetapkan | Menjawab dan mendokumentasikan | P dan KH | {{RETENSI_BUKTI}} | Bergantung pada penyedia kanal, misalnya email |

## B. Data yang tetap di perangkat peserta

Penyelenggara tidak menerima data di tabel ini. Kolom dasar menunjukkan dasar yang mungkin dipakai peserta atau organisasinya bila merekalah pengendalinya.

| Data | Asal | Tujuan/penerima | Lokasi | Tujuan pemrosesan | Dasar | Retensi | Lintas batas |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **Bukti persetujuan lokal**, termasuk keputusan menolak dan riwayat langkah pengiriman | Isian peserta | Peserta | `pilot.db`, SQLCipher, kunci di Keychain | Menunjukkan apa yang disetujui dan kapan | P | Sampai data aplikasi dihapus. Barisnya sengaja tidak bisa diubah atau dihapus satu per satu | Tidak |
| **Lisensi**: ID, peserta, bukti, sidik jari, cakupan, masa aktif, opsional ID instalasi dan sidik jari referensi | Penyelenggara, lewat chat atau berkas | Aplikasi di perangkat peserta | Kode di Keychain. Riwayat tanpa kode di `pilot.db` | Memeriksa hak pakai tanpa server | P | Kode dihapus setelah masa aktif habis. Riwayat sampai data aplikasi dihapus | Pengirimannya mengikuti kanal chat. Pemeriksaannya lokal |
| **Workspace**: tugas, jadwal, dokumen impor, hasil, konfigurasi agen | Peserta, agen | Peserta | Database workspace, SQLCipher | Mengerjakan tugas | Ditentukan peserta atau organisasinya | Sampai dihapus peserta | Tidak, kecuali dikirim lewat tabel C |
| **Log audit**: ID, digest, hasil. Tanpa prompt, token, isi dokumen, atau nilai kolom | Aplikasi | Peserta | Database workspace | Menelusuri tindakan dan persetujuan | Ditentukan peserta atau organisasinya | 90 hari | Tidak |
| **Metrik CPU dan RAM** | macOS | Peserta | Memori aplikasi | Menampilkan beban dan mencegah kehabisan memori | Bukan data pribadi bila berdiri sendiri | Histori terbatas, hilang saat aplikasi ditutup | Tidak. Tidak ada telemetri |
| **Notifikasi dan Kalender**: ID, judul, waktu | macOS, setelah izin | Peserta | Database workspace | Inbox dan pengingat. Kalender dan Pengingat **ditahan saat uji coba dimulai**, jadi isinya hanya peristiwa ruang kerja sendiri | Izin perangkat, lalu pilihan peserta | Bawaan 30 hari, dapat diatur 1 sampai 90 hari | Tidak |
| **OCR layar**: gambar dan teks jendela | macOS, setelah izin Perekaman Layar | Aplikasi | Gambar hanya di memori, dibaca Vision di perangkat | Agen membaca layar. **Ditahan saat uji coba dimulai** | Izin perangkat dan persetujuan tindakan | Gambar tidak disimpan. Teks yang masuk ke hasil tugas mengikuti workspace | Tidak, kecuali hasilnya dikirim lewat tabel C |
| **Model GGUF lokal**: perintah dan jawaban | Peserta | `llama-server` di perangkat | Memori proses terisolasi | Menjalankan AI tanpa layanan luar | Ditentukan peserta atau organisasinya | Dilepas setelah menganggur | Tidak |
| **Cadangan workspace** | Peserta | Peserta | Tempat yang dipilih peserta | Pemulihan | Ditentukan peserta atau organisasinya | Ditentukan peserta. Cadangan yang sudah beredar tidak bisa dicabut | Bergantung pada tempat simpannya. Isinya terenkripsi dengan frasa sandi, tanpa secret dan tanpa `pilot.db` |
| **Kunci API dan token bot** | Peserta | Aplikasi | Keychain | Menghubungi layanan milik peserta | Tindakan peserta sendiri | Sampai dicabut peserta | Hanya ke layanan pemilik kunci itu |

## C. Layanan luar, hanya bila peserta mengaktifkannya

**Saat uji coba dimulai, semua provider AI dan Telegram ditahan di inti aplikasi.** Yang bisa dihubungi hanya Hugging Face, untuk mengunduh model. Baris lainnya berlaku bila pemilik produk membukanya kemudian. Beri tahu peserta sebelum itu terjadi.

Data untuk semua provider AI: isi yang tampil di pratinjau dan disetujui per run, kunci API, dan alamat IP. Asalnya workspace peserta, dan tujuan pemrosesannya menghasilkan jawaban model. Aplikasi mengirim langsung dari perangkat, tanpa server Penyelenggara. Persetujuan per run adalah kendali produk. Persetujuan itu tidak otomatis menjadi dasar pemrosesan untuk data **orang lain** yang ada di dalam isinya.

| Data | Asal | Tujuan/penerima | Lokasi | Tujuan pemrosesan | Dasar | Retensi | Lintas batas |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Isi run ke **OpenAI** | Workspace | `api.openai.com` | Bawaan "Global". Lokasi pastinya **belum dipastikan** | Jawaban model | S per run dari peserta, dan dasar milik peserta atau organisasinya | Log penyalahgunaan sampai 30 hari walau `store: false`. Tidak untuk pelatihan kecuali pemilik akun mengizinkan. [Sumber](https://developers.openai.com/api/docs/guides/your-data), [lokasi](https://developers.openai.com/api/docs/guides/data-residency) | **Ya** |
| Isi run ke **Anthropic Claude** | Workspace | `api.anthropic.com` | Penyimpanan di Amerika Serikat. Inferensi bawaannya "global" | Jawaban model | Sama | Dokumentasi API menyebut isi percakapan tidak disimpan secara bawaan, sedangkan [pusat bantuannya](https://privacy.claude.com/en/articles/7996866-how-long-do-you-store-my-organization-s-data) menyebut penghapusan dalam 30 hari. Model tertentu, termasuk Claude Opus 5.6, **mensyaratkan** retensi 30 hari. Tidak untuk pelatihan tanpa izin. [Sumber](https://platform.claude.com/docs/en/manage-claude/api-and-data-retention), [lokasi](https://platform.claude.com/docs/en/manage-claude/data-residency) | **Ya** |
| Isi run ke **Google Gemini** | Workspace | `generativelanguage.googleapis.com` | Negara mana pun tempat Google atau agennya punya fasilitas | Jawaban model | Sama | "Waktu terbatas", lamanya tidak disebut. **Tingkat gratis: isi dipakai untuk mengembangkan produk dan dapat dibaca peninjau manusia.** Pemakai harus berusia 18 tahun ke atas. [Sumber](https://aistudio.google.com/docs/terms) | **Ya** |
| Isi run ke **DeepSeek** | Workspace | `api.deepseek.com` | Tiongkok | Jawaban model | Sama | Tidak ada angka untuk isi API. Masukan dapat dipakai untuk melatih model, dengan hak menolak. [Sumber](https://cdn.deepseek.com/policies/en-US/deepseek-privacy-policy.html). Ketentuan khusus Open Platform **belum dipastikan** | **Ya** |
| Isi run ke **Qwen Cloud** | Workspace | `{region}.maas.qwencloudapi.com` | Penyimpanan di region pilihan peserta. Pada cakupan "Global", inferensi dapat berjalan di negara lain, termasuk Tiongkok daratan | Jawaban model | Sama | Paling lama 30 hari. Isi yang dinilai melanggar dapat disimpan sampai 2 tahun. Tidak untuk pelatihan tanpa izin. [Region](https://docs.qwencloud.com/developer-guides/getting-started/regions), [retensi](https://www.alibabacloud.com/help/model-studio/data-retention-policy) | **Ya** |
| Isi run ke **layanan kompatibel OpenAI** | Workspace | Alamat HTTPS yang diisi peserta | Tidak diketahui COSMUS | Jawaban model | Sama | Tidak diketahui. Peserta harus memeriksanya | Dianggap **ya** sampai terbukti sebaliknya |
| **Telegram**: laporan, permintaan, persetujuan jarak jauh, token bot | Workspace, peserta | `api.telegram.org`, bot milik peserta | Lokasi untuk pengguna Indonesia **belum dipastikan** | Laporan dan kendali jarak jauh | S, dengan menghubungkan bot | Isi chat sampai dihapus di Telegram. Metadata tertentu paling lama 12 bulan. Tidak terenkripsi ujung ke ujung. [Sumber](https://telegram.org/privacy) | **Ya** |
| **Hugging Face**: permintaan unduhan, alamat IP | Aplikasi, dimulai peserta | `huggingface.co` dan jaringan unduhannya | Amerika Serikat | Mengunduh model | Tindakan peserta | Tidak ada angka di kebijakannya. [Sumber](https://huggingface.co/privacy) | **Ya**, tanpa kredensial dan tanpa isi workspace |

Sumber untuk WhatsApp: [Kebijakan Privasi](https://www.whatsapp.com/legal/privacy-policy?lang=id). Semua kebijakan pihak ketiga dibaca pada 26 Desember 2026 dan dapat berubah. Periksa lagi sebelum distribusi.

## Yang harus dibereskan sebelum distribusi

1. **Tempat simpan salinan bukti.** Tetapkan satu folder di volume terenkripsi (FileVault aktif), tidak tersinkron ke cloud, dan catat siapa yang boleh membukanya. Berlaku juga untuk `catatan.jsonl`, yang ditulis sebagai teks biasa.
2. **Penghapusan.** Tentukan cara menghapus PDF, chat, dan baris catatan lisensi saat {{RETENSI_BUKTI}} habis atau saat permintaan hapus dikabulkan. Buat berita acaranya.
3. **Kanal selain WhatsApp.** Naskah 1 dan 2 menjanjikan cara lain, jadi kanalnya harus sudah ada.
4. **Cadangan chat WhatsApp** di ponsel pemilik. Matikan, atau aktifkan enkripsinya, supaya bukti tidak tersimpan di cloud tanpa kendali.
5. **Analisis kepentingan yang sah** untuk penyimpanan setelah uji coba (PP 33/2026 Pasal 53 dan 54).
6. **Penilaian dampak (DPIA).** Pemakaian teknologi baru termasuk pemicu risiko tinggi (UU PDP Pasal 34). Buat penilaiannya, atau catat alasan tertulis bila disimpulkan tidak wajib.

Dua hal sudah dibereskan di kode pada 26 Desember 2026:

- **Akses setelah lisensi habis.** Peserta tetap bisa mengekspor data kerja dan buktinya, dan menghapus data kerjanya. Tesnya `work_can_be_taken_out_and_erased_after_the_trial_and_a_new_license_continues`.
- **Pemulihan cadangan tanpa SSO.** Cadangan yang dibuat selama uji coba bisa dipulihkan dengan lisensi berikutnya di perangkat yang sama. Tesnya `a_backup_from_the_trial_brings_the_same_work_back`. Cadangan itu tidak bisa dipindahkan ke peserta lain.
