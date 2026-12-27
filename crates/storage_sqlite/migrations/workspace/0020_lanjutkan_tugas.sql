-- Dua tombol baru untuk melanjutkan sebuah tugas. Daftar `act` hanya bisa bertambah dengan menulis ulang tabelnya, dan
-- pemicu di tabel lain yang membacanya ikut ditulis ulang tanpa berubah.
DROP TRIGGER egress_approvals_need_presence;
DROP TRIGGER model_calls_cloud_had_presence;
CREATE TABLE chat_buttons_next (
  opaque_id_digest TEXT PRIMARY KEY CHECK (length(opaque_id_digest) = 64),
  pairing_id TEXT NOT NULL REFERENCES telegram_pairings(id),
  message_id TEXT NOT NULL REFERENCES telegram_outbox(id),
  act TEXT NOT NULL CHECK (act IN ('send_cloud','decline_cloud','show_result','accept_result','accept_and_delegate',
    'accept_and_go_on','read_and_go_on')),
  subject_id TEXT NOT NULL,
  subject_digest TEXT NOT NULL CHECK (length(subject_digest) = 64),
  created_at_ms INTEGER NOT NULL,
  expires_at_ms INTEGER NOT NULL,
  used_at_ms INTEGER,
  CHECK (expires_at_ms > created_at_ms),
  CHECK (expires_at_ms - created_at_ms <= CASE WHEN act = 'send_cloud' THEN 300000 ELSE 86400000 END)
) STRICT;
INSERT INTO chat_buttons_next SELECT * FROM chat_buttons;
DROP TABLE chat_buttons;
ALTER TABLE chat_buttons_next RENAME TO chat_buttons;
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
