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
