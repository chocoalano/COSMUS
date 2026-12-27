-- Aplikasi yang boleh langsung dibaca ketika orangnya memintanya dari chat yang mengelola tim. Izin yang sudah ada tidak
-- ikut menyala, dan yang baru hanya menyala bersama bukti kehadiran.
ALTER TABLE automation_targets ADD COLUMN reads_on_request INTEGER NOT NULL DEFAULT 0 CHECK (reads_on_request IN (0,1));
CREATE TRIGGER automation_targets_start_asking BEFORE INSERT ON automation_targets WHEN new.reads_on_request = 1
BEGIN
  SELECT RAISE(ABORT, 'a new target always asks first');
END;
CREATE TRIGGER automation_targets_read_with_a_fresh_grant
  BEFORE UPDATE OF reads_on_request, enabled, grant_proof_id, grant_version, signer_identity ON automation_targets
  WHEN new.reads_on_request = 1 AND (new.enabled = 0 OR new.signer_identity IS NOT old.signer_identity
    OR (old.reads_on_request = 0
      AND (new.grant_proof_id IS old.grant_proof_id OR new.grant_version <= old.grant_version)))
BEGIN
  SELECT RAISE(ABORT, 'reading on request needs its own fresh grant');
END;

-- Perintah orangnya dari chat untuk satu tugas yang bahannya harus dibaca. Kosong pada `run_id` berarti masih menunggu,
-- misalnya izin aplikasinya.
CREATE TABLE chat_orders (
  task_id TEXT PRIMARY KEY REFERENCES tasks(id),
  pairing_id TEXT NOT NULL REFERENCES telegram_pairings(id),
  proof_id TEXT NOT NULL REFERENCES presence_proofs(id),
  ordered_at_ms INTEGER NOT NULL,
  run_id TEXT UNIQUE REFERENCES workflow_runs(id)
) STRICT;
CREATE TRIGGER chat_orders_need_a_manager BEFORE INSERT ON chat_orders
  WHEN new.run_id IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM chat_managers g WHERE g.pairing_id = new.pairing_id AND g.proof_id = new.proof_id
      AND new.ordered_at_ms >= g.since_ms)
BEGIN
  SELECT RAISE(ABORT, 'only a chat in charge gives orders');
END;
CREATE TRIGGER chat_orders_get_one_run BEFORE UPDATE ON chat_orders
  WHEN old.run_id IS NOT NULL OR new.task_id <> old.task_id OR new.pairing_id <> old.pairing_id
    OR new.proof_id <> old.proof_id OR new.ordered_at_ms <> old.ordered_at_ms OR NOT EXISTS (
      SELECT 1 FROM workflow_runs r JOIN workflow_versions v ON v.id = r.workflow_version_id
      WHERE r.id = new.run_id AND r.origin = 'telegram' AND r.status = 'pending_approval' AND r.started_at_ms IS NULL
        AND r.resumed_from IS NULL AND v.definition_json ->> '$.report.task_id' = new.task_id
        AND r.created_at_ms BETWEEN new.ordered_at_ms AND new.ordered_at_ms + 86400000)
BEGIN
  SELECT RAISE(ABORT, 'an order is carried out by one run for its own task');
END;

-- Run yang boleh membaca atas perintah itu, selama semuanya masih berlaku: chat-nya, izin tiap aplikasinya, dan
-- seluruh langkahnya hanya membaca. Tugas yang lahir dari hasil agen bukan perintah orangnya.
CREATE VIEW ordered_reads AS
  SELECT r.id AS run_id, o.proof_id, p.principal_id FROM chat_orders o
  JOIN workflow_runs r ON r.id = o.run_id
  JOIN chat_managers g ON g.pairing_id = o.pairing_id AND g.proof_id = o.proof_id
  JOIN telegram_pairings p ON p.id = o.pairing_id AND p.state = 'active' AND p.principal_id = r.requested_by
  JOIN telegram_connections c ON c.id = p.connection_id AND c.state = 'active'
  WHERE NOT EXISTS (SELECT 1 FROM delegations d WHERE d.task_id = o.task_id)
    AND EXISTS (SELECT 1 FROM workflow_step_runs s WHERE s.workflow_run_id = r.id)
    AND NOT EXISTS (
      SELECT 1 FROM workflow_step_runs s WHERE s.workflow_run_id = r.id AND NOT (s.action_key = 'ui.read' AND EXISTS (
        SELECT 1 FROM automation_targets t WHERE t.id = s.target_id AND t.enabled = 1 AND t.reads_on_request = 1
          AND t.grant_version = s.target_grant_version)));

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
  ) AND NOT (new.decision = 'approve' AND EXISTS (
    SELECT 1 FROM approval_requests a JOIN ordered_reads o ON o.run_id = a.workflow_run_id
    JOIN chat_approvals q ON q.approval_id = a.id AND q.proof_id = o.proof_id
    WHERE a.id = new.approval_id AND o.principal_id = new.principal_id
  ))
BEGIN
  SELECT RAISE(ABORT, 'a chat decision comes from its own button or order');
END;
