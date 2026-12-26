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
