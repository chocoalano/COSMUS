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
