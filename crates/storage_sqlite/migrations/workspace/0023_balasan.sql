-- Balasan yang ditulis agen dan sudah diperiksa, dikirim dengan satu tombol di chat. Dua tombol barunya hanya bisa ditambah
-- dengan menulis ulang tabelnya, dan pemicu di tabel lain yang membacanya ikut ditulis ulang tanpa berubah.
DROP TRIGGER egress_approvals_need_presence;
DROP TRIGGER model_calls_cloud_had_presence;
CREATE TABLE chat_buttons_next (
  opaque_id_digest TEXT PRIMARY KEY CHECK (length(opaque_id_digest) = 64),
  pairing_id TEXT NOT NULL REFERENCES telegram_pairings(id),
  message_id TEXT NOT NULL REFERENCES telegram_outbox(id),
  act TEXT NOT NULL CHECK (act IN ('send_cloud','decline_cloud','show_result','accept_result','accept_and_delegate',
    'accept_and_go_on','read_and_go_on','send_reply','drop_reply')),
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

-- Satu tekanan pada tombol Kirim, untuk satu run yang hanya mengirim balasan itu. Digest di tombolnya adalah digest
-- langkahnya, jadi yang dikirim selalu persis yang tampil: penerimanya, jendelanya, dan seluruh isinya.
CREATE TABLE chat_replies (
  run_id TEXT PRIMARY KEY REFERENCES workflow_runs(id),
  result_run_id TEXT NOT NULL REFERENCES task_runs(id),
  pairing_id TEXT NOT NULL REFERENCES telegram_pairings(id),
  proof_id TEXT NOT NULL REFERENCES presence_proofs(id),
  pressed_at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX chat_replies_result_idx ON chat_replies(result_run_id);
CREATE TRIGGER chat_replies_come_from_a_press BEFORE INSERT ON chat_replies
  WHEN NOT EXISTS (
    SELECT 1 FROM chat_buttons b JOIN chat_managers g ON g.pairing_id = b.pairing_id AND g.proof_id = new.proof_id
    JOIN workflow_runs r ON r.id = new.run_id AND r.origin = 'telegram' AND r.status = 'pending_approval'
      AND r.started_at_ms IS NULL AND r.resumed_from IS NULL AND r.created_at_ms = new.pressed_at_ms
    JOIN workflow_step_runs s ON s.workflow_run_id = r.id AND s.action_key = 'ui.set_text'
      AND s.risk = 'external_send' AND s.surface = 'screen' AND s.parameters_digest = b.subject_digest
    WHERE b.act = 'send_reply' AND b.pairing_id = new.pairing_id AND b.subject_id = new.result_run_id
      AND b.used_at_ms = new.pressed_at_ms
  ) OR (SELECT count(*) FROM workflow_step_runs WHERE workflow_run_id = new.run_id) <> 1
BEGIN
  SELECT RAISE(ABORT, 'a reply is sent by its own button, exactly as shown');
END;
-- Aplikasinya sama dengan yang dibaca atas perintah orangnya, dan hasilnya masih menunggu keputusannya.
CREATE TRIGGER chat_replies_answer_an_order BEFORE INSERT ON chat_replies
  WHEN NOT EXISTS (
    SELECT 1 FROM task_runs w JOIN tasks t ON t.id = w.task_id AND t.status = 'review' AND t.deleted_at_ms IS NULL
    JOIN chat_orders o ON o.task_id = t.id AND o.pairing_id = new.pairing_id AND o.proof_id = new.proof_id
    JOIN workflow_step_runs seen ON seen.workflow_run_id = o.run_id
    JOIN workflow_step_runs s ON s.workflow_run_id = new.run_id AND s.target_id = seen.target_id
    WHERE w.id = new.result_run_id AND w.id = (SELECT id FROM work_results WHERE task_id = t.id
        ORDER BY queued_at_ms DESC, id DESC LIMIT 1)
      AND NOT EXISTS (SELECT 1 FROM delegations d WHERE d.task_id = t.id)
  )
BEGIN
  SELECT RAISE(ABORT, 'a reply answers what its person asked for');
END;
-- Yang sudah terkirim, sedang dikirim, atau belum pasti terkirim tidak pernah dikirim lagi.
CREATE TRIGGER chat_replies_go_out_once BEFORE INSERT ON chat_replies
  WHEN EXISTS (SELECT 1 FROM chat_replies o JOIN workflow_runs r ON r.id = o.run_id
    WHERE o.result_run_id = new.result_run_id AND r.status NOT IN ('failed','blocked','cancelled'))
BEGIN
  SELECT RAISE(ABORT, 'a reply goes out once');
END;
CREATE TRIGGER chat_replies_final BEFORE UPDATE ON chat_replies
BEGIN
  SELECT RAISE(ABORT, 'a press is final');
END;
CREATE TRIGGER chat_replies_start_in_time BEFORE UPDATE OF started_at_ms ON workflow_step_runs
  WHEN new.started_at_ms IS NOT NULL AND EXISTS (SELECT 1 FROM chat_replies o WHERE o.run_id = new.workflow_run_id
    AND new.started_at_ms NOT BETWEEN o.pressed_at_ms AND o.pressed_at_ms + 300000)
BEGIN
  SELECT RAISE(ABORT, 'a press sends within five minutes');
END;

-- Balasan yang tombolnya masih berlaku: chat-nya, orangnya, dan izin aplikasinya belum berubah sejak ditekan.
CREATE VIEW button_replies AS
  SELECT r.id AS run_id, o.proof_id, p.principal_id FROM chat_replies o JOIN workflow_runs r ON r.id = o.run_id
  JOIN chat_managers g ON g.pairing_id = o.pairing_id AND g.proof_id = o.proof_id
  JOIN telegram_pairings p ON p.id = o.pairing_id AND p.state = 'active' AND p.principal_id = r.requested_by
  JOIN telegram_connections c ON c.id = p.connection_id AND c.state = 'active'
  JOIN workflow_step_runs s ON s.workflow_run_id = r.id
  JOIN automation_targets t ON t.id = s.target_id AND t.enabled = 1 AND t.grant_version = s.target_grant_version;
-- Semua run yang persetujuannya sudah diberikan orangnya dari chat.
CREATE VIEW ordered_runs AS
  SELECT run_id, proof_id, principal_id FROM ordered_reads
  UNION ALL SELECT run_id, proof_id, principal_id FROM button_replies;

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
    SELECT 1 FROM approval_requests a JOIN ordered_runs o ON o.run_id = a.workflow_run_id
    JOIN chat_approvals q ON q.approval_id = a.id AND q.proof_id = o.proof_id
    WHERE a.id = new.approval_id AND o.principal_id = new.principal_id
      AND NOT EXISTS (SELECT 1 FROM chat_replies y WHERE y.run_id = a.workflow_run_id
        AND new.decided_at_ms NOT BETWEEN y.pressed_at_ms AND y.pressed_at_ms + 300000)
  ))
BEGIN
  SELECT RAISE(ABORT, 'a chat decision comes from its own button or order');
END;
