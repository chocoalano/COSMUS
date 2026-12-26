ALTER TABLE notification_sources ADD COLUMN journal_cursor INTEGER NOT NULL DEFAULT 0 CHECK (journal_cursor >= 0);
ALTER TABLE notification_sources ADD COLUMN since_ms INTEGER NOT NULL DEFAULT 0;
ALTER TABLE inbox_notifications ADD COLUMN priority TEXT NOT NULL DEFAULT 'normal' CHECK (priority IN ('quiet','normal','important'));
ALTER TABLE inbox_notifications ADD COLUMN subject_id TEXT;
ALTER TABLE notification_rules ADD COLUMN title TEXT NOT NULL DEFAULT '';
ALTER TABLE notification_rules ADD COLUMN project_id TEXT REFERENCES projects(id);
ALTER TABLE notification_rules ADD COLUMN priority TEXT CHECK (priority IS NULL OR priority IN ('quiet','important'));
ALTER TABLE notification_rules ADD COLUMN approved_by TEXT REFERENCES workspace_members(principal_id);
ALTER TABLE notification_rules ADD COLUMN removed INTEGER NOT NULL DEFAULT 0 CHECK (removed IN (0,1));
ALTER TABLE notification_rule_matches ADD COLUMN outcome TEXT NOT NULL DEFAULT 'marked' CHECK (outcome IN ('marked','drafted','proposed','cooling','over_quota','stale'));
ALTER TABLE notification_rule_matches ADD COLUMN reason_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(reason_json));
ALTER TABLE notification_rule_matches ADD COLUMN proposed_version_id TEXT;

CREATE TRIGGER inbox_needs_active_source BEFORE INSERT ON inbox_notifications
  WHEN NOT EXISTS (SELECT 1 FROM notification_sources WHERE id = new.source_id AND state = 'active')
BEGIN
  SELECT RAISE(ABORT, 'the notification source is not active');
END;
CREATE TRIGGER inbox_content_immutable
  BEFORE UPDATE OF id, source_id, dedupe_key, source_app, category, summary_redacted, received_at_ms, expires_at_ms, subject_id
  ON inbox_notifications
BEGIN
  SELECT RAISE(ABORT, 'a stored notification is immutable');
END;
CREATE TRIGGER notification_rules_start_disabled BEFORE INSERT ON notification_rules WHEN new.enabled = 1
BEGIN
  SELECT RAISE(ABORT, 'a rule starts disabled');
END;
CREATE TRIGGER notification_rules_need_an_admin BEFORE UPDATE OF enabled, approved_by, removed ON notification_rules
  WHEN new.enabled = 1 AND (new.removed = 1 OR NOT EXISTS (
    SELECT 1 FROM workspace_members WHERE principal_id = new.approved_by AND active = 1 AND role IN ('owner','admin')
  ))
BEGIN
  SELECT RAISE(ABORT, 'a rule is turned on by an active owner or admin');
END;
CREATE TRIGGER notification_rules_change_is_visible
  BEFORE UPDATE OF source_id, filter_json, effect, workflow_version_id, cooldown_ms, title, project_id, priority ON notification_rules
  WHEN new.enabled = 1 OR new.rule_version <= old.rule_version
BEGIN
  SELECT RAISE(ABORT, 'a changed rule needs a new version and is off');
END;
CREATE TRIGGER rule_matches_need_active_rule BEFORE INSERT ON notification_rule_matches
  WHEN NOT EXISTS (
    SELECT 1 FROM notification_rules r JOIN inbox_notifications n ON n.source_id = r.source_id
    WHERE r.id = new.rule_id AND n.id = new.notification_id AND r.enabled = 1 AND r.rule_version = new.rule_version
  )
BEGIN
  SELECT RAISE(ABORT, 'the rule is not active for this notification');
END;
CREATE TRIGGER rule_matches_final
  BEFORE UPDATE OF notification_id, rule_id, rule_version, outcome, reason_json, proposed_version_id, matched_at_ms
  ON notification_rule_matches
BEGIN
  SELECT RAISE(ABORT, 'a rule match is final');
END;
CREATE TRIGGER rule_proposals_used_once BEFORE UPDATE OF outcome_ref ON notification_rule_matches
  WHEN old.outcome_ref IS NOT NULL OR old.outcome <> 'proposed'
BEGIN
  SELECT RAISE(ABORT, 'a proposal is used once');
END;
CREATE TRIGGER workflow_runs_notification_only_proposes BEFORE INSERT ON workflow_runs
  WHEN new.origin = 'notification' AND (new.requested_by IS NULL OR NOT EXISTS (
    SELECT 1 FROM notification_rule_matches WHERE notification_id = new.origin_notification_id
      AND outcome = 'proposed' AND outcome_ref IS NULL AND proposed_version_id = new.workflow_version_id
  ))
BEGIN
  SELECT RAISE(ABORT, 'a notification only proposes a workflow');
END;
