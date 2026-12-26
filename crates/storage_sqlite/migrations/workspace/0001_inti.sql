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
