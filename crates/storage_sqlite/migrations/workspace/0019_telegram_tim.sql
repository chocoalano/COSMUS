CREATE TABLE chat_managers (
  pairing_id TEXT PRIMARY KEY REFERENCES telegram_pairings(id),
  proof_id TEXT NOT NULL UNIQUE REFERENCES presence_proofs(id),
  since_ms INTEGER NOT NULL,
  told_sequence INTEGER NOT NULL CHECK (told_sequence >= 0)
) STRICT;
CREATE TRIGGER chat_managers_need_presence BEFORE INSERT ON chat_managers
  WHEN NOT EXISTS (
    SELECT 1 FROM telegram_pairings p JOIN telegram_connections c ON c.id = p.connection_id
    JOIN workspace_members m ON m.principal_id = p.principal_id
    JOIN presence_proofs f ON f.id = new.proof_id AND f.principal_id = p.principal_id
    WHERE p.id = new.pairing_id AND p.state = 'active' AND c.state = 'active'
      AND m.active = 1 AND m.role IN ('owner','admin')
      AND f.purpose = 'pair_telegram' AND f.subject_id = p.id || '/team'
      AND new.since_ms >= f.verified_at_ms AND new.since_ms < f.expires_at_ms
  )
BEGIN
  SELECT RAISE(ABORT, 'managing from a chat needs its own presence proof');
END;
CREATE TRIGGER chat_managers_stay BEFORE UPDATE OF pairing_id, proof_id, since_ms ON chat_managers
BEGIN
  SELECT RAISE(ABORT, 'a chat in charge is not handed over');
END;
CREATE TRIGGER telegram_pairings_release_first
  BEFORE UPDATE OF state, connection_id, principal_id, chat_id, telegram_user_id, paired_proof_id, paired_at_ms ON telegram_pairings
  WHEN EXISTS (SELECT 1 FROM chat_managers WHERE pairing_id = old.id)
BEGIN
  SELECT RAISE(ABORT, 'a chat stops managing before its pairing changes');
END;

CREATE TABLE chat_approvals (
  approval_id TEXT PRIMARY KEY REFERENCES approval_requests(id),
  proof_id TEXT NOT NULL REFERENCES presence_proofs(id)
) STRICT;
CREATE TRIGGER chat_approvals_need_a_manager BEFORE INSERT ON chat_approvals
  WHEN NOT EXISTS (
    SELECT 1 FROM approval_requests a, chat_managers g WHERE a.id = new.approval_id AND a.state = 'pending'
      AND g.proof_id = new.proof_id
  )
BEGIN
  SELECT RAISE(ABORT, 'only a chat in charge is asked');
END;
CREATE TRIGGER chat_approvals_final BEFORE UPDATE ON chat_approvals
BEGIN
  SELECT RAISE(ABORT, 'a question stays with its chat');
END;

CREATE TABLE chat_buttons (
  opaque_id_digest TEXT PRIMARY KEY CHECK (length(opaque_id_digest) = 64),
  pairing_id TEXT NOT NULL REFERENCES telegram_pairings(id),
  message_id TEXT NOT NULL REFERENCES telegram_outbox(id),
  act TEXT NOT NULL CHECK (act IN ('send_cloud','decline_cloud','show_result','accept_result','accept_and_delegate')),
  subject_id TEXT NOT NULL,
  subject_digest TEXT NOT NULL CHECK (length(subject_digest) = 64),
  created_at_ms INTEGER NOT NULL,
  expires_at_ms INTEGER NOT NULL,
  used_at_ms INTEGER,
  CHECK (expires_at_ms > created_at_ms),
  CHECK (expires_at_ms - created_at_ms <= CASE WHEN act = 'send_cloud' THEN 300000 ELSE 86400000 END)
) STRICT;
CREATE INDEX chat_buttons_subject_idx ON chat_buttons(subject_id, act);
CREATE TRIGGER chat_buttons_need_a_manager BEFORE INSERT ON chat_buttons
  WHEN new.used_at_ms IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM chat_managers g JOIN telegram_outbox o ON o.pairing_id = g.pairing_id
    WHERE g.pairing_id = new.pairing_id AND o.id = new.message_id
  )
BEGIN
  SELECT RAISE(ABORT, 'a work button is only for a chat in charge');
END;
CREATE TRIGGER chat_buttons_used_once BEFORE UPDATE ON chat_buttons
  WHEN old.used_at_ms IS NOT NULL OR new.used_at_ms IS NULL
    OR new.used_at_ms NOT BETWEEN old.created_at_ms AND old.expires_at_ms - 1
    OR new.opaque_id_digest <> old.opaque_id_digest OR new.pairing_id <> old.pairing_id
    OR new.message_id <> old.message_id OR new.act <> old.act OR new.subject_id <> old.subject_id
    OR new.subject_digest <> old.subject_digest OR new.created_at_ms <> old.created_at_ms
    OR new.expires_at_ms <> old.expires_at_ms
BEGIN
  SELECT RAISE(ABORT, 'a work button is used once and in time');
END;

CREATE TABLE delegations (
  task_id TEXT PRIMARY KEY REFERENCES tasks(id),
  run_id TEXT NOT NULL REFERENCES task_runs(id),
  created_at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX delegations_run_idx ON delegations(run_id);
CREATE TRIGGER delegations_need_an_approved_result BEFORE INSERT ON delegations
  WHEN NOT EXISTS (SELECT 1 FROM task_reviews WHERE run_id = new.run_id AND decision = 'approved')
BEGIN
  SELECT RAISE(ABORT, 'an agent hands out work only from an approved result');
END;
CREATE TRIGGER delegations_final BEFORE UPDATE ON delegations
BEGIN
  SELECT RAISE(ABORT, 'a delegation is final');
END;

DROP TRIGGER approval_telegram_scope;
CREATE TRIGGER approval_telegram_scope BEFORE INSERT ON approval_decisions
  WHEN new.channel = 'telegram'
    AND NOT EXISTS (
      SELECT 1 FROM approval_requests
      WHERE id = new.approval_id AND risk = 'read_only' AND allow_telegram = 1
    )
    AND NOT EXISTS (SELECT 1 FROM chat_approvals WHERE approval_id = new.approval_id)
BEGIN
  SELECT RAISE(ABORT, 'telegram approval outside scope');
END;
DROP TRIGGER telegram_callbacks_in_scope;
CREATE TRIGGER telegram_callbacks_in_scope BEFORE INSERT ON telegram_callback_grants
  WHEN new.used_at_ms IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM approval_requests a, telegram_pairings p WHERE a.id = new.approval_id AND p.id = new.pairing_id
      AND a.state = 'pending' AND new.expires_at_ms <= a.expires_at_ms AND p.state = 'active'
      AND ((a.allow_telegram = 1 AND a.risk = 'read_only' AND p.grant_read_approval = 1)
        OR EXISTS (SELECT 1 FROM chat_approvals q JOIN chat_managers g ON g.proof_id = q.proof_id
          WHERE q.approval_id = a.id AND g.pairing_id = p.id))
  )
BEGIN
  SELECT RAISE(ABORT, 'a chat button is only for an allowed read-only approval');
END;
DROP TRIGGER approval_telegram_needs_its_button;
CREATE TRIGGER approval_telegram_needs_its_button BEFORE INSERT ON approval_decisions
  WHEN new.channel = 'telegram' AND NOT EXISTS (
    SELECT 1 FROM telegram_callback_grants b JOIN telegram_pairings p ON p.id = b.pairing_id
    JOIN telegram_connections c ON c.id = p.connection_id
    JOIN approval_requests a ON a.id = b.approval_id
    WHERE b.approval_id = new.approval_id AND b.decision = new.decision AND b.used_at_ms = new.decided_at_ms
      AND p.principal_id = new.principal_id AND p.state = 'active' AND c.state = 'active'
      AND ((a.risk = 'read_only' AND a.allow_telegram = 1 AND p.grant_read_approval = 1)
        OR EXISTS (SELECT 1 FROM chat_approvals q JOIN chat_managers g ON g.proof_id = q.proof_id
          WHERE q.approval_id = a.id AND g.pairing_id = p.id))
  )
BEGIN
  SELECT RAISE(ABORT, 'a chat decision comes from its own button');
END;
DROP TRIGGER approval_write_needs_presence;
CREATE TRIGGER approval_write_needs_presence BEFORE INSERT ON approval_decisions
  WHEN new.decision = 'approve' AND new.channel = 'desktop'
    AND (SELECT risk FROM approval_requests WHERE id = new.approval_id) <> 'read_only'
    AND NOT EXISTS (
      SELECT 1 FROM approval_requests a
      JOIN presence_proofs p ON p.id = new.presence_proof_id
      WHERE a.id = new.approval_id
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
DROP TRIGGER step_dispatch_needs_own_approval;
CREATE TRIGGER step_dispatch_needs_own_approval BEFORE UPDATE OF status ON workflow_step_runs
  WHEN new.status = 'dispatching' AND new.risk <> 'read_only' AND NOT EXISTS (
    SELECT 1 FROM approval_requests a
    JOIN approval_decisions d ON d.approval_id = a.id AND d.decision = 'approve'
    WHERE a.step_run_id = new.id AND a.scope_kind = 'step' AND a.state = 'consumed'
      AND a.risk = new.risk AND a.scope_digest = new.scope_digest
      AND (d.channel = 'desktop' OR EXISTS (
        SELECT 1 FROM chat_approvals q JOIN chat_managers g ON g.proof_id = q.proof_id
        JOIN telegram_pairings p ON p.id = g.pairing_id AND p.principal_id = d.principal_id
        JOIN telegram_connections c ON c.id = p.connection_id AND c.state = 'active'
        WHERE q.approval_id = a.id))
  )
BEGIN
  SELECT RAISE(ABORT, 'write dispatch requires its own approval from someone in charge');
END;

DROP TRIGGER egress_approvals_need_presence;
CREATE TRIGGER egress_approvals_need_presence BEFORE INSERT ON egress_approvals
  WHEN NOT EXISTS (
    SELECT 1 FROM presence_proofs p
    WHERE p.id = new.proof_id AND p.purpose = 'external_send' AND p.subject_id = new.run_id
      AND p.principal_id = new.principal_id AND p.session_id = new.session_id
      AND new.approved_at_ms BETWEEN p.verified_at_ms AND p.expires_at_ms
  ) AND (new.proof_id IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM chat_buttons b JOIN chat_managers g ON g.pairing_id = b.pairing_id
    JOIN telegram_pairings p ON p.id = b.pairing_id AND p.principal_id = new.principal_id
    JOIN telegram_connections c ON c.id = p.connection_id AND c.state = 'active'
    WHERE b.act = 'send_cloud' AND b.subject_id = new.run_id AND b.subject_digest = new.egress_digest
      AND b.used_at_ms = new.approved_at_ms
  ))
BEGIN
  SELECT RAISE(ABORT, 'sending needs a presence proof for this run');
END;
DROP TRIGGER model_calls_cloud_had_presence;
CREATE TRIGGER model_calls_cloud_had_presence BEFORE UPDATE OF status ON model_calls
  WHEN new.status = 'dispatched'
    AND (SELECT route FROM task_runs WHERE id = new.run_id) = 'cloud'
    AND EXISTS (
      SELECT 1 FROM egress_approvals e WHERE e.run_id = new.run_id AND e.proof_id IS NULL AND NOT EXISTS (
        SELECT 1 FROM chat_buttons b JOIN chat_managers g ON g.pairing_id = b.pairing_id
        JOIN telegram_connections c ON c.state = 'active'
          AND c.id = (SELECT connection_id FROM telegram_pairings WHERE id = b.pairing_id)
        WHERE b.act = 'send_cloud' AND b.subject_id = e.run_id AND b.subject_digest = e.egress_digest
          AND b.used_at_ms = e.approved_at_ms
      )
    )
BEGIN
  SELECT RAISE(ABORT, 'cloud dispatch requires a confirmed approval');
END;
