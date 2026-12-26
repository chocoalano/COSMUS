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
