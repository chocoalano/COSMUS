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
