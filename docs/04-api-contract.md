# 04 · Kontrak aplikasi v1

## Transport, otoritas, dan format

GPUI memanggil `AppService` dengan command Rust bertipe di proses desktop. Metode dan path di dokumen ini adalah nama endpoint logis untuk kontrak, fixture, dan audit. Distribusi awal tidak membuka listener HTTP aplikasi. Bridge Telegram membuat command yang sama setelah verifikasi pairing dan role. Worker lokal memakai port privatnya sendiri sesuai dokumen arsitektur.

Setiap command memiliki `request_id` UUID. Identitas berasal dari `VerifiedSession`, yaitu sesi SSO-AUTH yang sudah diperiksa. Kanal, tenant, membership, dan scope workspace dihitung dari sesi itu, tidak pernah dari payload. Kelas perintah yang boleh berjalan pada tiap keadaan sesi mengikuti [tabel keadaan](08-sso-integration.md#yang-boleh-dilakukan-per-keadaan). `{w}` adalah UUID workspace dari command. `{p}` adalah proyek, `{t}` tugas, `{r}` run pekerjaan, `{wf}` workflow, dan `{wr}` run workflow. Parameter ini diperiksa terhadap data workspace. UUID lintas workspace tampil sebagai `NOT_FOUND` bagi pemanggil yang tidak berwenang.

- Payload JSON memakai `snake_case`, UUIDv7 untuk objek, timestamp UTC milidetik, dan integer untuk token. Field opsional yang tak diketahui dikirim sebagai null bila state perlu dibedakan.
- List memakai `limit` 1–100, default 50. `cursor` opaque mencakup workspace, filter, urutan, dan posisi hasil. Ubah filter dengan memulai cursor baru.
- Command yang membuat pekerjaan, keputusan, mutasi versi, atau dispatch eksternal memerlukan `idempotency_key` UUID. Kunci yang sama dengan payload sama memutar ulang hasil terdahulu. Payload berbeda mengembalikan `IDEMPOTENCY_CONFLICT`.
- Data yang dapat diedit memakai `expected_version` pada mutasi. Run menjaga snapshot model, sumber, dan parameter. Command ID, v1, dan kode status adalah metadata lokal yang dapat diuji.
- Hasil sukses tunggal memakai `{"request_id":"…","data":{...}}`. List menambahkan `page.next_cursor`. Error memakai `error.code`, `message`, `retryable`, dan `details` yang disaring.

## Akun, sesi, dan bukti kehadiran

| Endpoint logis | Request utama | Hasil |
| --- | --- | --- |
| `GET /v1/session` | — | `200` `state, reason, principal?, last_verified_at_ms, grace_expires_at_ms, app_locked`. Dapat dipanggil tanpa sesi. |
| `POST /v1/session/sign-in` | `switch_account?` untuk memilih akun lain | `202` `attempt_id, expires_at_ms`. Browser dibuka oleh aplikasi. Alamat login tidak dikembalikan ke UI. |
| `POST /v1/session/sign-in/{attempt_id}/cancel` | — | `200` listener ditutup dan rahasia percobaan dihapus. |
| `POST /v1/session/verify` | — | `200` hasil `userinfo` terbaru. Paling sering satu kali tiap 10 detik. |
| `POST /v1/session/sign-out` | — | `200` sesi lokal ditutup, `revocation` bernilai `done` atau `queued`. |
| `GET /v1/tenants` | — | `200` organisasi yang memberi `cosmus.access`. |
| `POST /v1/app/lock` | — | `200` aplikasi terkunci dan otomasi berhenti. |
| `POST /v1/app/unlock` | `credential_handle?` untuk PIN | `202` membuka dialog bukti kehadiran, atau `200` bila PIN benar. |
| `PUT /v1/app/lock-pin` | `credential_handle`, bukti kehadiran `set_lock_pin` | `200` PIN disimpan sebagai hash di vault. Hanya saat sesi segar. |
| `GET /v1/device/settings` | — | `200` `lock_after_minutes, theme, notifies, notify_sound, sync_service?`. Dapat dipanggil tanpa sesi, karena layar masuk memakai temanya. `sync_service` menyebut layanan cloud yang menyalin folder data. |
| `PUT /v1/device/settings` | `lock_after_minutes` 1 sampai 60, `theme` `system`, `light`, atau `dark`, `notifies` dan `notify_sound` boolean | `200` langsung berlaku dan dicatat sebagai `device.settings_changed`. Memerlukan sesi yang tidak terkunci. Di luar batas: `INVALID_INPUT`. |
| `GET /v1/device/intro` | — | `200` `seen`. Dapat dipanggil tanpa sesi, karena perkenalan sistem tampil sebelum layar masuk. |
| `PUT /v1/device/intro` | — | `200` perangkat ini dicatat sudah melihat atau melewati perkenalan. Dapat dipanggil tanpa sesi dan aman diulang. Hanya waktunya yang disimpan, tanpa identitas dan tanpa baris audit. |
| `POST /v1/presence-challenges` | `purpose, subject_id` | `202` `challenge_id, method`. Hasil datang lewat event. |

`purpose` menerima `automation_run`, `external_send`, `grant_target`, `enable_cloud`, `pair_telegram`, `export_backup`, `change_membership`, `release_stop`, `restore_backup`, `unlock_app`, dan `set_lock_pin`. Empat terakhir berlaku untuk perangkat dan dicatat di registry. Alasan yang tampil pada dialog OS disusun aplikasi dari objeknya, bukan dari payload.

PIN dimasukkan lewat dialog native dan hanya diteruskan sebagai handle. Tidak ada endpoint yang menerima password, kode login, token, atau `principal_id` sebagai identitas pemanggil. Tidak ada endpoint yang mengembalikan token.

## Workspace, kantor, proyek, dan pengetahuan

| Endpoint logis | Request utama | Hasil |
| --- | --- | --- |
| `GET /v1/workspaces` | cursor | `200` workspace yang boleh dibuka beserta role. |
| `POST /v1/workspaces` | `tenant_id, title, idempotency_key` | `201` workspace terenkripsi, status, serta owner; hasil idempoten. `slug` dibentuk dari judul. `tenant_id` harus ada pada verifikasi terbaru. |
| `GET /v1/workspaces/{w}/preferences` | — | `200` `locale, egress_mode, office_view, reduce_motion, show_xp`. |
| `PATCH /v1/workspaces/{w}/preferences` | `expected_version` dan perubahan preferensi. `office_view` dan `reduce_motion` boleh diubah semua anggota aktif. Mengizinkan cloud hanya untuk Owner dan Admin, dengan `presence_proof_id` dan sesi segar. Mematikannya tidak memerlukan bukti, mencabut persetujuan yang belum selesai, dan menghentikan pengiriman yang sedang berjalan. | `200` nilai efektif dan versi preferensi. |
| `GET /v1/workspaces/{w}/members` | Cursor dan status aktif opsional | `200` membership yang diizinkan. |
| `PATCH /v1/workspaces/{w}/members/{principal_id}` | `expected_updated_at_ms, role?, active?, presence_proof_id` | `200` membership. Terapkan aturan owner terakhir. |
| `POST /v1/workspaces/{w}/backups` | `credential_handle` passphrase, `destination_handle`, `presence_proof_id` | `202` paket cadangan terenkripsi. |
| `POST /v1/backups/restore` | `file_handle, credential_handle`, bukti kehadiran perangkat | `202` pemulihan ke staging, lalu workspace tanpa wewenang aktif. Memerlukan sesi segar. `INVALID_STATE` bila workspace yang sama masih bisa dibuka. |
| `POST /v1/workspaces/{w}/backups/decline` | — | `200` pemilik memilih melanjutkan tanpa cadangan. Tawarannya tidak tampil lagi. |
| `GET /v1/workspaces/{w}/audit` | `action?, from_ms?, to_ms?`, cursor | `200` peristiwa audit dan status rantai. |
| `GET /v1/workspaces/{w}/office` | — | `200` snapshot agen, room, activity, pose, XP, mode, dan status jeda. |
| `POST /v1/workspaces/{w}/office/pause` | `paused` boolean | `200` state visual efektif. Tidak disimpan, jadi kantor berjalan lagi setelah aplikasi terkunci atau workspace dibuka ulang. |
| `GET /v1/workspaces/{w}/agents` | `active`, cursor | `200` profil, aktivitas, pekerjaan, dan level jika XP aktif. |
| `PATCH /v1/workspaces/{w}/agents/{agent_id}` | `expected_version`, nama, peran, ruang, sprite terdaftar, status aktif | `200` perubahan profil terverifikasi. |
| `GET /v1/workspaces/{w}/projects` | `status`, cursor | `200` ringkasan proyek. |
| `POST /v1/workspaces/{w}/projects` | `name` | `201` proyek. |
| `POST /v1/workspaces/{w}/projects/example` | `idempotency_key` | `201` proyek contoh berisi satu dokumen dan tiga tugas: brief, naskah, dan checklist. |
| `PATCH /v1/workspaces/{w}/projects/{p}` | `expected_version`, `name` atau `status` | `200` perubahan proyek. Proyek di arsip bisa dibuka lagi. |
| `DELETE /v1/workspaces/{w}/projects/{p}` | `expected_version, name` | `204`. Hanya untuk proyek di arsip. `name` diketik pengguna. |
| `GET /v1/workspaces/{w}/impact/{jenis}/{id}` | — | `200` yang ikut terpengaruh bila dokumen, tugas, atau proyek itu dihapus: tugas yang menunggu, jumlah hasil, dan apakah ada pekerjaan yang berjalan. |
| `GET /v1/workspaces/{w}/archive` | — | `200` proyek dan tugas di arsip. |
| `DELETE /v1/workspaces/{w}` | `name, presence_proof_id` | `204`. Hanya Owner, untuk workspace yang sedang terbuka, dengan bukti kehadiran `delete_workspace` untuk workspace itu. Kuncinya dihapus lebih dulu, lalu datanya. Ditolak dengan `INVALID_STATE` selama ada pekerjaan yang berjalan. |
| `GET /v1/workspaces/{w}/copies` | — | `200` cadangan otomatis dan data yang pernah diganti di perangkat ini. |
| `POST /v1/workspaces/{w}/copies/{copy}/restore` | Bukti kehadiran `restore_backup` | `200` workspace dari salinan itu. Data sebelumnya disimpan 30 hari. |
| `POST /v1/workspaces/{w}/accept-older` | Bukti kehadiran `restore_backup` | `200` membuka data yang lebih lama dari yang terakhir dipakai. Semua izinnya dimatikan dan peristiwanya dicatat. |
| `POST /v1/workspaces/discover` | — | `200` ruang kerja di perangkat ini yang belum ada di daftar, misalnya sesudah daftarnya dibuat ulang. |
| `GET /v1/workspaces/{w}/projects/{p}/documents` | cursor | `200` dokumen aktif dan versi terbaru. |
| `POST /v1/workspaces/{w}/projects/{p}/documents` | `file_handle, title` | `201` dokumen dan versi awal, dengan jumlah halaman dan yang tidak ikut terbaca. `INVALID_INPUT` dengan sebabnya bila berkasnya ditolak. Haknya diperiksa sebelum berkasnya dibuka. |
| `POST /v1/workspaces/{w}/projects/{p}/documents/{doc_id}/versions` | `file_handle, expected_latest_version` | `201` versi baru dari file yang dipilih. |
| `DELETE /v1/workspaces/{w}/projects/{p}/documents/{doc_id}` | `expected_latest_version` | `204` semua versinya dihapus. Hasil yang pernah mengutipnya tetap ada tanpa cuplikannya. |
| `GET /v1/workspaces/{w}/projects/{p}/document-versions/{version_id}` | `start_scalar` dan `end_scalar` opsional | `200` sumber berversi dan cuplikan yang diizinkan. |
| `GET /v1/workspaces/{w}/projects/{p}/knowledge/search` | `q`, cursor | `200` hasil FTS dengan `version_id` dan cuplikan. |

`file_handle` berasal dari pemilih file native yang digunakan aplikasi. Cuplikan konteks memakai offset Unicode scalar, awal inklusif dan akhir eksklusif. Command pencarian dan simulasi kantor menggunakan penyimpanan serta aturan lokal.

## Tugas, review, dan token

| Endpoint logis | Request utama | Hasil |
| --- | --- | --- |
| `GET /v1/workspaces/{w}/projects/{p}/tasks` | `status, agent_id`, cursor | `200` tugas dan alasan jika belum dapat dijalankan. |
| `POST /v1/workspaces/{w}/projects/{p}/tasks` | `title, instructions, agent_id, template, dependencies[], starts_itself, due_on?, priority` | `201` tugas versi 1. `starts_itself` memulai tugas di perangkat ini begitu prasyaratnya disetujui. `due_on` berbentuk `2026-12-31`, dan `priority` bernilai `high`, `normal`, atau `low`. `template` bernilai `general`, `brief`, `script`, atau `checklist`, dan menentukan cara kerja serta XP. |
| `GET /v1/workspaces/{w}/tasks/{t}` | — | `200` tugas, versi, prasyarat, run terbaru, dan izin aksi efektif. |
| `PATCH /v1/workspaces/{w}/tasks/{t}` | `expected_version` dan field pekerjaan atau transisi sah. Mengarsipkan juga membawa `releasing[]`. | `200` tugas terbaru. `STILL_NEEDED` bila ada tugas yang menunggunya dan belum disebut di `releasing`. |
| `DELETE /v1/workspaces/{w}/tasks/{t}` | `expected_version, releasing[]` | `204`. Isi dan hasilnya hilang, sedangkan baris pemakaian dan XP tetap. |
| `POST /v1/workspaces/{w}/tasks/{t}/egress-preview` | `model_profile_id, expected_profile_version, context[], limits` | `200` `run_id`, provider, region, model, alamat, isi lengkap yang akan dikirim, batas, batas atas token masukan, dan `egress_digest`. Tidak mengirim atau menyimpan apa pun. |
| `POST /v1/workspaces/{w}/tasks/{t}/runs` | `expected_version, route, model_profile_id?, expected_profile_version?, context[], limits?, egress_digest?` | `202` run `queued` dan snapshot model/rute. |
| `GET /v1/workspaces/{w}/runs/{r}` | — | `200` status, hasil bila berhasil, penggunaan per panggilan dan rujukan versi. |
| `POST /v1/workspaces/{w}/runs/{r}/cancel` | `reason?` | `202` permintaan pembatalan; status akhir diamati lewat run/event. |
| `POST /v1/workspaces/{w}/runs/{r}/review` | `expected_version, decision, note?` | `200` keputusan, status tugas, dan `xp_awarded`. Revisi atas pengerjaan di perangkat ini langsung mengantrekan run baru. Dengan `delegate`, persetujuannya juga membuat tugas yang diusulkan hasil itu untuk agen lain. Dengan `go_on`, persetujuannya juga membuat satu tugas lanjutan untuk agen yang sama, dengan hasil itu sebagai bahannya. |
| `POST /v1/workspaces/{w}/runs/{r}/go-on` | — | `201` satu tugas lanjutan dari hasil yang sudah disetujui. `INVALID_STATE` bila hasilnya bukan yang disetujui, atau lanjutannya sudah ada. |
| `POST /v1/workspaces/{w}/tasks/{t}/read-first` | `note?, request_key` | `201` run `pending_approval` yang membaca aplikasi untuk tugas yang bahannya belum ada. Hasil yang sedang ditinjau dikembalikan sebagai revisi. Yang sudah diajukan dikembalikan apa adanya. Sesudah selesai, tugas yang sama dikerjakan lagi dengan isinya. |
| `GET /v1/workspaces/{w}/schedules` | — | `200` jadwal yang belum dihapus, saat berikutnya, dan lima hasil terakhir. |
| `POST /v1/workspaces/{w}/projects/{p}/schedules` | `work, timing, catches_up, request_key` | `201` jadwal aktif. `work` berisi workflow dengan jawabannya, atau tugas dengan cuplikannya. Jawaban yang tidak cocok dengan workflow-nya dan waktu yang sudah lewat ditolak dengan `INVALID_INPUT`. |
| `PUT /v1/workspaces/{w}/schedules/{s}` | `expected_version, work, timing, catches_up` | `200` jadwal terbaru. Workflow yang dijadwalkan tidak bisa diganti dengan workflow lain. |
| `POST /v1/workspaces/{w}/schedules/{s}/pause`, `/resume` | `expected_version` | `200`. Jadwal yang dilanjutkan mulai dari saat berikutnya, bukan dari yang terlewat. |
| `DELETE /v1/workspaces/{w}/schedules/{s}` | `expected_version` | `204`. Isinya hilang, dan yang sudah dibuatnya tetap ada. |
| `GET /v1/workspaces/{w}/usage` | `from_ms, to_ms, project_id?, task_id?, route?`, cursor | `200` total aktual, jumlah panggilan unknown, lalu baris per panggilan. |
| `SUBSCRIBE /v1/workspaces/{w}/events` | `after_sequence?` | Snapshot awal atau replay journal serta event perubahan. |

Contoh request untuk memulai pekerjaan model dengan konfigurasi lokal.

```json
{
  "idempotency_key": "019435de-9383-7f4a-9a6a-000000000010",
  "expected_version": 3,
  "route": "gguf",
  "model_profile_id": "019435de-9383-7f4a-9a6a-000000000011",
  "expected_profile_version": 2,
  "context": [
    {
      "version_id": "019435de-9383-7f4a-9a6a-000000000012",
      "start_scalar": 0,
      "end_scalar": 420
    }
  ],
  "limits": { "input_tokens": 4096, "output_tokens": 600, "model_calls": 1 }
}
```

`route` menerima `rules`, `gguf`, atau `cloud`. Rute harus cocok dengan `template` tugasnya: `checklist` hanya `rules`, dan yang lain hanya rute model. `rules` memakai parameter rule yang didefinisikan templat pekerjaan dan melarang field profil model serta batas token. Untuk rute model, jumlah batas input dan output berada dalam konteks efektif. Hitung prompt dan konteks yang akan dikirim sebelum dispatch serta teruskan batas output melalui adapter. Untuk `cloud`, layar konfirmasi menampilkan provider, model, sumber yang akan dikirim, dan batas. Pengguna menyetujui run dengan konteks snapshot yang sama. ID run dipilih saat pratinjau, karena ikut tertulis di penanda bahan yang dikirim. Mengirim pratinjau yang sama dua kali mengembalikan run yang sama. Service menyusun ulang isinya dan menghitung ulang `egress_digest`, saat disetujui dan sekali lagi tepat sebelum dikirim. Nilai yang berbeda mengembalikan `EGRESS_CHANGED`, dan rute cloud tanpa digest mengembalikan `APPROVAL_REQUIRED`. Persetujuan berlaku 30 menit untuk run itu saja. Batas run cloud ditentukan aplikasi, bukan payload.

Contoh respons dari query run sesudah model menyelesaikan brief. Angka ini fixture pengujian.

```json
{
  "request_id": "019435de-9383-7f4a-9a6a-000000000013",
  "data": {
    "run_id": "019435de-9383-7f4a-9a6a-000000000014",
    "status": "succeeded",
    "task_status": "review",
    "route": "gguf",
    "usage_state": "reported",
    "usage": [
      {
        "model_call_id": "019435de-9383-7f4a-9a6a-000000000015",
        "source": "runtime_counted",
        "input_tokens": 420,
        "output_tokens": 210,
        "total_tokens": 630
      }
    ]
  }
}
```

Untuk run `rules`, `usage_state=not_applicable` dengan `usage=[]`. Akumulasi jumlah model aktual menggunakan receipt saja. Panggilan yang belum diketahui tetap masuk daftar dengan `usage_state=unknown` dan jumlah token null. Beri konteks jumlah panggilan yang belum diketahui pada ringkasan. Rincian cache dan reasoning berasal dari mapping provider dan tidak dijumlahkan kembali ke total jika sudah termasuk.

## Profil model, perangkat, dan unduhan

| Endpoint logis | Request utama | Hasil |
| --- | --- | --- |
| `GET /v1/workspaces/{w}/models/profiles` | `route?`, cursor | `200` profil, capabilities, status koneksi, dan versi. |
| `POST /v1/workspaces/{w}/models/profiles` | `route, provider_key, model_ref, region_key?, base_url?, parameters, credential_handle?, price` | `201` profil setelah input disahkan. `base_url` wajib untuk `openai_compatible` dan ditolak untuk provider lain. Alamat koneksi tidak bisa diubah, jadi alamat baru berarti koneksi baru dengan kuncinya sendiri. Untuk cloud hanya Owner dan Admin. Tidak menghubungi provider, dan kuncinya tidak pernah dikembalikan. |
| `PATCH /v1/workspaces/{w}/models/profiles/{profile_id}` | `expected_version` dan field profil yang diizinkan | `200` profil terbaru. Koneksi cloud hanya bisa diputus, dan mengganti kunci berarti menghubungkan ulang. |
| `POST /v1/workspaces/{w}/models/profiles/{profile_id}/check` | `expected_version` | `200` hasil uji metadata/koneksi yang didukung, tanpa mengirim isi. Membutuhkan izin cloud dan sesi segar. Tidak tersedia untuk Qwen Cloud. Uji inferensi mengikuti run kerja eksplisit. |
| `PUT /v1/workspaces/{w}/models/profiles/{profile_id}/price` | `expected_version, input_micros, output_micros, presence_proof_id` | `200` harga per satu juta token dalam sepersejuta dolar AS, 0 sampai US$10.000. Buktinya terikat pada koneksi dan kedua angka itu. Berlaku mulai pengiriman berikutnya. Owner dan Admin. |
| `GET /v1/workspaces/{w}/costs` | — | `200` biaya hari ini dan bulan ini menurut zona waktu perangkat, serta batasnya. Cadangan yang belum dilaporkan ikut dihitung. |
| `PUT /v1/workspaces/{w}/cost-limits` | `daily_micros?, monthly_micros?, presence_proof_id` | `200` batas yang baru. Yang tidak diisi berarti tidak dibatasi, dan batas harian tidak boleh di atas batas bulanan. Buktinya terikat pada kedua angka itu. Owner dan Admin. |
| `GET /v1/workspaces/{w}/models/local` | — | `200` perangkat, katalog dengan kecocokannya, model terpasang, pemindahan, dan model di memori. Semua peran boleh membaca. |
| `POST /v1/workspaces/{w}/model-transfers` | `source` berupa ID katalog atau file yang dipilih untuk impor | `202` ID pemindahan. Unduhan memerlukan sesi segar, impor tidak. |
| `POST /v1/workspaces/{w}/model-transfers/{transfer_id}/pause` | — | `202` dijeda. Yang sudah terunduh disimpan. |
| `POST /v1/workspaces/{w}/model-transfers/{transfer_id}/resume` | — | `202` lanjut bila isi yang dituju masih sama, atau mulai dari awal. Memerlukan sesi segar. |
| `POST /v1/workspaces/{w}/model-transfers/{transfer_id}/cancel` | — | `202` dibatalkan, dan file sementaranya dihapus. |
| `POST /v1/workspaces/{w}/models/local/{model_id}/load-check` | — | `202` uji load. Konteksnya dipilih COSMUS menurut perangkat. |
| `DELETE /v1/workspaces/{w}/models/local/{model_id}` | — | `204` catatan dan file model dihapus dari perangkat, untuk semua workspace. |
| `POST /v1/workspaces/{w}/models/local/unload` | — | `202` model dilepas dari memori setelah pekerjaannya selesai. Owner, Admin, dan Operator. |

Selain membaca dan melepas dari memori, semua perintah model lokal hanya untuk Owner dan Admin. Katalog tidak punya perintah penyegaran, karena datanya ikut rilis aplikasi.

`credential_handle` berasal dari dialog credential store native. Ia terbatas pada proses dan workspace, hanya dapat dikonsumsi untuk satu perubahan profil, serta tidak masuk persistensi command. Endpoint baca menampilkan `credential_state`. Kunci tersedia untuk adapter melalui vault OS.

## Aplikasi, workflow, approval, dan notifikasi

| Endpoint logis | Request utama | Hasil |
| --- | --- | --- |
| `GET /v1/workspaces/{w}/automation/targets` | — | `200` aplikasi terdaftar, aksi yang diizinkan, dan status izinnya. |
| `GET /v1/workspaces/{w}/automation/running-apps` | — | `200` aplikasi berjalan yang identitasnya bisa diverifikasi. Aplikasi terlarang tidak ikut. |
| `POST /v1/workspaces/{w}/automation/targets` | `app_id` | `201` aplikasi terdaftar dalam keadaan mati. Identitas dan penanda tangannya dibaca dari OS, bukan dari pemanggil. |
| `POST /v1/workspaces/{w}/automation/targets/{target_id}/inspect` | — | `200` `controls[]` berisi jenis dan nama kontrol, dan `marks[]` berisi tulisan yang terbaca dari layar. Tanpa isi kolom dan tanpa field rahasia. `controls` memerlukan izin `ui.read` dan `marks` memerlukan izin `screen.read`. Hanya untuk aplikasi yang diizinkan, dan hanya saat orang memintanya. Audit mencatat jumlahnya saja. |
| `POST /v1/workspaces/{w}/automation/targets/{target_id}/plans` | `project_id, agent_id?, goal, request_key` | `201` tugas yang bahannya daftar dari aplikasi itu sekarang. Belum ada model yang dipanggil. Tanpa sesuatu yang bisa ditunjuk, jawabannya `INVALID_STATE`. |
| `POST /v1/workspaces/{w}/automation/targets/{target_id}/control/preview` | `project_id, agent_id, goal, model, steps, minutes` | `200` tujuan, aplikasi, model, alamat, batas, aksi yang boleh dipakai, dan isi putaran pertama. Jendelanya dilihat satu kali. Tidak ada yang dikirim atau dijalankan. |
| `POST /v1/workspaces/{w}/automation/control` | `preview_id, presence_proof_id` | `201` tugas dan run-nya dalam antrean. Pratinjau yang sama hanya menghasilkan satu sesi. Digest, epoch, koneksi, dan versi izinnya harus masih sama. |
| `POST /v1/workspaces/{w}/automation/control/steps/{step_id}/answer` | `allow, presence_proof_id?` | `200`. Mengizinkan membutuhkan bukti `external_send` untuk langkah itu. Menolak tidak. |
| `GET /v1/workspaces/{w}/automation/control/texts/{id}` | — | `200` isi satu putaran persis seperti yang dikirim, atau teks yang dibaca satu langkah. Kosong sesudah masa simpannya. |
| `GET /v1/workspaces/{w}/automation/targets/{target_id}/vigils/places` | — | `200` jendela dan kolom yang bisa dipantau sekarang, menurut izin membacanya. Tanpa isinya. |
| `POST /v1/workspaces/{w}/automation/targets/{target_id}/vigils/preview` | `place, until, minutes` | `200` aplikasi, tempat, syarat, dan lamanya. Tempatnya harus sedang terlihat dan tepat satu. Isinya belum dibaca. Syarat yang tidak jelas ditolak dengan `INVALID_INPUT`. |
| `POST /v1/workspaces/{w}/automation/vigils` | `preview_id, presence_proof_id` | `201` pantauan berjalan. Buktinya `automation_run` untuk pantauan itu. Paling banyak tiga sekaligus, dan yang keempat ditolak dengan `INVALID_STATE`. |
| `POST /v1/workspaces/{w}/automation/vigils/{id}/stop` | — | `200` pantauannya berakhir, juga selama otomasi dihentikan. |
| `GET /v1/workspaces/{w}/connectors` | — | `200` connector, alat dengan pilihannya, dan masalah terakhirnya. Token tidak pernah ikut. |
| `POST /v1/workspaces/{w}/connectors` | `name, address, sign_in, token?, client_id?, client_secret?, presence_proof_id` | `201` connector yang daftar alatnya belum dibaca. `sign_in` `token` atau `browser`. Alamatnya harus `https` dengan nama domain publik. Buktinya `grant_target` untuk connector itu. Paling banyak 20. |
| `POST /v1/workspaces/{w}/connectors/{id}/sign-in` | — | `200` alamat halaman masuk yang ditunjuk servernya, untuk dibaca sebelum browser dibuka. Token ditulis ke vault sesudah jawabannya lolos pemeriksaan `state`, `iss`, dan PKCE. |
| `POST /v1/workspaces/{w}/connectors/{id}/read` | — | `200` daftar alat dari servernya. Pada pembacaan pertama yang tidak terlarang `ask`. Sesudahnya yang baru atau berubah `off`. |
| `PUT /v1/workspaces/{w}/connectors/{id}/tools` | `choices[]: {name, digest, choice}, presence_proof_id?` | `200`. `choice` `off`, `ask`, atau `runs`. Menyalakan membutuhkan bukti `grant_target`, mematikan tidak. `digest` harus masih sama dengan alat yang dilihat orangnya. |
| `DELETE /v1/workspaces/{w}/connectors/{id}` | — | `200` tokennya dihapus dari vault, dan pekerjaan yang memakainya berhenti. |
| `POST /v1/workspaces/{w}/connectors/missions/preview` | `project_id, agent_id, connector_ids[], goal, model, calls, minutes` | `200` tujuan, connector, alat yang boleh dipakai, model, alamat, batas, dan isi putaran pertama. Tidak ada yang dikirim. |
| `POST /v1/workspaces/{w}/connectors/missions` | `preview_id, presence_proof_id` | `201` tugas dan run-nya dalam antrean. Buktinya `automation_run` untuk run itu. |
| `POST /v1/workspaces/{w}/connectors/calls/{call_id}/answer` | `allow, presence_proof_id?` | `200`. Mengizinkan membutuhkan bukti `external_send` untuk panggilan itu. Menolak tidak. |
| `GET /v1/workspaces/{w}/connectors/texts/{id}` | — | `200` isi satu putaran persis seperti yang dikirim, atau jawaban satu panggilan. Kosong sesudah masa simpannya. |
| `POST /v1/workspaces/{w}/runs/{run_id}/workflow` | — | `201` workflow baru dari jawaban model, dengan versi `model_suggestion` yang belum aktif dan belum ditinjau. Diperiksa terhadap izin aplikasinya sekarang. Run yang sama selalu mengembalikan workflow yang sama. |
| `PUT /v1/workspaces/{w}/automation/targets/{target_id}` | `expected_grant_version, enabled, allowed_actions[], reads_on_request, presence_proof_id?` | `200` grant lokal berversi. Mengaktifkan memerlukan bukti kehadiran. `reads_on_request` adalah **Langsung baca**, hanya berlaku bila ada aksi membaca, dan mati bersama izinnya. Aplikasi terlarang mengembalikan `TARGET_BLOCKED`. |
| `GET /v1/workspaces/{w}/workflows` | `state, project_id`, cursor | `200` workflow dan versi aktif. |
| `POST /v1/workspaces/{w}/workflows` | `project_id, title, request_key` | `201` workflow draf. |
| `POST /v1/workspaces/{w}/workflows/{wf}/versions` | `expected_version, steps[], again, report`. Langkah isi kolom boleh memakai pertanyaan (`ask`) atau nilai yang dibaca sebelumnya (`fill`) sebagai ganti nilai. Langkah membaca boleh mengambil satu nilai (`take`), dan setiap langkah boleh punya syarat (`when`) dan waktu tunggu (`wait_s`). `again` mengulang satu bagian dengan jumlah tetap. Seluruhnya paling banyak 20 langkah sesudah pengulangan dihitung. | `201` versi immutable dengan digest. |
| `POST /v1/workspaces/{w}/workflows/{wf}/activate` | `expected_version, version_id` | `200` versi ditandai sudah ditinjau pemanggil dan menjadi yang aktif, dalam satu transaksi. Layar menampilkan perbedaannya lebih dulu. Run dari versi lain berakhir. |
| `PATCH /v1/workspaces/{w}/workflows/{wf}` | `expected_version, state` | `200` workflow dimatikan atau diarsipkan. Run yang belum selesai berakhir. |
| `POST /v1/workspaces/{w}/workflows/{wf}/runs` | `values[], request_key` | `202` run `pending_approval` dari versi yang aktif, dengan nilai literal di dalam rencananya. Tidak pernah langsung antre. Pada workflow bertahap, run pertama hanya memuat langkah yang nilainya sudah pasti. Tahap berikutnya menjadi run baru dengan nilai yang terbaca di dalamnya, dan menunggu persetujuannya sendiri. Bila nilainya tidak pasti, run pertama selesai dengan `follow_code` dan tidak ada yang diajukan. |
| `POST /v1/workspaces/{w}/workflow-runs/{wr}/repeat` | `request_key` | `202` run baru dengan nilai yang sama. Ditolak bila versi aktifnya sudah berganti. Persetujuan lama tidak ikut. |
| `GET /v1/workspaces/{w}/workflow-runs/{wr}` | — | `200` rencana, status, approval, dan bukti langkah yang diizinkan. |
| `POST /v1/workspaces/{w}/workflow-runs/{wr}/cancel` | — | `202` pembatalan dan status efek yang belum pasti. |
| `POST /v1/workspaces/{w}/workflow-runs/{wr}/resolve` | `happened` | `200` jawaban orang setelah memeriksa efeknya. Berlaku pada `needs_confirmation`, dan langkah sesudahnya tidak ikut berjalan. |
| `POST /v1/workspaces/{w}/workflow-runs/{wr}/resume` | `request_key` | `202` run baru yang dimulai dari langkah pertama yang belum selesai. Ditolak selama ada langkah yang belum pasti, bila versi aktifnya sudah berganti, atau bila run itu sudah pernah dilanjutkan. |
| `POST /v1/workspaces/{w}/workflow-runs/{wr}/approvals` | — | `201` permintaan persetujuan untuk rencana atau langkah berikutnya, berisi nilai literal, risiko, waktu habis, dan bukti yang diperlukan. Baru dibuat ketika orang membuka run-nya. |
| `POST /v1/workspaces/{w}/approvals/{approval_id}/decision` | `decision, plan_digest, scope_digest, presence_proof_id?` | `200` keputusan. `presence_proof_id` wajib untuk menyetujui `ui_write` dan `external_send`. Executor tetap menjalankan dua belas gerbang saat memakai approval. |
| `POST /v1/device/automation/stop` | — | `202` penghentian tersimpan, epoch naik, semua approval hangus, dan langkah berjalan diminta berhenti. Dapat dipanggil pada semua keadaan sesi. Bila tidak bisa disimpan, jawabannya `STORAGE_UNAVAILABLE` dan otomasi tetap berhenti. |
| `POST /v1/device/automation/resume` | Bukti kehadiran `release_stop` | `200` epoch baru. Approval lama tetap hangus dan setiap run diajukan ulang. Hanya untuk Owner dan Admin, dan ditolak selama audit terbukti pernah diubah. |
| `GET /v1/workspaces/{w}/notification-sources` | — | `200` keadaan tiap sumber, izin OS saat ini, pilihannya, dan jumlah yang tersimpan. |
| `POST /v1/workspaces/{w}/notification-sources/{source_key}/permission` | — | `202` dialog izin milik OS ditampilkan. Sumbernya tetap mati. Yang tidak didukung mengembalikan `INVALID_STATE`. |
| `PUT /v1/workspaces/{w}/notification-sources/{source_key}` | `enabled, categories[], retention_days, allowed_fields[]` | `200` pilihan sumber. Masa simpannya 1 sampai 90 hari. `allowed_fields` kosong atau berisi `summary`. Tanpa izin OS, sumber tidak bisa dinyalakan. |
| `DELETE /v1/workspaces/{w}/notification-sources/{source_key}/notifications` | — | `200` jumlah yang dihapus. Draf dan run yang sudah dibuat tetap ada. |
| `GET /v1/workspaces/{w}/inbox` | — | `200` paling banyak 100 notifikasi. Yang penting dan terbaru lebih dulu, yang diabaikan paling akhir. Tiap notifikasi membawa aturan yang cocok, alasannya, dan hasilnya. |
| `PATCH /v1/workspaces/{w}/inbox/{notification_id}` | `state` | `200` belum dibaca, dibaca, atau diabaikan. |
| `POST /v1/workspaces/{w}/inbox/{notification_id}/proposals/{rule_id}/accept` | `request_key` | `202` run `pending_approval`, dengan pemanggil sebagai pengajunya. Usulan hanya berlaku satu kali, dan ditolak bila versi workflow-nya berganti, notifikasinya diabaikan, atau otomasi berhenti. |
| `PUT /v1/workspaces/{w}/notification-rules/{rule_id}` | `expected_rule_version?, source_key, title, filter, effect, cooldown_ms, request_key` | `200` versi aturan dalam keadaan mati. `filter` hanya berisi `categories[]` dan `hours`. Jedanya paling lama 24 jam, dan satu ruang kerja punya paling banyak 50 aturan. |
| `PATCH /v1/workspaces/{w}/notification-rules/{rule_id}` | `expected_rule_version, enabled` | `200` aturan dinyalakan atau dimatikan. Mematikan tidak memerlukan versi terbaru. |
| `DELETE /v1/workspaces/{w}/notification-rules/{rule_id}` | `expected_rule_version` | `204`. Alasan pada notifikasi lama tetap bisa dibaca. |

Definisi workflow menerima daftar langkah dengan ID unik, `action_key` dari registry aksi, parameter tervalidasi, referensi aplikasi, prasyarat, dan postcondition. Nilai risiko dihitung dari registry serta parameter aktual. Snapshot tidak menerima override risiko dari pemanggil. `action_key` di luar tabel berikut ditolak, dan tabel ini tidak dapat ditambah lewat konfigurasi, workflow, atau impor.

Satu run berisi paling banyak 20 langkah dan bekerja paling lama 10 menit. Waktu menunggu jawaban orang tidak dihitung, dan dibatasi tujuh hari. Satu nilai paling panjang 16.000 karakter, dan nama kontrol, tulisan, atau jendela 200 karakter. Ketikan lewat layar paling panjang 1.000 karakter dalam satu baris.

| `action_key` awal | Parameter | Scope minimum |
| --- | --- | --- |
| `app.launch` | `target_id` saja. Tanpa argumen, URL, atau file. | `ui_write` dan keputusan lokal. |
| `window.focus` | `target_id, window_selector_id` | `ui_write` dan keputusan lokal. |
| `app.open_file` | `target_id, file` berisi `path, bytes, sha256` | `external_send`. Membuka satu dokumen yang dipilih orangnya di dialog OS. Jenisnya dari daftar tertutup, paling besar 50 MB, dan ketiga isinya dihitung ulang sebelum dibuka. |
| `app.open_url` | `target_id, address` | `external_send`. Hanya untuk browser. Alamatnya `https` dengan nama domain publik, tanpa nama pengguna, paling panjang 2.000 karakter, dan disimpan dalam satu bentuk tunggal. Selesai bila jendela browsernya menampilkan alamat itu atau pengalihannya di situs yang sama. |
| `ui.read` | `target_id, control_selector_id, fields[]` | `read_only` pada elemen yang sudah dapat diakses. Field rahasia ditolak. |
| `ui.set_text` | `target_id, control_selector_id` dan nilai literal | `ui_write`. Isi lama kolom diganti seluruhnya. |
| `ui.invoke` | `target_id, control_selector_id` dan tanda selesai yang boleh kosong | `external_send`, kecuali label tombolnya termasuk daftar pendek yang dikenal tidak mengirim, seperti **Simpan**, **Batal**, **Tutup**, dan **Berikutnya**, dan jendela di sekitarnya tidak menyebut akibat lain. Label itu `ui_write`. |
| `ui.select` | `target_id, control_selector_id, choice` | `ui_write`. Memilih tepat satu pilihan yang namanya sama dari sebuah daftar. |
| `ui.menu` | `target_id, window?, path[]` dan tanda selesai yang boleh kosong | `external_send`, kecuali butirnya dikenal tidak mengirim, seperti **Simpan**. Jalurnya 2 sampai 4 nama, mulai dari bilah menu. Setiap nama dinilai. |
| `ui.key` | `target_id, control_selector_id, stroke` | `stroke` hanya `tab`, `back_tab`, `enter`, atau `escape`. Enter `external_send` dan boleh punya tanda selesai. Yang lain `ui_write`. |
| `ui.shortcut` | `target_id, window?, shortcut` dan tanda selesai yang boleh kosong | `ui_write`. Hanya dokumen baru, buka, simpan, cari, pilih semua, urungkan, dan ulangi. Dijalankan sebagai butir menu yang memakai pintasan itu, lalu dinilai dari nama butirnya. |
| `screen.read` | `target_id, window?` | `read_only`. Semua tulisan di satu jendela. |
| `screen.type` | `target_id, mark, place` dan nilai literal | `external_send`. Mengklik di, di kanan, atau di bawah sebuah tulisan, lalu mengetik. Isi lama tidak dihapus. |
| `screen.press` | `target_id, mark` dan tulisan yang diharapkan baru muncul | `external_send`, apa pun tulisannya. |
| `screen.drag` | `target_id, from, to` dan tulisan yang diharapkan baru muncul | `external_send`. Menarik dari satu tulisan ke tulisan lain di jendela yang sama. Tempat sampah dan tulisan yang terlarang ditolak. |
| `screen.scroll` | `target_id, window?, pane, way, pages` | `ui_write`. Membaca sambil menggulir 2 sampai 10 layar di satu bagian jendela. |
| `screen.tour` | `target_id, window?, names[], way, pages` | `external_send`. Membuka 1 sampai 10 percakapan yang namanya tertulis di sini, lalu membaca 1 sampai 5 layar dari masing-masing. |
| `screen.reply` | `target_id, window?, name` dan isi balasan | `external_send`. Membuka satu percakapan dengan nama persis itu, menulis di kolom pesannya yang kosong, lalu menekan Enter satu kali. Hanya dibuat dari tombol **Kirim** di chat, dan tidak bisa ditulis di workflow. |
| `task.run_model` | `task_id, model_profile_id, context[]` dan limits | Snapshot run model. Rute cloud termasuk `external_send` dan disetujui per run. Belum didukung, dan rencana yang memuatnya ditolak. |

Pembayaran, transfer, penghapusan, login, dan pemberian izin tidak pernah ditekan, apa pun persetujuannya, dan diserahkan kepada pengguna. Yang dinilai adalah nama tombol, jenis kontrol, jendela, dan tulisan di sekitarnya. **OK** pada dialog penghapusan karena itu ditolak, sedangkan baris **Sales Order** di daftar menu boleh dibuka. Bila akibatnya tidak bisa dinilai, langkahnya ditahan dengan `impact_unknown`. Tombol tanpa tanda selesai selalu berakhir `needs_confirmation`, karena COSMUS tidak bisa membuktikan akibatnya.

Di browser, `control_selector_id` wajib memuat `origin`: skema `https`, host, dan port situsnya, tanpa jalur. Yang boleh hanya `ui.read`, `screen.read`, `ui.set_text`, `ui.invoke`, `ui.select`, `ui.key`, dan `app.open_url` yang tidak memakai kontrol. Semuanya selain membaca berkelas `external_send`. Tanda selesainya harus berada di situs yang sama. Kontrol dengan `origin` tidak bisa dipakai di aplikasi yang bukan browser.

Contoh permintaan persetujuan yang ditampilkan untuk langkah isi formulir pada aplikasi terdaftar.

```json
{
  "approval_id": "019435de-9383-7f4a-9a6a-000000000020",
  "workflow_run_id": "019435de-9383-7f4a-9a6a-000000000021",
  "step_run_id": "019435de-9383-7f4a-9a6a-000000000022",
  "scope_kind": "step",
  "risk": "ui_write",
  "target": { "app_label": "Editor kerja", "action_key": "ui.set_text" },
  "plan_digest": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
  "scope_digest": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
  "allowed_channels": ["desktop"],
  "presence_required": true,
  "expires_at_ms": 1798157100000
}
```

Fitur **Hentikan otomasi** berlaku pada seluruh agen dan workspace di profil OS. Run yang sudah mencoba efek menampilkan status aktual. Resume tidak melanjutkan run lama.

Run yang tidak selesai menyimpan alasannya di `workflow_runs.error_code` dengan huruf kecil. Layanan mengembalikan kode di kolom kedua bila alasan yang sama menolak sebuah command.

| Alasan yang disimpan | Kode command |
| --- | --- |
| `stopped` | `AUTOMATION_PAUSED` |
| `session_not_fresh` | `ONLINE_VERIFICATION_REQUIRED` |
| `device_locked` | `DEVICE_LOCKED` |
| `approver_not_allowed` | `FORBIDDEN` |
| `session_changed`, `approval_required` | `APPROVAL_REQUIRED` |
| `approval_expired` | `APPROVAL_EXPIRED` |
| `presence_required` | `PRESENCE_REQUIRED` |
| `plan_changed`, `step_changed`, `target_missing`, `target_ambiguous`, `target_changed`, `target_moved`, `target_covered`, `field_unproven`, `element_missing`, `element_ambiguous`, `person_active` | `TARGET_CHANGED` |
| `target_disabled`, `permission_missing`, `screen_permission_missing` | `PERMISSION_REQUIRED` |
| `target_blocked`, `secret_field`, `prohibited`, `prohibited_here`, `impact_unknown` | `TARGET_BLOCKED` |
| `screen_unreadable` | `RUNTIME_UNAVAILABLE` |
| `run_active`, `budget_exceeded` | `INVALID_STATE` |
| `rejected` | — Orang menolak rencana atau langkahnya. |
| `not_done` | — Aplikasi menolak aksinya. Pasti tidak ada efek. |
| `field_occupied` | — Kolom pesannya sudah berisi tulisan. Tidak ada yang diketik. |
| `text_altered` | — Tulisan di kolom pesan berbeda dari yang disetujui, jadi ditarik lagi dan tidak dikirim. |
| `not_sent` | — Aplikasinya tidak menerima Enter. Tulisannya ditarik lagi. |
| `person_active` | — Mouse atau papan ketiknya sedang dipakai orangnya. Tidak ada yang dikirim. |
| `uncertain` | — Efeknya mungkin terjadi, dan orang harus memastikannya. |
| `partial` | — Ketikannya berhenti di tengah, dan orang harus memeriksa isi kolomnya. |
| `paused`, `restarted` | — COSMUS terkunci atau tertutup di sela langkah. Run bisa dilanjutkan. |
| `waited_too_long` | — Tidak dijawab selama tujuh hari. |
| `restored`, `project_deleted` | — Run berasal dari cadangan, atau proyeknya dihapus. |

## Agen, riwayat, monitoring, dan uji coba

Semuanya perintah di dalam proses, seperti yang lain di dokumen ini.

| Perintah | Aturan |
| --- | --- |
| Tambah, ubah, aktifkan, nonaktifkan agen | Nama bebas, peran yang ada, dan karakter dari galeri. Perubahan memakai versi, dan hanya berlaku untuk run berikutnya |
| Keluarkan agen | Agen dengan run aktif ditolak. Tugas yang belum selesai dialihkan ke agen lain atau dilepas, dalam transaksi yang sama. Barisnya diarsipkan, jadi riwayatnya tetap |
| Buat, ubah, arsipkan peran | Nama, deskripsi, dan instruksi kerja. Peran yang masih dipakai agen tidak bisa diarsipkan |
| Riwayat | Filter tanggal, agen, jenis, dan status, dengan halaman. Isinya dari catatan run dan audit yang sebenarnya |
| Ekspor riwayat | Berkas CSV berisi waktu, jenis, objek, dan hasil, tanpa prompt atau isi dokumen. Tercatat di audit |
| Simpan hasil ke file | Satu hasil sebagai teks, atau satu tabelnya sebagai CSV. Untuk siapa pun yang boleh membacanya, seperti tombol **Salin**. Tercatat di audit sebagai `result.export` dengan ID run dan bentuknya saja |
| Periksa berkas pembaruan | Perlu COSMUS yang terbuka kuncinya. Memeriksa tanda tangan, versi, perangkat, susunan data, isi, dan penanda tangan aplikasinya, lalu membukanya di folder data. Aplikasi yang terpasang belum berubah. Tercatat sebagai `update.checked` atau `update.refused` dengan kodenya |
| Pasang pembaruan | Hanya yang baru saja diperiksa, dan satu kali. Ditolak selama ada tugas yang sedang dikerjakan. Menukar aplikasinya lalu membuka ulang COSMUS. Tercatat sebagai `update.installed` atau `update.failed` |
| Monitoring | CPU dan RAM COSMUS serta perangkat, ruang disk, run aktif, antrean persetujuan, dan keadaan pekerja. Disampel tiap 2 detik saat Kantor terlihat dan 15 detik saat tidak, paling banyak 60 sampel di memori |

`PART_HELD` berarti tindakannya ditahan di profil uji coba. Mencabut, memutuskan, dan menghentikan tidak pernah ditahan.

## Kontrak agen coding

`cosmus-mcp` adalah server MCP lewat stdio untuk satu sambungan. Versinya `2026-07-28`, dan yang memakai `initialize` sampai `2025-03-26`. Yang ditawarkan hanya `tools`. Perintahnya disalin orangnya dari Pengaturan, bagian Agen coding.

| Alat | Isian | Jawaban |
| --- | --- | --- |
| `list_apps` | — | Nama aplikasi yang diizinkan dan yang boleh dilakukan di sana. Tidak membaca isinya |
| `start_session` | `app`, `goal` paling banyak 2.000 karakter, `steps` 1–60, `minutes` 1–30 | Menunggu orangnya paling lama 45 detik untuk satu panggilan. Sesudah disetujui: aturan mainnya dan yang terlihat di jendelanya |
| `take_steps` | Tepat satu dari `langkah` (paling banyak tiga, bernomor), `selesai` (laporannya), atau `belum_bisa` (sebabnya), sama dengan jawaban model di Kendali AI | Akhir tiap langkah dan yang terlihat sesudahnya |
| `session_status` | — | Keadaan permintaan atau sesinya, atau layar terakhir yang diserahkan |
| `session_events` | `after`, nomor langkah terakhir yang sudah diketahui | Langkah di sesi yang sedang berjalan sesudah nomor itu: nomor, aksi, keadaan, sebab, dan waktunya. Tanpa nama kontrol dan tanpa tulisan |
| `stop_session` | — | Permintaannya ditarik atau sesinya diakhiri |

- Yang ditolak COSMUS dijawab sebagai hasil alat dengan `isError`, dalam kalimat yang bisa dibaca agennya, bukan sebagai kode. Kesalahan bentuk pesan memakai kode JSON-RPC: `-32700`, `-32600`, `-32601`, `-32602`, dan `-32022` untuk versi yang tidak dikenal.
- COSMUS yang tertutup, terkunci, atau menghentikan otomasi dijawab dengan sebabnya. Programnya tetap berjalan, dan panggilan berikutnya mencoba lagi.
- Perintah di dalam aplikasinya `add_guest`, `remove_guest`, `preview_guest`, dan `decline_guest`. Semuanya untuk owner dan admin, dan hanya di desktop. Sesinya dimulai lewat `start_control` dengan bukti kehadiran seperti Kendali AI lain.

## Kontrak Telegram

| Endpoint logis desktop | Request utama | Hasil |
| --- | --- | --- |
| `GET /v1/workspaces/{w}/telegram` | — | `200` bot, chat yang dipasangkan, pairing yang sedang berjalan, izin laporan, dan sepuluh pesan terakhir. Token tidak pernah ikut. |
| `POST /v1/workspaces/{w}/telegram/connections` | `token` | `201` bot yang tokennya dibenarkan `getMe` dan disimpan di vault. Semua izin laporan mati. Token baru untuk bot yang sama mengganti yang lama dan mempertahankan chat-nya. |
| `POST …/connections/{connection_id}/disconnect` | — | `200` token dihapus dari vault, chat dicabut, dan pesan yang antre dibatalkan. |
| `POST …/connections/{connection_id}/resume` | — | `200` bot yang berhenti sendiri dibaca lagi. |
| `PUT …/connections/{connection_id}/report-policy` | `automatic, titles, daily_hour?` | `200` izin laporan yang baru. |
| `POST …/connections/{connection_id}/pairing-challenges` | `presence_proof_id` untuk koneksi itu | `201` kode sekali pakai, tiga menit, lima percobaan. Hanya ada di memori. |
| `POST …/pairing-challenges/confirm` | `telegram_user_id` yang sedang tampil | `201` chat terpasang. Chat sebelumnya dicabut, dan izin menyetujui mati. |
| `POST …/pairings/{pairing_id}/read-approval` | `presence_proof_id` untuk pairing itu | `200` chat boleh menjawab run `read_only`. Mencabutnya tidak memerlukan bukti. |
| `POST …/pairings/{pairing_id}/team` | `presence_proof_id` untuk `{pairing_id}/team` | `200` chat boleh mengelola tim. Mencabutnya tidak memerlukan bukti, dan menghentikan yang sudah disetujui dari sana dan belum berjalan. |
| `POST …/pairings/{pairing_id}/revoke` | — | `200` pairing dicabut beserta tombol dan pesannya yang belum terkirim. |
| `POST …/telegram/test-report` | — | `202` pesan uji masuk antrean. |
| `POST …/telegram/messages/{outbox_id}/resend` | — | `202` hanya untuk pesan `failed` atau `unknown` yang bukan pertanyaan persetujuan. |

| Input Bot | Penerjemahan |
| --- | --- |
| `/start <kode>` | Mulai pairing chat privat. Desktop menampilkan identitas kandidat. Pemilik mengonfirmasi sebelum koneksi berstatus aktif. |
| `/help` | Daftar perintah. |
| `/status` | Aplikasi terkunci atau terbuka, otomasi diizinkan atau dihentikan, jumlah tugas dan run, run yang perlu dipastikan, run yang selesai dan yang gagal dalam 24 jam terakhir, serta token 24 jam terakhir. |
| `/tasks` | Jumlah tugas. Sepuluh tugas pertama disebut judulnya bila pemilik menyalakannya dan aplikasi tidak terkunci. |
| `/approvals` | Kode dan kelas risiko run yang menunggu, tanpa nilai parameter. Judulnya mengikuti aturan `/tasks`. Bila chat boleh menjawab, paling banyak tiga run `read_only` dikirim sebagai pertanyaan bertombol. Selama aplikasi terkunci, jawabannya hanya jumlah yang menunggu persetujuan dan jumlah yang perlu dipastikan, tanpa kode dan tanpa tombol. |
| `/run <slug>` | Buat run `pending_approval` dari workflow aktif. Workflow yang meminta isian dijalankan dari desktop. Paling banyak lima run dari Telegram menunggu bersamaan. |
| `/cancel <kode>` | Batalkan run yang belum selesai. Kodenya delapan karakter terakhir ID run. |
| Tombol **Setujui** dan **Tolak** | Pakai ID acak yang terikat pada pairing, persetujuan, keputusan, dan masa berlakunya, satu kali. |

Perintah berikut hanya dilayani untuk chat yang mengelola tim. Kode tugas adalah delapan karakter terakhir ID-nya.

| Input Bot | Penerjemahan |
| --- | --- |
| `/agents` | Semua agen, perannya, tugas yang sedang dikerjakan, dan jumlah yang menunggu. |
| `/task <agen> <tugas>` atau `@agen tugas` | Buat tugas di proyek **Dari Telegram** dan kerjakan di perangkat ini. Tanpa model lokal, pengirimannya ke cloud ditanyakan. Bila tugasnya menyebut aplikasi sebagai sumbernya, tugasnya menunggu sampai aplikasinya dibaca. Dengan **Langsung baca** semuanya berjalan tanpa pertanyaan. Tanpa itu, pembacaannya ditanyakan. Perencana menerima tugasnya, pelaksana mengerjakan, dan pemeriksa memeriksa sebelum hasilnya dikirim. Permintaan membalas percakapan berakhir dengan balasan bertombol **Kirim**. Percakapan yang tidak ketemu ditanyakan satu kali, dan jawabannya melanjutkan tugas yang sama. Izin yang belum ada disebut satu kali, dan tugasnya berlanjut sendiri sesudahnya, paling lama 24 jam. |
| `/tasks` | Tugas yang belum selesai, dengan agen dan kodenya. |
| `/result <kode>` | Kirim lagi hasil terakhirnya. |
| `/revise <kode> <catatan>` | Minta revisi dan langsung kerjakan lagi. Bila bahannya belum ada, aplikasinya dibaca dulu. |
| `/accept <kode>` | Setujui hasilnya. |
| `/work <kode> [cloud]` | Kerjakan tugas yang siap. Bila bahannya belum ada, aplikasinya dibaca dulu. |
| `/approvals` | Tanyakan lagi semua yang menunggu, dengan nilai lengkapnya. |
| Tombol kerja | **Setujui**, **Setujui dan kerjakan**, **Setujui dan tugaskan**, **Baca aplikasinya dan lanjutkan**, **Kirim isi**, **Kirim ke cloud**, **Kirim**, dan **Jangan kirim**. Terikat pada pesan yang memuatnya. Tombol cloud berlaku lima menit, yang lain 24 jam. **Kirim isi** ditolak selama aplikasi terkunci, dan tombolnya belum terpakai. **Kirim ke cloud** dan **Kirim** tetap berlaku selama komputernya sendiri tidak terkunci. **Kirim** mengirim satu balasan percakapan persis seperti yang tampil. **Baca aplikasinya dan lanjutkan** mencatat perintah membaca, yang menunggu bila belum bisa dikerjakan. Jawaban yang diawali **BELUM BISA:** hanya punya **Baca aplikasinya dan lanjutkan**, dan hanya bila aplikasinya bisa dibaca. |

Kabar yang datang tanpa diminta: tugas diterima, dimulai, selesai, gagal, dihentikan, disetujui, direvisi, diubah, dan diarsipkan; langkah dan akhir tiap run; pertanyaan persetujuan; COSMUS terkunci, otomasi dihentikan atau diizinkan lagi; agen bergabung, dinonaktifkan, aktif lagi, atau keluar; dan jadwal yang tidak berjalan pada waktunya. Tiap perubahan dikabarkan satu kali.

Update diproses berurutan, dan `(connection_id, update_id)` hanya diproses satu kali. Perintah harus sama persis dan paling panjang 160 byte, kecuali `/task` dan `/revise` yang memuat teks bebas. ID Telegram disimpan sebagai teks desimal. Paling banyak 20 perintah per menit dilayani. Yang pertama di atas itu diberi tahu, dan sisanya tidak dijawab. Pesan dari grup, orang lain, bot lain, atau yang diteruskan dilewati tanpa jawaban dan tanpa catatan. Perintah yang lebih tua dari 2 menit dibuang, dan jumlahnya disebut dalam satu balasan. [Telegram Bot API](https://core.telegram.org/bots/api)

## Event dan error

| Event | Isi minimum |
| --- | --- |
| `session.state_changed` | `state, reason, grace_expires_at_ms`. Tanpa token atau alamat login. |
| `presence.completed` | `challenge_id, outcome, presence_proof_id?`. |
| `automation.stopped` | `epoch, reason`. |
| `office.agent.activity_changed` | `agent_id, room_id, activity_key`. Ephemeral dan lokal. |
| `task.status_changed` | `task_id, status, version`. |
| `run.progress` | `run_id, stage, message_key`. |
| `usage.receipt_committed` | `run_id, model_call_id, input_tokens, output_tokens`. |
| `automation.approval_requested` | `workflow_run_id, approval_id, risk, expires_at_ms`. |
| `automation.step_finished` | `workflow_run_id, step_run_id, status, evidence_ref?`. |
| `notification.received` | `notification_id, source_id, category`. |
| `telegram.delivery_changed` | `outbox_id, status`. |

Event durabel membawa `sequence, workspace_id, type, occurred_at_ms, payload`. Replay dibatasi oleh workspace dan role. Cursor di luar masa retensi mengembalikan `SNAPSHOT_REQUIRED`. Event ephemeral memakai snapshot terbaru, izin subscription yang sama, dan lifecycle mengikuti jendela.

| Kode | Status | Tindakan antarmuka |
| --- | --- | --- |
| `UNAUTHENTICATED`, `FORBIDDEN` | 401, 403 | Tampilkan layar masuk, atau jelaskan izin yang kurang. |
| `SESSION_EXPIRED`, `SESSION_REVOKED` | 401 | Kunci data dan minta masuk ulang. Jelaskan bahwa data tidak dihapus. |
| `TENANT_ACCESS_LOST` | 403 | Kunci workspace organisasi itu dan arahkan ke admin organisasi. |
| `ONLINE_VERIFICATION_REQUIRED`, `CLOCK_ROLLBACK` | 409 | Minta koneksi untuk verifikasi, atau perbaikan jam perangkat. |
| `SIGN_IN_FAILED`, `SIGN_IN_TIMEOUT`, `CALLBACK_PORT_BUSY` | 409 | Tampilkan tahap yang gagal dan tombol coba lagi. |
| `VAULT_UNAVAILABLE` | 503 | Jelaskan cara membuka vault OS. Jangan menawarkan penyimpanan tanpa enkripsi. |
| `STORAGE_UNAVAILABLE` | 503 | Jelaskan bahwa data di perangkat tidak dapat dibaca atau ditulis. Jangan menghapus atau membuat ulang file. |
| `DISK_FULL` | 503 | Workspace dibuka hanya untuk dibaca. Bisa ditulis lagi dengan sendirinya setelah ada ruang. |
| `KEY_LOST` | 409 | Tawarkan pemulihan dari cadangan. Data lama disisihkan, tidak dihapus. |
| `DATA_ROLLED_BACK`, `AUDIT_BROKEN` | 409 | Data lebih lama dari yang terakhir dipakai, atau riwayatnya tidak utuh. Tampilkan pilihan pemulihan. |
| `STILL_NEEDED` | 409 | Ada tugas yang menunggu dan belum dilihat pengguna. Tampilkan akibatnya lagi. |
| `TEXT_GONE` | 410 | Teks dari aplikasi lain sudah lewat masa simpannya. |
| `APP_LOCKED`, `PRESENCE_REQUIRED` | 409 | Buka dialog bukti kehadiran. |
| `SUGGESTION_INVALID` | 422 | Jelaskan bagian usulan model yang tidak bisa dipakai. Tidak ada workflow yang dibuat. |
| `TARGET_BLOCKED` | 403 | Jelaskan bahwa aplikasi itu tidak dapat diotomasi. |
| `EGRESS_CHANGED` | 409 | Tampilkan ulang pratinjau dan minta persetujuan baru. |
| `COST_UNKNOWN`, `COST_DAILY_LIMIT`, `COST_MONTHLY_LIMIT` | 409 | Buka harga koneksinya atau batas biayanya di **Model AI**. Jangan mengirim sebagian. |
| `NOT_FOUND` | 404 | Objek tidak tersedia pada scope permintaan. |
| `BACKUP_REFUSED` | 422 | Passphrase salah atau file rusak. Keduanya tidak dibedakan. |
| `INVALID_INPUT`, `UNSUPPORTED_CAPABILITY` | 422 | Tandai field atau kemampuan yang perlu diperbaiki. |
| `VERSION_CONFLICT`, `IDEMPOTENCY_CONFLICT`, `INVALID_STATE` | 409 | Muat ulang state dan tampilkan penyebab konflik. |
| `APPROVAL_REQUIRED`, `TARGET_CHANGED`, `PERMISSION_REQUIRED` | 409 | Tampilkan permintaan persetujuan, target terbaru, atau langkah izin OS. |
| `APPROVAL_EXPIRED`, `CALLBACK_EXPIRED` | 410 | Buat permintaan baru melalui alur yang sah. |
| `NETWORK_DISABLED`, `DEVICE_LOCKED`, `AUTOMATION_PAUSED` | 409 | Tampilkan kebijakan aktif atau sesi yang perlu diperiksa. |
| `WORKFLOW_STATE_UNCERTAIN`, `SNAPSHOT_REQUIRED` | 409 | Minta verifikasi efek atau muat ulang snapshot. |
| `RATE_LIMITED` | 429 | Tampilkan waktu tunggu jika tersedia. |
| `PROVIDER_ERROR`, `RUNTIME_UNAVAILABLE` | 502, 503 | Tampilkan kegagalan adapter dan status pemakaian yang diketahui. |
| `MODEL_INCOMPATIBLE`, `INSUFFICIENT_DISK`, `MEMORY_LIMIT` | 422 | Tampilkan alasan perangkat dan tindakan yang tersedia. |
| `MODEL_TRANSFER_EXISTS` | 409 | Model itu sedang dipasang atau dijeda. Arahkan ke daftar **Pemasangan**. |
| `UPDATE_NOT_A_PACKAGE`, `UPDATE_FORGED`, `UPDATE_DAMAGED`, `UPDATE_OTHER_MAKER` | 422 | Berkasnya bukan pembaruan COSMUS, bukan dari penerbitnya, atau tidak utuh. Minta berkas yang baru dari penerbit. Tidak ada yang berubah. |
| `UPDATE_OTHER_APP`, `UPDATE_OTHER_MACHINE`, `UPDATE_OLD_SYSTEM`, `UPDATE_NOT_NEWER`, `UPDATE_OLDER_DATA` | 409 | Pembaruannya asli, tetapi bukan untuk COSMUS, perangkat, atau data ini. Sebutkan sebabnya. |
| `UPDATE_BUSY`, `UPDATE_NOT_REPLACEABLE`, `UPDATE_OTHER_DISK`, `UPDATE_DISK_FULL`, `UPDATE_IO` | 409 | Aplikasinya belum bisa diganti. Sebutkan yang perlu dilakukan, seperti menunggu tugasnya selesai atau memindahkan COSMUS ke folder Aplikasi. |
| `VOICE_UNAVAILABLE` | 409 | Mikrofonnya belum diizinkan, paket bahasanya belum ada, atau perangkatnya tidak mendukung. Sebutkan yang kurang, dengan tombol **Siapkan suara** bila bisa disiapkan. |

Saat jadwal yang tidak menghasilkan pekerjaan menyimpan alasannya di `schedule_fires.code`. Selain kode di atas, alasannya adalah `late` (terlambat melewati batasnya), `still_waiting` (usulan sebelumnya belum diputuskan), `stopped` (orang menghentikan otomasi), `no_local_model` (tugasnya hanya disiapkan), atau `timing_unreadable` (zona waktunya tidak dikenal lagi).

Run yang gagal menyimpan salah satu kode ini di `task_runs.error_code`. Tugasnya kembali bisa dijalankan. Jawaban yang sempat diterima sebelum terpotong disimpan sebagai `partial`, dan tidak bisa disetujui atau dijadikan workflow. Jawaban utuh yang gagal ditulis tetap di memori dan dicoba disimpan lagi tanpa memanggil model.

| Kode run | Arti |
| --- | --- |
| `INPUT_TOO_LONG` | Instruksi dan bahannya melebihi batas token masukan. Batas COSMUS diperiksa sebelum dikirim. Batas milik model cloud baru diketahui dari jawabannya. |
| `MODEL_TIMEOUT` | Model tidak menjawab dalam batas waktu run: 600 detik untuk lokal, 300 detik untuk cloud. Juga bila model lokal belum siap setelah 120 detik dimuat, atau batas waktu CPU-nya habis. |
| `RUNTIME_UNAVAILABLE`, `PROVIDER_ERROR` | Tidak ada model yang bisa dipakai, atau model gagal menjawab. |
| `RUNTIME_DAMAGED` | Isi folder runtime berbeda dari manifest, jadi tidak ada yang dijalankan. |
| `MODEL_FILE_MISSING` | File modelnya hilang atau berubah sejak diperiksa. |
| `MEMORY_LIMIT` | Memori perangkat tidak cukup untuk memuat model, atau runtime dihentikan karena melewati batas memorinya. |
| `NETWORK_DISABLED`, `PROVIDER_ADDRESS_REFUSED` | Paksa offline aktif, cloud dimatikan, atau nama provider mengarah ke alamat yang bukan internet publik. Tidak ada yang dikirim. |
| `PROVIDER_UNREACHABLE` | Koneksi tidak terbentuk, jadi tidak ada yang dikirim. Pemakaiannya tetap `unknown`, karena panggilannya sudah dicatat. |
| `APPROVAL_REQUIRED`, `APPROVAL_EXPIRED`, `EGRESS_CHANGED` | Persetujuannya dicabut, lewat 30 menit, atau isinya berubah. Tidak ada yang dikirim. |
| `COST_UNKNOWN` | Koneksinya belum punya harga, jadi biayanya tidak bisa diperkirakan. Tidak ada yang dikirim. |
| `COST_DAILY_LIMIT`, `COST_MONTHLY_LIMIT` | Biaya terbesar permintaan ini melewati sisa batas hari ini atau bulan ini. Tidak ada yang dikirim. Diperiksa saat pratinjau, saat disetujui, dan sekali lagi tepat sebelum dikirim. |
| `ONLINE_VERIFICATION_REQUIRED` | Sesinya tidak segar lagi tepat sebelum pengiriman. Tidak ada yang dikirim. |
| `CREDENTIAL_MISSING`, `CREDENTIAL_REJECTED`, `PROVIDER_FORBIDDEN` | Kuncinya tidak ada di vault, ditolak provider, atau tidak berhak atas model atau region itu. |
| `PROVIDER_QUOTA`, `RATE_LIMITED`, `PROVIDER_BUSY` | Saldo habis, terlalu banyak permintaan, atau provider sedang gangguan. `retry_at_ms` pada run menyimpan waktu tunggu bila provider menyebutnya. |
| `PROVIDER_PATH_NOT_FOUND` | Hanya pada layanan kompatibel. Alamat dasarnya tidak mengenal jalur yang dituju, atau ID modelnya tidak ada. |
| `MODEL_NOT_FOUND`, `PROVIDER_REJECTED` | ID model tidak dikenal, atau provider menolak bentuk permintaannya. |
| `MODEL_REFUSED`, `OUTPUT_LIMIT`, `PROVIDER_INTERRUPTED` | Model menolak menjawab, jawabannya terpotong batas token, atau koneksinya putus di tengah. Pemakaian yang sempat dilaporkan tetap dicatat. |
| `FORBIDDEN`, `VERSION_CONFLICT` | Sebelum run dimulai, pemintanya kehilangan hak atau profil modelnya berubah. |
| `INTERRUPTED` | Aplikasi tertutup di tengah run. Tidak ada yang dikirim ulang. |
| `WORKER_CRASHED` | Pekerja latarnya gagal karena kesalahan program. Pekerja lain tetap berjalan. |
| `CONTROL_LIMIT` | Sesi Kendali AI mencapai batas langkah, waktu, atau putarannya. Yang sudah dikerjakan disimpan sebagai `partial`. |
| `CONTROL_REFUSED` | Dua langkah ditolak aturan COSMUS atau tidak diizinkan orangnya. |
| `CONTROL_STALLED` | Model mencoba langkah yang sama untuk ketiga kalinya di layar yang sama. |
| `CONTROL_UNREADABLE` | Dua jawaban model berturut-turut tidak bisa dipakai. |
| `CONTROL_PERSON_ACTIVE` | Orangnya memakai mouse atau papan ketik selagi COSMUS menekan atau mengetik. |
| `CONTROL_UNANSWERED` | Satu langkah yang ditanyakan tidak dijawab dalam lima menit, jadi tidak dilakukan. |
| `CONTROL_AGENT_GONE` | Agen codingnya tertutup, terlalu lama diam, atau sambungannya dicabut. Yang sudah dikerjakan disimpan sebagai `partial`. |
| `CONNECTOR_CHANGED` | Connector, alat, atau pekerjaannya berubah sesudah disetujui. Panggilannya tidak dikirim. |
| `CONNECTOR_LIMIT` | Pekerjaan dengan connector mencapai batas panggilan, waktu, pertanyaan, atau putarannya. Yang sudah dikerjakan disimpan sebagai `partial`. |
| `CONNECTOR_DENIED` | Dua panggilan ditolak aturan COSMUS atau tidak diizinkan orangnya. |
| `CONNECTOR_STALLED` | Model meminta panggilan yang sama persis untuk ketiga kalinya. |
| `CONNECTOR_UNREADABLE` | Dua jawaban model berturut-turut tidak bisa dipakai. |
| `CONNECTOR_UNANSWERED` | Satu panggilan yang ditanyakan tidak dijawab dalam lima menit, jadi tidak dikirim. |
| `CONNECTOR_SIGN_IN`, `CONNECTOR_CLIENT_NEEDED` | Servernya tidak menerima tokennya, atau membutuhkan ID klien yang dibuat orangnya di layanan itu. |
| `CONNECTOR_UNAVAILABLE`, `CONNECTOR_REFUSED`, `CONNECTOR_UNSUPPORTED` | Servernya tidak bisa dihubungi, menolak permintaannya, atau memakai cara yang belum didukung. |
| `CONNECTOR_ADDRESS_REFUSED` | Alamat server, halaman masuk, atau penerbit tokennya tidak berada di internet publik. Tidak ada yang dikirim ke sana. |
| `STORAGE_UNAVAILABLE` | Catatan panggilan tidak bisa ditulis, jadi model tidak dipanggil. |
| `UNSUPPORTED_CAPABILITY` | Rute run belum didukung. |

Panggilan connector menyimpan sebab akhirnya di `connector_calls.code`: salah satu kode `CONNECTOR_` di atas, `RATE_LIMITED`, `CONNECTOR_TOOL_FAILED` (alatnya berjalan tetapi melaporkan kegagalan), `ended` (pekerjaannya berhenti sebelum jawabannya diterima), atau alasan dari gerbangnya, seperti `tool_off` dan `answer_expired`.

Pemindahan model yang gagal menyimpan kodenya di `model_transfers.error_code`, dan uji load di `model_load_checks.error_code`. Uji load memakai kode run di atas, ditambah `MODEL_INCOMPATIBLE` bila runtime menolak modelnya.

| Kode pemindahan | Arti |
| --- | --- |
| `MODEL_GATED` | Model meminta persetujuan di Hugging Face, yang tidak didukung COSMUS. |
| `MODEL_SOURCE_CHANGED` | File di Hugging Face hilang atau tidak sama lagi dengan katalog. Tidak ada yang diunduh. |
| `DOWNLOAD_INTERRUPTED` | Koneksi terputus. Yang sudah terunduh disimpan dan bisa dilanjutkan. |
| `MODEL_HASH_MISMATCH` | SHA-256 seluruh file berbeda dari katalog. Filenya dihapus. |
| `MODEL_FILE_INVALID`, `MODEL_SHARDED` | Filenya bukan GGUF yang utuh, atau hanya satu bagian dari beberapa file. |
| `INSUFFICIENT_DISK`, `MEMORY_LIMIT` | Ruang disk kurang, atau modelnya terlalu besar untuk perangkat ini. |
| `NETWORK_DISABLED`, `STORAGE_UNAVAILABLE` | Paksa offline aktif, atau filenya tidak bisa disimpan. |
| `INTERRUPTED` | Aplikasi tertutup atau akun keluar saat file sedang diimpor. File harus dipilih lagi. |

```json
{
  "request_id": "019435de-9383-7f4a-9a6a-000000000030",
  "error": {
    "code": "TARGET_CHANGED",
    "message": "Jendela target berubah sebelum langkah dijalankan.",
    "retryable": false,
    "details": { "requires_new_approval": true }
  }
}
```
