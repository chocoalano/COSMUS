# 04 · Kontrak aplikasi v1

## Transport, otoritas, dan format

GPUI memanggil `AppService` dengan command Rust bertipe di proses desktop. Metode dan path di dokumen ini adalah nama endpoint logis untuk kontrak, fixture, dan audit. Distribusi awal tidak membuka listener HTTP aplikasi. Bridge Telegram membuat command yang sama setelah verifikasi pairing dan role. Worker lokal memakai port privatnya sendiri sesuai dokumen arsitektur.

Setiap command memiliki `request_id` UUID. Identitas, kanal, membership, dan scope workspace dihitung dari konteks terpercaya. `{w}` adalah UUID workspace dari command. `{p}` adalah proyek, `{t}` tugas, `{r}` run pekerjaan, `{wf}` workflow, dan `{wr}` run workflow. Parameter ini diperiksa terhadap data workspace. UUID lintas workspace tampil sebagai `NOT_FOUND` bagi pemanggil yang tidak berwenang.

- Payload JSON memakai `snake_case`, UUIDv7 untuk objek, timestamp UTC milidetik, dan integer untuk token. Field opsional yang tak diketahui dikirim sebagai null bila state perlu dibedakan.
- List memakai `limit` 1–100, default 50. `cursor` opaque mencakup workspace, filter, urutan, dan posisi hasil. Ubah filter dengan memulai cursor baru.
- Command yang membuat pekerjaan, keputusan, mutasi versi, atau dispatch eksternal memerlukan `idempotency_key` UUID. Kunci yang sama dengan payload sama memutar ulang hasil terdahulu. Payload berbeda mengembalikan `IDEMPOTENCY_CONFLICT`.
- Data yang dapat diedit memakai `expected_version` pada mutasi. Run menjaga snapshot model, sumber, dan parameter. Command ID, v1, dan kode status adalah metadata lokal yang dapat diuji.
- Hasil sukses tunggal memakai `{"request_id":"…","data":{...}}`. List menambahkan `page.next_cursor`. Error memakai `error.code`, `message`, `retryable`, dan `details` yang disaring.

## Workspace, kantor, proyek, dan pengetahuan

| Endpoint logis | Request utama | Hasil |
| --- | --- | --- |
| `GET /v1/workspaces` | cursor | `200` workspace yang boleh dibuka beserta role. |
| `POST /v1/workspaces` | `slug, title` | `201` workspace lokal, status, serta owner; hasil idempoten. |
| `GET /v1/workspaces/{w}/preferences` | — | `200` `locale, egress_mode, office_view, reduce_motion, show_xp`. |
| `PATCH /v1/workspaces/{w}/preferences` | `expected_version` dan perubahan preferensi. Egress memerlukan peran yang tepat. | `200` nilai efektif dan versi preferensi. |
| `GET /v1/workspaces/{w}/members` | Cursor dan status aktif opsional | `200` membership yang diizinkan. |
| `PATCH /v1/workspaces/{w}/members/{principal_id}` | `expected_updated_at_ms, role?, active?` | `200` membership. Terapkan aturan owner terakhir. |
| `GET /v1/workspaces/{w}/office` | — | `200` snapshot agen, room, activity, pose, XP, mode, dan status jeda. |
| `POST /v1/workspaces/{w}/office/pause` | `paused` boolean | `200` state visual efektif. |
| `GET /v1/workspaces/{w}/agents` | `active`, cursor | `200` profil, aktivitas, pekerjaan, dan level jika XP aktif. |
| `PATCH /v1/workspaces/{w}/agents/{agent_id}` | `expected_version`, nama, peran, ruang, sprite terdaftar, status aktif | `200` perubahan profil terverifikasi. |
| `GET /v1/workspaces/{w}/projects` | `status`, cursor | `200` ringkasan proyek. |
| `POST /v1/workspaces/{w}/projects` | `name` | `201` proyek. |
| `PATCH /v1/workspaces/{w}/projects/{p}` | `expected_version`, `name` atau `status` | `200` perubahan proyek. |
| `GET /v1/workspaces/{w}/projects/{p}/documents` | cursor | `200` dokumen aktif dan versi terbaru. |
| `POST /v1/workspaces/{w}/projects/{p}/documents` | `file_handle, title` | `201` dokumen dan versi awal. |
| `POST /v1/workspaces/{w}/projects/{p}/documents/{doc_id}/versions` | `file_handle, expected_latest_version` | `201` versi baru dari file yang dipilih. |
| `GET /v1/workspaces/{w}/projects/{p}/document-versions/{version_id}` | `start_scalar` dan `end_scalar` opsional | `200` sumber berversi dan cuplikan yang diizinkan. |
| `GET /v1/workspaces/{w}/projects/{p}/knowledge/search` | `q`, cursor | `200` hasil FTS dengan `version_id` dan cuplikan. |

`file_handle` berasal dari pemilih file native yang digunakan aplikasi. Cuplikan konteks memakai offset Unicode scalar, awal inklusif dan akhir eksklusif. Command pencarian dan simulasi kantor menggunakan penyimpanan serta aturan lokal.

## Tugas, review, dan token

| Endpoint logis | Request utama | Hasil |
| --- | --- | --- |
| `GET /v1/workspaces/{w}/projects/{p}/tasks` | `status, agent_id`, cursor | `200` tugas dan alasan jika belum dapat dijalankan. |
| `POST /v1/workspaces/{w}/projects/{p}/tasks` | `title, instructions, agent_id, execution_kind, dependencies[]` | `201` tugas versi 1. |
| `GET /v1/workspaces/{w}/tasks/{t}` | — | `200` tugas, versi, prasyarat, run terbaru, dan izin aksi efektif. |
| `PATCH /v1/workspaces/{w}/tasks/{t}` | `expected_version` dan field pekerjaan atau transisi sah | `200` tugas terbaru. |
| `POST /v1/workspaces/{w}/tasks/{t}/runs` | `expected_version, route, model_profile_id?, expected_profile_version?, context[], limits?` | `202` run `queued` dan snapshot model/rute. |
| `GET /v1/workspaces/{w}/runs/{r}` | — | `200` status, hasil bila berhasil, penggunaan per panggilan dan rujukan versi. |
| `POST /v1/workspaces/{w}/runs/{r}/cancel` | `reason?` | `202` permintaan pembatalan; status akhir diamati lewat run/event. |
| `POST /v1/workspaces/{w}/runs/{r}/review` | `expected_version, decision, note?` | `200` keputusan, status tugas, dan `xp_awarded`. |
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
  "limits": { "input_tokens": 4096, "output_tokens": 600 }
}
```

`route` menerima `rules`, `gguf`, atau `cloud`. `rules` memakai parameter rule yang didefinisikan templat pekerjaan dan melarang field profil model serta batas token. Untuk rute model, jumlah batas input dan output berada dalam konteks efektif. Hitung prompt dan konteks yang akan dikirim sebelum dispatch serta teruskan batas output melalui adapter. Untuk `cloud`, layar konfirmasi menampilkan provider, model, sumber yang akan dikirim, dan batas. Pengguna menyetujui run dengan konteks snapshot yang sama.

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
| `POST /v1/workspaces/{w}/models/profiles` | `route, provider_key, model_ref, region_key?, parameters, credential_handle?` | `201` profil setelah input disahkan. |
| `PATCH /v1/workspaces/{w}/models/profiles/{profile_id}` | `expected_version` dan field profil yang diizinkan | `200` profil terbaru. |
| `POST /v1/workspaces/{w}/models/profiles/{profile_id}/check` | `expected_version` | `200` hasil uji metadata/koneksi yang didukung. Uji inferensi mengikuti run kerja eksplisit. |
| `GET /v1/workspaces/{w}/device-profile` | — | `200` RAM, kelas GPU, memori tersedia, backend, disk, waktu pemeriksaan. |
| `GET /v1/workspaces/{w}/model-catalog` | `q, fit?, installed?, context_tokens?`, cursor | `200` varian dan `fit_reasons[]`. |
| `POST /v1/workspaces/{w}/model-catalog/refresh` | — | `202` pembaruan manifest yang pengguna minta. |
| `POST /v1/workspaces/{w}/model-transfers` | `source` berupa varian katalog dengan revisi atau `file_handle` impor | `202` transfer/import dan perkiraan ruang. |
| `GET /v1/workspaces/{w}/model-transfers/{transfer_id}` | — | `200` state, byte yang terverifikasi, dan error. |
| `POST /v1/workspaces/{w}/model-transfers/{transfer_id}/cancel` | — | `202` pembatalan dengan kebijakan file parsial. |
| `POST /v1/workspaces/{w}/model-transfers/{transfer_id}/resume` | — | `202` lanjut dari validator yang masih cocok atau mulai ulang yang diinformasikan. |
| `POST /v1/workspaces/{w}/models/local/{model_id}/load-check` | `backend, context_tokens` | `202` uji kesiapan load dengan profil yang dipilih. |

`credential_handle` berasal dari dialog credential store native. Ia terbatas pada proses dan workspace, hanya dapat dikonsumsi untuk satu perubahan profil, serta tidak masuk persistensi command. Endpoint baca menampilkan `credential_state`. Kunci tersedia untuk adapter melalui vault OS.

## Aplikasi, workflow, approval, dan notifikasi

| Endpoint logis | Request utama | Hasil |
| --- | --- | --- |
| `GET /v1/workspaces/{w}/automation/targets` | Filter platform dan kemampuan | `200` aplikasi terdeteksi atau terdaftar, aksi yang didukung, status izin. |
| `PUT /v1/workspaces/{w}/automation/targets/{target_id}` | `expected_grant_version, enabled, allowed_actions[]` | `200` grant lokal berversi. |
| `GET /v1/workspaces/{w}/workflows` | `state, project_id`, cursor | `200` workflow dan versi aktif. |
| `POST /v1/workspaces/{w}/workflows` | `project_id, slug, title` | `201` workflow draf. |
| `POST /v1/workspaces/{w}/workflows/{wf}/versions` | `expected_version, parameters_schema, steps[]` | `201` versi immutable dengan digest. |
| `PATCH /v1/workspaces/{w}/workflows/{wf}` | `expected_version, active_version_id?, state?` | `200` perubahan aktivasi versi atau status arsip. |
| `POST /v1/workspaces/{w}/workflow-versions/{version_id}/preview` | `parameters` | `200` daftar target, cakupan izin, precondition, postcondition, dan kelas risiko. |
| `POST /v1/workspaces/{w}/workflow-versions/{version_id}/runs` | `parameters, preview_digest?` | `202` run draf atau `pending_approval` dan snapshot plan. |
| `GET /v1/workspaces/{w}/workflow-runs/{wr}` | — | `200` rencana, status, approval, dan bukti langkah yang diizinkan. |
| `POST /v1/workspaces/{w}/workflow-runs/{wr}/cancel` | `reason?` | `202` pembatalan dan status efek yang belum pasti. |
| `POST /v1/workspaces/{w}/workflow-runs/{wr}/resolve` | `expected_version, step_run_id, outcome, evidence_note` | `200` resolusi operator setelah memeriksa efek. Berlaku pada `needs_confirmation`. |
| `GET /v1/workspaces/{w}/approvals` | `state, workflow_run_id?`, cursor | `200` request approval, risiko, expiry, preview parameter yang teredaksi. |
| `POST /v1/workspaces/{w}/approvals/{approval_id}/decision` | `decision, expected_run_version, plan_digest, scope_digest, note?` | `200` keputusan. Executor tetap memeriksa scope saat memakai approval. |
| `POST /v1/device/automation/stop` | `reason?` | `202` blokir aksi baru di sesi OS dan minta penghentian langkah berjalan. |
| `POST /v1/device/automation/resume` | Konfirmasi lokal | `200` scope baru; approval sebelumnya ditinjau ulang sebelum dispatch. |
| `GET /v1/workspaces/{w}/notification-sources` | — | `200` kapabilitas OS atau connector dan izin saat ini. |
| `PUT /v1/workspaces/{w}/notification-sources/{source_id}` | `enabled, categories, retention_days, allowed_fields` | `200` kebijakan sumber. Prompt izin OS berasal dari aksi lokal. |
| `GET /v1/workspaces/{w}/inbox` | `state, category, source_id?`, cursor | `200` notifikasi teredaksi dan tindakan yang disarankan. |
| `PATCH /v1/workspaces/{w}/inbox/{notification_id}` | `state` | `200` status dibaca atau disingkirkan. |
| `PUT /v1/workspaces/{w}/notification-rules/{rule_id}` | `expected_rule_version?, filter, effect, cooldown_ms, enabled` | `200` versi rule dan preview hasil. |

Definisi workflow menerima daftar langkah dengan ID unik, `action_key` dari registry aksi, parameter tervalidasi, referensi aplikasi, prasyarat, dan postcondition. Nilai risiko dihitung dari registry serta parameter aktual. Snapshot tidak menerima override risiko dari pemanggil.

| `action_key` awal | Parameter | Scope minimum |
| --- | --- | --- |
| `app.launch` | `target_id`, profil pembukaan yang tersedia | `ui_write` dan keputusan lokal. |
| `window.focus` | `target_id, window_selector_id` | `ui_write` dan keputusan lokal. |
| `ui.read` | `target_id, control_selector_id, fields[]` | `read_only` pada elemen yang sudah dapat diakses. |
| `ui.set_text`, `ui.invoke` | `target_id, control_selector_id` dan nilai atau aksi terdaftar | `ui_write`. Naik ke `external_send` bila aksi mengirim atau menerbitkan data keluar. |
| `task.run_model` | `task_id, model_profile_id, context[]` dan limits | Snapshot run model. Rute cloud termasuk `external_send` dan disetujui di desktop. |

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
  "expires_at_ms": 1798157100000
}
```

Fitur **Hentikan otomasi** berlaku pada seluruh agen di sesi OS. Run yang sudah mencoba efek menampilkan status aktual. Resume memakai current grant dan pemeriksaan ulang rencana.

## Kontrak Telegram

| Endpoint logis desktop | Request utama | Hasil |
| --- | --- | --- |
| `GET /v1/workspaces/{w}/telegram` | — | `200` status, bot account ID, daftar pairing teredaksi, dan izin laporan. |
| `POST /v1/workspaces/{w}/telegram/connections` | `credential_handle, report_policy` | `201` koneksi bot yang kredensialnya telah disimpan di vault. |
| `POST /v1/workspaces/{w}/telegram/connections/{connection_id}/pairing-challenges` | `grant_read_approval=false` secara default | `201` challenge masa pendek tampil di desktop. |
| `POST /v1/workspaces/{w}/telegram/pairings/{pairing_id}/revoke` | `reason?` | `200` pairing dicabut dan callback/grant kedaluwarsa. |
| `POST /v1/workspaces/{w}/telegram/connections/{connection_id}/test-report` | `report_kind=health` | `202` pesan uji teredaksi ke pairing pengguna. |

| Input Bot | Penerjemahan |
| --- | --- |
| `/start <kode>` | Mulai pairing chat privat. Desktop menampilkan identitas kandidat. Pemilik mengonfirmasi sebelum koneksi berstatus aktif. |
| `/status` | Ringkasan pekerjaan, status listener, dan pemakaian workspace yang terhubung. |
| `/tasks` | Daftar tugas terbatas sesuai role. |
| `/approvals` | Approval yang boleh dilihat, dengan tombol keputusan hanya untuk scope baca-saja yang sudah diizinkan. |
| `/run <slug>` | Siapkan run dari workflow terdaftar. Parameter sensitif atau belum lengkap dibuka dan dikonfirmasi lewat desktop. |
| `/cancel <run_id>` | Meminta pembatalan run yang boleh dikendalikan identitas tersebut. |
| Callback approve/reject | Konsumsi ID opaque yang terikat pairing, approval, keputusan, dan expiry setelah verifikasi. |

Update diproses berurutan menggunakan `(connection_id, update_id)` sebagai dedupe key. Parse command exact dengan batas input. Identitas Telegram dan chat diproses sebagai string desimal. Adapter menerapkan rate limit, memastikan pesan berasal dari chat privat yang cocok, mengikat workspace, dan menulis hasil penerimaan sebelum menaikkan offset. Update lama dapat muncul saat komputer offline. Permintaan yang usang atau callback kedaluwarsa harus dimulai ulang oleh pengguna. [Telegram Bot API](https://core.telegram.org/bots/api)

## Event dan error

| Event | Isi minimum |
| --- | --- |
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
| `UNAUTHENTICATED`, `FORBIDDEN` | 401, 403 | Minta sesi atau izin yang tepat. |
| `NOT_FOUND` | 404 | Objek tidak tersedia pada scope permintaan. |
| `INVALID_INPUT`, `UNSUPPORTED_CAPABILITY` | 422 | Tandai field atau kemampuan yang perlu diperbaiki. |
| `VERSION_CONFLICT`, `IDEMPOTENCY_CONFLICT`, `INVALID_STATE` | 409 | Muat ulang state dan tampilkan penyebab konflik. |
| `APPROVAL_REQUIRED`, `TARGET_CHANGED`, `PERMISSION_REQUIRED` | 409 | Tampilkan permintaan persetujuan, target terbaru, atau langkah izin OS. |
| `APPROVAL_EXPIRED`, `CALLBACK_EXPIRED` | 410 | Buat permintaan baru melalui alur yang sah. |
| `NETWORK_DISABLED`, `DEVICE_LOCKED`, `AUTOMATION_PAUSED` | 409 | Tampilkan kebijakan aktif atau sesi yang perlu diperiksa. |
| `WORKFLOW_STATE_UNCERTAIN`, `SNAPSHOT_REQUIRED` | 409 | Minta verifikasi efek atau muat ulang snapshot. |
| `RATE_LIMITED` | 429 | Tampilkan waktu tunggu jika tersedia. |
| `PROVIDER_ERROR`, `RUNTIME_UNAVAILABLE` | 502, 503 | Tampilkan kegagalan adapter dan status pemakaian yang diketahui. |
| `MODEL_INCOMPATIBLE`, `INSUFFICIENT_DISK` | 422 | Tampilkan alasan perangkat dan tindakan yang tersedia. |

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
