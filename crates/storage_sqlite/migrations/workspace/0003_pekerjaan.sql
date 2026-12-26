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
