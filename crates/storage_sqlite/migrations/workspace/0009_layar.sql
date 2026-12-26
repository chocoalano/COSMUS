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
