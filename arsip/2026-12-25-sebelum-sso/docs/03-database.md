# 03 · Database dan penyimpanan

SQLite dengan dua lapis penyimpanan. Registry berlaku per profil OS dan hanya mengatur identitas lokal, routing workspace, profil perangkat, serta file model. Setiap workspace memiliki database yang otoritatif untuk membership, proyek, tugas, ledger, notifikasi, dan workflow. Direktori workspace diturunkan dari UUID yang disahkan registry.

```text
data/
  registry.sqlite3
  workspaces/<workspace_id>/workspace.sqlite3
  workspaces/<workspace_id>/artifacts/
cache/
  gguf/<sha256>
  transfers/<transfer_id>.part
```

ID entitas memakai UUIDv7 yang diserialisasi sebagai teks. Timestamp memakai Unix UTC dalam milidetik pada kolom `*_at_ms`. Nilai enum SQL di bawah merupakan representasi penyimpanan. Metadata fleksibel memakai JSON tervalidasi. Secret disimpan di vault OS, dengan referensi opaque di database.

Nyalakan foreign keys pada setiap koneksi, gunakan WAL pada database lokal, `synchronous=FULL` untuk baseline, writer terkoordinasi per workspace, dan `busy_timeout` dari konfigurasi. Bootstrap migrasi di bawah dapat dieksekusi pada SQLite dengan JSON dan FTS5. Tabel registry dan workspace menjadi migration stream berbeda. [SQLite foreign keys](https://www.sqlite.org/foreignkeys.html) · [SQLite WAL](https://www.sqlite.org/wal.html) · [SQLite Backup API](https://www.sqlite.org/backup.html)

## ERD ringkas

```mermaid
erDiagram
    PRINCIPALS ||--o{ WORKSPACE_ACCESS : routes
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
```

Relasi lain dikunci dengan FK pada migrasi. Otoritas role disimpan di `workspace_members`. `workspace_access` merupakan rute kandidat yang harus diperiksa kembali melalui database workspace. Hubungan model GGUF antara registry dan workspace diresolusi melalui service, karena SQLite menggunakan file yang berbeda.

## SQL registry

```sql
PRAGMA foreign_keys = ON;
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL;
PRAGMA busy_timeout = 5000;

CREATE TABLE principals (
  id TEXT PRIMARY KEY,
  os_account_key TEXT NOT NULL UNIQUE,
  display_name TEXT NOT NULL,
  created_at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE workspaces (
  id TEXT PRIMARY KEY,
  slug TEXT NOT NULL UNIQUE,
  title TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('provisioning','active','archived')),
  created_at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE workspace_access (
  workspace_id TEXT NOT NULL REFERENCES workspaces(id),
  principal_id TEXT NOT NULL REFERENCES principals(id),
  created_at_ms INTEGER NOT NULL,
  PRIMARY KEY (workspace_id, principal_id)
) STRICT;
CREATE INDEX workspace_access_principal_idx ON workspace_access(principal_id, workspace_id);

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

## SQL workspace inti

```sql
PRAGMA foreign_keys = ON;
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL;
PRAGMA busy_timeout = 5000;

CREATE TABLE workspace_meta (
  slot INTEGER PRIMARY KEY CHECK (slot = 1),
  workspace_id TEXT NOT NULL UNIQUE,
  created_at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE workspace_members (
  principal_id TEXT PRIMARY KEY,
  display_name TEXT NOT NULL,
  role TEXT NOT NULL CHECK (role IN ('owner','admin','operator','reviewer','viewer')),
  active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0,1)),
  updated_at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX workspace_members_role_idx ON workspace_members(role, active);

CREATE TABLE workspace_preferences (
  slot INTEGER PRIMARY KEY REFERENCES workspace_meta(slot),
  locale TEXT NOT NULL DEFAULT 'id-ID',
  egress_mode TEXT NOT NULL DEFAULT 'local_only' CHECK (egress_mode IN ('local_only','cloud_allowed')),
  office_view TEXT NOT NULL DEFAULT 'map' CHECK (office_view IN ('map','list')),
  reduce_motion INTEGER NOT NULL DEFAULT 0 CHECK (reduce_motion IN (0,1)),
  show_xp INTEGER NOT NULL DEFAULT 1 CHECK (show_xp IN (0,1)),
  version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
  updated_at_ms INTEGER NOT NULL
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
  CHECK ((route = 'rules' AND model_profile_id IS NULL AND model_ref IS NULL
    AND profile_version IS NULL AND input_token_limit IS NULL AND output_token_limit IS NULL)
    OR (route IN ('gguf','cloud') AND model_profile_id IS NOT NULL AND model_ref IS NOT NULL
    AND profile_version IS NOT NULL AND input_token_limit IS NOT NULL AND output_token_limit IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX task_runs_one_active_idx ON task_runs(task_id) WHERE status IN ('queued','running');
CREATE INDEX task_runs_claim_idx ON task_runs(status, route, queued_at_ms, id);
CREATE INDEX task_runs_history_idx ON task_runs(task_id, queued_at_ms DESC, id);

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

CREATE TABLE audit_events (
  id TEXT PRIMARY KEY,
  actor_kind TEXT NOT NULL CHECK (actor_kind IN ('member','system')),
  principal_id TEXT REFERENCES workspace_members(principal_id),
  action TEXT NOT NULL,
  subject_type TEXT NOT NULL,
  subject_id TEXT,
  outcome TEXT NOT NULL CHECK (outcome IN ('allowed','denied','failed','unknown')),
  details_json TEXT NOT NULL CHECK (json_valid(details_json)),
  created_at_ms INTEGER NOT NULL,
  CHECK (actor_kind <> 'member' OR principal_id IS NOT NULL)
) STRICT;
CREATE INDEX audit_time_idx ON audit_events(created_at_ms DESC, id);
```

## Aturan integritas dan transaksi kerja

| Operasi | Invarian |
| --- | --- |
| Provision workspace | Buat registry `provisioning`, bootstrap file database, cocokkan `workspace_meta.workspace_id` dan owner, lalu aktifkan registry. Recovery melanjutkan bootstrap yang belum lengkap. |
| Prasyarat | `task_dependencies` memperkuat relasi dalam satu proyek. Service memeriksa siklus di transaksi yang menulis perubahan. Run hanya boleh antre saat semua prasyarat disetujui. |
| Klaim run | Update bersyarat dari `queued`, tulis perubahan tugas dan event dalam transaksi, lalu mulai kerja setelah commit. Gunakan indeks satu run aktif, idempotency key, dan optimistic `tasks.version`. |
| Simpan hasil | Tulis satu `task_results` per run terminal berhasil dan ubah tugas ke `review` dalam transaksi. Run lama tetap immutable ketika revisi dijalankan. Cuplikan konteks memakai offset Unicode scalar dari versi dokumen. |
| Persetujuan | Verifikasi reviewer, run sukses yang sedang ditinjau, dan versi tugas. Tulis `task_reviews`, `xp_events` berbasis snapshot, versi tugas, dan event dalam satu transaksi. Satu keputusan per run, satu XP persetujuan per tugas. |
| Dispatch model | Simpan row `prepared` dahulu. Transisi dispatch dicatat sebelum I/O. Service memeriksa route, anggota aktif, dan kebijakan egress. Tugas aturan lokal hanya punya `task_runs`, hasil, dan audit. |
| Pemakaian | Normalisasi input dan output ke dua kategori saling lepas. Cache dan reasoning hanya dimasukkan sebagai subset bila pemetaan adapter terbukti. Simpan angka vendor teredaksi pada `raw_usage_json`. Upsert dengan pemeriksaan isi berdasarkan call ID dan commit bersama `usage_state`. Konflik data masuk rekonsiliasi. |
| Pemulihan | Tanda proses berhenti setelah dispatch adalah panggilan belum pasti. Tampilkan `unknown` sampai ada receipt yang sah. Penghitungan total hanya membaca receipt aktual. Pekerjaan ulang memiliki ID panggilan baru. |
| Konten dan file | Kueri FTS menggabungkan `document_versions` dan `documents` dengan project scope serta filter versi aktif. Tenant aktif ditentukan sebelum membuka lokasi artefak. |
| Cadangan dan retensi | Buat snapshot konsisten via Backup API. Sertakan versi skema dan manifest file. Pulihkan ke workspace staging lalu cek FK dan integritas. Untuk baseline, retensi inbox 30 hari dan audit 90 hari. Simpan ledger kerja, keputusan, dan XP bersama riwayat proyek. |

Sumber event untuk UI dapat diputar ulang dari `event_journal.sequence`. Penghapusan event lama menuntut snapshot baru jika cursor sudah terlewat. Event visual rutin memakai buffer proses. Gunakan `EXPLAIN QUERY PLAN` untuk memastikan jalur umum kasus tugas, ledger, dan role menggunakan indeks sesuai filter.

## SQL ekstensi otomasi, notifikasi, dan Telegram

Jalankan sesudah skema workspace inti. Scope approval ini melindungi tindakan pada perangkat. `task_reviews` tetap menjadi keputusan atas hasil kerja dan sumber XP.

```sql
CREATE TABLE automation_targets (
  id TEXT PRIMARY KEY,
  platform TEXT NOT NULL CHECK (platform IN ('windows','linux','macos')),
  app_identity TEXT NOT NULL,
  display_name TEXT NOT NULL,
  capabilities_json TEXT NOT NULL CHECK (json_valid(capabilities_json)),
  allowed_actions_json TEXT NOT NULL CHECK (json_valid(allowed_actions_json)),
  grant_version INTEGER NOT NULL DEFAULT 1 CHECK (grant_version >= 1),
  reviewed_by TEXT NOT NULL REFERENCES workspace_members(principal_id),
  enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0,1)),
  updated_at_ms INTEGER NOT NULL,
  UNIQUE (platform, app_identity)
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
  definition_json TEXT NOT NULL CHECK (json_valid(definition_json)),
  definition_digest TEXT NOT NULL CHECK (length(definition_digest) = 64),
  created_at_ms INTEGER NOT NULL,
  UNIQUE (workflow_id, version_number),
  UNIQUE (id, workflow_id)
) STRICT;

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
  version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
  created_at_ms INTEGER NOT NULL,
  finished_at_ms INTEGER,
  CHECK (origin = 'notification' OR requested_by IS NOT NULL)
) STRICT;
CREATE INDEX workflow_runs_status_idx ON workflow_runs(status, created_at_ms DESC);
CREATE INDEX workflow_runs_version_idx ON workflow_runs(workflow_version_id, created_at_ms DESC);

CREATE TABLE workflow_step_runs (
  id TEXT PRIMARY KEY,
  workflow_run_id TEXT NOT NULL REFERENCES workflow_runs(id),
  ordinal INTEGER NOT NULL CHECK (ordinal >= 1),
  action_key TEXT NOT NULL,
  risk TEXT NOT NULL CHECK (risk IN ('read_only','ui_write','external_send')),
  target_id TEXT REFERENCES automation_targets(id),
  target_grant_version INTEGER,
  parameters_digest TEXT NOT NULL CHECK (length(parameters_digest) = 64),
  linked_task_run_id TEXT UNIQUE REFERENCES task_runs(id),
  status TEXT NOT NULL CHECK (status IN ('pending','awaiting_approval','ready','dispatching','verified','blocked','failed','cancelled','needs_confirmation')),
  evidence_json TEXT NOT NULL CHECK (json_valid(evidence_json)),
  started_at_ms INTEGER,
  finished_at_ms INTEGER,
  UNIQUE (workflow_run_id, ordinal),
  UNIQUE (id, workflow_run_id)
) STRICT;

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
  created_at_ms INTEGER NOT NULL,
  expires_at_ms INTEGER NOT NULL,
  consumed_at_ms INTEGER,
  FOREIGN KEY (step_run_id, workflow_run_id) REFERENCES workflow_step_runs(id, workflow_run_id),
  CHECK (allow_telegram = 0 OR risk = 'read_only'),
  CHECK (expires_at_ms > created_at_ms),
  CHECK (state <> 'consumed' OR consumed_at_ms IS NOT NULL),
  CHECK ((scope_kind = 'plan' AND step_run_id IS NULL) OR (scope_kind = 'step' AND step_run_id IS NOT NULL))
) STRICT;
CREATE INDEX approval_requests_pending_idx ON approval_requests(state, expires_at_ms);

CREATE TABLE approval_decisions (
  approval_id TEXT PRIMARY KEY REFERENCES approval_requests(id),
  principal_id TEXT NOT NULL REFERENCES workspace_members(principal_id),
  channel TEXT NOT NULL CHECK (channel IN ('desktop','telegram')),
  decision TEXT NOT NULL CHECK (decision IN ('approve','reject')),
  decided_at_ms INTEGER NOT NULL,
  note TEXT NOT NULL DEFAULT ''
) STRICT;
CREATE TRIGGER approval_telegram_scope BEFORE INSERT ON approval_decisions
  WHEN new.channel = 'telegram' AND NOT EXISTS (
    SELECT 1 FROM approval_requests
    WHERE id = new.approval_id AND risk = 'read_only' AND allow_telegram = 1
  )
BEGIN
  SELECT RAISE(ABORT, 'telegram approval outside scope');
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

## Konsistensi otomasi dan integrasi

- Versi workflow immutable. Approval mengikat versi, plan digest, aplikasi, parameter, kelas risiko, pemeriksa, dan expiry. Dalam transaksi, konsumsi scope yang cocok, tandai `dispatching`, dan simpan bukti keputusan sebelum mengirim tindakan. Verifikasi postcondition lalu catat receipt langkah.
- Persetujuan baca-saja dapat mencakup rangkaian langkah yang tercantum pada snapshot. Persetujuan plan yang memuat aksi tulis mengizinkan antrean. Sebelum efek tulis atau kirim eksternal, periksa persetujuan desktop per langkah. Jurnal langkah memastikan aksi mengikuti versi yang disetujui.
- Jika proses berhenti setelah `dispatching`, petakan ke `needs_confirmation`. Pemulihan memeriksa efek yang mungkin telah terjadi. Lanjut hanya pada bagian yang terbukti aman setelah pengguna memeriksa state.
- Dedupe notifikasi memakai sumber dan ID yang stabil atau digest metadata serta jendela waktu yang dibatasi. Buat `notification_rule_matches` dan efek draft dalam transaksi yang sama. Isi yang tidak dipercaya disimpan teredaksi.
- Pairing token sementara dibuat di memori, berlaku singkat, dan dipakai sekali. Chat ID dan user ID disimpan sebagai string bilangan desimal. Buat update record dan command dalam transaksi yang sama sebelum memajukan offset koneksi. Gunakan binding registry dan lease proses untuk satu pemilik polling aktif per bot pada profil OS. Recovery merekonsiliasi binding provisioning dengan koneksi workspace.
- Dedup outbox berdasarkan pasangan chat dan peristiwa bisnis. Bila respons send tidak diketahui, catat `unknown`, lalu tampilkan untuk rekonsiliasi. Hapus payload laporan menurut retensi inbox. Simpan metadata audit sesuai kebijakan tanpa menyertakan isi sensitif.
- Langkah kerja berbasis model terhubung ke `task_runs` yang memiliki ID panggilan sendiri. Notifikasi, pairing, approval, dan langkah UI yang deterministik tidak menulis receipt model.
