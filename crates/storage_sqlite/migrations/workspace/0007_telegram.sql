ALTER TABLE telegram_connections ADD COLUMN bot_name TEXT NOT NULL DEFAULT '';
ALTER TABLE telegram_connections ADD COLUMN blocked_code TEXT CHECK (blocked_code IS NULL OR blocked_code IN ('token','conflict'));
ALTER TABLE telegram_connections ADD COLUMN last_update_at_ms INTEGER;
ALTER TABLE telegram_pairings ADD COLUMN person_name TEXT NOT NULL DEFAULT '';
ALTER TABLE telegram_pairings ADD COLUMN approval_proof_id TEXT REFERENCES presence_proofs(id);
CREATE UNIQUE INDEX telegram_one_connection_idx ON telegram_connections((1)) WHERE state IN ('pairing','active','blocked');
CREATE UNIQUE INDEX telegram_one_pairing_idx ON telegram_pairings(connection_id) WHERE state = 'active';

CREATE TRIGGER telegram_connections_start_unpaired BEFORE INSERT ON telegram_connections WHEN new.state <> 'pairing'
BEGIN
  SELECT RAISE(ABORT, 'a bot starts without a paired chat');
END;
CREATE TRIGGER telegram_connections_need_a_pairing BEFORE UPDATE OF state ON telegram_connections
  WHEN new.state = 'active' AND NOT EXISTS (
    SELECT 1 FROM telegram_pairings WHERE connection_id = new.id AND state = 'active'
  )
BEGIN
  SELECT RAISE(ABORT, 'a bot is active only with a paired chat');
END;
CREATE TRIGGER telegram_pairings_need_presence BEFORE INSERT ON telegram_pairings
  WHEN new.grant_read_approval = 1 OR NOT EXISTS (
    SELECT 1 FROM presence_proofs p JOIN workspace_members m ON m.principal_id = p.principal_id
    WHERE p.id = new.paired_proof_id AND p.purpose = 'pair_telegram' AND p.subject_id = new.connection_id
      AND p.principal_id = new.principal_id AND new.paired_at_ms >= p.verified_at_ms AND new.paired_at_ms < p.expires_at_ms
      AND m.active = 1 AND m.role IN ('owner','admin')
  )
BEGIN
  SELECT RAISE(ABORT, 'pairing needs the presence of an owner or admin');
END;
CREATE TRIGGER telegram_pairings_change_needs_presence
  BEFORE UPDATE OF state, connection_id, principal_id, chat_id, telegram_user_id, paired_proof_id, paired_at_ms ON telegram_pairings
  WHEN new.state = 'active' AND (new.grant_read_approval = 1 OR NOT EXISTS (
    SELECT 1 FROM presence_proofs p JOIN workspace_members m ON m.principal_id = p.principal_id
    WHERE p.id = new.paired_proof_id AND p.id <> old.paired_proof_id AND p.purpose = 'pair_telegram'
      AND p.subject_id = new.connection_id AND p.principal_id = new.principal_id
      AND new.paired_at_ms >= p.verified_at_ms AND new.paired_at_ms < p.expires_at_ms
      AND m.active = 1 AND m.role IN ('owner','admin')
  ))
BEGIN
  SELECT RAISE(ABORT, 'a changed pairing needs a new presence proof');
END;
CREATE TRIGGER telegram_approval_needs_presence BEFORE UPDATE OF grant_read_approval, approval_proof_id ON telegram_pairings
  WHEN new.grant_read_approval = 1 AND (new.state <> 'active' OR new.approval_proof_id IS old.approval_proof_id OR NOT EXISTS (
    SELECT 1 FROM presence_proofs WHERE id = new.approval_proof_id AND purpose = 'pair_telegram'
      AND subject_id = new.id AND principal_id = new.principal_id
  ))
BEGIN
  SELECT RAISE(ABORT, 'approving from a chat needs its own presence proof');
END;
CREATE TRIGGER telegram_updates_final BEFORE UPDATE ON telegram_updates
BEGIN
  SELECT RAISE(ABORT, 'a handled update is final');
END;
CREATE TRIGGER telegram_callbacks_in_scope BEFORE INSERT ON telegram_callback_grants
  WHEN new.used_at_ms IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM approval_requests a, telegram_pairings p WHERE a.id = new.approval_id AND p.id = new.pairing_id
      AND a.allow_telegram = 1 AND a.risk = 'read_only' AND a.state = 'pending' AND new.expires_at_ms <= a.expires_at_ms
      AND p.state = 'active' AND p.grant_read_approval = 1
  )
BEGIN
  SELECT RAISE(ABORT, 'a chat button is only for an allowed read-only approval');
END;
CREATE TRIGGER telegram_callbacks_used_once BEFORE UPDATE ON telegram_callback_grants
  WHEN old.used_at_ms IS NOT NULL OR new.used_at_ms IS NULL OR new.used_at_ms >= old.expires_at_ms
    OR new.opaque_id_digest <> old.opaque_id_digest OR new.pairing_id <> old.pairing_id
    OR new.approval_id <> old.approval_id OR new.decision <> old.decision OR new.expires_at_ms <> old.expires_at_ms
BEGIN
  SELECT RAISE(ABORT, 'a chat button is used once and in time');
END;
CREATE TRIGGER telegram_outbox_starts_queued BEFORE INSERT ON telegram_outbox
  WHEN new.status <> 'queued' OR NOT EXISTS (SELECT 1 FROM telegram_pairings WHERE id = new.pairing_id AND state = 'active')
BEGIN
  SELECT RAISE(ABORT, 'a message is queued for a paired chat');
END;
CREATE TRIGGER telegram_outbox_content_immutable
  BEFORE UPDATE OF id, pairing_id, dedupe_key, report_redacted_json ON telegram_outbox
BEGIN
  SELECT RAISE(ABORT, 'a queued message is immutable');
END;
CREATE TRIGGER telegram_outbox_needs_active_bot BEFORE UPDATE OF status ON telegram_outbox
  WHEN new.status = 'sending' AND (old.status <> 'queued' OR NOT EXISTS (
    SELECT 1 FROM telegram_pairings p JOIN telegram_connections c ON c.id = p.connection_id
    WHERE p.id = new.pairing_id AND p.state = 'active' AND c.state = 'active'
  ))
BEGIN
  SELECT RAISE(ABORT, 'a message leaves once, from an active bot');
END;
CREATE TRIGGER workflow_runs_telegram_needs_a_pairing BEFORE INSERT ON workflow_runs
  WHEN new.origin = 'telegram' AND NOT EXISTS (
    SELECT 1 FROM telegram_pairings p JOIN telegram_connections c ON c.id = p.connection_id
    WHERE p.principal_id = new.requested_by AND p.state = 'active' AND c.state = 'active'
  )
BEGIN
  SELECT RAISE(ABORT, 'a chat run needs its paired member');
END;
CREATE TRIGGER approval_telegram_needs_its_button BEFORE INSERT ON approval_decisions
  WHEN new.channel = 'telegram' AND NOT EXISTS (
    SELECT 1 FROM telegram_callback_grants g JOIN telegram_pairings p ON p.id = g.pairing_id
    JOIN telegram_connections c ON c.id = p.connection_id
    WHERE g.approval_id = new.approval_id AND g.decision = new.decision AND g.used_at_ms = new.decided_at_ms
      AND p.principal_id = new.principal_id AND p.state = 'active' AND p.grant_read_approval = 1 AND c.state = 'active'
  )
BEGIN
  SELECT RAISE(ABORT, 'a chat decision comes from its own button');
END;

DROP TRIGGER workflow_runs_notification_only_proposes;
CREATE TABLE notification_rule_matches_next (
  notification_id TEXT NOT NULL REFERENCES inbox_notifications(id) ON DELETE CASCADE,
  rule_id TEXT NOT NULL REFERENCES notification_rules(id),
  rule_version INTEGER NOT NULL,
  outcome_ref TEXT,
  matched_at_ms INTEGER NOT NULL,
  outcome TEXT NOT NULL CHECK (outcome IN ('marked','drafted','proposed','relayed','cooling','over_quota','stale')),
  reason_json TEXT NOT NULL CHECK (json_valid(reason_json)),
  proposed_version_id TEXT,
  PRIMARY KEY (notification_id, rule_id, rule_version)
) STRICT;
INSERT INTO notification_rule_matches_next SELECT notification_id, rule_id, rule_version, outcome_ref, matched_at_ms,
  outcome, reason_json, proposed_version_id FROM notification_rule_matches;
DROP TABLE notification_rule_matches;
ALTER TABLE notification_rule_matches_next RENAME TO notification_rule_matches;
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
