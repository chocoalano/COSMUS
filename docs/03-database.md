# 03 · Database dan penyimpanan

Penyimpanan memakai SQLCipher (SQLite terenkripsi) dalam dua lapis. Registry berlaku per profil OS dan mengatur akun SSO yang pernah masuk, akses tenant, sesi, rute workspace, profil perangkat, serta file model. Setiap workspace memiliki database sendiri yang otoritatif untuk membership, proyek, tugas, ledger, persetujuan, notifikasi, dan workflow. Direktori workspace diturunkan dari UUID yang disahkan registry.

```text
data/
  registry.db                              # SQLCipher, kunci registry_key
  workspaces/<workspace_id>/workspace.db   # SQLCipher, kunci DEK workspace
  workspaces/<workspace_id>/artifacts/     # XChaCha20-Poly1305 per file
  workspaces/<workspace_id>.lama-<waktu>/  # folder yang digantikan pemulihan, tidak dihapus
  pemulihan/                               # staging cadangan, dibersihkan setelah dipakai
cache/
  gguf/<sha256>                            # bobot model, tidak rahasia, diverifikasi hash
  transfers/<transfer_id>.part             # unduhan atau impor yang belum selesai
```

ID entitas memakai UUIDv7 yang diserialisasi sebagai teks, kecuali `principals.id`. ID principal adalah UUIDv5 dari namespace `09108b69-8ef0-4e34-8c89-ab9f78646936` dan `issuer + "\n" + sub`, sehingga akun SSO yang sama mendapat ID yang sama di setiap perangkat dan setelah pemulihan cadangan. Timestamp memakai Unix UTC dalam milidetik pada kolom `*_at_ms`. Metadata fleksibel memakai JSON tervalidasi. Token dan secret tidak pernah masuk database. Database hanya menyimpan referensi opaque ke vault OS.

## Enkripsi dan koneksi

| Kunci | Asal | Disimpan di | Melindungi |
| --- | --- | --- | --- |
| `registry_key` | 32 byte dari CSPRNG OS saat pertama dijalankan | Vault OS | `registry.db` |
| DEK workspace | 32 byte dari CSPRNG OS per workspace | Vault OS | `workspace.db` dan turunannya |
| Kunci artefak | HKDF-SHA256 dari DEK, konteks `artifact/<id>` | Tidak disimpan | Satu file artefak |
| Kunci audit | HKDF-SHA256 dari DEK atau `registry_key`, konteks `audit/v1` | Tidak disimpan | `entry_hash` pada `audit_events` dan `security_events` |
| Hash PIN | Argon2id dari PIN kunci aplikasi | Vault OS | Layar terkunci saat offline |
| Kunci cadangan | Argon2id dari passphrase pengguna | Tidak disimpan | DEK di dalam paket cadangan |

Buka koneksi dengan urutan tetap. Kegagalan pada langkah mana pun menutup koneksi.

1. Ambil kunci dari vault, kirim sebagai kunci mentah 32 byte dengan `PRAGMA key`, lalu hapus salinan di memori.
2. Baca `sqlite_master` untuk membuktikan kunci benar. File yang bisa dibaca tanpa kunci ditolak.
3. Jalankan PRAGMA di bawah, periksa `foreign_keys` dan `recursive_triggers` benar-benar aktif.
4. Cocokkan `workspace_meta` dengan registry untuk `workspace_id`, `issuer`, dan `tenant_id`.

`recursive_triggers` wajib aktif karena tanpa itu `INSERT OR REPLACE` dapat menghapus baris tanpa memicu trigger pelindung. Extension loading dimatikan. Bila vault tidak tersedia atau kunci hilang, aplikasi menampilkan `VAULT_UNAVAILABLE`. Aplikasi tidak membuat database tanpa enkripsi sebagai pengganti.

Gunakan WAL, `synchronous=FULL`, `fullfsync=ON` agar commit di macOS bertahan saat listrik mati, writer terkoordinasi per workspace, dan `busy_timeout` dari konfigurasi. Tabel registry dan workspace menjadi migration stream berbeda. [SQLite foreign keys](https://www.sqlite.org/foreignkeys.html) · [SQLite WAL](https://www.sqlite.org/wal.html) · [SQLite Backup API](https://www.sqlite.org/backup.html) · [SQLCipher API](https://www.zetetic.net/sqlcipher/sqlcipher-api/)

### Format artefak

Satu artefak adalah satu file bernama UUID-nya, dengan izin `0600`.

| Byte | Isi |
| --- | --- |
| 0–7 | Penanda format `COSMUSA1`, ikut diautentikasi |
| 8–31 | Nonce acak dari CSPRNG OS |
| 32 dan seterusnya | Isi XChaCha20-Poly1305 beserta tag 16 byte |

Kuncinya diturunkan dari DEK dan ID artefak, sehingga file yang diubah, dipotong, dipindah ke ID lain, atau disalin dari workspace lain tidak terbuka. File ditulis ke `<id>.part`, di-sync, lalu diganti namanya. Artefak yang sudah ada tidak pernah ditimpa. Seluruh isi dimuat ke memori, cukup untuk impor 5 MiB.

## ERD ringkas

```mermaid
erDiagram
    PRINCIPALS ||--o{ TENANT_GRANTS : holds
    TENANTS ||--o{ TENANT_GRANTS : gives
    PRINCIPALS ||--o{ SSO_SESSIONS : signs_in
    TENANTS ||--o{ WORKSPACES : owns
    TENANT_GRANTS ||--o{ WORKSPACE_ACCESS : allows
    WORKSPACES ||--o{ WORKSPACE_ACCESS : has
    MODEL_FILES ||--|{ MODEL_FILE_PARTS : contains
```

```mermaid
erDiagram
    PROJECTS ||--o{ TASKS : contains
    TASKS ||--o{ TASK_RUNS : executed_as
    TASK_RUNS ||--o{ MODEL_CALLS : dispatches
    MODEL_CALLS ||--o| USAGE_RECEIPTS : reports
```

```mermaid
erDiagram
    AUTOMATION_WORKFLOWS ||--|{ WORKFLOW_VERSIONS : versions
    WORKFLOW_VERSIONS ||--o{ WORKFLOW_RUNS : executes
    WORKFLOW_RUNS ||--o{ WORKFLOW_STEP_RUNS : contains
    WORKFLOW_RUNS ||--o{ APPROVAL_REQUESTS : requests
    APPROVAL_REQUESTS ||--o| APPROVAL_DECISIONS : decided_by
    PRESENCE_PROOFS ||--o{ APPROVAL_DECISIONS : proves
    TASK_RUNS ||--o| EGRESS_APPROVALS : may_send
```

Relasi lain dikunci dengan FK pada migrasi. Otoritas role disimpan di `workspace_members`. `workspace_access` merupakan rute kandidat yang harus diperiksa kembali melalui database workspace. Foreign key gabungannya memastikan rute hanya ada untuk tenant yang memang pernah memberi akses kepada akun itu. Hubungan model GGUF antara registry dan workspace diresolusi melalui service, karena SQLite menggunakan file yang berbeda.

## SQL registry

```sql
PRAGMA foreign_keys = ON;
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL;
PRAGMA fullfsync = ON;
PRAGMA busy_timeout = 5000;
PRAGMA recursive_triggers = ON;
PRAGMA temp_store = MEMORY;
PRAGMA trusted_schema = OFF;

CREATE TABLE principals (
  id TEXT PRIMARY KEY,
  issuer TEXT NOT NULL,
  subject TEXT NOT NULL,
  display_name TEXT NOT NULL,
  email_cached TEXT,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  UNIQUE (issuer, subject),
  UNIQUE (id, issuer)
) STRICT;
CREATE TRIGGER principals_identity_immutable BEFORE UPDATE OF id, issuer, subject ON principals
BEGIN
  SELECT RAISE(ABORT, 'SSO identity is immutable');
END;

CREATE TABLE tenants (
  issuer TEXT NOT NULL,
  tenant_id TEXT NOT NULL,
  slug TEXT,
  display_name TEXT,
  updated_at_ms INTEGER NOT NULL,
  PRIMARY KEY (issuer, tenant_id)
) STRICT;

CREATE TABLE tenant_grants (
  principal_id TEXT NOT NULL,
  issuer TEXT NOT NULL,
  tenant_id TEXT NOT NULL,
  app_role TEXT NOT NULL CHECK (app_role IN ('user','admin')),
  permissions_json TEXT NOT NULL CHECK (json_valid(permissions_json)),
  state TEXT NOT NULL CHECK (state IN ('active','revoked')),
  verified_at_ms INTEGER NOT NULL,
  PRIMARY KEY (principal_id, issuer, tenant_id),
  FOREIGN KEY (principal_id, issuer) REFERENCES principals(id, issuer),
  FOREIGN KEY (issuer, tenant_id) REFERENCES tenants(issuer, tenant_id)
) STRICT;

CREATE TABLE sso_sessions (
  id TEXT PRIMARY KEY,
  principal_id TEXT NOT NULL REFERENCES principals(id),
  state TEXT NOT NULL CHECK (state IN ('online','offline_grace','expired','revoked','signed_out')),
  state_reason TEXT,
  refresh_ref TEXT,
  refresh_state TEXT NOT NULL CHECK (refresh_state IN ('ready','in_flight','lost','none')),
  auth_time_s INTEGER NOT NULL,
  signed_in_at_ms INTEGER NOT NULL,
  last_verified_at_ms INTEGER NOT NULL,
  grace_expires_at_ms INTEGER NOT NULL,
  clock_high_water_ms INTEGER NOT NULL,
  CHECK (grace_expires_at_ms - last_verified_at_ms BETWEEN 0 AND 604800000),
  CHECK (clock_high_water_ms >= last_verified_at_ms),
  CHECK (refresh_state <> 'ready' OR refresh_ref IS NOT NULL)
) STRICT;
CREATE UNIQUE INDEX sso_sessions_one_live_idx ON sso_sessions((1)) WHERE state IN ('online','offline_grace');
CREATE INDEX sso_sessions_principal_idx ON sso_sessions(principal_id, signed_in_at_ms DESC);
CREATE TRIGGER sso_sessions_no_revival BEFORE UPDATE OF state ON sso_sessions
  WHEN old.state IN ('expired','revoked','signed_out') AND new.state IN ('online','offline_grace')
BEGIN
  SELECT RAISE(ABORT, 'a closed session cannot be reopened');
END;

CREATE TABLE automation_kill_switch (
  slot INTEGER PRIMARY KEY CHECK (slot = 1),
  engaged INTEGER NOT NULL DEFAULT 1 CHECK (engaged IN (0,1)),
  epoch INTEGER NOT NULL DEFAULT 1 CHECK (epoch >= 1),
  changed_by TEXT REFERENCES principals(id),
  reason TEXT,
  changed_at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER kill_switch_epoch_grows BEFORE UPDATE ON automation_kill_switch
  WHEN new.epoch <> old.epoch + 1
BEGIN
  SELECT RAISE(ABORT, 'every kill switch change needs the next epoch');
END;
CREATE TRIGGER kill_switch_stays BEFORE DELETE ON automation_kill_switch
BEGIN
  SELECT RAISE(ABORT, 'the kill switch cannot be removed');
END;

CREATE TABLE workspaces (
  id TEXT PRIMARY KEY,
  issuer TEXT NOT NULL,
  tenant_id TEXT NOT NULL,
  slug TEXT NOT NULL,
  title TEXT NOT NULL,
  dek_ref TEXT NOT NULL UNIQUE,
  status TEXT NOT NULL CHECK (status IN ('provisioning','active','archived')),
  created_at_ms INTEGER NOT NULL,
  FOREIGN KEY (issuer, tenant_id) REFERENCES tenants(issuer, tenant_id),
  UNIQUE (issuer, tenant_id, slug),
  UNIQUE (id, issuer, tenant_id)
) STRICT;
CREATE TRIGGER workspaces_tenant_immutable BEFORE UPDATE OF id, issuer, tenant_id ON workspaces
BEGIN
  SELECT RAISE(ABORT, 'a workspace cannot move to another tenant');
END;

CREATE TABLE workspace_access (
  workspace_id TEXT NOT NULL,
  issuer TEXT NOT NULL,
  tenant_id TEXT NOT NULL,
  principal_id TEXT NOT NULL,
  created_at_ms INTEGER NOT NULL,
  PRIMARY KEY (workspace_id, principal_id),
  FOREIGN KEY (workspace_id, issuer, tenant_id) REFERENCES workspaces(id, issuer, tenant_id),
  FOREIGN KEY (principal_id, issuer, tenant_id) REFERENCES tenant_grants(principal_id, issuer, tenant_id)
) STRICT;
CREATE INDEX workspace_access_principal_idx ON workspace_access(principal_id, workspace_id);

CREATE TABLE security_events (
  sequence INTEGER PRIMARY KEY AUTOINCREMENT,
  principal_id TEXT REFERENCES principals(id),
  session_id TEXT,
  action TEXT NOT NULL,
  outcome TEXT NOT NULL CHECK (outcome IN ('allowed','denied','failed')),
  details_json TEXT NOT NULL CHECK (json_valid(details_json)),
  created_at_ms INTEGER NOT NULL,
  previous_hash TEXT NOT NULL CHECK (length(previous_hash) = 64),
  entry_hash TEXT NOT NULL UNIQUE CHECK (length(entry_hash) = 64)
) STRICT;
CREATE TRIGGER security_events_chain BEFORE INSERT ON security_events
  WHEN new.previous_hash <> coalesce(
    (SELECT entry_hash FROM security_events ORDER BY sequence DESC LIMIT 1),
    '0000000000000000000000000000000000000000000000000000000000000000')
BEGIN
  SELECT RAISE(ABORT, 'security event chain is broken');
END;
CREATE TRIGGER security_events_no_delete BEFORE DELETE ON security_events
BEGIN
  SELECT RAISE(ABORT, 'security events are kept');
END;
CREATE TRIGGER security_events_no_update BEFORE UPDATE ON security_events
BEGIN
  SELECT RAISE(ABORT, 'security events are append-only');
END;

CREATE TABLE telegram_bot_bindings (
  bot_account_id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL REFERENCES workspaces(id),
  connection_id TEXT NOT NULL UNIQUE,
  binding_state TEXT NOT NULL CHECK (binding_state IN ('provisioning','active','revoking')),
  updated_at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE registry_request_keys (
  principal_id TEXT NOT NULL REFERENCES principals(id),
  operation TEXT NOT NULL,
  request_key TEXT NOT NULL,
  payload_digest TEXT NOT NULL,
  workspace_id TEXT NOT NULL REFERENCES workspaces(id),
  created_at_ms INTEGER NOT NULL,
  PRIMARY KEY (principal_id, operation, request_key)
) STRICT;

CREATE TABLE device_profiles (
  id TEXT PRIMARY KEY,
  platform TEXT NOT NULL CHECK (platform IN ('windows','linux','macos')),
  ram_total_bytes INTEGER NOT NULL CHECK (ram_total_bytes > 0),
  ram_available_bytes INTEGER NOT NULL CHECK (ram_available_bytes >= 0),
  gpu_profile_json TEXT NOT NULL CHECK (json_valid(gpu_profile_json)),
  disk_free_bytes INTEGER NOT NULL CHECK (disk_free_bytes >= 0),
  backends_json TEXT NOT NULL CHECK (json_valid(backends_json)),
  sampled_at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX device_profiles_recent_idx ON device_profiles(sampled_at_ms DESC);

CREATE TABLE model_files (
  id TEXT PRIMARY KEY,
  source_kind TEXT NOT NULL CHECK (source_kind IN ('import','hugging_face')),
  repo_id TEXT,
  revision TEXT,
  display_name TEXT NOT NULL,
  gguf_arch TEXT NOT NULL,
  quantization TEXT NOT NULL,
  license_id TEXT,
  manifest_digest TEXT NOT NULL UNIQUE,
  metadata_json TEXT NOT NULL CHECK (json_valid(metadata_json)),
  state TEXT NOT NULL CHECK (state IN ('ready','invalid','missing')),
  verified_at_ms INTEGER NOT NULL,
  CHECK (source_kind <> 'hugging_face' OR (repo_id IS NOT NULL AND revision IS NOT NULL))
) STRICT;
CREATE INDEX model_files_state_idx ON model_files(state, display_name);

CREATE TABLE model_file_parts (
  model_id TEXT NOT NULL REFERENCES model_files(id) ON DELETE CASCADE,
  ordinal INTEGER NOT NULL CHECK (ordinal >= 1),
  source_filename TEXT NOT NULL,
  blob_sha256 TEXT NOT NULL CHECK (length(blob_sha256) = 64),
  size_bytes INTEGER NOT NULL CHECK (size_bytes > 0),
  PRIMARY KEY (model_id, ordinal)
) STRICT;
CREATE INDEX model_file_parts_digest_idx ON model_file_parts(blob_sha256);

CREATE TABLE model_transfers (
  id TEXT PRIMARY KEY,
  initiated_workspace_id TEXT NOT NULL REFERENCES workspaces(id),
  source_kind TEXT NOT NULL CHECK (source_kind IN ('import','hugging_face')),
  source_locator_json TEXT NOT NULL CHECK (json_valid(source_locator_json)),
  state TEXT NOT NULL CHECK (state IN ('queued','running','paused','verifying','ready','cancelled','failed')),
  received_bytes INTEGER NOT NULL DEFAULT 0 CHECK (received_bytes >= 0),
  expected_bytes INTEGER CHECK (expected_bytes IS NULL OR expected_bytes > 0),
  resume_validator TEXT,
  model_id TEXT REFERENCES model_files(id),
  error_code TEXT,
  updated_at_ms INTEGER NOT NULL,
  CHECK (state <> 'ready' OR model_id IS NOT NULL)
) STRICT;
CREATE INDEX model_transfers_state_idx ON model_transfers(state, updated_at_ms);
```

### Pengaturan perangkat

Migrasi kedua registry. Tanpa baris berarti nilai bawaan: kunci setelah 15 menit dan tema mengikuti OS. Tema dibaca sebelum ada yang masuk, sehingga layar masuk sudah memakainya. Perubahannya memerlukan sesi yang tidak terkunci dan dicatat di `security_events`.

```sql
CREATE TABLE device_settings (
  slot INTEGER PRIMARY KEY CHECK (slot = 1),
  lock_after_minutes INTEGER NOT NULL CHECK (lock_after_minutes BETWEEN 1 AND 60),
  theme TEXT NOT NULL CHECK (theme IN ('system','light','dark')),
  changed_by TEXT NOT NULL REFERENCES principals(id),
  updated_at_ms INTEGER NOT NULL
) STRICT;
```

## Uji load dan pelepasan model

Migrasi ketiga registry. `model_load_checks` menyimpan hasil terakhir saja, bersama versi runtime yang mengujinya, sehingga penggantian runtime membuat semua model diuji ulang. Indeksnya menolak dua pemindahan hidup dari sumber yang sama. Kolom baru di `device_settings` menentukan berapa lama model boleh menganggur di memori. Kolom `backend` hanya menerima `cpu`, sesuai keputusan di [arsitektur](02-architecture.md#katalog-dan-runtime-model).

`resume_validator` berisi SHA-256 dari katalog. Unduhan hanya dilanjutkan bila nilainya masih sama. `metadata_json` pada `model_files` berisi angka untuk perkiraan memori, atau `{}` bila filenya tidak menyebutnya. Tabel `device_profiles` belum dipakai, karena perangkat dibaca langsung setiap kali diperlukan.

```sql
CREATE TABLE model_load_checks (
  model_id TEXT PRIMARY KEY REFERENCES model_files(id) ON DELETE CASCADE,
  runtime_build TEXT NOT NULL,
  backend TEXT NOT NULL CHECK (backend IN ('cpu')),
  context_tokens INTEGER NOT NULL CHECK (context_tokens BETWEEN 256 AND 32768),
  error_code TEXT,
  load_ms INTEGER CHECK (load_ms >= 0),
  checked_at_ms INTEGER NOT NULL,
  CHECK ((error_code IS NULL) = (load_ms IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX model_transfers_live_idx ON model_transfers(source_kind, source_locator_json)
  WHERE state IN ('queued','running','paused','verifying');
ALTER TABLE device_settings ADD COLUMN unload_model_after_minutes INTEGER NOT NULL DEFAULT 5
  CHECK (unload_model_after_minutes BETWEEN 1 AND 60);
```

Migrasi keempat registry. `keep_running` membuat COSMUS tetap menyala saat jendelanya ditutup, supaya Telegram tetap dilayani. Bawaannya mati.

```sql
ALTER TABLE device_settings ADD COLUMN keep_running INTEGER NOT NULL DEFAULT 0 CHECK (keep_running IN (0,1));
```

Migrasi kelima registry. Satu baris berarti perkenalan sistem sudah selesai atau dilewati di perangkat ini. Tabelnya terpisah dari `device_settings`, karena perkenalan selesai sebelum ada akun yang bisa mengisi `changed_by`. Isinya hanya waktu, tanpa identitas.

```sql
CREATE TABLE device_intro (
  slot INTEGER PRIMARY KEY CHECK (slot = 1),
  seen_at_ms INTEGER NOT NULL
) STRICT;
```

## Sambungan registry

Vault OS menyimpan nomor dan hash baris terakhir `security_events`. Tabel ini mencatat bahwa penandanya pernah dibuat, sehingga penanda yang hilang tidak dianggap registry baru.

```sql
-- Penanda sambungan registry ini pernah disimpan di vault OS. Bila penandanya kemudian hilang, sambungannya tidak bisa
-- dipastikan.
CREATE TABLE continuity (
  slot INTEGER PRIMARY KEY CHECK (slot = 1),
  anchored_at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER continuity_stays BEFORE DELETE ON continuity
BEGIN
  SELECT RAISE(ABORT, 'the continuity marker stays');
END;
```

## Siapa yang menghentikan otomasi

Tombol berhenti, sesi yang berakhir, dan audit yang rusak mengakhiri semua run. Aplikasi yang terkunci atau baru dibuka juga mencabut semua persetujuan, tetapi usulan yang belum disetujui tetap menunggu.

```sql
-- Penghentian oleh orang mengakhiri semua run. Penghentian karena aplikasi terkunci atau baru dibuka hanya mencabut
-- persetujuannya. `called_epoch` adalah epoch terakhir yang mengakhiri semuanya.
ALTER TABLE automation_kill_switch ADD COLUMN called_epoch INTEGER NOT NULL DEFAULT 1;
ALTER TABLE automation_kill_switch ADD COLUMN is_called INTEGER NOT NULL DEFAULT 0 CHECK (is_called IN (0,1));
UPDATE automation_kill_switch SET called_epoch = epoch + 1, is_called = engaged, epoch = epoch + 1;
CREATE TRIGGER kill_switch_call_stays BEFORE UPDATE ON automation_kill_switch
  WHEN new.called_epoch < old.called_epoch OR new.called_epoch > new.epoch
    OR (old.is_called = 1 AND new.is_called = 0 AND new.engaged = 1)
BEGIN
  SELECT RAISE(ABORT, 'a call to stop holds until automation is released');
END;
```

## Ruang kerja yang dihapus

Migrasi kedelapan registry. Menghapus ruang kerja membutuhkan role `owner`, sesi yang baru dibenarkan ESAS, nama yang diketik ulang, dan bukti kehadiran `delete_workspace`. Barisnya tetap ada tanpa nama, supaya catatan keamanan punya rujukan. Urutannya: tandai di registry, hapus kunci provider dan token bot, hapus kunci data, lalu hapus foldernya beserta cadangan otomatis dan data yang pernah diganti. Tanpa kunci data, sisa file yang belum terhapus tidak bisa dibaca. Bila prosesnya mati di tengah, `cleared_at_ms` masih kosong dan penghapusannya diselesaikan saat aplikasi dibuka lagi.

```sql
-- Ruang kerja yang dihapus tetap tercatat tanpa nama. `cleared_at_ms` kosong berarti kunci atau filenya belum habis
-- dihapus, sehingga penghapusannya diselesaikan saat aplikasi dibuka lagi.
ALTER TABLE workspaces ADD COLUMN deleted_at_ms INTEGER;
ALTER TABLE workspaces ADD COLUMN cleared_at_ms INTEGER;
CREATE TRIGGER workspaces_deleted_are_closed BEFORE UPDATE ON workspaces
  WHEN new.deleted_at_ms IS NOT NULL AND (new.status <> 'archived' OR new.title <> '')
BEGIN
  SELECT RAISE(ABORT, 'a deleted workspace is closed and has no name');
END;
```

Migrasi kesembilan registry, untuk pemberitahuan di luar jendela COSMUS. Perangkat lama ikut mendapat nilai bawaannya: pemberitahuan menyala dan suaranya mati. macOS tetap menanyakan izinnya sendiri sebelum yang pertama tampil.

```sql
-- Pemberitahuan OS dan lencana Dock hanya berisi jumlah. Suaranya pilihan tersendiri.
ALTER TABLE device_settings ADD COLUMN notifies INTEGER NOT NULL DEFAULT 1 CHECK (notifies IN (0,1));
ALTER TABLE device_settings ADD COLUMN notify_sound INTEGER NOT NULL DEFAULT 0 CHECK (notify_sound IN (0,1));
```

## SQL workspace inti

```sql
PRAGMA foreign_keys = ON;
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL;
PRAGMA fullfsync = ON;
PRAGMA busy_timeout = 5000;
PRAGMA recursive_triggers = ON;
PRAGMA temp_store = MEMORY;
PRAGMA trusted_schema = OFF;

CREATE TABLE workspace_meta (
  slot INTEGER PRIMARY KEY CHECK (slot = 1),
  workspace_id TEXT NOT NULL UNIQUE,
  issuer TEXT NOT NULL,
  tenant_id TEXT NOT NULL,
  created_at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER workspace_meta_immutable BEFORE UPDATE ON workspace_meta
BEGIN
  SELECT RAISE(ABORT, 'workspace binding is immutable');
END;

CREATE TABLE workspace_members (
  principal_id TEXT PRIMARY KEY,
  issuer TEXT NOT NULL,
  subject TEXT NOT NULL,
  display_name TEXT NOT NULL,
  role TEXT NOT NULL CHECK (role IN ('owner','admin','operator','reviewer','viewer')),
  active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0,1)),
  updated_at_ms INTEGER NOT NULL,
  UNIQUE (issuer, subject)
) STRICT;
CREATE INDEX workspace_members_role_idx ON workspace_members(role, active);
CREATE TRIGGER workspace_members_last_owner BEFORE UPDATE OF role, active ON workspace_members
  WHEN old.role = 'owner' AND old.active = 1 AND (new.role <> 'owner' OR new.active = 0)
    AND (SELECT count(*) FROM workspace_members WHERE role = 'owner' AND active = 1) = 1
BEGIN
  SELECT RAISE(ABORT, 'the last active owner must stay');
END;

CREATE TABLE presence_proofs (
  id TEXT PRIMARY KEY,
  principal_id TEXT NOT NULL REFERENCES workspace_members(principal_id),
  session_id TEXT NOT NULL,
  method TEXT NOT NULL CHECK (method IN ('os_local_auth','sso_reauth')),
  purpose TEXT NOT NULL CHECK (purpose IN ('automation_run','external_send','grant_target','enable_cloud','pair_telegram','export_backup','change_membership')),
  subject_id TEXT NOT NULL,
  verified_at_ms INTEGER NOT NULL,
  expires_at_ms INTEGER NOT NULL,
  CHECK (expires_at_ms > verified_at_ms AND expires_at_ms - verified_at_ms <= 300000)
) STRICT;
CREATE INDEX presence_proofs_subject_idx ON presence_proofs(purpose, subject_id, verified_at_ms DESC);
CREATE TRIGGER presence_proofs_immutable BEFORE UPDATE ON presence_proofs
BEGIN
  SELECT RAISE(ABORT, 'presence proofs are immutable');
END;

CREATE TABLE workspace_preferences (
  slot INTEGER PRIMARY KEY REFERENCES workspace_meta(slot),
  locale TEXT NOT NULL DEFAULT 'id-ID',
  egress_mode TEXT NOT NULL DEFAULT 'local_only' CHECK (egress_mode IN ('local_only','cloud_allowed')),
  office_view TEXT NOT NULL DEFAULT 'map' CHECK (office_view IN ('map','list')),
  reduce_motion INTEGER NOT NULL DEFAULT 0 CHECK (reduce_motion IN (0,1)),
  show_xp INTEGER NOT NULL DEFAULT 1 CHECK (show_xp IN (0,1)),
  cloud_proof_id TEXT REFERENCES presence_proofs(id),
  version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
  updated_at_ms INTEGER NOT NULL,
  CHECK (egress_mode = 'local_only' OR cloud_proof_id IS NOT NULL)
) STRICT;

CREATE TABLE projects (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('active','archived')),
  version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX projects_status_idx ON projects(status, updated_at_ms DESC, id);

CREATE TABLE agents (
  id TEXT PRIMARY KEY,
  display_name TEXT NOT NULL,
  role_key TEXT NOT NULL,
  home_room_id TEXT NOT NULL,
  sprite_id TEXT NOT NULL,
  active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0,1)),
  version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1)
) STRICT;
CREATE INDEX agents_active_idx ON agents(active, display_name);

CREATE TABLE documents (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  title TEXT NOT NULL,
  source_kind TEXT NOT NULL CHECK (source_kind IN ('markdown','text')),
  created_at_ms INTEGER NOT NULL,
  deleted_at_ms INTEGER,
  UNIQUE (id, project_id)
) STRICT;
CREATE INDEX documents_project_idx ON documents(project_id, deleted_at_ms, created_at_ms DESC);

CREATE TABLE document_versions (
  id TEXT PRIMARY KEY,
  document_id TEXT NOT NULL,
  project_id TEXT NOT NULL,
  version_number INTEGER NOT NULL CHECK (version_number >= 1),
  content_text TEXT NOT NULL,
  content_sha256 TEXT NOT NULL CHECK (length(content_sha256) = 64),
  created_at_ms INTEGER NOT NULL,
  FOREIGN KEY (document_id, project_id) REFERENCES documents(id, project_id),
  UNIQUE (document_id, version_number),
  UNIQUE (id, project_id)
) STRICT;
CREATE VIRTUAL TABLE document_fts USING fts5(
  version_id UNINDEXED, project_id UNINDEXED, content, tokenize = 'unicode61'
);
CREATE TRIGGER document_versions_fts_insert AFTER INSERT ON document_versions BEGIN
  INSERT INTO document_fts(version_id, project_id, content)
    VALUES (new.id, new.project_id, new.content_text);
END;
CREATE TRIGGER document_versions_fts_delete AFTER DELETE ON document_versions BEGIN
  DELETE FROM document_fts WHERE version_id = old.id;
END;

CREATE TABLE model_profiles (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  route TEXT NOT NULL CHECK (route IN ('gguf','cloud')),
  provider_key TEXT NOT NULL CHECK (provider_key IN ('llama_cpp','openai','anthropic','gemini','deepseek','qwen_cloud')),
  model_ref TEXT NOT NULL,
  secret_ref TEXT,
  region_key TEXT,
  parameters_json TEXT NOT NULL CHECK (json_valid(parameters_json)),
  active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0,1)),
  version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
  updated_at_ms INTEGER NOT NULL,
  CHECK ((route = 'gguf' AND provider_key = 'llama_cpp' AND secret_ref IS NULL)
      OR (route = 'cloud' AND provider_key <> 'llama_cpp' AND secret_ref IS NOT NULL))
) STRICT;
CREATE INDEX model_profiles_active_idx ON model_profiles(active, route, provider_key);

CREATE TABLE tasks (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  agent_id TEXT REFERENCES agents(id),
  title TEXT NOT NULL,
  instructions TEXT NOT NULL DEFAULT '',
  execution_kind TEXT NOT NULL CHECK (execution_kind IN ('rules','model')),
  status TEXT NOT NULL CHECK (status IN ('draft','ready','queued','running','review','revision_requested','approved','archived')),
  reward_xp INTEGER NOT NULL DEFAULT 0 CHECK (reward_xp BETWEEN 0 AND 1000),
  version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  UNIQUE (id, project_id)
) STRICT;
CREATE INDEX tasks_project_status_idx ON tasks(project_id, status, updated_at_ms DESC, id);
CREATE INDEX tasks_agent_status_idx ON tasks(agent_id, status);

CREATE TABLE task_dependencies (
  task_id TEXT NOT NULL,
  prerequisite_task_id TEXT NOT NULL,
  project_id TEXT NOT NULL,
  FOREIGN KEY (task_id, project_id) REFERENCES tasks(id, project_id),
  FOREIGN KEY (prerequisite_task_id, project_id) REFERENCES tasks(id, project_id),
  PRIMARY KEY (task_id, prerequisite_task_id),
  CHECK (task_id <> prerequisite_task_id)
) STRICT;
CREATE INDEX task_dependencies_reverse_idx ON task_dependencies(prerequisite_task_id, task_id);

CREATE TABLE task_runs (
  id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL,
  project_id TEXT NOT NULL,
  agent_id TEXT NOT NULL REFERENCES agents(id),
  requested_by TEXT NOT NULL REFERENCES workspace_members(principal_id),
  requested_from TEXT NOT NULL CHECK (requested_from IN ('ready','revision_requested')),
  status TEXT NOT NULL CHECK (status IN ('queued','running','succeeded','failed','cancelled','interrupted')),
  route TEXT NOT NULL CHECK (route IN ('rules','gguf','cloud')),
  model_profile_id TEXT REFERENCES model_profiles(id),
  profile_version INTEGER,
  model_ref TEXT,
  input_token_limit INTEGER CHECK (input_token_limit IS NULL OR input_token_limit > 0),
  output_token_limit INTEGER CHECK (output_token_limit IS NULL OR output_token_limit > 0),
  max_model_calls INTEGER NOT NULL DEFAULT 0 CHECK (max_model_calls BETWEEN 0 AND 20),
  egress_digest TEXT CHECK (egress_digest IS NULL OR length(egress_digest) = 64),
  snapshot_json TEXT NOT NULL CHECK (json_valid(snapshot_json)),
  request_key TEXT NOT NULL,
  queued_at_ms INTEGER NOT NULL,
  started_at_ms INTEGER,
  finished_at_ms INTEGER,
  error_code TEXT,
  FOREIGN KEY (task_id, project_id) REFERENCES tasks(id, project_id),
  UNIQUE (id, project_id),
  UNIQUE (id, task_id),
  UNIQUE (task_id, requested_by, request_key),
  CHECK ((route = 'cloud') = (egress_digest IS NOT NULL)),
  CHECK ((route = 'rules') = (max_model_calls = 0)),
  CHECK ((route = 'rules' AND model_profile_id IS NULL AND model_ref IS NULL
    AND profile_version IS NULL AND input_token_limit IS NULL AND output_token_limit IS NULL)
    OR (route IN ('gguf','cloud') AND model_profile_id IS NOT NULL AND model_ref IS NOT NULL
    AND profile_version IS NOT NULL AND input_token_limit IS NOT NULL AND output_token_limit IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX task_runs_one_active_idx ON task_runs(task_id) WHERE status IN ('queued','running');
CREATE INDEX task_runs_claim_idx ON task_runs(status, route, queued_at_ms, id);
CREATE INDEX task_runs_history_idx ON task_runs(task_id, queued_at_ms DESC, id);
CREATE TRIGGER task_runs_snapshot_immutable
  BEFORE UPDATE OF task_id, project_id, agent_id, requested_by, route, model_profile_id, profile_version, model_ref,
    input_token_limit, output_token_limit, max_model_calls, egress_digest, snapshot_json ON task_runs
BEGIN
  SELECT RAISE(ABORT, 'a run snapshot is immutable');
END;

CREATE TABLE egress_approvals (
  id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL UNIQUE REFERENCES task_runs(id),
  principal_id TEXT NOT NULL REFERENCES workspace_members(principal_id),
  session_id TEXT NOT NULL,
  egress_digest TEXT NOT NULL CHECK (length(egress_digest) = 64),
  approved_at_ms INTEGER NOT NULL,
  expires_at_ms INTEGER NOT NULL,
  revoked_at_ms INTEGER,
  CHECK (expires_at_ms > approved_at_ms AND expires_at_ms - approved_at_ms <= 1800000)
) STRICT;
CREATE TRIGGER egress_approvals_match_run BEFORE INSERT ON egress_approvals
  WHEN NOT EXISTS (
    SELECT 1 FROM task_runs WHERE id = new.run_id AND route = 'cloud' AND egress_digest = new.egress_digest
  )
BEGIN
  SELECT RAISE(ABORT, 'egress approval must match what the run will send');
END;
CREATE TRIGGER egress_approvals_immutable
  BEFORE UPDATE OF id, run_id, principal_id, session_id, egress_digest, approved_at_ms, expires_at_ms ON egress_approvals
BEGIN
  SELECT RAISE(ABORT, 'egress approvals are immutable');
END;

CREATE TABLE run_context (
  run_id TEXT NOT NULL,
  project_id TEXT NOT NULL,
  version_id TEXT NOT NULL,
  ordinal INTEGER NOT NULL CHECK (ordinal >= 1),
  start_scalar INTEGER NOT NULL CHECK (start_scalar >= 0),
  end_scalar INTEGER NOT NULL CHECK (end_scalar > start_scalar),
  FOREIGN KEY (run_id, project_id) REFERENCES task_runs(id, project_id),
  FOREIGN KEY (version_id, project_id) REFERENCES document_versions(id, project_id),
  PRIMARY KEY (run_id, ordinal)
) STRICT;

CREATE TABLE task_results (
  run_id TEXT PRIMARY KEY REFERENCES task_runs(id),
  media_type TEXT NOT NULL CHECK (media_type IN ('text/plain','text/markdown','application/json')),
  result_text TEXT NOT NULL,
  checksum_sha256 TEXT NOT NULL CHECK (length(checksum_sha256) = 64),
  created_at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE task_reviews (
  id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL UNIQUE,
  task_id TEXT NOT NULL,
  reviewer_id TEXT NOT NULL REFERENCES workspace_members(principal_id),
  decision TEXT NOT NULL CHECK (decision IN ('approved','revision_requested')),
  note TEXT NOT NULL DEFAULT '',
  decided_at_ms INTEGER NOT NULL,
  FOREIGN KEY (run_id, task_id) REFERENCES task_runs(id, task_id),
  FOREIGN KEY (run_id) REFERENCES task_results(run_id),
  UNIQUE (id, task_id)
) STRICT;

CREATE TABLE xp_events (
  id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES tasks(id),
  review_id TEXT NOT NULL,
  agent_id TEXT NOT NULL REFERENCES agents(id),
  rule_key TEXT NOT NULL,
  points INTEGER NOT NULL CHECK (points > 0),
  awarded_at_ms INTEGER NOT NULL,
  FOREIGN KEY (review_id, task_id) REFERENCES task_reviews(id, task_id),
  UNIQUE (task_id, rule_key)
) STRICT;
CREATE INDEX xp_agent_idx ON xp_events(agent_id, awarded_at_ms DESC);
CREATE TRIGGER xp_events_require_approved_review BEFORE INSERT ON xp_events
  WHEN NOT EXISTS (
    SELECT 1 FROM task_reviews rv JOIN task_runs r ON r.id = rv.run_id
    WHERE rv.id = new.review_id AND rv.decision = 'approved' AND r.agent_id = new.agent_id
  )
BEGIN
  SELECT RAISE(ABORT, 'XP requires an approved result for the same agent');
END;

CREATE TABLE model_calls (
  id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL REFERENCES task_runs(id),
  ordinal INTEGER NOT NULL CHECK (ordinal >= 1),
  provider_key TEXT NOT NULL,
  provider_scope TEXT NOT NULL,
  provider_response_id TEXT,
  model_ref TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('prepared','dispatched','completed','failed','cancelled')),
  usage_state TEXT NOT NULL CHECK (usage_state IN ('pending','reported','unknown')),
  prepared_at_ms INTEGER NOT NULL,
  dispatched_at_ms INTEGER,
  settled_at_ms INTEGER,
  UNIQUE (run_id, ordinal)
) STRICT;
CREATE UNIQUE INDEX model_calls_provider_response_idx
  ON model_calls(provider_key, provider_scope, provider_response_id)
  WHERE provider_response_id IS NOT NULL;
CREATE INDEX model_calls_usage_idx ON model_calls(usage_state, dispatched_at_ms);
CREATE TRIGGER model_calls_require_model_run BEFORE INSERT ON model_calls
  WHEN coalesce((SELECT route FROM task_runs WHERE id = new.run_id), '') NOT IN ('gguf','cloud')
BEGIN
  SELECT RAISE(ABORT, 'model call requires a model run');
END;
CREATE TRIGGER model_calls_within_limit BEFORE INSERT ON model_calls
  WHEN (SELECT count(*) FROM model_calls WHERE run_id = new.run_id)
    >= coalesce((SELECT max_model_calls FROM task_runs WHERE id = new.run_id), 0)
BEGIN
  SELECT RAISE(ABORT, 'model call limit reached');
END;
CREATE TRIGGER model_calls_start_prepared BEFORE INSERT ON model_calls WHEN new.status <> 'prepared'
BEGIN
  SELECT RAISE(ABORT, 'a model call starts as prepared');
END;
CREATE TRIGGER model_calls_cloud_needs_approval BEFORE UPDATE OF status ON model_calls
  WHEN new.status = 'dispatched'
    AND (SELECT route FROM task_runs WHERE id = new.run_id) = 'cloud'
    AND NOT EXISTS (
      SELECT 1 FROM task_runs r
      JOIN egress_approvals e ON e.run_id = r.id AND e.egress_digest = r.egress_digest
      JOIN workspace_preferences p ON p.slot = 1 AND p.egress_mode = 'cloud_allowed'
      WHERE r.id = new.run_id AND e.revoked_at_ms IS NULL
        AND new.dispatched_at_ms BETWEEN e.approved_at_ms AND e.expires_at_ms
    )
BEGIN
  SELECT RAISE(ABORT, 'cloud dispatch requires a valid egress approval');
END;

CREATE TABLE usage_receipts (
  call_id TEXT PRIMARY KEY REFERENCES model_calls(id),
  source TEXT NOT NULL CHECK (source IN ('provider_reported','runtime_counted')),
  input_tokens INTEGER NOT NULL CHECK (input_tokens >= 0),
  output_tokens INTEGER NOT NULL CHECK (output_tokens >= 0),
  total_tokens INTEGER GENERATED ALWAYS AS (input_tokens + output_tokens) STORED,
  cache_read_tokens INTEGER CHECK (cache_read_tokens BETWEEN 0 AND input_tokens),
  cache_write_tokens INTEGER CHECK (cache_write_tokens BETWEEN 0 AND input_tokens),
  reasoning_tokens INTEGER CHECK (reasoning_tokens BETWEEN 0 AND output_tokens),
  raw_usage_json TEXT NOT NULL CHECK (json_valid(raw_usage_json)),
  recorded_at_ms INTEGER NOT NULL,
  CHECK (coalesce(cache_read_tokens, 0) + coalesce(cache_write_tokens, 0) <= input_tokens)
) STRICT;
CREATE INDEX usage_receipts_time_idx ON usage_receipts(recorded_at_ms DESC, call_id);
CREATE TRIGGER usage_receipts_require_matching_source BEFORE INSERT ON usage_receipts
  WHEN NOT EXISTS (
    SELECT 1 FROM model_calls c JOIN task_runs r ON r.id = c.run_id
    WHERE c.id = new.call_id AND c.dispatched_at_ms IS NOT NULL
      AND ((r.route = 'gguf' AND new.source = 'runtime_counted')
        OR (r.route = 'cloud' AND new.source = 'provider_reported'))
  )
BEGIN
  SELECT RAISE(ABORT, 'usage source must match a dispatched model call');
END;

CREATE TABLE command_dedup (
  principal_id TEXT NOT NULL REFERENCES workspace_members(principal_id),
  operation_scope TEXT NOT NULL,
  request_key TEXT NOT NULL,
  payload_digest TEXT NOT NULL,
  result_json TEXT NOT NULL CHECK (json_valid(result_json)),
  created_at_ms INTEGER NOT NULL,
  PRIMARY KEY (principal_id, operation_scope, request_key)
) STRICT;

CREATE TABLE event_journal (
  sequence INTEGER PRIMARY KEY AUTOINCREMENT,
  subject_type TEXT NOT NULL,
  subject_id TEXT NOT NULL,
  event_type TEXT NOT NULL,
  payload_json TEXT NOT NULL CHECK (json_valid(payload_json)),
  created_at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX event_journal_subject_idx ON event_journal(subject_type, subject_id, sequence);

CREATE TABLE audit_checkpoints (
  through_sequence INTEGER PRIMARY KEY CHECK (through_sequence >= 1),
  chain_hash TEXT NOT NULL CHECK (length(chain_hash) = 64),
  created_at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE audit_events (
  sequence INTEGER PRIMARY KEY AUTOINCREMENT,
  id TEXT NOT NULL UNIQUE,
  actor_kind TEXT NOT NULL CHECK (actor_kind IN ('member','system')),
  principal_id TEXT REFERENCES workspace_members(principal_id),
  session_id TEXT,
  action TEXT NOT NULL,
  subject_type TEXT NOT NULL,
  subject_id TEXT,
  outcome TEXT NOT NULL CHECK (outcome IN ('allowed','denied','failed','unknown')),
  details_json TEXT NOT NULL CHECK (json_valid(details_json)),
  created_at_ms INTEGER NOT NULL,
  previous_hash TEXT NOT NULL CHECK (length(previous_hash) = 64),
  entry_hash TEXT NOT NULL UNIQUE CHECK (length(entry_hash) = 64),
  CHECK (actor_kind <> 'member' OR principal_id IS NOT NULL)
) STRICT;
CREATE INDEX audit_time_idx ON audit_events(created_at_ms DESC, sequence);
CREATE TRIGGER audit_chain_continues BEFORE INSERT ON audit_events
  WHEN new.previous_hash <> coalesce(
    (SELECT entry_hash FROM audit_events ORDER BY sequence DESC LIMIT 1),
    (SELECT chain_hash FROM audit_checkpoints ORDER BY through_sequence DESC LIMIT 1),
    '0000000000000000000000000000000000000000000000000000000000000000')
BEGIN
  SELECT RAISE(ABORT, 'audit chain is broken');
END;
CREATE TRIGGER audit_no_update BEFORE UPDATE ON audit_events
BEGIN
  SELECT RAISE(ABORT, 'audit events are append-only');
END;
CREATE TRIGGER audit_delete_after_checkpoint BEFORE DELETE ON audit_events
  WHEN old.sequence > coalesce((SELECT max(through_sequence) FROM audit_checkpoints), 0)
BEGIN
  SELECT RAISE(ABORT, 'audit events need a checkpoint before removal');
END;
```

## Aturan integritas dan transaksi kerja

| Operasi | Invarian |
| --- | --- |
| Masuk dan verifikasi | Tulis principal, tenant, dan grant dari `userinfo` dalam satu transaksi registry. Tenant yang tidak lagi disebut diubah ke `revoked`, tidak dihapus. Sesi yang sudah ditutup tidak dapat dihidupkan lagi, login baru membuat baris baru. |
| Provision workspace | Periksa grant tenant aktif, buat registry `provisioning`, simpan DEK ke vault, bootstrap file database terenkripsi, cocokkan `workspace_meta`, tulis owner, lalu aktifkan registry. Baris registry ditulis paling dulu, sehingga proses yang mati di langkah mana pun selalu meninggalkan jejak. Membuka workspace itu melanjutkan langkah yang belum lengkap. DEK yang hilang padahal file sudah ada tidak pernah diganti dengan yang baru. |
| Hentikan otomasi | Ubah `engaged` dan naikkan `epoch` dalam satu commit sebelum memberi tahu worker. Semua approval dengan epoch lama kehilangan daya. Nilai awal instalasi baru adalah berhenti, dan setiap kali aplikasi dimulai COSMUS menekannya lagi. Bila commit-nya gagal, misalnya karena disk penuh, penghentian tetap berlaku di memori, dan pelepasan berikutnya harus berhasil menuliskannya lebih dulu. `reason` berisi kata tetap: `user`, `app_locked`, `app_started`, `session_replaced`, alasan sesi berakhir, `audit_broken`, atau `retried`. Melepas penghentian, membuka kunci aplikasi, dan memulihkan cadangan membutuhkan bukti kehadiran tingkat perangkat yang dicatat di `security_events` registry. |
| Prasyarat | `task_dependencies` memperkuat relasi dalam satu proyek. Service memeriksa siklus di transaksi yang menulis perubahan. Run hanya boleh antre saat semua prasyarat disetujui. |
| Transaksi tulis | Dimulai dengan `BEGIN IMMEDIATE`. Dua penulis karena itu saling menunggu sampai batas waktunya, bukan gagal di tengah jalan. Pembacaan yang harus melihat satu keadaan memakai transaksi baca tersendiri. |
| Jadwal | `schedule_fires` dan yang dibuatnya ditulis dalam satu transaksi. Kunci utamanya menolak saat yang sama dipakai dua kali. |
| Klaim run | Update bersyarat dari `queued`, tulis perubahan tugas dan event dalam transaksi, lalu mulai kerja setelah commit. Gunakan indeks satu run aktif, idempotency key, dan optimistic `tasks.version`. |
| Simpan hasil | Tulis satu `task_results` per run terminal berhasil dan ubah tugas ke `review` dalam transaksi. Run lama tetap immutable ketika revisi dijalankan. Cuplikan konteks memakai offset Unicode scalar dari versi dokumen. |
| Persetujuan | Verifikasi reviewer, run sukses yang sedang ditinjau, dan versi tugas. Tulis `task_reviews`, `xp_events` berbasis snapshot, versi tugas, dan event dalam satu transaksi. Satu keputusan per run, satu XP persetujuan per tugas. |
| Dispatch model | Simpan row `prepared` dahulu. Transisi dispatch dicatat sebelum I/O. Service memeriksa route, sesi, anggota aktif, dan kebijakan egress di transaksi yang sama dengan transisinya. Untuk rute cloud, trigger menolak dispatch tanpa `egress_approvals` yang cocok dengan digest run. Tugas aturan lokal hanya punya `task_runs`, hasil, dan audit. |
| Pemakaian | Normalisasi input dan output ke dua kategori saling lepas. Cache dan reasoning hanya dimasukkan sebagai subset bila pemetaan adapter terbukti. Simpan angka vendor teredaksi pada `raw_usage_json`. Upsert dengan pemeriksaan isi berdasarkan call ID dan commit bersama `usage_state`. Konflik data masuk rekonsiliasi. |
| Pemulihan | Tanda proses berhenti setelah dispatch adalah panggilan belum pasti. Tampilkan `unknown` sampai ada receipt yang sah. Penghitungan total hanya membaca receipt aktual. Pekerjaan ulang memiliki ID panggilan baru. |
| Konten dan file | Kueri FTS menggabungkan `document_versions` dan `documents` dengan project scope serta filter versi aktif. Tenant aktif ditentukan sebelum membuka lokasi artefak. |
| Audit | Tulis dalam transaksi yang sama dengan perubahan yang dicatat. `entry_hash` adalah HMAC-SHA256 dengan kunci audit atas isi baris dan `previous_hash`. Verifikasi rantai saat workspace dibuka dan sebelum ekspor. |
| Cadangan dan retensi | Buat snapshot konsisten via Backup API ke file terenkripsi. Bungkus DEK dengan kunci dari passphrase. Sertakan versi skema dan manifest file. Pulihkan ke workspace staging lalu cek FK, integritas, rantai audit, dan kecocokan akun SSO serta tenant. Setelah pemulihan, semua target otomasi, workflow aktif, approval, dan pairing Telegram dimatikan. Untuk baseline, retensi inbox 30 hari dan audit 90 hari. Audit lama dihapus hanya setelah `audit_checkpoints` mencatat hash terakhirnya. Simpan ledger kerja, keputusan, dan XP bersama riwayat proyek. |

Sumber event untuk UI dapat diputar ulang dari `event_journal.sequence`. Penghapusan event lama menuntut snapshot baru jika cursor sudah terlewat. Event visual rutin memakai buffer proses. Gunakan `EXPLAIN QUERY PLAN` untuk memastikan jalur umum kasus tugas, ledger, dan role menggunakan indeks sesuai filter.

### Format cadangan

Satu file berisi satu workspace.

| Bagian | Isi |
| --- | --- |
| 8 byte | `COSMUSB1` |
| 4 byte | Panjang kepala, big-endian, paling banyak 16 MiB |
| Kepala | Salt 16 byte, nonce 24 byte, lalu DEK dan manifest JSON yang dikunci XChaCha20-Poly1305. Kuncinya Argon2id dari passphrase: 64 MiB, 3 putaran, 1 jalur. `COSMUSB1` ikut diautentikasi. |
| Isi | `workspace.db` lalu setiap artefak, berurutan menurut manifest. Semuanya sudah terenkripsi dengan DEK. |

Manifest memuat ID workspace, issuer, tenant, judul, pembuat, waktu, serta nama, ukuran, dan SHA-256 tiap file. Manifest ikut terkunci, jadi file cadangan tidak memperlihatkan nama organisasi atau judul kepada orang tanpa passphrase. Passphrase paling sedikit 12 karakter dengan 5 karakter berbeda. Mengubah ongkos Argon2id membuat cadangan lama tidak terbuka, sehingga perubahan itu membutuhkan penanda format baru.

Pemulihan berjalan dengan urutan tetap:

1. Buka kepala dengan passphrase, lalu salin file ke `pemulihan/` sambil memeriksa ukuran dan SHA-256.
2. Buka database staging, lalu periksa ikatan, skema, integritas, foreign key, dan rantai audit.
3. Cocokkan pembuat dengan akun yang sedang masuk, dan tenant dengan grant yang aktif.
4. Tolak bila workspace yang sama di perangkat ini masih bisa dibuka, atau bila pemulihnya bukan `owner` di dalamnya.
5. Matikan semua wewenang dan batalkan run yang antre atau berjalan.
6. Simpan DEK ke vault, sisihkan folder lama, pindahkan folder staging, dan terakhir tulis rutenya di registry. Proses yang mati di tengah tidak meninggalkan workspace kosong di daftar.

## SQL ekstensi otomasi, notifikasi, dan Telegram

Jalankan sesudah skema workspace inti. Scope approval ini melindungi tindakan pada perangkat. `task_reviews` tetap menjadi keputusan atas hasil kerja dan sumber XP. Trigger di bawah adalah lapis kedua. Lapis pertama tetap pemeriksaan service, sehingga satu kesalahan kode tidak cukup untuk menjalankan aksi tanpa persetujuan.

```sql
CREATE TABLE automation_targets (
  id TEXT PRIMARY KEY,
  platform TEXT NOT NULL CHECK (platform IN ('windows','linux','macos')),
  app_identity TEXT NOT NULL,
  signer_identity TEXT,
  binary_digest TEXT CHECK (binary_digest IS NULL OR length(binary_digest) = 64),
  sensitivity TEXT NOT NULL CHECK (sensitivity IN ('standard','blocked')),
  display_name TEXT NOT NULL,
  capabilities_json TEXT NOT NULL CHECK (json_valid(capabilities_json)),
  allowed_actions_json TEXT NOT NULL CHECK (json_valid(allowed_actions_json)),
  grant_version INTEGER NOT NULL DEFAULT 1 CHECK (grant_version >= 1),
  reviewed_by TEXT NOT NULL REFERENCES workspace_members(principal_id),
  grant_proof_id TEXT REFERENCES presence_proofs(id),
  enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0,1)),
  updated_at_ms INTEGER NOT NULL,
  UNIQUE (platform, app_identity),
  CHECK (enabled = 0 OR (sensitivity = 'standard' AND grant_proof_id IS NOT NULL)),
  CHECK (enabled = 0 OR signer_identity IS NOT NULL OR binary_digest IS NOT NULL)
) STRICT;

CREATE TABLE notification_sources (
  id TEXT PRIMARY KEY,
  source_kind TEXT NOT NULL CHECK (source_kind IN ('os','connector','app')),
  source_key TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('disabled','active','permission_required','unsupported')),
  policy_json TEXT NOT NULL CHECK (json_valid(policy_json)),
  updated_at_ms INTEGER NOT NULL,
  UNIQUE (source_kind, source_key)
) STRICT;

CREATE TABLE inbox_notifications (
  id TEXT PRIMARY KEY,
  source_id TEXT NOT NULL REFERENCES notification_sources(id),
  dedupe_key TEXT NOT NULL,
  source_app TEXT NOT NULL,
  category TEXT NOT NULL,
  summary_redacted TEXT,
  state TEXT NOT NULL CHECK (state IN ('unread','read','dismissed')),
  received_at_ms INTEGER NOT NULL,
  expires_at_ms INTEGER NOT NULL,
  UNIQUE (source_id, dedupe_key),
  CHECK (expires_at_ms > received_at_ms)
) STRICT;
CREATE INDEX inbox_notifications_recent_idx ON inbox_notifications(state, received_at_ms DESC, id);
CREATE INDEX inbox_notifications_expiry_idx ON inbox_notifications(expires_at_ms);

CREATE TABLE automation_workflows (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  slug TEXT NOT NULL UNIQUE,
  title TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('draft','active','archived')),
  active_version_id TEXT,
  version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
  updated_at_ms INTEGER NOT NULL,
  FOREIGN KEY (active_version_id, id) REFERENCES workflow_versions(id, workflow_id),
  CHECK (state <> 'active' OR active_version_id IS NOT NULL)
) STRICT;

CREATE TABLE workflow_versions (
  id TEXT PRIMARY KEY,
  workflow_id TEXT NOT NULL REFERENCES automation_workflows(id),
  version_number INTEGER NOT NULL CHECK (version_number >= 1),
  created_by TEXT NOT NULL REFERENCES workspace_members(principal_id),
  authored_via TEXT NOT NULL CHECK (authored_via IN ('user','model_suggestion','import')),
  reviewed_by TEXT REFERENCES workspace_members(principal_id),
  reviewed_at_ms INTEGER,
  definition_json TEXT NOT NULL CHECK (json_valid(definition_json)),
  definition_digest TEXT NOT NULL CHECK (length(definition_digest) = 64),
  created_at_ms INTEGER NOT NULL,
  UNIQUE (workflow_id, version_number),
  UNIQUE (id, workflow_id),
  CHECK ((reviewed_by IS NULL) = (reviewed_at_ms IS NULL))
) STRICT;
CREATE TRIGGER workflow_versions_immutable
  BEFORE UPDATE OF id, workflow_id, version_number, created_by, authored_via, definition_json, definition_digest ON workflow_versions
BEGIN
  SELECT RAISE(ABORT, 'workflow versions are immutable');
END;
CREATE TRIGGER workflow_activation_needs_review BEFORE UPDATE OF state, active_version_id ON automation_workflows
  WHEN new.state = 'active' AND NOT EXISTS (
    SELECT 1 FROM workflow_versions WHERE id = new.active_version_id AND reviewed_by IS NOT NULL
  )
BEGIN
  SELECT RAISE(ABORT, 'a person must review the version first');
END;
CREATE TRIGGER workflows_start_as_draft BEFORE INSERT ON automation_workflows WHEN new.state <> 'draft'
BEGIN
  SELECT RAISE(ABORT, 'a workflow starts as draft');
END;

CREATE TABLE notification_rules (
  id TEXT PRIMARY KEY,
  source_id TEXT REFERENCES notification_sources(id),
  rule_version INTEGER NOT NULL CHECK (rule_version >= 1),
  filter_json TEXT NOT NULL CHECK (json_valid(filter_json)),
  effect TEXT NOT NULL CHECK (effect IN ('triage','draft_task','propose_workflow','report_metadata')),
  workflow_version_id TEXT REFERENCES workflow_versions(id),
  cooldown_ms INTEGER NOT NULL CHECK (cooldown_ms >= 0),
  enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0,1)),
  CHECK (effect <> 'propose_workflow' OR workflow_version_id IS NOT NULL)
) STRICT;
CREATE INDEX notification_rules_enabled_idx ON notification_rules(enabled, source_id);

CREATE TABLE notification_rule_matches (
  notification_id TEXT NOT NULL REFERENCES inbox_notifications(id) ON DELETE CASCADE,
  rule_id TEXT NOT NULL REFERENCES notification_rules(id),
  rule_version INTEGER NOT NULL,
  outcome_ref TEXT,
  matched_at_ms INTEGER NOT NULL,
  PRIMARY KEY (notification_id, rule_id, rule_version)
) STRICT;

CREATE TABLE workflow_runs (
  id TEXT PRIMARY KEY,
  workflow_version_id TEXT NOT NULL REFERENCES workflow_versions(id),
  requested_by TEXT REFERENCES workspace_members(principal_id),
  origin TEXT NOT NULL CHECK (origin IN ('desktop','telegram','notification')),
  origin_notification_id TEXT REFERENCES inbox_notifications(id) ON DELETE SET NULL,
  status TEXT NOT NULL CHECK (status IN ('draft','pending_approval','queued','running','succeeded','blocked','failed','cancelled','needs_confirmation')),
  plan_json TEXT NOT NULL CHECK (json_valid(plan_json)),
  plan_digest TEXT NOT NULL CHECK (length(plan_digest) = 64),
  policy_version INTEGER NOT NULL,
  kill_switch_epoch INTEGER NOT NULL CHECK (kill_switch_epoch >= 1),
  version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
  created_at_ms INTEGER NOT NULL,
  finished_at_ms INTEGER,
  CHECK (origin = 'notification' OR requested_by IS NOT NULL)
) STRICT;
CREATE TRIGGER workflow_runs_start_unapproved BEFORE INSERT ON workflow_runs
  WHEN new.status NOT IN ('draft','pending_approval')
BEGIN
  SELECT RAISE(ABORT, 'a workflow run starts without approval');
END;
CREATE TRIGGER workflow_runs_plan_immutable
  BEFORE UPDATE OF id, workflow_version_id, origin, plan_json, plan_digest, policy_version, kill_switch_epoch ON workflow_runs
BEGIN
  SELECT RAISE(ABORT, 'a planned run is immutable');
END;
CREATE INDEX workflow_runs_status_idx ON workflow_runs(status, created_at_ms DESC);
CREATE INDEX workflow_runs_version_idx ON workflow_runs(workflow_version_id, created_at_ms DESC);

CREATE TABLE workflow_step_runs (
  id TEXT PRIMARY KEY,
  workflow_run_id TEXT NOT NULL REFERENCES workflow_runs(id),
  ordinal INTEGER NOT NULL CHECK (ordinal >= 1),
  action_key TEXT NOT NULL CHECK (action_key IN ('app.launch','window.focus','ui.read','ui.set_text','ui.invoke','task.run_model')),
  risk TEXT NOT NULL CHECK (risk IN ('read_only','ui_write','external_send')),
  target_id TEXT REFERENCES automation_targets(id),
  target_grant_version INTEGER,
  parameters_digest TEXT NOT NULL CHECK (length(parameters_digest) = 64),
  scope_digest TEXT NOT NULL CHECK (length(scope_digest) = 64),
  linked_task_run_id TEXT UNIQUE REFERENCES task_runs(id),
  status TEXT NOT NULL CHECK (status IN ('pending','awaiting_approval','ready','dispatching','verified','blocked','failed','cancelled','needs_confirmation')),
  evidence_json TEXT NOT NULL CHECK (json_valid(evidence_json)),
  started_at_ms INTEGER,
  finished_at_ms INTEGER,
  UNIQUE (workflow_run_id, ordinal),
  UNIQUE (id, workflow_run_id),
  CHECK (ordinal <= 20),
  CHECK (action_key IN ('ui.read','task.run_model') OR risk <> 'read_only'),
  CHECK (action_key = 'task.run_model' OR (target_id IS NOT NULL AND target_grant_version IS NOT NULL))
) STRICT;
CREATE TRIGGER workflow_steps_start_pending BEFORE INSERT ON workflow_step_runs WHEN new.status <> 'pending'
BEGIN
  SELECT RAISE(ABORT, 'a step starts as pending');
END;
CREATE TRIGGER workflow_steps_scope_immutable
  BEFORE UPDATE OF id, workflow_run_id, ordinal, action_key, risk, target_id, target_grant_version, parameters_digest, scope_digest
  ON workflow_step_runs
BEGIN
  SELECT RAISE(ABORT, 'an approved scope is immutable');
END;
CREATE TRIGGER workflow_steps_no_replay BEFORE UPDATE OF status ON workflow_step_runs
  WHEN (old.status = 'dispatching' AND new.status NOT IN ('verified','failed','needs_confirmation'))
    OR (old.status = 'needs_confirmation' AND new.status NOT IN ('verified','failed'))
    OR old.status IN ('verified','failed','cancelled','blocked')
    OR (new.status = 'dispatching' AND old.status <> 'ready')
BEGIN
  SELECT RAISE(ABORT, 'a step cannot be replayed or skipped ahead');
END;

CREATE TABLE approval_requests (
  id TEXT PRIMARY KEY,
  workflow_run_id TEXT NOT NULL REFERENCES workflow_runs(id),
  step_run_id TEXT,
  scope_kind TEXT NOT NULL CHECK (scope_kind IN ('plan','step')),
  risk TEXT NOT NULL CHECK (risk IN ('read_only','ui_write','external_send')),
  plan_digest TEXT NOT NULL CHECK (length(plan_digest) = 64),
  scope_digest TEXT NOT NULL CHECK (length(scope_digest) = 64),
  state TEXT NOT NULL CHECK (state IN ('pending','approved','rejected','expired','consumed','revoked')),
  allow_telegram INTEGER NOT NULL DEFAULT 0 CHECK (allow_telegram IN (0,1)),
  session_id TEXT NOT NULL,
  kill_switch_epoch INTEGER NOT NULL CHECK (kill_switch_epoch >= 1),
  created_at_ms INTEGER NOT NULL,
  expires_at_ms INTEGER NOT NULL,
  consumed_at_ms INTEGER,
  FOREIGN KEY (step_run_id, workflow_run_id) REFERENCES workflow_step_runs(id, workflow_run_id),
  CHECK (allow_telegram = 0 OR risk = 'read_only'),
  CHECK (expires_at_ms > created_at_ms AND expires_at_ms - created_at_ms <= 300000),
  CHECK ((state = 'consumed') = (consumed_at_ms IS NOT NULL)),
  CHECK (consumed_at_ms IS NULL OR consumed_at_ms BETWEEN created_at_ms AND expires_at_ms),
  CHECK ((scope_kind = 'plan' AND step_run_id IS NULL) OR (scope_kind = 'step' AND step_run_id IS NOT NULL))
) STRICT;
CREATE INDEX approval_requests_pending_idx ON approval_requests(state, expires_at_ms);

CREATE TRIGGER approval_requests_match_scope BEFORE INSERT ON approval_requests
  WHEN new.state <> 'pending'
    OR NOT EXISTS (
      SELECT 1 FROM workflow_runs r WHERE r.id = new.workflow_run_id
        AND r.plan_digest = new.plan_digest AND r.kill_switch_epoch = new.kill_switch_epoch)
    OR (new.scope_kind = 'step' AND NOT EXISTS (
      SELECT 1 FROM workflow_step_runs s WHERE s.id = new.step_run_id
        AND s.risk = new.risk AND s.scope_digest = new.scope_digest))
    OR (new.scope_kind = 'plan' AND new.risk = 'read_only' AND EXISTS (
      SELECT 1 FROM workflow_step_runs s WHERE s.workflow_run_id = new.workflow_run_id AND s.risk <> 'read_only'))
BEGIN
  SELECT RAISE(ABORT, 'approval request does not match the plan');
END;
CREATE TRIGGER approval_requests_scope_immutable
  BEFORE UPDATE OF id, workflow_run_id, step_run_id, scope_kind, risk, plan_digest, scope_digest, allow_telegram,
    session_id, kill_switch_epoch, created_at_ms, expires_at_ms ON approval_requests
BEGIN
  SELECT RAISE(ABORT, 'an approval scope is immutable');
END;

CREATE TABLE approval_decisions (
  approval_id TEXT PRIMARY KEY REFERENCES approval_requests(id),
  principal_id TEXT NOT NULL REFERENCES workspace_members(principal_id),
  session_id TEXT NOT NULL,
  channel TEXT NOT NULL CHECK (channel IN ('desktop','telegram')),
  decision TEXT NOT NULL CHECK (decision IN ('approve','reject')),
  presence_proof_id TEXT REFERENCES presence_proofs(id),
  plan_digest TEXT NOT NULL CHECK (length(plan_digest) = 64),
  scope_digest TEXT NOT NULL CHECK (length(scope_digest) = 64),
  decided_at_ms INTEGER NOT NULL,
  note TEXT NOT NULL DEFAULT ''
) STRICT;
CREATE TRIGGER approval_decision_matches_request BEFORE INSERT ON approval_decisions
  WHEN NOT EXISTS (
    SELECT 1 FROM approval_requests a
    JOIN workspace_members m ON m.principal_id = new.principal_id AND m.active = 1
      AND m.role IN ('owner','admin','reviewer')
    WHERE a.id = new.approval_id AND a.state = 'pending' AND a.session_id = new.session_id
      AND a.plan_digest = new.plan_digest AND a.scope_digest = new.scope_digest
      AND new.decided_at_ms BETWEEN a.created_at_ms AND a.expires_at_ms
  )
BEGIN
  SELECT RAISE(ABORT, 'decision does not match a pending approval');
END;
CREATE TRIGGER approval_telegram_scope BEFORE INSERT ON approval_decisions
  WHEN new.channel = 'telegram' AND NOT EXISTS (
    SELECT 1 FROM approval_requests
    WHERE id = new.approval_id AND risk = 'read_only' AND allow_telegram = 1
  )
BEGIN
  SELECT RAISE(ABORT, 'telegram approval outside scope');
END;
CREATE TRIGGER approval_write_needs_presence BEFORE INSERT ON approval_decisions
  WHEN new.decision = 'approve'
    AND (SELECT risk FROM approval_requests WHERE id = new.approval_id) <> 'read_only'
    AND NOT EXISTS (
      SELECT 1 FROM approval_requests a
      JOIN presence_proofs p ON p.id = new.presence_proof_id
      WHERE a.id = new.approval_id AND new.channel = 'desktop'
        AND p.principal_id = new.principal_id AND p.session_id = new.session_id
        AND new.decided_at_ms BETWEEN p.verified_at_ms AND p.expires_at_ms
        AND ((a.scope_kind = 'step' AND a.risk = 'external_send'
              AND p.purpose = 'external_send' AND p.subject_id = a.id)
          OR (NOT (a.scope_kind = 'step' AND a.risk = 'external_send')
              AND p.purpose = 'automation_run' AND p.subject_id = a.workflow_run_id))
    )
BEGIN
  SELECT RAISE(ABORT, 'this approval needs proof that the person is present');
END;
CREATE TRIGGER approval_decisions_no_update BEFORE UPDATE ON approval_decisions
BEGIN
  SELECT RAISE(ABORT, 'decisions are final');
END;
CREATE TRIGGER approval_decisions_no_delete BEFORE DELETE ON approval_decisions
BEGIN
  SELECT RAISE(ABORT, 'decisions are final');
END;
CREATE TRIGGER approval_state_follows_decision BEFORE UPDATE OF state ON approval_requests
  WHEN NOT (
    (old.state = 'pending' AND new.state IN ('expired','revoked'))
    OR (old.state = 'pending' AND new.state = 'approved'
      AND EXISTS (SELECT 1 FROM approval_decisions WHERE approval_id = old.id AND decision = 'approve'))
    OR (old.state = 'pending' AND new.state = 'rejected'
      AND EXISTS (SELECT 1 FROM approval_decisions WHERE approval_id = old.id AND decision = 'reject'))
    OR (old.state = 'approved' AND new.state IN ('consumed','expired','revoked'))
  )
BEGIN
  SELECT RAISE(ABORT, 'approval state needs a matching decision');
END;

CREATE TRIGGER step_dispatch_needs_plan BEFORE UPDATE OF status ON workflow_step_runs
  WHEN new.status = 'dispatching' AND NOT EXISTS (
    SELECT 1 FROM workflow_runs r
    JOIN approval_requests a ON a.workflow_run_id = r.id AND a.scope_kind = 'plan'
      AND a.state = 'consumed' AND a.plan_digest = r.plan_digest AND a.kill_switch_epoch = r.kill_switch_epoch
    WHERE r.id = new.workflow_run_id AND r.status = 'running'
  )
BEGIN
  SELECT RAISE(ABORT, 'dispatch requires an approved plan');
END;
CREATE TRIGGER step_dispatch_needs_own_approval BEFORE UPDATE OF status ON workflow_step_runs
  WHEN new.status = 'dispatching' AND new.risk <> 'read_only' AND NOT EXISTS (
    SELECT 1 FROM approval_requests a
    JOIN approval_decisions d ON d.approval_id = a.id AND d.decision = 'approve' AND d.channel = 'desktop'
    WHERE a.step_run_id = new.id AND a.scope_kind = 'step' AND a.state = 'consumed'
      AND a.risk = new.risk AND a.scope_digest = new.scope_digest
  )
BEGIN
  SELECT RAISE(ABORT, 'write dispatch requires its own desktop approval');
END;
CREATE TRIGGER step_dispatch_needs_live_target BEFORE UPDATE OF status ON workflow_step_runs
  WHEN new.status = 'dispatching' AND new.target_id IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM automation_targets t
    WHERE t.id = new.target_id AND t.enabled = 1 AND t.grant_version = new.target_grant_version
  )
BEGIN
  SELECT RAISE(ABORT, 'the target grant changed or is disabled');
END;

CREATE TABLE telegram_connections (
  id TEXT PRIMARY KEY,
  bot_account_id TEXT NOT NULL UNIQUE,
  secret_ref TEXT NOT NULL,
  report_policy_json TEXT NOT NULL CHECK (json_valid(report_policy_json)),
  state TEXT NOT NULL CHECK (state IN ('disabled','pairing','active','revoked','blocked')),
  next_update_offset INTEGER NOT NULL DEFAULT 0 CHECK (next_update_offset >= 0),
  updated_at_ms INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX telegram_one_active_idx ON telegram_connections(state) WHERE state = 'active';

CREATE TABLE telegram_pairings (
  id TEXT PRIMARY KEY,
  connection_id TEXT NOT NULL REFERENCES telegram_connections(id),
  principal_id TEXT NOT NULL REFERENCES workspace_members(principal_id),
  chat_id TEXT NOT NULL,
  telegram_user_id TEXT NOT NULL,
  grant_read_approval INTEGER NOT NULL DEFAULT 0 CHECK (grant_read_approval IN (0,1)),
  paired_proof_id TEXT NOT NULL REFERENCES presence_proofs(id),
  state TEXT NOT NULL CHECK (state IN ('active','revoked')),
  paired_at_ms INTEGER NOT NULL,
  UNIQUE (id, connection_id),
  UNIQUE (connection_id, chat_id),
  UNIQUE (connection_id, telegram_user_id)
) STRICT;

CREATE TABLE telegram_updates (
  connection_id TEXT NOT NULL REFERENCES telegram_connections(id),
  update_id INTEGER NOT NULL CHECK (update_id >= 0),
  pairing_id TEXT,
  status TEXT NOT NULL CHECK (status IN ('accepted','rejected','ignored')),
  request_digest TEXT NOT NULL,
  result_ref TEXT,
  handled_at_ms INTEGER NOT NULL,
  PRIMARY KEY (connection_id, update_id),
  FOREIGN KEY (pairing_id, connection_id) REFERENCES telegram_pairings(id, connection_id)
) STRICT;

CREATE TABLE telegram_callback_grants (
  opaque_id_digest TEXT PRIMARY KEY CHECK (length(opaque_id_digest) = 64),
  pairing_id TEXT NOT NULL REFERENCES telegram_pairings(id),
  approval_id TEXT NOT NULL REFERENCES approval_requests(id),
  decision TEXT NOT NULL CHECK (decision IN ('approve','reject')),
  expires_at_ms INTEGER NOT NULL,
  used_at_ms INTEGER
) STRICT;
CREATE INDEX telegram_callback_expiry_idx ON telegram_callback_grants(expires_at_ms);

CREATE TABLE telegram_outbox (
  id TEXT PRIMARY KEY,
  pairing_id TEXT NOT NULL REFERENCES telegram_pairings(id),
  dedupe_key TEXT NOT NULL,
  report_redacted_json TEXT NOT NULL CHECK (json_valid(report_redacted_json)),
  status TEXT NOT NULL CHECK (status IN ('queued','sending','sent','unknown','failed','cancelled')),
  attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
  telegram_message_id TEXT,
  next_attempt_at_ms INTEGER NOT NULL,
  created_at_ms INTEGER NOT NULL,
  UNIQUE (pairing_id, dedupe_key)
) STRICT;
CREATE INDEX telegram_outbox_dispatch_idx ON telegram_outbox(status, next_attempt_at_ms);
```

## SQL pekerjaan

Migrasi ketiga workspace. `template_key` menentukan jenis pekerjaan dan imbalannya. `char_count` menghindari pembacaan seluruh isi dokumen untuk daftar. `backup_state` mencatat apakah pemilik sudah membuat cadangan atau memilih melanjutkan tanpa cadangan.

`task_runs.snapshot_json` memuat `template`, `title`, `instructions`, `agent_name`, `inputs` berisi rujukan hasil tugas pendahulu, dan `revises` berisi ID run yang diminta revisi. Isi hasil dan catatan tidak disalin, melainkan dibaca dari baris aslinya yang tidak bisa berubah.

Trigger-nya menjaga empat hal: status tugas dan run hanya berpindah menurut urutan yang sah, run menunggu prasyaratnya, panggilan model dikirim satu kali, dan riwayat yang menjadi dasar XP serta pemakaian tidak dapat diubah.

```sql
ALTER TABLE tasks ADD COLUMN template_key TEXT NOT NULL DEFAULT 'general'
  CHECK (template_key IN ('general','brief','script','checklist'));
UPDATE tasks SET template_key = 'checklist' WHERE execution_kind = 'rules';
ALTER TABLE document_versions ADD COLUMN char_count INTEGER NOT NULL DEFAULT 0 CHECK (char_count >= 0);
UPDATE document_versions SET char_count = length(content_text);
ALTER TABLE workspace_preferences ADD COLUMN backup_state TEXT NOT NULL DEFAULT 'none'
  CHECK (backup_state IN ('none','declined','made'));
ALTER TABLE workspace_preferences ADD COLUMN backed_up_at_ms INTEGER;

CREATE TRIGGER tasks_follow_the_path BEFORE UPDATE OF status ON tasks
  WHEN new.status <> old.status AND NOT (
    (old.status = 'draft' AND new.status IN ('ready','archived'))
    OR (old.status = 'ready' AND new.status IN ('draft','queued','archived'))
    OR (old.status = 'queued' AND new.status IN ('running','ready','revision_requested'))
    OR (old.status = 'running' AND new.status IN ('review','ready','revision_requested'))
    OR (old.status = 'review' AND new.status IN ('approved','revision_requested'))
    OR (old.status = 'revision_requested' AND new.status IN ('queued','archived'))
    OR (old.status = 'approved' AND new.status = 'archived')
  )
BEGIN
  SELECT RAISE(ABORT, 'a task cannot skip a step');
END;
CREATE TRIGGER task_runs_need_prerequisites BEFORE INSERT ON task_runs
  WHEN EXISTS (
    SELECT 1 FROM task_dependencies d WHERE d.task_id = new.task_id AND NOT EXISTS (
      SELECT 1 FROM task_reviews rv WHERE rv.task_id = d.prerequisite_task_id AND rv.decision = 'approved')
  )
BEGIN
  SELECT RAISE(ABORT, 'every prerequisite must be approved first');
END;
CREATE TRIGGER task_runs_end_once BEFORE UPDATE OF status ON task_runs
  WHEN old.status IN ('succeeded','failed','cancelled','interrupted')
BEGIN
  SELECT RAISE(ABORT, 'a finished run stays finished');
END;
CREATE TRIGGER model_calls_dispatch_once BEFORE UPDATE OF status ON model_calls
  WHEN new.status = 'dispatched'
    AND (old.status <> 'prepared' OR (SELECT status FROM task_runs WHERE id = new.run_id) <> 'running')
BEGIN
  SELECT RAISE(ABORT, 'a call is dispatched once, by a running run');
END;

CREATE TRIGGER document_versions_immutable BEFORE UPDATE ON document_versions
BEGIN
  SELECT RAISE(ABORT, 'document versions are immutable');
END;
CREATE TRIGGER run_context_immutable BEFORE UPDATE ON run_context
BEGIN
  SELECT RAISE(ABORT, 'the sources of a run are immutable');
END;
CREATE TRIGGER task_results_immutable BEFORE UPDATE ON task_results
BEGIN
  SELECT RAISE(ABORT, 'results are immutable');
END;
CREATE TRIGGER task_reviews_immutable BEFORE UPDATE ON task_reviews
BEGIN
  SELECT RAISE(ABORT, 'review decisions are immutable');
END;
CREATE TRIGGER task_reviews_stay BEFORE DELETE ON task_reviews
BEGIN
  SELECT RAISE(ABORT, 'review decisions are kept');
END;
CREATE TRIGGER xp_events_immutable BEFORE UPDATE ON xp_events
BEGIN
  SELECT RAISE(ABORT, 'XP events are immutable');
END;
CREATE TRIGGER xp_events_stay BEFORE DELETE ON xp_events
BEGIN
  SELECT RAISE(ABORT, 'XP events are kept');
END;
CREATE TRIGGER usage_receipts_immutable BEFORE UPDATE ON usage_receipts
BEGIN
  SELECT RAISE(ABORT, 'usage receipts are immutable');
END;
CREATE TRIGGER usage_receipts_stay BEFORE DELETE ON usage_receipts
BEGIN
  SELECT RAISE(ABORT, 'usage receipts are kept');
END;
```

## SQL pengiriman cloud

Migrasi workspace keempat, ditambahkan di M4. Koneksi ke provider disimpan di `model_profiles` dengan `route='cloud'`. `secret_ref` hanya nama entri di vault OS, dan isinya acak. `retry_at_ms` mencatat kapan provider membolehkan permintaan berikutnya.

`egress_digest` adalah SHA-256 dari host, path, query, badan permintaan, dan header bukan rahasia, masing-masing didahului panjangnya. Kunci API tidak ikut dihitung. Worker menyusun ulang permintaan dari salinan isi run, menghitung digest-nya lagi, lalu membandingkannya di transaksi yang menandai panggilan terkirim.

```sql
ALTER TABLE task_runs ADD COLUMN retry_at_ms INTEGER CHECK (retry_at_ms IS NULL OR retry_at_ms > 0);

CREATE TRIGGER workspace_preferences_cloud_proof BEFORE UPDATE OF egress_mode, cloud_proof_id ON workspace_preferences
  WHEN new.egress_mode = 'cloud_allowed' AND new.cloud_proof_id IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM presence_proofs WHERE id = new.cloud_proof_id AND purpose = 'enable_cloud'
  )
BEGIN
  SELECT RAISE(ABORT, 'cloud needs a presence proof for this purpose');
END;
CREATE TRIGGER model_profiles_change_is_visible
  BEFORE UPDATE OF route, provider_key, model_ref, secret_ref, region_key, parameters_json ON model_profiles
  WHEN new.version <= old.version
BEGIN
  SELECT RAISE(ABORT, 'a changed profile needs a new version');
END;
CREATE TRIGGER egress_approvals_own_run BEFORE INSERT ON egress_approvals
  WHEN NOT EXISTS (SELECT 1 FROM task_runs WHERE id = new.run_id AND requested_by = new.principal_id)
BEGIN
  SELECT RAISE(ABORT, 'only the requester approves what a run sends');
END;
CREATE TRIGGER egress_approvals_no_revival BEFORE UPDATE OF revoked_at_ms ON egress_approvals
  WHEN old.revoked_at_ms IS NOT NULL
BEGIN
  SELECT RAISE(ABORT, 'a revoked egress approval stays revoked');
END;
CREATE TRIGGER egress_approvals_stay BEFORE DELETE ON egress_approvals
BEGIN
  SELECT RAISE(ABORT, 'egress approvals are kept');
END;
CREATE TRIGGER model_calls_cloud_is_current BEFORE UPDATE OF status ON model_calls
  WHEN new.status = 'dispatched'
    AND (SELECT route FROM task_runs WHERE id = new.run_id) = 'cloud'
    AND NOT EXISTS (
      SELECT 1 FROM task_runs r
      JOIN workspace_members m ON m.principal_id = r.requested_by AND m.active = 1
        AND m.role IN ('owner','admin','operator')
      JOIN model_profiles p ON p.id = r.model_profile_id AND p.active = 1 AND p.version = r.profile_version
      WHERE r.id = new.run_id
    )
BEGIN
  SELECT RAISE(ABORT, 'cloud dispatch requires a current member and connection');
END;
```

## Perubahan skema run otomasi

Migrasi kelima untuk workspace. Paling banyak satu run otomasi yang sudah dimulai dan belum selesai, dan satu permintaan persetujuan yang terbuka untuk tiap rencana atau langkah. Mengaktifkan aplikasi membutuhkan bukti kehadiran untuk aplikasi itu sendiri, dan setiap perubahan izin aplikasi yang aktif menaikkan `grant_version`. Langkah hanya dikirim setelah semua langkah sebelumnya terverifikasi.

`workflow_runs.error_code` menyimpan alasan akhir run. Daftar katanya ada di [kontrak](04-api-contract.md#aplikasi-workflow-approval-dan-notifikasi). `workflow_step_runs.evidence_json` berisi salah satu dari ini:

| Isi | Arti |
| --- | --- |
| `{"text": "…", "is_cut": false}` | Teks yang dibaca langkah `ui.read`, paling banyak 8.000 karakter. `is_cut` bernilai benar bila sisanya dipotong. Teks ini tidak pernah masuk audit atau jurnal. |
| `{"confirmed_by": "<principal_id>"}` | Orang yang memastikan langkah yang hasilnya tidak pasti. |
| `{}` | Tidak ada yang perlu disimpan. |

```sql
ALTER TABLE workflow_runs ADD COLUMN started_at_ms INTEGER CHECK (started_at_ms IS NULL OR started_at_ms > 0);
ALTER TABLE workflow_runs ADD COLUMN error_code TEXT;

CREATE UNIQUE INDEX workflow_runs_one_started_idx ON workflow_runs((started_at_ms IS NOT NULL))
  WHERE started_at_ms IS NOT NULL AND finished_at_ms IS NULL;
CREATE UNIQUE INDEX approval_requests_one_open_idx ON approval_requests(workflow_run_id, coalesce(step_run_id, ''))
  WHERE state IN ('pending','approved');

CREATE TRIGGER automation_targets_new_grant_proof BEFORE INSERT ON automation_targets
  WHEN new.enabled = 1 AND NOT EXISTS (
    SELECT 1 FROM presence_proofs WHERE id = new.grant_proof_id AND purpose = 'grant_target' AND subject_id = new.id
  )
BEGIN
  SELECT RAISE(ABORT, 'a new target needs a presence proof for that target');
END;
CREATE TRIGGER automation_targets_grant_proof BEFORE UPDATE OF id, enabled, grant_proof_id ON automation_targets
  WHEN new.enabled = 1 AND NOT EXISTS (
    SELECT 1 FROM presence_proofs WHERE id = new.grant_proof_id AND purpose = 'grant_target' AND subject_id = new.id
  )
BEGIN
  SELECT RAISE(ABORT, 'enabling a target needs a presence proof for that target');
END;
CREATE TRIGGER automation_targets_change_is_visible
  BEFORE UPDATE OF platform, app_identity, signer_identity, binary_digest, allowed_actions_json, enabled ON automation_targets
  WHEN new.enabled = 1 AND new.grant_version <= old.grant_version
BEGIN
  SELECT RAISE(ABORT, 'a changed grant needs a new version');
END;
CREATE TRIGGER workflow_runs_start_once BEFORE UPDATE OF started_at_ms ON workflow_runs
  WHEN old.started_at_ms IS NOT NULL
BEGIN
  SELECT RAISE(ABORT, 'a run starts once');
END;
CREATE TRIGGER workflow_runs_end_once BEFORE UPDATE OF status, finished_at_ms ON workflow_runs
  WHEN old.status IN ('succeeded','blocked','failed','cancelled')
    OR (old.status = 'needs_confirmation' AND new.status NOT IN ('succeeded','blocked','failed','cancelled'))
BEGIN
  SELECT RAISE(ABORT, 'a finished run stays finished');
END;
CREATE TRIGGER workflow_steps_in_order BEFORE UPDATE OF status ON workflow_step_runs
  WHEN new.status = 'dispatching' AND EXISTS (
    SELECT 1 FROM workflow_step_runs s
    WHERE s.workflow_run_id = new.workflow_run_id AND s.ordinal < new.ordinal AND s.status <> 'verified'
  )
BEGIN
  SELECT RAISE(ABORT, 'earlier steps must be verified first');
END;
```

## Perubahan skema inbox notifikasi

Aturan yang diubah selalu mati dan naik versinya, sehingga orang yang berhak harus menyalakannya lagi. Trigger pada `workflow_runs` membuat notifikasi paling jauh mengusulkan: run baru ada setelah seseorang mengajukan usulan itu. `since_ms` mencatat kapan sumber dinyalakan atau terakhir dikosongkan, dan kejadian sebelum itu tidak masuk. `journal_cursor` adalah letak baca jurnal ruang kerja. `outcome` dan `reason_json` menyimpan hasil dan alasan sebuah aturan seperti keadaannya saat itu, walaupun aturannya kemudian diubah atau dihapus.

```sql
ALTER TABLE notification_sources ADD COLUMN journal_cursor INTEGER NOT NULL DEFAULT 0 CHECK (journal_cursor >= 0);
ALTER TABLE notification_sources ADD COLUMN since_ms INTEGER NOT NULL DEFAULT 0;
ALTER TABLE inbox_notifications ADD COLUMN priority TEXT NOT NULL DEFAULT 'normal' CHECK (priority IN ('quiet','normal','important'));
ALTER TABLE inbox_notifications ADD COLUMN subject_id TEXT;
ALTER TABLE notification_rules ADD COLUMN title TEXT NOT NULL DEFAULT '';
ALTER TABLE notification_rules ADD COLUMN project_id TEXT REFERENCES projects(id);
ALTER TABLE notification_rules ADD COLUMN priority TEXT CHECK (priority IS NULL OR priority IN ('quiet','important'));
ALTER TABLE notification_rules ADD COLUMN approved_by TEXT REFERENCES workspace_members(principal_id);
ALTER TABLE notification_rules ADD COLUMN removed INTEGER NOT NULL DEFAULT 0 CHECK (removed IN (0,1));
ALTER TABLE notification_rule_matches ADD COLUMN outcome TEXT NOT NULL DEFAULT 'marked' CHECK (outcome IN ('marked','drafted','proposed','cooling','over_quota','stale'));
ALTER TABLE notification_rule_matches ADD COLUMN reason_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(reason_json));
ALTER TABLE notification_rule_matches ADD COLUMN proposed_version_id TEXT;

CREATE TRIGGER inbox_needs_active_source BEFORE INSERT ON inbox_notifications
  WHEN NOT EXISTS (SELECT 1 FROM notification_sources WHERE id = new.source_id AND state = 'active')
BEGIN
  SELECT RAISE(ABORT, 'the notification source is not active');
END;
CREATE TRIGGER inbox_content_immutable
  BEFORE UPDATE OF id, source_id, dedupe_key, source_app, category, summary_redacted, received_at_ms, expires_at_ms, subject_id
  ON inbox_notifications
BEGIN
  SELECT RAISE(ABORT, 'a stored notification is immutable');
END;
CREATE TRIGGER notification_rules_start_disabled BEFORE INSERT ON notification_rules WHEN new.enabled = 1
BEGIN
  SELECT RAISE(ABORT, 'a rule starts disabled');
END;
CREATE TRIGGER notification_rules_need_an_admin BEFORE UPDATE OF enabled, approved_by, removed ON notification_rules
  WHEN new.enabled = 1 AND (new.removed = 1 OR NOT EXISTS (
    SELECT 1 FROM workspace_members WHERE principal_id = new.approved_by AND active = 1 AND role IN ('owner','admin')
  ))
BEGIN
  SELECT RAISE(ABORT, 'a rule is turned on by an active owner or admin');
END;
CREATE TRIGGER notification_rules_change_is_visible
  BEFORE UPDATE OF source_id, filter_json, effect, workflow_version_id, cooldown_ms, title, project_id, priority ON notification_rules
  WHEN new.enabled = 1 OR new.rule_version <= old.rule_version
BEGIN
  SELECT RAISE(ABORT, 'a changed rule needs a new version and is off');
END;
CREATE TRIGGER rule_matches_need_active_rule BEFORE INSERT ON notification_rule_matches
  WHEN NOT EXISTS (
    SELECT 1 FROM notification_rules r JOIN inbox_notifications n ON n.source_id = r.source_id
    WHERE r.id = new.rule_id AND n.id = new.notification_id AND r.enabled = 1 AND r.rule_version = new.rule_version
  )
BEGIN
  SELECT RAISE(ABORT, 'the rule is not active for this notification');
END;
CREATE TRIGGER rule_matches_final
  BEFORE UPDATE OF notification_id, rule_id, rule_version, outcome, reason_json, proposed_version_id, matched_at_ms
  ON notification_rule_matches
BEGIN
  SELECT RAISE(ABORT, 'a rule match is final');
END;
CREATE TRIGGER rule_proposals_used_once BEFORE UPDATE OF outcome_ref ON notification_rule_matches
  WHEN old.outcome_ref IS NOT NULL OR old.outcome <> 'proposed'
BEGIN
  SELECT RAISE(ABORT, 'a proposal is used once');
END;
CREATE TRIGGER workflow_runs_notification_only_proposes BEFORE INSERT ON workflow_runs
  WHEN new.origin = 'notification' AND (new.requested_by IS NULL OR NOT EXISTS (
    SELECT 1 FROM notification_rule_matches WHERE notification_id = new.origin_notification_id
      AND outcome = 'proposed' AND outcome_ref IS NULL AND proposed_version_id = new.workflow_version_id
  ))
BEGIN
  SELECT RAISE(ABORT, 'a notification only proposes a workflow');
END;
```

## Perubahan skema Telegram

Migrasi ketujuh workspace. Satu ruang kerja punya paling banyak satu bot yang hidup, dan satu bot punya paling banyak satu chat. `blocked_code` menyebut mengapa integrasi berhenti sendiri. `approval_proof_id` adalah bukti kehadiran terpisah untuk izin menyetujui dari chat, jadi memasangkan chat tidak ikut memberinya.

Trigger-nya menjaga empat hal: pairing dan izin menyetujui selalu punya bukti kehadiran sendiri dari owner atau admin, tombol hanya ada untuk persetujuan baca-saja yang diizinkan dan berlaku sekali, run dari chat selalu menunggu persetujuan, dan pesan keluar sekali dari bot yang aktif. Tabel `notification_rule_matches` dibangun ulang karena SQLite tidak bisa menambah kata baru, yaitu `relayed`, pada `CHECK` yang sudah ada.

```sql
ALTER TABLE telegram_connections ADD COLUMN bot_name TEXT NOT NULL DEFAULT '';
ALTER TABLE telegram_connections ADD COLUMN blocked_code TEXT CHECK (blocked_code IS NULL OR blocked_code IN ('token','conflict'));
ALTER TABLE telegram_connections ADD COLUMN last_update_at_ms INTEGER;
ALTER TABLE telegram_pairings ADD COLUMN person_name TEXT NOT NULL DEFAULT '';
ALTER TABLE telegram_pairings ADD COLUMN approval_proof_id TEXT REFERENCES presence_proofs(id);
CREATE UNIQUE INDEX telegram_one_connection_idx ON telegram_connections((1)) WHERE state IN ('pairing','active','blocked');
CREATE UNIQUE INDEX telegram_one_pairing_idx ON telegram_pairings(connection_id) WHERE state = 'active';

CREATE TRIGGER telegram_connections_start_unpaired BEFORE INSERT ON telegram_connections WHEN new.state <> 'pairing'
BEGIN
  SELECT RAISE(ABORT, 'a bot starts without a paired chat');
END;
CREATE TRIGGER telegram_connections_need_a_pairing BEFORE UPDATE OF state ON telegram_connections
  WHEN new.state = 'active' AND NOT EXISTS (
    SELECT 1 FROM telegram_pairings WHERE connection_id = new.id AND state = 'active'
  )
BEGIN
  SELECT RAISE(ABORT, 'a bot is active only with a paired chat');
END;
CREATE TRIGGER telegram_pairings_need_presence BEFORE INSERT ON telegram_pairings
  WHEN new.grant_read_approval = 1 OR NOT EXISTS (
    SELECT 1 FROM presence_proofs p JOIN workspace_members m ON m.principal_id = p.principal_id
    WHERE p.id = new.paired_proof_id AND p.purpose = 'pair_telegram' AND p.subject_id = new.connection_id
      AND p.principal_id = new.principal_id AND new.paired_at_ms >= p.verified_at_ms AND new.paired_at_ms < p.expires_at_ms
      AND m.active = 1 AND m.role IN ('owner','admin')
  )
BEGIN
  SELECT RAISE(ABORT, 'pairing needs the presence of an owner or admin');
END;
CREATE TRIGGER telegram_pairings_change_needs_presence
  BEFORE UPDATE OF state, connection_id, principal_id, chat_id, telegram_user_id, paired_proof_id, paired_at_ms ON telegram_pairings
  WHEN new.state = 'active' AND (new.grant_read_approval = 1 OR NOT EXISTS (
    SELECT 1 FROM presence_proofs p JOIN workspace_members m ON m.principal_id = p.principal_id
    WHERE p.id = new.paired_proof_id AND p.id <> old.paired_proof_id AND p.purpose = 'pair_telegram'
      AND p.subject_id = new.connection_id AND p.principal_id = new.principal_id
      AND new.paired_at_ms >= p.verified_at_ms AND new.paired_at_ms < p.expires_at_ms
      AND m.active = 1 AND m.role IN ('owner','admin')
  ))
BEGIN
  SELECT RAISE(ABORT, 'a changed pairing needs a new presence proof');
END;
CREATE TRIGGER telegram_approval_needs_presence BEFORE UPDATE OF grant_read_approval, approval_proof_id ON telegram_pairings
  WHEN new.grant_read_approval = 1 AND (new.state <> 'active' OR new.approval_proof_id IS old.approval_proof_id OR NOT EXISTS (
    SELECT 1 FROM presence_proofs WHERE id = new.approval_proof_id AND purpose = 'pair_telegram'
      AND subject_id = new.id AND principal_id = new.principal_id
  ))
BEGIN
  SELECT RAISE(ABORT, 'approving from a chat needs its own presence proof');
END;
CREATE TRIGGER telegram_updates_final BEFORE UPDATE ON telegram_updates
BEGIN
  SELECT RAISE(ABORT, 'a handled update is final');
END;
CREATE TRIGGER telegram_callbacks_in_scope BEFORE INSERT ON telegram_callback_grants
  WHEN new.used_at_ms IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM approval_requests a, telegram_pairings p WHERE a.id = new.approval_id AND p.id = new.pairing_id
      AND a.allow_telegram = 1 AND a.risk = 'read_only' AND a.state = 'pending' AND new.expires_at_ms <= a.expires_at_ms
      AND p.state = 'active' AND p.grant_read_approval = 1
  )
BEGIN
  SELECT RAISE(ABORT, 'a chat button is only for an allowed read-only approval');
END;
CREATE TRIGGER telegram_callbacks_used_once BEFORE UPDATE ON telegram_callback_grants
  WHEN old.used_at_ms IS NOT NULL OR new.used_at_ms IS NULL OR new.used_at_ms >= old.expires_at_ms
    OR new.opaque_id_digest <> old.opaque_id_digest OR new.pairing_id <> old.pairing_id
    OR new.approval_id <> old.approval_id OR new.decision <> old.decision OR new.expires_at_ms <> old.expires_at_ms
BEGIN
  SELECT RAISE(ABORT, 'a chat button is used once and in time');
END;
CREATE TRIGGER telegram_outbox_starts_queued BEFORE INSERT ON telegram_outbox
  WHEN new.status <> 'queued' OR NOT EXISTS (SELECT 1 FROM telegram_pairings WHERE id = new.pairing_id AND state = 'active')
BEGIN
  SELECT RAISE(ABORT, 'a message is queued for a paired chat');
END;
CREATE TRIGGER telegram_outbox_content_immutable
  BEFORE UPDATE OF id, pairing_id, dedupe_key, report_redacted_json ON telegram_outbox
BEGIN
  SELECT RAISE(ABORT, 'a queued message is immutable');
END;
CREATE TRIGGER telegram_outbox_needs_active_bot BEFORE UPDATE OF status ON telegram_outbox
  WHEN new.status = 'sending' AND (old.status <> 'queued' OR NOT EXISTS (
    SELECT 1 FROM telegram_pairings p JOIN telegram_connections c ON c.id = p.connection_id
    WHERE p.id = new.pairing_id AND p.state = 'active' AND c.state = 'active'
  ))
BEGIN
  SELECT RAISE(ABORT, 'a message leaves once, from an active bot');
END;
CREATE TRIGGER workflow_runs_telegram_needs_a_pairing BEFORE INSERT ON workflow_runs
  WHEN new.origin = 'telegram' AND NOT EXISTS (
    SELECT 1 FROM telegram_pairings p JOIN telegram_connections c ON c.id = p.connection_id
    WHERE p.principal_id = new.requested_by AND p.state = 'active' AND c.state = 'active'
  )
BEGIN
  SELECT RAISE(ABORT, 'a chat run needs its paired member');
END;
CREATE TRIGGER approval_telegram_needs_its_button BEFORE INSERT ON approval_decisions
  WHEN new.channel = 'telegram' AND NOT EXISTS (
    SELECT 1 FROM telegram_callback_grants g JOIN telegram_pairings p ON p.id = g.pairing_id
    JOIN telegram_connections c ON c.id = p.connection_id
    WHERE g.approval_id = new.approval_id AND g.decision = new.decision AND g.used_at_ms = new.decided_at_ms
      AND p.principal_id = new.principal_id AND p.state = 'active' AND p.grant_read_approval = 1 AND c.state = 'active'
  )
BEGIN
  SELECT RAISE(ABORT, 'a chat decision comes from its own button');
END;

DROP TRIGGER workflow_runs_notification_only_proposes;
CREATE TABLE notification_rule_matches_next (
  notification_id TEXT NOT NULL REFERENCES inbox_notifications(id) ON DELETE CASCADE,
  rule_id TEXT NOT NULL REFERENCES notification_rules(id),
  rule_version INTEGER NOT NULL,
  outcome_ref TEXT,
  matched_at_ms INTEGER NOT NULL,
  outcome TEXT NOT NULL CHECK (outcome IN ('marked','drafted','proposed','relayed','cooling','over_quota','stale')),
  reason_json TEXT NOT NULL CHECK (json_valid(reason_json)),
  proposed_version_id TEXT,
  PRIMARY KEY (notification_id, rule_id, rule_version)
) STRICT;
INSERT INTO notification_rule_matches_next SELECT notification_id, rule_id, rule_version, outcome_ref, matched_at_ms,
  outcome, reason_json, proposed_version_id FROM notification_rule_matches;
DROP TABLE notification_rule_matches;
ALTER TABLE notification_rule_matches_next RENAME TO notification_rule_matches;
CREATE TRIGGER rule_matches_need_active_rule BEFORE INSERT ON notification_rule_matches
  WHEN NOT EXISTS (
    SELECT 1 FROM notification_rules r JOIN inbox_notifications n ON n.source_id = r.source_id
    WHERE r.id = new.rule_id AND n.id = new.notification_id AND r.enabled = 1 AND r.rule_version = new.rule_version
  )
BEGIN
  SELECT RAISE(ABORT, 'the rule is not active for this notification');
END;
CREATE TRIGGER rule_matches_final
  BEFORE UPDATE OF notification_id, rule_id, rule_version, outcome, reason_json, proposed_version_id, matched_at_ms
  ON notification_rule_matches
BEGIN
  SELECT RAISE(ABORT, 'a rule match is final');
END;
CREATE TRIGGER rule_proposals_used_once BEFORE UPDATE OF outcome_ref ON notification_rule_matches
  WHEN old.outcome_ref IS NOT NULL OR old.outcome <> 'proposed'
BEGIN
  SELECT RAISE(ABORT, 'a proposal is used once');
END;
CREATE TRIGGER workflow_runs_notification_only_proposes BEFORE INSERT ON workflow_runs
  WHEN new.origin = 'notification' AND (new.requested_by IS NULL OR NOT EXISTS (
    SELECT 1 FROM notification_rule_matches WHERE notification_id = new.origin_notification_id
      AND outcome = 'proposed' AND outcome_ref IS NULL AND proposed_version_id = new.workflow_version_id
  ))
BEGIN
  SELECT RAISE(ABORT, 'a notification only proposes a workflow');
END;
```

## Perubahan skema alamat dasar

Migrasi workspace kedelapan, ditambahkan di M9. Layanan yang kompatibel dengan OpenAI disimpan sebagai `provider_key='openai'` dengan `base_url` berisi `OPENAI_API_BASE`. `base_url` yang kosong berarti OpenAI sendiri. Alamat dan kunci selalu berpasangan, jadi alamat sebuah koneksi tidak bisa diganti. Di `model_calls`, panggilannya tercatat sebagai `openai_compatible` dengan alamat itu di `provider_scope`, sehingga ID jawaban dari dua layanan tidak pernah tertukar.

```sql
ALTER TABLE model_profiles ADD COLUMN base_url TEXT CHECK (base_url IS NULL OR (
  provider_key = 'openai' AND length(base_url) <= 200 AND base_url GLOB 'https://[a-z0-9]*.[a-z]*'
  AND base_url NOT GLOB '*[^A-Za-z0-9:/._~-]*'));

CREATE TRIGGER model_profiles_address_stays BEFORE UPDATE OF base_url ON model_profiles
  WHEN new.base_url IS NOT old.base_url
BEGIN
  SELECT RAISE(ABORT, 'a connection keeps its address');
END;
```

## Perubahan skema aksi layar

Migrasi workspace kesembilan, ditambahkan di M9. Aksi `screen.read`, `screen.type`, dan `screen.press` disimpan dengan `surface='screen'` dan `action_key` padanannya, yaitu `ui.read`, `ui.set_text`, dan `ui.invoke`. Daftar `action_key` tidak berubah, sehingga tabelnya tidak perlu dibangun ulang. Selain membaca, langkah layar selalu berkelas `external_send`.

`plan_offers` menyimpan daftar yang dilihat model saat sebuah usulan diminta. Isinya tulisan, bukan gambar. `plan_suggestions` menghubungkan versi workflow dengan run yang mengusulkannya, dan satu run hanya bisa menjadi satu workflow.

```sql
ALTER TABLE workflow_step_runs ADD COLUMN surface TEXT NOT NULL DEFAULT 'ui' CHECK (surface = 'ui' OR (
  surface = 'screen' AND ((action_key = 'ui.read' AND risk = 'read_only')
    OR (action_key IN ('ui.set_text','ui.invoke') AND risk = 'external_send'))));
CREATE TRIGGER workflow_steps_surface_immutable BEFORE UPDATE OF surface ON workflow_step_runs
BEGIN
  SELECT RAISE(ABORT, 'an approved surface is immutable');
END;

CREATE TABLE plan_offers (
  task_id TEXT PRIMARY KEY REFERENCES tasks(id),
  target_id TEXT NOT NULL REFERENCES automation_targets(id),
  offer_json TEXT NOT NULL CHECK (json_valid(offer_json)),
  material TEXT NOT NULL CHECK (length(material) BETWEEN 1 AND 20000),
  created_at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER plan_offers_immutable BEFORE UPDATE ON plan_offers
BEGIN
  SELECT RAISE(ABORT, 'what the model saw is immutable');
END;
CREATE TRIGGER plan_offers_stay BEFORE DELETE ON plan_offers
BEGIN
  SELECT RAISE(ABORT, 'what the model saw is kept');
END;

CREATE TABLE plan_suggestions (
  run_id TEXT PRIMARY KEY REFERENCES task_runs(id),
  version_id TEXT NOT NULL UNIQUE REFERENCES workflow_versions(id)
) STRICT;
CREATE TRIGGER plan_suggestions_from_the_model BEFORE INSERT ON plan_suggestions
  WHEN NOT EXISTS (
    SELECT 1 FROM task_runs r JOIN plan_offers o ON o.task_id = r.task_id
    WHERE r.id = new.run_id AND r.status = 'succeeded'
  ) OR NOT EXISTS (
    SELECT 1 FROM workflow_versions
    WHERE id = new.version_id AND authored_via = 'model_suggestion' AND reviewed_by IS NULL
  )
BEGIN
  SELECT RAISE(ABORT, 'a suggestion comes from a finished run and starts unreviewed');
END;
CREATE TRIGGER plan_suggestions_immutable BEFORE UPDATE ON plan_suggestions
BEGIN
  SELECT RAISE(ABORT, 'the origin of a suggestion is immutable');
END;
CREATE TRIGGER workflow_suggestions_start_unreviewed BEFORE INSERT ON workflow_versions
  WHEN new.authored_via = 'model_suggestion' AND new.reviewed_by IS NOT NULL
BEGIN
  SELECT RAISE(ABORT, 'a suggestion waits for a person');
END;
```

## Perubahan skema kehadiran cloud

Migrasi workspace kesepuluh, bagian dari remediasi audit. Menghubungkan provider dan menyetujui pengiriman sekarang masing-masing membawa bukti kehadirannya sendiri. Bukti `external_send` menyebut ID run, dan bukti `enable_cloud` menyebut ID koneksi atau `workspace`. Persetujuan pengiriman dari versi lama tidak punya bukti, jadi run yang masih menunggu ditolak dan perlu disetujui ulang. Koneksi lama tetap bisa dipakai, karena tiap pengirimannya tetap meminta bukti.

```sql
ALTER TABLE egress_approvals ADD COLUMN proof_id TEXT REFERENCES presence_proofs(id);
ALTER TABLE model_profiles ADD COLUMN proof_id TEXT REFERENCES presence_proofs(id);

CREATE TRIGGER egress_approvals_need_presence BEFORE INSERT ON egress_approvals
  WHEN NOT EXISTS (
    SELECT 1 FROM presence_proofs p
    WHERE p.id = new.proof_id AND p.purpose = 'external_send' AND p.subject_id = new.run_id
      AND p.principal_id = new.principal_id AND p.session_id = new.session_id
      AND new.approved_at_ms BETWEEN p.verified_at_ms AND p.expires_at_ms
  )
BEGIN
  SELECT RAISE(ABORT, 'sending needs a presence proof for this run');
END;
CREATE TRIGGER egress_approvals_keep_proof BEFORE UPDATE OF proof_id ON egress_approvals
BEGIN
  SELECT RAISE(ABORT, 'egress approvals keep their proof');
END;
CREATE TRIGGER model_calls_cloud_had_presence BEFORE UPDATE OF status ON model_calls
  WHEN new.status = 'dispatched'
    AND (SELECT route FROM task_runs WHERE id = new.run_id) = 'cloud'
    AND EXISTS (SELECT 1 FROM egress_approvals WHERE run_id = new.run_id AND proof_id IS NULL)
BEGIN
  SELECT RAISE(ABORT, 'cloud dispatch requires a confirmed approval');
END;
CREATE TRIGGER model_profiles_cloud_needs_presence BEFORE INSERT ON model_profiles
  WHEN new.route = 'cloud' AND NOT EXISTS (
    SELECT 1 FROM presence_proofs p
    WHERE p.id = new.proof_id AND p.purpose = 'enable_cloud' AND p.subject_id = new.id
      AND new.updated_at_ms BETWEEN p.verified_at_ms AND p.expires_at_ms
  )
BEGIN
  SELECT RAISE(ABORT, 'a cloud connection needs its own presence proof');
END;
CREATE TRIGGER model_profiles_route_stays BEFORE UPDATE OF id, route, proof_id ON model_profiles
BEGIN
  SELECT RAISE(ABORT, 'a profile keeps its route and proof');
END;

DROP TRIGGER workspace_preferences_cloud_proof;
CREATE TRIGGER workspace_preferences_cloud_proof BEFORE UPDATE OF egress_mode, cloud_proof_id ON workspace_preferences
  WHEN new.egress_mode = 'cloud_allowed' AND new.cloud_proof_id IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM presence_proofs
    WHERE id = new.cloud_proof_id AND purpose = 'enable_cloud' AND subject_id = 'workspace'
  )
BEGIN
  SELECT RAISE(ABORT, 'cloud needs a presence proof for this purpose');
END;
```

## Sambungan workspace

Sama seperti di registry, untuk baris terakhir `audit_events`. Cara memakainya ada di `docs/06-security.md`.

```sql
-- Penanda sambungan workspace ini pernah disimpan di vault OS. Bila penandanya kemudian hilang, sambungannya tidak bisa
-- dipastikan.
CREATE TABLE continuity (
  slot INTEGER PRIMARY KEY CHECK (slot = 1),
  anchored_at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER continuity_stays BEFORE DELETE ON continuity
BEGIN
  SELECT RAISE(ABORT, 'the continuity marker stays');
END;
```

### Jawaban yang terpotong

Bagian jawaban yang sempat diterima sebelum run gagal disimpan di tabel sendiri. Peninjauan dan usulan rencana hanya membaca `task_results`, jadi jawaban yang terpotong tidak bisa disetujui, menjadi bahan tugas lain, atau menjadi rencana.

```sql
-- Bagian jawaban yang sempat diterima sebelum runnya gagal. Terpisah dari `task_results`, sehingga tidak bisa
-- disetujui, menjadi bahan tugas lain, atau menjadi rencana.
CREATE TABLE task_partials (
  run_id TEXT PRIMARY KEY REFERENCES task_runs(id),
  partial_text TEXT NOT NULL CHECK (length(partial_text) > 0),
  created_at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER task_partials_only_of_failed_runs BEFORE INSERT ON task_partials
WHEN NOT EXISTS (SELECT 1 FROM task_runs WHERE id = NEW.run_id AND status = 'failed')
BEGIN
  SELECT RAISE(ABORT, 'partial text belongs to a failed run');
END;
CREATE TRIGGER task_partials_immutable BEFORE UPDATE ON task_partials
BEGIN
  SELECT RAISE(ABORT, 'partial text is immutable');
END;
```

### Melanjutkan run

Run yang berhenti di tengah tidak dihidupkan lagi. Sisa langkahnya menjadi run baru dengan `resumed_from`, rencana sendiri, dan persetujuan sendiri. Nomor langkah di workflow disimpan di `number`, sehingga skema bisa menolak lanjutan yang mengulang langkah yang sudah terbukti selesai. Satu run hanya bisa dilanjutkan sekali, dan hanya setelah semua akibatnya pasti.

Teks yang dibaca dari aplikasi lain dan daftar yang dilihat model dihapus tujuh hari sesudah run selesai atau daftarnya dibuat. Trigger hanya mengizinkan penghapusan itu, bukan penggantian isinya.

```sql
-- Run yang berhenti di tengah dilanjutkan sebagai run baru, dengan persetujuan baru dan hanya berisi sisa langkahnya.
ALTER TABLE workflow_runs ADD COLUMN resumed_from TEXT REFERENCES workflow_runs(id);
-- Waktu kerja dihitung terpisah dari waktu menunggu keputusan orang.
ALTER TABLE workflow_runs ADD COLUMN active_ms INTEGER NOT NULL DEFAULT 0 CHECK (active_ms >= 0);
ALTER TABLE workflow_runs ADD COLUMN active_since_ms INTEGER;
ALTER TABLE workflow_runs ADD COLUMN waiting_since_ms INTEGER;
-- Alasan lanjutannya belum bisa disusun.
ALTER TABLE workflow_runs ADD COLUMN follow_code TEXT;
-- Nomor langkah di workflow-nya, yang tidak sama dengan urutannya di run lanjutan.
ALTER TABLE workflow_step_runs ADD COLUMN number INTEGER NOT NULL DEFAULT 1 CHECK (number BETWEEN 1 AND 20);
UPDATE workflow_runs SET waiting_since_ms = created_at_ms;
UPDATE workflow_step_runs SET number = ordinal;

CREATE UNIQUE INDEX workflow_runs_resumed_once_idx ON workflow_runs(resumed_from) WHERE resumed_from IS NOT NULL;
CREATE TRIGGER workflow_runs_resume_a_settled_run BEFORE INSERT ON workflow_runs
  WHEN new.resumed_from IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM workflow_runs r
    WHERE r.id = new.resumed_from AND r.workflow_version_id = new.workflow_version_id
      AND r.status IN ('succeeded','blocked','failed','cancelled')
      AND NOT EXISTS (
        SELECT 1 FROM workflow_step_runs s
        WHERE s.workflow_run_id = r.id AND s.status IN ('dispatching','needs_confirmation')
      )
  )
BEGIN
  SELECT RAISE(ABORT, 'only a settled run of the same version can be resumed');
END;
CREATE TRIGGER workflow_steps_never_repeat BEFORE INSERT ON workflow_step_runs
  WHEN EXISTS (
    SELECT 1 FROM workflow_runs r JOIN workflow_step_runs s ON s.workflow_run_id = r.resumed_from
    WHERE r.id = new.workflow_run_id
      AND ((s.status = 'verified' AND s.number >= new.number) OR (s.ordinal = 1 AND s.number > new.number))
  )
BEGIN
  SELECT RAISE(ABORT, 'a verified step is never repeated by a resumed run');
END;
CREATE TRIGGER workflow_steps_number_immutable BEFORE UPDATE OF number ON workflow_step_runs
BEGIN
  SELECT RAISE(ABORT, 'a step keeps its number');
END;
CREATE TRIGGER workflow_steps_evidence_final BEFORE UPDATE OF evidence_json ON workflow_step_runs
  WHEN old.status IN ('verified','failed','cancelled','blocked')
    AND new.evidence_json <> json_set(json_remove(old.evidence_json, '$.text'), '$.is_gone', json('true'))
BEGIN
  SELECT RAISE(ABORT, 'evidence only loses the text that was read');
END;

-- Usulan yang belum disetujui tidak memberi izin apa pun, jadi boleh menunggu melewati penghentian karena terkunci.
DROP TRIGGER workflow_runs_plan_immutable;
CREATE TRIGGER workflow_runs_plan_immutable
  BEFORE UPDATE OF id, workflow_version_id, origin, plan_json, plan_digest, policy_version, resumed_from ON workflow_runs
BEGIN
  SELECT RAISE(ABORT, 'a planned run is immutable');
END;
CREATE TRIGGER workflow_runs_epoch_follows_only_proposals BEFORE UPDATE OF kill_switch_epoch ON workflow_runs
  WHEN old.started_at_ms IS NOT NULL OR old.status <> 'pending_approval'
    OR new.kill_switch_epoch < old.kill_switch_epoch
    OR EXISTS (
      SELECT 1 FROM approval_requests
      WHERE workflow_run_id = old.id AND state IN ('pending','approved','consumed')
    )
BEGIN
  SELECT RAISE(ABORT, 'an approved run keeps the epoch of its approval');
END;

-- Yang dilihat model tidak bisa diubah, hanya dihapus sesudah masa simpannya.
DROP TRIGGER plan_offers_immutable;
CREATE TRIGGER plan_offers_immutable BEFORE UPDATE ON plan_offers
  WHEN new.task_id <> old.task_id OR new.target_id <> old.target_id OR new.created_at_ms <> old.created_at_ms
    OR new.offer_json <> '{}' OR new.material <> '-'
BEGIN
  SELECT RAISE(ABORT, 'what the model saw is immutable');
END;
```

## Penghapusan

Migrasi keempat belas workspace. Barisnya tetap ada tanpa isi, karena persetujuan, tinjauan, pemakaian token, dan XP merujuk kepadanya. Penanda `deleted_at_ms` ditulis lebih dulu, dan hanya sesudah itu trigger mengizinkan isinya dikosongkan. Tidak ada jalan untuk menulis isi lain atau membatalkan penghapusan.

| Yang dihapus | Syarat | Yang hilang | Yang tetap |
| --- | --- | --- | --- |
| Dokumen | Tidak dipakai run yang antre atau berjalan | Judul, semua versi, dan indeks pencariannya | Hasil yang pernah mengutipnya, tanpa kutipannya |
| Tugas | Tidak antre atau berjalan, dan tugas yang menunggunya dilepas dengan sadar | Judul, instruksi, hasil, catatan tinjauan, dan daftar yang dilihat model | Keputusan tinjauan, pemakaian token, XP, audit |
| Proyek | Sudah diarsipkan, tidak ada pekerjaan yang berjalan atau langkah yang belum dipastikan, dan namanya diketik ulang | Semua dokumen, tugas, workflow, dan rencana run di dalamnya. Aturan notifikasi yang menuju ke sana ikut dicabut | Sama seperti di atas |
| Ruang kerja | Lihat [ruang kerja yang dihapus](#ruang-kerja-yang-dihapus) | Semuanya | Satu baris tanpa nama di registry |

Tugas yang belum disetujui dan masih ditunggu tugas lain tidak bisa diarsipkan diam-diam. Daftar tugas yang terpengaruh dikirim bersama permintaannya. Bila ada tugas yang belum ada di daftar itu, permintaannya ditolak dengan `STILL_NEEDED`. Prasyarat yang sudah disetujui tetap memenuhi tugas yang menunggunya walaupun diarsipkan, karena yang diperiksa adalah keputusan tinjauannya.

```sql
-- Yang dihapus kehilangan isinya, sedangkan persetujuan, tinjauan, pemakaian, dan XP tetap tercatat. Penandanya ditulis
-- lebih dulu, dan baru sesudah itu isinya boleh dikosongkan.
ALTER TABLE tasks ADD COLUMN deleted_at_ms INTEGER;
ALTER TABLE projects ADD COLUMN deleted_at_ms INTEGER;

CREATE TRIGGER tasks_deleted_only_from_archive BEFORE UPDATE OF deleted_at_ms ON tasks
  WHEN new.deleted_at_ms IS NOT NULL AND new.status <> 'archived'
BEGIN
  SELECT RAISE(ABORT, 'only an archived task can be deleted');
END;
CREATE TRIGGER tasks_stay_deleted BEFORE UPDATE ON tasks WHEN old.deleted_at_ms IS NOT NULL
BEGIN
  SELECT RAISE(ABORT, 'a deleted task stays deleted');
END;
CREATE TRIGGER projects_deleted_only_from_archive BEFORE UPDATE OF deleted_at_ms ON projects
  WHEN new.deleted_at_ms IS NOT NULL AND new.status <> 'archived'
BEGIN
  SELECT RAISE(ABORT, 'only an archived project can be deleted');
END;
CREATE TRIGGER projects_stay_deleted BEFORE UPDATE ON projects WHEN old.deleted_at_ms IS NOT NULL
BEGIN
  SELECT RAISE(ABORT, 'a deleted project stays deleted');
END;
CREATE TRIGGER documents_stay_deleted BEFORE UPDATE ON documents WHEN old.deleted_at_ms IS NOT NULL
BEGIN
  SELECT RAISE(ABORT, 'a deleted document stays deleted');
END;

-- Hasil yang belum ditinjau boleh dibuang.
DROP TRIGGER tasks_follow_the_path;
CREATE TRIGGER tasks_follow_the_path BEFORE UPDATE OF status ON tasks
  WHEN new.status <> old.status AND NOT (
    (old.status = 'draft' AND new.status IN ('ready','archived'))
    OR (old.status = 'ready' AND new.status IN ('draft','queued','archived'))
    OR (old.status = 'queued' AND new.status IN ('running','ready','revision_requested'))
    OR (old.status = 'running' AND new.status IN ('review','ready','revision_requested'))
    OR (old.status = 'review' AND new.status IN ('approved','revision_requested','archived'))
    OR (old.status = 'revision_requested' AND new.status IN ('queued','archived'))
    OR (old.status = 'approved' AND new.status = 'archived')
  )
BEGIN
  SELECT RAISE(ABORT, 'a task cannot skip a step');
END;

DROP TRIGGER document_versions_immutable;
CREATE TRIGGER document_versions_immutable BEFORE UPDATE ON document_versions
  WHEN new.content_text <> ''
    OR (new.id, new.document_id, new.project_id, new.version_number, new.content_sha256, new.created_at_ms, new.char_count)
      IS NOT (old.id, old.document_id, old.project_id, old.version_number, old.content_sha256, old.created_at_ms, old.char_count)
    OR NOT EXISTS (SELECT 1 FROM documents WHERE id = old.document_id AND deleted_at_ms IS NOT NULL)
BEGIN
  SELECT RAISE(ABORT, 'document versions are immutable');
END;
CREATE TRIGGER document_versions_fts_blank AFTER UPDATE OF content_text ON document_versions BEGIN
  DELETE FROM document_fts WHERE version_id = old.id;
END;
DROP TRIGGER task_results_immutable;
CREATE TRIGGER task_results_immutable BEFORE UPDATE ON task_results
  WHEN new.result_text <> ''
    OR (new.run_id, new.media_type, new.checksum_sha256, new.created_at_ms)
      IS NOT (old.run_id, old.media_type, old.checksum_sha256, old.created_at_ms)
    OR NOT EXISTS (
      SELECT 1 FROM task_runs r JOIN tasks t ON t.id = r.task_id WHERE r.id = old.run_id AND t.deleted_at_ms IS NOT NULL)
BEGIN
  SELECT RAISE(ABORT, 'results are immutable');
END;
DROP TRIGGER task_reviews_immutable;
CREATE TRIGGER task_reviews_immutable BEFORE UPDATE ON task_reviews
  WHEN new.note <> ''
    OR (new.id, new.run_id, new.task_id, new.reviewer_id, new.decision, new.decided_at_ms)
      IS NOT (old.id, old.run_id, old.task_id, old.reviewer_id, old.decision, old.decided_at_ms)
    OR NOT EXISTS (SELECT 1 FROM tasks WHERE id = old.task_id AND deleted_at_ms IS NOT NULL)
BEGIN
  SELECT RAISE(ABORT, 'review decisions are immutable');
END;
DROP TRIGGER task_runs_snapshot_immutable;
CREATE TRIGGER task_runs_snapshot_immutable
  BEFORE UPDATE OF task_id, project_id, agent_id, requested_by, route, model_profile_id, profile_version, model_ref,
    input_token_limit, output_token_limit, max_model_calls, egress_digest, snapshot_json ON task_runs
  WHEN new.snapshot_json <> '{}'
    OR (new.task_id, new.project_id, new.agent_id, new.requested_by, new.route, new.model_profile_id, new.profile_version,
        new.model_ref, new.input_token_limit, new.output_token_limit, new.max_model_calls, new.egress_digest)
      IS NOT (old.task_id, old.project_id, old.agent_id, old.requested_by, old.route, old.model_profile_id, old.profile_version,
        old.model_ref, old.input_token_limit, old.output_token_limit, old.max_model_calls, old.egress_digest)
    OR NOT EXISTS (SELECT 1 FROM tasks WHERE id = old.task_id AND deleted_at_ms IS NOT NULL)
BEGIN
  SELECT RAISE(ABORT, 'a run snapshot is immutable');
END;
DROP TRIGGER workflow_versions_immutable;
CREATE TRIGGER workflow_versions_immutable
  BEFORE UPDATE OF id, workflow_id, version_number, created_by, authored_via, definition_json, definition_digest ON workflow_versions
  WHEN new.definition_json <> '{}'
    OR (new.id, new.workflow_id, new.version_number, new.created_by, new.authored_via, new.definition_digest)
      IS NOT (old.id, old.workflow_id, old.version_number, old.created_by, old.authored_via, old.definition_digest)
    OR NOT EXISTS (
      SELECT 1 FROM automation_workflows w JOIN projects p ON p.id = w.project_id
      WHERE w.id = old.workflow_id AND p.deleted_at_ms IS NOT NULL)
BEGIN
  SELECT RAISE(ABORT, 'workflow versions are immutable');
END;
DROP TRIGGER workflow_runs_plan_immutable;
CREATE TRIGGER workflow_runs_plan_immutable
  BEFORE UPDATE OF id, workflow_version_id, origin, plan_json, plan_digest, policy_version, resumed_from ON workflow_runs
  WHEN new.plan_json <> '{}'
    OR (new.id, new.workflow_version_id, new.origin, new.plan_digest, new.policy_version, new.resumed_from)
      IS NOT (old.id, old.workflow_version_id, old.origin, old.plan_digest, old.policy_version, old.resumed_from)
    OR NOT EXISTS (
      SELECT 1 FROM workflow_versions v JOIN automation_workflows w ON w.id = v.workflow_id
      JOIN projects p ON p.id = w.project_id WHERE v.id = old.workflow_version_id AND p.deleted_at_ms IS NOT NULL)
BEGIN
  SELECT RAISE(ABORT, 'a planned run is immutable');
END;

-- Kata yang dihapus ikut hilang dari indeks pencariannya, tidak hanya ditandai.
INSERT INTO document_fts (document_fts, rank) VALUES ('secure-delete', 1);

-- Daftar tugas dan dokumen membaca keputusan dan versi terbaru tanpa membuka isinya.
CREATE INDEX task_reviews_decision_idx ON task_reviews(task_id, decision, run_id);
CREATE INDEX document_versions_latest_idx
  ON document_versions(document_id, version_number DESC, char_count, created_at_ms, id);
```

Migrasi workspace kelima belas, untuk jadwal. `timing` berisi aturan jam dinding seperti `weekly 1,3 09:00 Asia/Jakarta`, jadi zona waktunya ikut tersimpan. Kunci utama `schedule_fires` membuat satu saat hanya bisa dipakai satu kali, juga sesudah aplikasi dimulai ulang, perangkat tidur, atau jamnya mundur. Yang ditulis sebuah jadwal hanya usulan run, tugas lokal, atau alasan mengapa tidak ada yang dibuat. `starts_for` di `tasks` menyimpan siapa yang mengizinkan tugas itu mulai sendiri.

```sql
-- Sebuah jadwal hanya membuat run workflow yang menunggu persetujuan, atau tugas yang dikerjakan di perangkat ini.
CREATE TABLE schedules (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  created_by TEXT NOT NULL REFERENCES workspace_members(principal_id),
  kind TEXT NOT NULL CHECK (kind IN ('workflow','task')),
  workflow_id TEXT REFERENCES automation_workflows(id),
  title TEXT NOT NULL,
  work_json TEXT NOT NULL CHECK (json_valid(work_json)),
  timing TEXT NOT NULL CHECK (length(timing) BETWEEN 1 AND 100),
  catches_up INTEGER NOT NULL CHECK (catches_up IN (0,1)),
  state TEXT NOT NULL CHECK (state IN ('active','paused','ended','removed')),
  next_due_ms INTEGER,
  version INTEGER NOT NULL DEFAULT 1,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  CHECK ((kind = 'workflow') = (workflow_id IS NOT NULL)),
  CHECK ((state = 'active') = (next_due_ms IS NOT NULL)),
  CHECK (state <> 'removed' OR (title = '' AND work_json = '{}'))
) STRICT;
CREATE INDEX schedules_due_idx ON schedules(next_due_ms) WHERE state = 'active';
CREATE INDEX schedules_project_idx ON schedules(project_id, state);

-- Satu baris untuk tiap saat yang tiba, ditulis bersama yang dibuatnya. Saat yang sama tidak bisa dipakai dua kali.
CREATE TABLE schedule_fires (
  schedule_id TEXT NOT NULL REFERENCES schedules(id),
  due_at_ms INTEGER NOT NULL,
  decided_at_ms INTEGER NOT NULL,
  outcome TEXT NOT NULL CHECK (outcome IN ('proposed','started','drafted','missed','skipped','failed')),
  code TEXT,
  earlier INTEGER NOT NULL DEFAULT 0 CHECK (earlier >= 0),
  workflow_run_id TEXT UNIQUE REFERENCES workflow_runs(id),
  task_id TEXT UNIQUE REFERENCES tasks(id),
  PRIMARY KEY (schedule_id, due_at_ms),
  CHECK (decided_at_ms >= due_at_ms),
  CHECK ((outcome = 'proposed') = (workflow_run_id IS NOT NULL)),
  CHECK ((outcome IN ('started','drafted')) = (task_id IS NOT NULL)),
  CHECK ((outcome IN ('proposed','started')) = (code IS NULL))
) STRICT;

CREATE TRIGGER schedules_keep_their_owner BEFORE UPDATE OF id, project_id, created_by, kind, workflow_id ON schedules
BEGIN
  SELECT RAISE(ABORT, 'a schedule acts for the member who made it');
END;
CREATE TRIGGER schedules_stay_removed BEFORE UPDATE ON schedules WHEN old.state = 'removed'
BEGIN
  SELECT RAISE(ABORT, 'a removed schedule stays removed');
END;
CREATE TRIGGER schedules_never_look_back BEFORE UPDATE OF next_due_ms ON schedules
  WHEN EXISTS (SELECT 1 FROM schedule_fires WHERE schedule_id = old.id AND due_at_ms >= new.next_due_ms)
BEGIN
  SELECT RAISE(ABORT, 'a schedule never returns to a moment it has used');
END;
CREATE TRIGGER schedule_fires_only_when_due BEFORE INSERT ON schedule_fires
  WHEN NOT EXISTS (
    SELECT 1 FROM schedules WHERE id = new.schedule_id AND state = 'active' AND next_due_ms <= new.due_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'only an active schedule can fire, and only when it is due');
END;
CREATE TRIGGER schedule_fires_only_propose BEFORE INSERT ON schedule_fires
  WHEN new.workflow_run_id IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM workflow_runs r JOIN workflow_versions v ON v.id = r.workflow_version_id
    JOIN schedules s ON s.workflow_id = v.workflow_id AND s.created_by = r.requested_by
    WHERE r.id = new.workflow_run_id AND s.id = new.schedule_id AND r.status = 'pending_approval'
      AND r.started_at_ms IS NULL)
BEGIN
  SELECT RAISE(ABORT, 'a schedule only proposes a run of its own workflow');
END;
CREATE TRIGGER schedule_fires_stay_local BEFORE INSERT ON schedule_fires
  WHEN new.task_id IS NOT NULL AND (
    NOT EXISTS (
      SELECT 1 FROM tasks t JOIN schedules s ON s.project_id = t.project_id AND s.kind = 'task'
      WHERE t.id = new.task_id AND s.id = new.schedule_id)
    OR EXISTS (SELECT 1 FROM task_runs WHERE task_id = new.task_id AND route = 'cloud'))
BEGIN
  SELECT RAISE(ABORT, 'a schedule only starts work that stays on this device');
END;
CREATE TRIGGER schedule_fires_immutable BEFORE UPDATE ON schedule_fires
BEGIN
  SELECT RAISE(ABORT, 'what a schedule did is immutable');
END;
CREATE TRIGGER schedule_fires_keep_the_last BEFORE DELETE ON schedule_fires
  WHEN old.due_at_ms = (SELECT max(due_at_ms) FROM schedule_fires WHERE schedule_id = old.schedule_id)
BEGIN
  SELECT RAISE(ABORT, 'the last moment a schedule used is kept');
END;

-- Tugas yang boleh mulai sendiri begitu semua prasyaratnya disetujui, atas nama anggota yang mengizinkannya.
ALTER TABLE tasks ADD COLUMN starts_for TEXT REFERENCES workspace_members(principal_id);
CREATE INDEX tasks_starting_idx ON tasks(status) WHERE starts_for IS NOT NULL;
```

Migrasi workspace keenam belas, untuk tenggat dan prioritas tugas.

```sql
-- Tugas lama tidak punya tenggat, dan prioritasnya biasa.
ALTER TABLE tasks ADD COLUMN due_on TEXT CHECK (due_on IS NULL OR due_on = date(due_on));
ALTER TABLE tasks ADD COLUMN priority TEXT NOT NULL DEFAULT 'normal' CHECK (priority IN ('high','normal','low'));
```

### Masa simpan

| Data | Dihapus |
| --- | --- |
| Teks yang dibaca dari aplikasi lain, dan daftar yang dilihat model | 7 hari sesudah run selesai atau daftarnya dibuat |
| Notifikasi | Menurut pilihan pemilik di setiap sumber |
| Kunci permintaan untuk mengenali pengulangan | 30 hari |
| Jurnal perubahan selain riwayat tugas | 180 hari |
| Riwayat jadwal | 180 hari. Yang terakhir dari tiap jadwal selalu ada, supaya saatnya tidak terpakai lagi |
| Cadangan otomatis | Sesudah 30 hari atau lebih dari tujuh salinan. Yang terbaru selalu ada |
| Data yang diganti oleh pemulihan | 30 hari, selama kuncinya masih ada |
| Catatan kerja aplikasi | 14 hari |
| Dokumen, tugas, dan hasil | Saat pengguna menghapusnya |
| Audit | Sesudah 90 hari. Baris lama dibuang dengan checkpoint, lihat [audit](06-security.md#audit) |

Isi yang dihapus masih ada di cadangan otomatis paling lama 30 hari, dan di file cadangan yang pernah diekspor selama file itu disimpan. Antarmuka mengatakannya sebelum penghapusan.

### Agen dan peran

Tiga keadaan agen: aktif (`active = 1`), nonaktif (`active = 0`), dan dikeluarkan (`archived_at_ms` terisi). Baris agen tidak pernah dihapus, sehingga tugas, run, dan XP lama tetap menyebut agen yang mengerjakannya. Saat run diminta, `snapshot_json` menyalin nama dan versi agen beserta nama, versi, dan instruksi perannya. Mengubah agen atau peran hanya berlaku untuk run berikutnya. Ini migrasi workspace ketujuh belas.

```sql
-- Peran agen. Instruksi kerjanya ikut dikirim ke model, dan tidak memberi izin apa pun.
CREATE TABLE agent_roles (
  role_key TEXT PRIMARY KEY,
  display_name TEXT NOT NULL CHECK (length(trim(display_name)) > 0),
  description TEXT NOT NULL,
  work_instructions TEXT NOT NULL,
  version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
  archived_at_ms INTEGER,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX agent_roles_name_idx ON agent_roles(display_name COLLATE NOCASE) WHERE archived_at_ms IS NULL;
-- Agen yang dikeluarkan tetap punya baris, supaya tugas dan run lamanya tetap menyebut namanya.
ALTER TABLE agents ADD COLUMN archived_at_ms INTEGER CHECK (archived_at_ms IS NULL OR active = 0);
```

### Laporan dari yang dibaca

Workflow boleh meminta laporan. Sesudah run-nya selesai, COSMUS membuat satu tugas AI yang bahannya teks yang dibaca run itu. Tabel ini hanya menyambungkan keduanya: teksnya tetap satu, di `workflow_step_runs`, dan ikut hilang setelah tujuh hari. Tugas yang bahannya sudah hilang tidak bisa dijalankan lagi, sedangkan hasil yang sudah ditulis tetap ada. Ini migrasi workspace kedelapan belas.

```sql
-- Tugas yang menulis laporan dari teks yang dibaca satu run. Teksnya tidak disalin ke sini, jadi ikut hilang saat
-- masa simpannya habis.
CREATE TABLE flow_reports (
  run_id TEXT PRIMARY KEY REFERENCES workflow_runs(id),
  task_id TEXT NOT NULL UNIQUE REFERENCES tasks(id),
  created_at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER flow_reports_only_of_succeeded_runs BEFORE INSERT ON flow_reports
WHEN NOT EXISTS (SELECT 1 FROM workflow_runs WHERE id = NEW.run_id AND status = 'succeeded')
BEGIN
  SELECT RAISE(ABORT, 'a report is written from a finished run');
END;
CREATE TRIGGER flow_reports_immutable BEFORE UPDATE ON flow_reports
BEGIN
  SELECT RAISE(ABORT, 'a report keeps its run');
END;
```

### Mengelola tim dari Telegram

Chat yang dipasangkan boleh mengelola tim bila pemilik menyalakannya di desktop dengan bukti kehadiran tersendiri. Selama barisnya ada di `chat_managers`, chat itu boleh menugaskan agen, menerima hasil, dan menjawab semua persetujuan. Menghapus barisnya langsung menghentikan langkah dan pengiriman yang disetujui dari sana dan belum berjalan. `told_sequence` adalah letak kabar terakhir di `event_journal`.

`chat_approvals` menandai pertanyaan yang dibuat untuk sebuah chat, sehingga pertanyaan desktop tidak bisa dijawab dari Telegram. Isinya terikat pada bukti yang menyalakan izin itu, sehingga izin yang dicabut lalu dinyalakan lagi tidak menghidupkan persetujuan lama. `chat_buttons` menyimpan digest tombol selain persetujuan workflow. `delegations` mencatat hasil yang meminta sebuah tugas. Ini migrasi workspace kesembilan belas.

```sql
CREATE TABLE chat_managers (
  pairing_id TEXT PRIMARY KEY REFERENCES telegram_pairings(id),
  proof_id TEXT NOT NULL UNIQUE REFERENCES presence_proofs(id),
  since_ms INTEGER NOT NULL,
  told_sequence INTEGER NOT NULL CHECK (told_sequence >= 0)
) STRICT;
CREATE TRIGGER chat_managers_need_presence BEFORE INSERT ON chat_managers
  WHEN NOT EXISTS (
    SELECT 1 FROM telegram_pairings p JOIN telegram_connections c ON c.id = p.connection_id
    JOIN workspace_members m ON m.principal_id = p.principal_id
    JOIN presence_proofs f ON f.id = new.proof_id AND f.principal_id = p.principal_id
    WHERE p.id = new.pairing_id AND p.state = 'active' AND c.state = 'active'
      AND m.active = 1 AND m.role IN ('owner','admin')
      AND f.purpose = 'pair_telegram' AND f.subject_id = p.id || '/team'
      AND new.since_ms >= f.verified_at_ms AND new.since_ms < f.expires_at_ms
  )
BEGIN
  SELECT RAISE(ABORT, 'managing from a chat needs its own presence proof');
END;
CREATE TRIGGER chat_managers_stay BEFORE UPDATE OF pairing_id, proof_id, since_ms ON chat_managers
BEGIN
  SELECT RAISE(ABORT, 'a chat in charge is not handed over');
END;
CREATE TRIGGER telegram_pairings_release_first
  BEFORE UPDATE OF state, connection_id, principal_id, chat_id, telegram_user_id, paired_proof_id, paired_at_ms ON telegram_pairings
  WHEN EXISTS (SELECT 1 FROM chat_managers WHERE pairing_id = old.id)
BEGIN
  SELECT RAISE(ABORT, 'a chat stops managing before its pairing changes');
END;

CREATE TABLE chat_approvals (
  approval_id TEXT PRIMARY KEY REFERENCES approval_requests(id),
  proof_id TEXT NOT NULL REFERENCES presence_proofs(id)
) STRICT;
CREATE TRIGGER chat_approvals_need_a_manager BEFORE INSERT ON chat_approvals
  WHEN NOT EXISTS (
    SELECT 1 FROM approval_requests a, chat_managers g WHERE a.id = new.approval_id AND a.state = 'pending'
      AND g.proof_id = new.proof_id
  )
BEGIN
  SELECT RAISE(ABORT, 'only a chat in charge is asked');
END;
CREATE TRIGGER chat_approvals_final BEFORE UPDATE ON chat_approvals
BEGIN
  SELECT RAISE(ABORT, 'a question stays with its chat');
END;

CREATE TABLE chat_buttons (
  opaque_id_digest TEXT PRIMARY KEY CHECK (length(opaque_id_digest) = 64),
  pairing_id TEXT NOT NULL REFERENCES telegram_pairings(id),
  message_id TEXT NOT NULL REFERENCES telegram_outbox(id),
  act TEXT NOT NULL CHECK (act IN ('send_cloud','decline_cloud','show_result','accept_result','accept_and_delegate')),
  subject_id TEXT NOT NULL,
  subject_digest TEXT NOT NULL CHECK (length(subject_digest) = 64),
  created_at_ms INTEGER NOT NULL,
  expires_at_ms INTEGER NOT NULL,
  used_at_ms INTEGER,
  CHECK (expires_at_ms > created_at_ms),
  CHECK (expires_at_ms - created_at_ms <= CASE WHEN act = 'send_cloud' THEN 300000 ELSE 86400000 END)
) STRICT;
CREATE INDEX chat_buttons_subject_idx ON chat_buttons(subject_id, act);
CREATE TRIGGER chat_buttons_need_a_manager BEFORE INSERT ON chat_buttons
  WHEN new.used_at_ms IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM chat_managers g JOIN telegram_outbox o ON o.pairing_id = g.pairing_id
    WHERE g.pairing_id = new.pairing_id AND o.id = new.message_id
  )
BEGIN
  SELECT RAISE(ABORT, 'a work button is only for a chat in charge');
END;
CREATE TRIGGER chat_buttons_used_once BEFORE UPDATE ON chat_buttons
  WHEN old.used_at_ms IS NOT NULL OR new.used_at_ms IS NULL
    OR new.used_at_ms NOT BETWEEN old.created_at_ms AND old.expires_at_ms - 1
    OR new.opaque_id_digest <> old.opaque_id_digest OR new.pairing_id <> old.pairing_id
    OR new.message_id <> old.message_id OR new.act <> old.act OR new.subject_id <> old.subject_id
    OR new.subject_digest <> old.subject_digest OR new.created_at_ms <> old.created_at_ms
    OR new.expires_at_ms <> old.expires_at_ms
BEGIN
  SELECT RAISE(ABORT, 'a work button is used once and in time');
END;

CREATE TABLE delegations (
  task_id TEXT PRIMARY KEY REFERENCES tasks(id),
  run_id TEXT NOT NULL REFERENCES task_runs(id),
  created_at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX delegations_run_idx ON delegations(run_id);
CREATE TRIGGER delegations_need_an_approved_result BEFORE INSERT ON delegations
  WHEN NOT EXISTS (SELECT 1 FROM task_reviews WHERE run_id = new.run_id AND decision = 'approved')
BEGIN
  SELECT RAISE(ABORT, 'an agent hands out work only from an approved result');
END;
CREATE TRIGGER delegations_final BEFORE UPDATE ON delegations
BEGIN
  SELECT RAISE(ABORT, 'a delegation is final');
END;

DROP TRIGGER approval_telegram_scope;
CREATE TRIGGER approval_telegram_scope BEFORE INSERT ON approval_decisions
  WHEN new.channel = 'telegram'
    AND NOT EXISTS (
      SELECT 1 FROM approval_requests
      WHERE id = new.approval_id AND risk = 'read_only' AND allow_telegram = 1
    )
    AND NOT EXISTS (SELECT 1 FROM chat_approvals WHERE approval_id = new.approval_id)
BEGIN
  SELECT RAISE(ABORT, 'telegram approval outside scope');
END;
DROP TRIGGER telegram_callbacks_in_scope;
CREATE TRIGGER telegram_callbacks_in_scope BEFORE INSERT ON telegram_callback_grants
  WHEN new.used_at_ms IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM approval_requests a, telegram_pairings p WHERE a.id = new.approval_id AND p.id = new.pairing_id
      AND a.state = 'pending' AND new.expires_at_ms <= a.expires_at_ms AND p.state = 'active'
      AND ((a.allow_telegram = 1 AND a.risk = 'read_only' AND p.grant_read_approval = 1)
        OR EXISTS (SELECT 1 FROM chat_approvals q JOIN chat_managers g ON g.proof_id = q.proof_id
          WHERE q.approval_id = a.id AND g.pairing_id = p.id))
  )
BEGIN
  SELECT RAISE(ABORT, 'a chat button is only for an allowed read-only approval');
END;
DROP TRIGGER approval_telegram_needs_its_button;
CREATE TRIGGER approval_telegram_needs_its_button BEFORE INSERT ON approval_decisions
  WHEN new.channel = 'telegram' AND NOT EXISTS (
    SELECT 1 FROM telegram_callback_grants b JOIN telegram_pairings p ON p.id = b.pairing_id
    JOIN telegram_connections c ON c.id = p.connection_id
    JOIN approval_requests a ON a.id = b.approval_id
    WHERE b.approval_id = new.approval_id AND b.decision = new.decision AND b.used_at_ms = new.decided_at_ms
      AND p.principal_id = new.principal_id AND p.state = 'active' AND c.state = 'active'
      AND ((a.risk = 'read_only' AND a.allow_telegram = 1 AND p.grant_read_approval = 1)
        OR EXISTS (SELECT 1 FROM chat_approvals q JOIN chat_managers g ON g.proof_id = q.proof_id
          WHERE q.approval_id = a.id AND g.pairing_id = p.id))
  )
BEGIN
  SELECT RAISE(ABORT, 'a chat decision comes from its own button');
END;
DROP TRIGGER approval_write_needs_presence;
CREATE TRIGGER approval_write_needs_presence BEFORE INSERT ON approval_decisions
  WHEN new.decision = 'approve' AND new.channel = 'desktop'
    AND (SELECT risk FROM approval_requests WHERE id = new.approval_id) <> 'read_only'
    AND NOT EXISTS (
      SELECT 1 FROM approval_requests a
      JOIN presence_proofs p ON p.id = new.presence_proof_id
      WHERE a.id = new.approval_id
        AND p.principal_id = new.principal_id AND p.session_id = new.session_id
        AND new.decided_at_ms BETWEEN p.verified_at_ms AND p.expires_at_ms
        AND ((a.scope_kind = 'step' AND a.risk = 'external_send'
              AND p.purpose = 'external_send' AND p.subject_id = a.id)
          OR (NOT (a.scope_kind = 'step' AND a.risk = 'external_send')
              AND p.purpose = 'automation_run' AND p.subject_id = a.workflow_run_id))
    )
BEGIN
  SELECT RAISE(ABORT, 'this approval needs proof that the person is present');
END;
DROP TRIGGER step_dispatch_needs_own_approval;
CREATE TRIGGER step_dispatch_needs_own_approval BEFORE UPDATE OF status ON workflow_step_runs
  WHEN new.status = 'dispatching' AND new.risk <> 'read_only' AND NOT EXISTS (
    SELECT 1 FROM approval_requests a
    JOIN approval_decisions d ON d.approval_id = a.id AND d.decision = 'approve'
    WHERE a.step_run_id = new.id AND a.scope_kind = 'step' AND a.state = 'consumed'
      AND a.risk = new.risk AND a.scope_digest = new.scope_digest
      AND (d.channel = 'desktop' OR EXISTS (
        SELECT 1 FROM chat_approvals q JOIN chat_managers g ON g.proof_id = q.proof_id
        JOIN telegram_pairings p ON p.id = g.pairing_id AND p.principal_id = d.principal_id
        JOIN telegram_connections c ON c.id = p.connection_id AND c.state = 'active'
        WHERE q.approval_id = a.id))
  )
BEGIN
  SELECT RAISE(ABORT, 'write dispatch requires its own approval from someone in charge');
END;

DROP TRIGGER egress_approvals_need_presence;
CREATE TRIGGER egress_approvals_need_presence BEFORE INSERT ON egress_approvals
  WHEN NOT EXISTS (
    SELECT 1 FROM presence_proofs p
    WHERE p.id = new.proof_id AND p.purpose = 'external_send' AND p.subject_id = new.run_id
      AND p.principal_id = new.principal_id AND p.session_id = new.session_id
      AND new.approved_at_ms BETWEEN p.verified_at_ms AND p.expires_at_ms
  ) AND (new.proof_id IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM chat_buttons b JOIN chat_managers g ON g.pairing_id = b.pairing_id
    JOIN telegram_pairings p ON p.id = b.pairing_id AND p.principal_id = new.principal_id
    JOIN telegram_connections c ON c.id = p.connection_id AND c.state = 'active'
    WHERE b.act = 'send_cloud' AND b.subject_id = new.run_id AND b.subject_digest = new.egress_digest
      AND b.used_at_ms = new.approved_at_ms
  ))
BEGIN
  SELECT RAISE(ABORT, 'sending needs a presence proof for this run');
END;
DROP TRIGGER model_calls_cloud_had_presence;
CREATE TRIGGER model_calls_cloud_had_presence BEFORE UPDATE OF status ON model_calls
  WHEN new.status = 'dispatched'
    AND (SELECT route FROM task_runs WHERE id = new.run_id) = 'cloud'
    AND EXISTS (
      SELECT 1 FROM egress_approvals e WHERE e.run_id = new.run_id AND e.proof_id IS NULL AND NOT EXISTS (
        SELECT 1 FROM chat_buttons b JOIN chat_managers g ON g.pairing_id = b.pairing_id
        JOIN telegram_connections c ON c.state = 'active'
          AND c.id = (SELECT connection_id FROM telegram_pairings WHERE id = b.pairing_id)
        WHERE b.act = 'send_cloud' AND b.subject_id = e.run_id AND b.subject_digest = e.egress_digest
          AND b.used_at_ms = e.approved_at_ms
      )
    )
BEGIN
  SELECT RAISE(ABORT, 'cloud dispatch requires a confirmed approval');
END;
```

### Melanjutkan tugas

Hasil yang disetujui bisa dikerjakan isinya sebagai tugas baru untuk agen yang sama. Tugas baru itu menunggu tugas asalnya di `task_dependencies`, dan `delegations` mencatat run yang melahirkannya, sehingga jejak isi aplikasi ikut terbawa. Satu hasil melahirkan lanjutan satu kali.

Bahan belum ada bila tugasnya menyebut aplikasi yang harus dibaca, tetapi tidak punya `flow_reports`, dokumen, atau hasil sebelumnya yang berasal dari aplikasi. Keadaan ini dihitung saat dibaca, tidak disimpan. Workflow yang membacanya menyimpan ID tugasnya di `definition_json`, bagian `report.task_id`, sehingga bacaannya masuk ke tugas yang sama. Bila tugas itu sudah dihapus, disetujui, atau sedang dikerjakan, bacaannya menjadi tugas laporan tersendiri.

Dua tombol baru di `chat_buttons` membutuhkan daftar `act` yang lebih panjang. SQLite tidak bisa mengubah `CHECK`, jadi tabelnya ditulis ulang bersama pemicunya. Ini migrasi workspace kedua puluh.

```sql
-- Dua tombol baru untuk melanjutkan sebuah tugas. Daftar `act` hanya bisa bertambah dengan menulis ulang tabelnya, dan
-- pemicu di tabel lain yang membacanya ikut ditulis ulang tanpa berubah.
DROP TRIGGER egress_approvals_need_presence;
DROP TRIGGER model_calls_cloud_had_presence;
CREATE TABLE chat_buttons_next (
  opaque_id_digest TEXT PRIMARY KEY CHECK (length(opaque_id_digest) = 64),
  pairing_id TEXT NOT NULL REFERENCES telegram_pairings(id),
  message_id TEXT NOT NULL REFERENCES telegram_outbox(id),
  act TEXT NOT NULL CHECK (act IN ('send_cloud','decline_cloud','show_result','accept_result','accept_and_delegate',
    'accept_and_go_on','read_and_go_on')),
  subject_id TEXT NOT NULL,
  subject_digest TEXT NOT NULL CHECK (length(subject_digest) = 64),
  created_at_ms INTEGER NOT NULL,
  expires_at_ms INTEGER NOT NULL,
  used_at_ms INTEGER,
  CHECK (expires_at_ms > created_at_ms),
  CHECK (expires_at_ms - created_at_ms <= CASE WHEN act = 'send_cloud' THEN 300000 ELSE 86400000 END)
) STRICT;
INSERT INTO chat_buttons_next SELECT * FROM chat_buttons;
DROP TABLE chat_buttons;
ALTER TABLE chat_buttons_next RENAME TO chat_buttons;
CREATE INDEX chat_buttons_subject_idx ON chat_buttons(subject_id, act);
CREATE TRIGGER chat_buttons_need_a_manager BEFORE INSERT ON chat_buttons
  WHEN new.used_at_ms IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM chat_managers g JOIN telegram_outbox o ON o.pairing_id = g.pairing_id
    WHERE g.pairing_id = new.pairing_id AND o.id = new.message_id
  )
BEGIN
  SELECT RAISE(ABORT, 'a work button is only for a chat in charge');
END;
CREATE TRIGGER chat_buttons_used_once BEFORE UPDATE ON chat_buttons
  WHEN old.used_at_ms IS NOT NULL OR new.used_at_ms IS NULL
    OR new.used_at_ms NOT BETWEEN old.created_at_ms AND old.expires_at_ms - 1
    OR new.opaque_id_digest <> old.opaque_id_digest OR new.pairing_id <> old.pairing_id
    OR new.message_id <> old.message_id OR new.act <> old.act OR new.subject_id <> old.subject_id
    OR new.subject_digest <> old.subject_digest OR new.created_at_ms <> old.created_at_ms
    OR new.expires_at_ms <> old.expires_at_ms
BEGIN
  SELECT RAISE(ABORT, 'a work button is used once and in time');
END;
CREATE TRIGGER egress_approvals_need_presence BEFORE INSERT ON egress_approvals
  WHEN NOT EXISTS (
    SELECT 1 FROM presence_proofs p
    WHERE p.id = new.proof_id AND p.purpose = 'external_send' AND p.subject_id = new.run_id
      AND p.principal_id = new.principal_id AND p.session_id = new.session_id
      AND new.approved_at_ms BETWEEN p.verified_at_ms AND p.expires_at_ms
  ) AND (new.proof_id IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM chat_buttons b JOIN chat_managers g ON g.pairing_id = b.pairing_id
    JOIN telegram_pairings p ON p.id = b.pairing_id AND p.principal_id = new.principal_id
    JOIN telegram_connections c ON c.id = p.connection_id AND c.state = 'active'
    WHERE b.act = 'send_cloud' AND b.subject_id = new.run_id AND b.subject_digest = new.egress_digest
      AND b.used_at_ms = new.approved_at_ms
  ))
BEGIN
  SELECT RAISE(ABORT, 'sending needs a presence proof for this run');
END;
CREATE TRIGGER model_calls_cloud_had_presence BEFORE UPDATE OF status ON model_calls
  WHEN new.status = 'dispatched'
    AND (SELECT route FROM task_runs WHERE id = new.run_id) = 'cloud'
    AND EXISTS (
      SELECT 1 FROM egress_approvals e WHERE e.run_id = new.run_id AND e.proof_id IS NULL AND NOT EXISTS (
        SELECT 1 FROM chat_buttons b JOIN chat_managers g ON g.pairing_id = b.pairing_id
        JOIN telegram_connections c ON c.state = 'active'
          AND c.id = (SELECT connection_id FROM telegram_pairings WHERE id = b.pairing_id)
        WHERE b.act = 'send_cloud' AND b.subject_id = e.run_id AND b.subject_digest = e.egress_digest
          AND b.used_at_ms = e.approved_at_ms
      )
    )
BEGIN
  SELECT RAISE(ABORT, 'cloud dispatch requires a confirmed approval');
END;
```

### Langsung baca

Migrasi 21 membuat perintah dari chat menjadi persetujuan untuk membaca aplikasi yang dinyalakan **Langsung baca**. `chat_orders` menyimpan perintahnya bersama tugasnya, jadi perintah yang datang sebelum izinnya ada tidak hilang. View `ordered_reads` memuat run yang boleh berjalan atas perintah itu, dan kehilangan run begitu salah satu syaratnya berubah.

```sql
-- Aplikasi yang boleh langsung dibaca ketika orangnya memintanya dari chat yang mengelola tim. Izin yang sudah ada tidak
-- ikut menyala, dan yang baru hanya menyala bersama bukti kehadiran.
ALTER TABLE automation_targets ADD COLUMN reads_on_request INTEGER NOT NULL DEFAULT 0 CHECK (reads_on_request IN (0,1));
CREATE TRIGGER automation_targets_start_asking BEFORE INSERT ON automation_targets WHEN new.reads_on_request = 1
BEGIN
  SELECT RAISE(ABORT, 'a new target always asks first');
END;
CREATE TRIGGER automation_targets_read_with_a_fresh_grant
  BEFORE UPDATE OF reads_on_request, enabled, grant_proof_id, grant_version, signer_identity ON automation_targets
  WHEN new.reads_on_request = 1 AND (new.enabled = 0 OR new.signer_identity IS NOT old.signer_identity
    OR (old.reads_on_request = 0
      AND (new.grant_proof_id IS old.grant_proof_id OR new.grant_version <= old.grant_version)))
BEGIN
  SELECT RAISE(ABORT, 'reading on request needs its own fresh grant');
END;

-- Perintah orangnya dari chat untuk satu tugas yang bahannya harus dibaca. Kosong pada `run_id` berarti masih menunggu,
-- misalnya izin aplikasinya.
CREATE TABLE chat_orders (
  task_id TEXT PRIMARY KEY REFERENCES tasks(id),
  pairing_id TEXT NOT NULL REFERENCES telegram_pairings(id),
  proof_id TEXT NOT NULL REFERENCES presence_proofs(id),
  ordered_at_ms INTEGER NOT NULL,
  run_id TEXT UNIQUE REFERENCES workflow_runs(id)
) STRICT;
CREATE TRIGGER chat_orders_need_a_manager BEFORE INSERT ON chat_orders
  WHEN new.run_id IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM chat_managers g WHERE g.pairing_id = new.pairing_id AND g.proof_id = new.proof_id
      AND new.ordered_at_ms >= g.since_ms)
BEGIN
  SELECT RAISE(ABORT, 'only a chat in charge gives orders');
END;
CREATE TRIGGER chat_orders_get_one_run BEFORE UPDATE ON chat_orders
  WHEN old.run_id IS NOT NULL OR new.task_id <> old.task_id OR new.pairing_id <> old.pairing_id
    OR new.proof_id <> old.proof_id OR new.ordered_at_ms <> old.ordered_at_ms OR NOT EXISTS (
      SELECT 1 FROM workflow_runs r JOIN workflow_versions v ON v.id = r.workflow_version_id
      WHERE r.id = new.run_id AND r.origin = 'telegram' AND r.status = 'pending_approval' AND r.started_at_ms IS NULL
        AND r.resumed_from IS NULL AND v.definition_json ->> '$.report.task_id' = new.task_id
        AND r.created_at_ms BETWEEN new.ordered_at_ms AND new.ordered_at_ms + 86400000)
BEGIN
  SELECT RAISE(ABORT, 'an order is carried out by one run for its own task');
END;

-- Run yang boleh membaca atas perintah itu, selama semuanya masih berlaku: chat-nya, izin tiap aplikasinya, dan
-- seluruh langkahnya hanya membaca. Tugas yang lahir dari hasil agen bukan perintah orangnya.
CREATE VIEW ordered_reads AS
  SELECT r.id AS run_id, o.proof_id, p.principal_id FROM chat_orders o
  JOIN workflow_runs r ON r.id = o.run_id
  JOIN chat_managers g ON g.pairing_id = o.pairing_id AND g.proof_id = o.proof_id
  JOIN telegram_pairings p ON p.id = o.pairing_id AND p.state = 'active' AND p.principal_id = r.requested_by
  JOIN telegram_connections c ON c.id = p.connection_id AND c.state = 'active'
  WHERE NOT EXISTS (SELECT 1 FROM delegations d WHERE d.task_id = o.task_id)
    AND EXISTS (SELECT 1 FROM workflow_step_runs s WHERE s.workflow_run_id = r.id)
    AND NOT EXISTS (
      SELECT 1 FROM workflow_step_runs s WHERE s.workflow_run_id = r.id AND NOT (s.action_key = 'ui.read' AND EXISTS (
        SELECT 1 FROM automation_targets t WHERE t.id = s.target_id AND t.enabled = 1 AND t.reads_on_request = 1
          AND t.grant_version = s.target_grant_version)));

DROP TRIGGER approval_telegram_needs_its_button;
CREATE TRIGGER approval_telegram_needs_its_button BEFORE INSERT ON approval_decisions
  WHEN new.channel = 'telegram' AND NOT EXISTS (
    SELECT 1 FROM telegram_callback_grants b JOIN telegram_pairings p ON p.id = b.pairing_id
    JOIN telegram_connections c ON c.id = p.connection_id
    JOIN approval_requests a ON a.id = b.approval_id
    WHERE b.approval_id = new.approval_id AND b.decision = new.decision AND b.used_at_ms = new.decided_at_ms
      AND p.principal_id = new.principal_id AND p.state = 'active' AND c.state = 'active'
      AND ((a.risk = 'read_only' AND a.allow_telegram = 1 AND p.grant_read_approval = 1)
        OR EXISTS (SELECT 1 FROM chat_approvals q JOIN chat_managers g ON g.proof_id = q.proof_id
          WHERE q.approval_id = a.id AND g.pairing_id = p.id))
  ) AND NOT (new.decision = 'approve' AND EXISTS (
    SELECT 1 FROM approval_requests a JOIN ordered_reads o ON o.run_id = a.workflow_run_id
    JOIN chat_approvals q ON q.approval_id = a.id AND q.proof_id = o.proof_id
    WHERE a.id = new.approval_id AND o.principal_id = new.principal_id
  ))
BEGIN
  SELECT RAISE(ABORT, 'a chat decision comes from its own button or order');
END;
```

### Alur tim

Migrasi 22 menyimpan pembagian tugas dari chat. `crew_tasks` mencatat perencana dan pemeriksanya, dan `check_runs` menandai pengerjaan yang memeriksa hasil pengerjaan lain. Hasil kerjanya dibaca dari view `work_results`, jadi pemeriksaan tidak pernah tampil atau disetujui sebagai hasil.

```sql
-- Alur satu tugas dari chat: perencana menerima, pelaksana mengerjakan, pemeriksa memeriksa, lalu menjadi hasil yang
-- diputuskan orangnya. Tugas tanpa baris di sini tetap dikerjakan satu agen.
CREATE TABLE crew_tasks (
  task_id TEXT PRIMARY KEY REFERENCES tasks(id),
  planner_id TEXT NOT NULL REFERENCES agents(id),
  checker_id TEXT NOT NULL REFERENCES agents(id),
  -- Agen yang disebut di perintahnya, bila bukan perencananya sendiri.
  told_id TEXT REFERENCES agents(id),
  planned_at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER crew_tasks_final BEFORE UPDATE ON crew_tasks
BEGIN
  SELECT RAISE(ABORT, 'a plan for a task is final');
END;

-- Pengerjaan yang memeriksa hasil pengerjaan lain di tugas yang sama. `outcome` kosong sampai putusannya ada.
CREATE TABLE check_runs (
  run_id TEXT PRIMARY KEY REFERENCES task_runs(id),
  work_run_id TEXT NOT NULL REFERENCES task_runs(id),
  outcome TEXT CHECK (outcome IN ('good','fix','unclear')),
  CHECK (run_id <> work_run_id)
) STRICT;
CREATE INDEX check_runs_work_idx ON check_runs(work_run_id);
CREATE TRIGGER check_runs_look_at_finished_work BEFORE INSERT ON check_runs
  WHEN new.outcome IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM task_runs c JOIN task_runs w ON w.task_id = c.task_id JOIN crew_tasks k ON k.task_id = c.task_id
    WHERE c.id = new.run_id AND w.id = new.work_run_id AND w.status = 'succeeded' AND w.agent_id <> c.agent_id
      AND NOT EXISTS (SELECT 1 FROM check_runs o WHERE o.run_id = w.id))
BEGIN
  SELECT RAISE(ABORT, 'a check looks at finished work of someone else');
END;
CREATE TRIGGER check_runs_decide_once BEFORE UPDATE ON check_runs
  WHEN old.outcome IS NOT NULL OR new.outcome IS NULL OR new.run_id <> old.run_id OR new.work_run_id <> old.work_run_id
    OR (SELECT status FROM task_runs WHERE id = new.run_id) <> 'succeeded'
BEGIN
  SELECT RAISE(ABORT, 'a verdict is given once, by a finished check');
END;

-- Hasil kerja, tanpa pemeriksaannya. Hanya ini yang bisa ditinjau orangnya.
CREATE VIEW work_results AS
  SELECT r.id, r.task_id, r.agent_id, r.requested_by, r.queued_at_ms, r.finished_at_ms FROM task_runs r
  WHERE r.status = 'succeeded' AND NOT EXISTS (SELECT 1 FROM check_runs c WHERE c.run_id = r.id);
CREATE TRIGGER task_reviews_are_about_work BEFORE INSERT ON task_reviews
  WHEN EXISTS (SELECT 1 FROM check_runs WHERE run_id = new.run_id)
BEGIN
  SELECT RAISE(ABORT, 'a person decides about the work, not about its check');
END;

DROP TRIGGER tasks_follow_the_path;
CREATE TRIGGER tasks_follow_the_path BEFORE UPDATE OF status ON tasks
  WHEN new.status <> old.status AND NOT (
    (old.status = 'draft' AND new.status IN ('ready','archived'))
    OR (old.status = 'ready' AND new.status IN ('draft','queued','archived'))
    OR (old.status = 'queued' AND new.status IN ('running','ready','revision_requested'))
    OR (old.status = 'running' AND new.status IN ('review','ready','revision_requested'))
    OR (old.status = 'review' AND new.status IN ('approved','revision_requested','archived'))
    OR (old.status = 'revision_requested' AND new.status IN ('queued','archived'))
    OR (old.status = 'approved' AND new.status = 'archived')
    -- Hasil yang tidak jadi diperiksa tetap sampai ke orangnya.
    OR (old.status IN ('ready','queued') AND new.status = 'review'
      AND EXISTS (SELECT 1 FROM crew_tasks k WHERE k.task_id = new.id)
      AND EXISTS (SELECT 1 FROM work_results w WHERE w.task_id = new.id
        AND NOT EXISTS (SELECT 1 FROM task_reviews v WHERE v.run_id = w.id)))
  )
BEGIN
  SELECT RAISE(ABORT, 'a task cannot skip a step');
END;
```

### Balasan percakapan

Migrasi 23 membuat satu tekanan pada **Kirim** menjadi persetujuan untuk satu balasan. Digest di tombolnya adalah digest langkahnya, jadi penerima, jendela, dan seluruh isi yang dikirim sama persis dengan yang tampil. `chat_replies` mengikat tekanan itu ke run-nya, dan view `ordered_runs` menggabungkannya dengan perintah membaca.

```sql
-- Balasan yang ditulis agen dan sudah diperiksa, dikirim dengan satu tombol di chat. Dua tombol barunya hanya bisa ditambah
-- dengan menulis ulang tabelnya, dan pemicu di tabel lain yang membacanya ikut ditulis ulang tanpa berubah.
DROP TRIGGER egress_approvals_need_presence;
DROP TRIGGER model_calls_cloud_had_presence;
CREATE TABLE chat_buttons_next (
  opaque_id_digest TEXT PRIMARY KEY CHECK (length(opaque_id_digest) = 64),
  pairing_id TEXT NOT NULL REFERENCES telegram_pairings(id),
  message_id TEXT NOT NULL REFERENCES telegram_outbox(id),
  act TEXT NOT NULL CHECK (act IN ('send_cloud','decline_cloud','show_result','accept_result','accept_and_delegate',
    'accept_and_go_on','read_and_go_on','send_reply','drop_reply')),
  subject_id TEXT NOT NULL,
  subject_digest TEXT NOT NULL CHECK (length(subject_digest) = 64),
  created_at_ms INTEGER NOT NULL,
  expires_at_ms INTEGER NOT NULL,
  used_at_ms INTEGER,
  CHECK (expires_at_ms > created_at_ms),
  CHECK (expires_at_ms - created_at_ms <= CASE WHEN act = 'send_cloud' THEN 300000 ELSE 86400000 END)
) STRICT;
INSERT INTO chat_buttons_next SELECT * FROM chat_buttons;
DROP TABLE chat_buttons;
ALTER TABLE chat_buttons_next RENAME TO chat_buttons;
CREATE INDEX chat_buttons_subject_idx ON chat_buttons(subject_id, act);
CREATE TRIGGER chat_buttons_need_a_manager BEFORE INSERT ON chat_buttons
  WHEN new.used_at_ms IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM chat_managers g JOIN telegram_outbox o ON o.pairing_id = g.pairing_id
    WHERE g.pairing_id = new.pairing_id AND o.id = new.message_id
  )
BEGIN
  SELECT RAISE(ABORT, 'a work button is only for a chat in charge');
END;
CREATE TRIGGER chat_buttons_used_once BEFORE UPDATE ON chat_buttons
  WHEN old.used_at_ms IS NOT NULL OR new.used_at_ms IS NULL
    OR new.used_at_ms NOT BETWEEN old.created_at_ms AND old.expires_at_ms - 1
    OR new.opaque_id_digest <> old.opaque_id_digest OR new.pairing_id <> old.pairing_id
    OR new.message_id <> old.message_id OR new.act <> old.act OR new.subject_id <> old.subject_id
    OR new.subject_digest <> old.subject_digest OR new.created_at_ms <> old.created_at_ms
    OR new.expires_at_ms <> old.expires_at_ms
BEGIN
  SELECT RAISE(ABORT, 'a work button is used once and in time');
END;
CREATE TRIGGER egress_approvals_need_presence BEFORE INSERT ON egress_approvals
  WHEN NOT EXISTS (
    SELECT 1 FROM presence_proofs p
    WHERE p.id = new.proof_id AND p.purpose = 'external_send' AND p.subject_id = new.run_id
      AND p.principal_id = new.principal_id AND p.session_id = new.session_id
      AND new.approved_at_ms BETWEEN p.verified_at_ms AND p.expires_at_ms
  ) AND (new.proof_id IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM chat_buttons b JOIN chat_managers g ON g.pairing_id = b.pairing_id
    JOIN telegram_pairings p ON p.id = b.pairing_id AND p.principal_id = new.principal_id
    JOIN telegram_connections c ON c.id = p.connection_id AND c.state = 'active'
    WHERE b.act = 'send_cloud' AND b.subject_id = new.run_id AND b.subject_digest = new.egress_digest
      AND b.used_at_ms = new.approved_at_ms
  ))
BEGIN
  SELECT RAISE(ABORT, 'sending needs a presence proof for this run');
END;
CREATE TRIGGER model_calls_cloud_had_presence BEFORE UPDATE OF status ON model_calls
  WHEN new.status = 'dispatched'
    AND (SELECT route FROM task_runs WHERE id = new.run_id) = 'cloud'
    AND EXISTS (
      SELECT 1 FROM egress_approvals e WHERE e.run_id = new.run_id AND e.proof_id IS NULL AND NOT EXISTS (
        SELECT 1 FROM chat_buttons b JOIN chat_managers g ON g.pairing_id = b.pairing_id
        JOIN telegram_connections c ON c.state = 'active'
          AND c.id = (SELECT connection_id FROM telegram_pairings WHERE id = b.pairing_id)
        WHERE b.act = 'send_cloud' AND b.subject_id = e.run_id AND b.subject_digest = e.egress_digest
          AND b.used_at_ms = e.approved_at_ms
      )
    )
BEGIN
  SELECT RAISE(ABORT, 'cloud dispatch requires a confirmed approval');
END;

-- Satu tekanan pada tombol Kirim, untuk satu run yang hanya mengirim balasan itu. Digest di tombolnya adalah digest
-- langkahnya, jadi yang dikirim selalu persis yang tampil: penerimanya, jendelanya, dan seluruh isinya.
CREATE TABLE chat_replies (
  run_id TEXT PRIMARY KEY REFERENCES workflow_runs(id),
  result_run_id TEXT NOT NULL REFERENCES task_runs(id),
  pairing_id TEXT NOT NULL REFERENCES telegram_pairings(id),
  proof_id TEXT NOT NULL REFERENCES presence_proofs(id),
  pressed_at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX chat_replies_result_idx ON chat_replies(result_run_id);
CREATE TRIGGER chat_replies_come_from_a_press BEFORE INSERT ON chat_replies
  WHEN NOT EXISTS (
    SELECT 1 FROM chat_buttons b JOIN chat_managers g ON g.pairing_id = b.pairing_id AND g.proof_id = new.proof_id
    JOIN workflow_runs r ON r.id = new.run_id AND r.origin = 'telegram' AND r.status = 'pending_approval'
      AND r.started_at_ms IS NULL AND r.resumed_from IS NULL AND r.created_at_ms = new.pressed_at_ms
    JOIN workflow_step_runs s ON s.workflow_run_id = r.id AND s.action_key = 'ui.set_text'
      AND s.risk = 'external_send' AND s.surface = 'screen' AND s.parameters_digest = b.subject_digest
    WHERE b.act = 'send_reply' AND b.pairing_id = new.pairing_id AND b.subject_id = new.result_run_id
      AND b.used_at_ms = new.pressed_at_ms
  ) OR (SELECT count(*) FROM workflow_step_runs WHERE workflow_run_id = new.run_id) <> 1
BEGIN
  SELECT RAISE(ABORT, 'a reply is sent by its own button, exactly as shown');
END;
-- Aplikasinya sama dengan yang dibaca atas perintah orangnya, dan hasilnya masih menunggu keputusannya.
CREATE TRIGGER chat_replies_answer_an_order BEFORE INSERT ON chat_replies
  WHEN NOT EXISTS (
    SELECT 1 FROM task_runs w JOIN tasks t ON t.id = w.task_id AND t.status = 'review' AND t.deleted_at_ms IS NULL
    JOIN chat_orders o ON o.task_id = t.id AND o.pairing_id = new.pairing_id AND o.proof_id = new.proof_id
    JOIN workflow_step_runs seen ON seen.workflow_run_id = o.run_id
    JOIN workflow_step_runs s ON s.workflow_run_id = new.run_id AND s.target_id = seen.target_id
    WHERE w.id = new.result_run_id AND w.id = (SELECT id FROM work_results WHERE task_id = t.id
        ORDER BY queued_at_ms DESC, id DESC LIMIT 1)
      AND NOT EXISTS (SELECT 1 FROM delegations d WHERE d.task_id = t.id)
  )
BEGIN
  SELECT RAISE(ABORT, 'a reply answers what its person asked for');
END;
-- Yang sudah terkirim, sedang dikirim, atau belum pasti terkirim tidak pernah dikirim lagi.
CREATE TRIGGER chat_replies_go_out_once BEFORE INSERT ON chat_replies
  WHEN EXISTS (SELECT 1 FROM chat_replies o JOIN workflow_runs r ON r.id = o.run_id
    WHERE o.result_run_id = new.result_run_id AND r.status NOT IN ('failed','blocked','cancelled'))
BEGIN
  SELECT RAISE(ABORT, 'a reply goes out once');
END;
CREATE TRIGGER chat_replies_final BEFORE UPDATE ON chat_replies
BEGIN
  SELECT RAISE(ABORT, 'a press is final');
END;
CREATE TRIGGER chat_replies_start_in_time BEFORE UPDATE OF started_at_ms ON workflow_step_runs
  WHEN new.started_at_ms IS NOT NULL AND EXISTS (SELECT 1 FROM chat_replies o WHERE o.run_id = new.workflow_run_id
    AND new.started_at_ms NOT BETWEEN o.pressed_at_ms AND o.pressed_at_ms + 300000)
BEGIN
  SELECT RAISE(ABORT, 'a press sends within five minutes');
END;

-- Balasan yang tombolnya masih berlaku: chat-nya, orangnya, dan izin aplikasinya belum berubah sejak ditekan.
CREATE VIEW button_replies AS
  SELECT r.id AS run_id, o.proof_id, p.principal_id FROM chat_replies o JOIN workflow_runs r ON r.id = o.run_id
  JOIN chat_managers g ON g.pairing_id = o.pairing_id AND g.proof_id = o.proof_id
  JOIN telegram_pairings p ON p.id = o.pairing_id AND p.state = 'active' AND p.principal_id = r.requested_by
  JOIN telegram_connections c ON c.id = p.connection_id AND c.state = 'active'
  JOIN workflow_step_runs s ON s.workflow_run_id = r.id
  JOIN automation_targets t ON t.id = s.target_id AND t.enabled = 1 AND t.grant_version = s.target_grant_version;
-- Semua run yang persetujuannya sudah diberikan orangnya dari chat.
CREATE VIEW ordered_runs AS
  SELECT run_id, proof_id, principal_id FROM ordered_reads
  UNION ALL SELECT run_id, proof_id, principal_id FROM button_replies;

DROP TRIGGER approval_telegram_needs_its_button;
CREATE TRIGGER approval_telegram_needs_its_button BEFORE INSERT ON approval_decisions
  WHEN new.channel = 'telegram' AND NOT EXISTS (
    SELECT 1 FROM telegram_callback_grants b JOIN telegram_pairings p ON p.id = b.pairing_id
    JOIN telegram_connections c ON c.id = p.connection_id
    JOIN approval_requests a ON a.id = b.approval_id
    WHERE b.approval_id = new.approval_id AND b.decision = new.decision AND b.used_at_ms = new.decided_at_ms
      AND p.principal_id = new.principal_id AND p.state = 'active' AND c.state = 'active'
      AND ((a.risk = 'read_only' AND a.allow_telegram = 1 AND p.grant_read_approval = 1)
        OR EXISTS (SELECT 1 FROM chat_approvals q JOIN chat_managers g ON g.proof_id = q.proof_id
          WHERE q.approval_id = a.id AND g.pairing_id = p.id))
  ) AND NOT (new.decision = 'approve' AND EXISTS (
    SELECT 1 FROM approval_requests a JOIN ordered_runs o ON o.run_id = a.workflow_run_id
    JOIN chat_approvals q ON q.approval_id = a.id AND q.proof_id = o.proof_id
    WHERE a.id = new.approval_id AND o.principal_id = new.principal_id
      AND NOT EXISTS (SELECT 1 FROM chat_replies y WHERE y.run_id = a.workflow_run_id
        AND new.decided_at_ms NOT BETWEEN y.pressed_at_ms AND y.pressed_at_ms + 300000)
  ))
BEGIN
  SELECT RAISE(ABORT, 'a chat decision comes from its own button or order');
END;
```

## Database uji coba

`pilot.db` hanya ada di profil uji coba. Kuncinya terpisah di vault, dan filenya tidak pernah ikut cadangan ruang kerja. Skemanya di `crates/storage_sqlite/migrations/pilot/0001_awal.sql`.

| Tabel | Isi | Aturan |
| --- | --- | --- |
| `installation` | ID acak perangkat | Satu baris |
| `participant` | ID peserta, nama, organisasi, kapasitas | ID-nya terkunci setelah tercetak di bukti |
| `consents` | Keputusan, kedua naskah yang tampil, PDF, dan sidik jarinya | Trigger menolak perubahan dan penghapusan |
| `deliveries` | PDF disimpan, WhatsApp dibuka, dan kegagalannya | Hanya bertambah |
| `licenses` | ID, masa aktif, status, alasan berakhir, dan kapan vault terbukti kosong | Kodenya tidak pernah ditulis. Yang berakhir tidak bisa aktif lagi |

## Konsistensi otomasi dan integrasi

- `scope_digest` adalah SHA-256 dari JSON kanonik yang memuat plan digest, nomor langkah, `action_key`, kelas risiko, identitas dan penanda tangan aplikasi, versi grant, selektor jendela dan kontrol, serta digest nilai literal. Perubahan satu karakter menghasilkan digest baru dan membutuhkan persetujuan baru.
- Versi workflow immutable. Approval mengikat versi, plan digest, aplikasi, parameter, kelas risiko, pemeriksa, sesi SSO, epoch penghentian, dan expiry. Dalam transaksi, konsumsi scope yang cocok, tandai `dispatching`, dan simpan bukti keputusan sebelum mengirim tindakan. Verifikasi postcondition lalu catat receipt langkah.
- Persetujuan baca-saja dapat mencakup rangkaian langkah yang tercantum pada snapshot. Persetujuan plan yang memuat aksi tulis mengizinkan antrean. Sebelum efek tulis atau kirim eksternal, periksa persetujuan desktop per langkah. Jurnal langkah memastikan aksi mengikuti versi yang disetujui.
- Jika proses berhenti setelah `dispatching`, petakan ke `needs_confirmation`. Orang memeriksa efeknya lebih dulu dan menjawab apakah langkah itu terjadi. Baru sesudah itu run bisa dilanjutkan.
- Melanjutkan run membuat run baru dengan `resumed_from`, berisi langkah yang belum selesai saja, dari versi workflow yang sama. Langkah yang sudah terbukti selesai tidak ikut. Persetujuan lama tidak ikut, jadi rencananya disetujui lagi. Satu run hanya bisa dilanjutkan satu kali.
- `dedupe_key` adalah SHA-256 dari sumber, kategori, aplikasi, ID, dan waktu kejadian. Teksnya tidak ikut, jadi judul yang diganti tidak membuat notifikasi baru, sedangkan acara yang dipindah jamnya membuatnya. Notifikasi, `notification_rule_matches`, dan draf tugas ditulis dalam satu transaksi. Judul disimpan teredaksi, dan hanya bila pemiliknya memilih itu.
- Pairing token sementara dibuat di memori, berlaku singkat, dan dipakai sekali. Chat ID dan user ID disimpan sebagai string bilangan desimal. Buat update record dan command dalam transaksi yang sama sebelum memajukan offset koneksi. Gunakan binding registry dan lease proses untuk satu pemilik polling aktif per bot pada profil OS. Recovery merekonsiliasi binding provisioning dengan koneksi workspace.
- Dedup outbox berdasarkan pasangan chat dan peristiwa bisnis. Bila respons send tidak diketahui, catat `unknown`, lalu tampilkan untuk rekonsiliasi. Hapus payload laporan menurut retensi inbox. Simpan metadata audit sesuai kebijakan tanpa menyertakan isi sensitif.
- Langkah kerja berbasis model terhubung ke `task_runs` yang memiliki ID panggilan sendiri. Notifikasi, pairing, approval, dan langkah UI yang deterministik tidak menulis receipt model.
- Saat aplikasi dimulai ulang, sesi berganti, aplikasi terkunci, atau **Hentikan otomasi** ditekan, ubah semua approval `pending` dan `approved` menjadi `revoked` dalam satu transaksi. Run yang masih `running` masuk `blocked`, atau `needs_confirmation` bila ada langkah `dispatching`. Run yang berhenti karena kunci atau aplikasi tertutup di sela langkah menyimpan alasan `paused` dan bisa dilanjutkan.
- Batas sepuluh menit dihitung dari `active_ms`, yaitu waktu langkah benar-benar bekerja. Waktu menunggu jawaban orang tidak ikut dan dibatasi tujuh hari.
- Trigger melindungi dari kesalahan kode COSMUS. Trigger tidak melindungi dari penyerang yang sudah memegang kunci database, karena ia dapat mengubah skema. Batas itu dijelaskan pada [model ancaman](09-threat-model.md).
