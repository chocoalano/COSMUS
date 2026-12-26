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
