-- Kendali AI: satu persetujuan untuk satu tujuan di satu aplikasi. Runnya run tugas biasa, jadi hasilnya diperiksa dan
-- ditinjau seperti hasil lain. Untuk model cloud, digest persetujuannya juga menjadi digest pengirimannya.
CREATE TABLE control_sessions (
  run_id TEXT PRIMARY KEY REFERENCES task_runs(id),
  target_id TEXT NOT NULL REFERENCES automation_targets(id),
  mandate_json TEXT NOT NULL CHECK (json_valid(mandate_json)),
  mandate_digest TEXT NOT NULL CHECK (length(mandate_digest) = 64),
  proof_id TEXT NOT NULL UNIQUE REFERENCES presence_proofs(id),
  kill_switch_epoch INTEGER NOT NULL CHECK (kill_switch_epoch >= 0),
  approved_at_ms INTEGER NOT NULL,
  waited_ms INTEGER NOT NULL DEFAULT 0 CHECK (waited_ms >= 0)
) STRICT;
CREATE TRIGGER control_sessions_need_presence BEFORE INSERT ON control_sessions
  WHEN NOT EXISTS (
    SELECT 1 FROM task_runs r JOIN presence_proofs p ON p.id = new.proof_id
    JOIN workspace_members m ON m.principal_id = r.requested_by AND m.active = 1 AND m.role IN ('owner','admin')
    WHERE r.id = new.run_id AND r.status = 'queued' AND r.route IN ('gguf','cloud')
      AND (r.route = 'gguf' OR r.egress_digest = new.mandate_digest)
      AND p.purpose = 'automation_run' AND p.subject_id = r.id AND p.principal_id = r.requested_by
      AND new.approved_at_ms >= p.verified_at_ms AND new.approved_at_ms < p.expires_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'a control session needs a confirmed approval');
END;
CREATE TRIGGER control_sessions_immutable
  BEFORE UPDATE OF run_id, target_id, mandate_json, mandate_digest, proof_id, kill_switch_epoch, approved_at_ms
  ON control_sessions
  WHEN new.mandate_json <> '{}'
    OR (new.run_id, new.target_id, new.mandate_digest, new.proof_id, new.kill_switch_epoch, new.approved_at_ms)
      IS NOT (old.run_id, old.target_id, old.mandate_digest, old.proof_id, old.kill_switch_epoch, old.approved_at_ms)
    OR NOT EXISTS (
      SELECT 1 FROM task_runs r JOIN tasks t ON t.id = r.task_id WHERE r.id = old.run_id AND t.deleted_at_ms IS NOT NULL)
BEGIN
  SELECT RAISE(ABORT, 'a control session is immutable');
END;
CREATE TRIGGER control_sessions_stay BEFORE DELETE ON control_sessions
BEGIN
  SELECT RAISE(ABORT, 'control sessions are kept');
END;

-- Yang dikirim ke model di satu putaran, supaya orangnya bisa melihat persis apa yang keluar.
CREATE TABLE control_rounds (
  call_id TEXT PRIMARY KEY REFERENCES model_calls(id),
  run_id TEXT NOT NULL REFERENCES control_sessions(run_id),
  sent_digest TEXT NOT NULL CHECK (length(sent_digest) = 64),
  sent_text TEXT,
  sent_at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX control_rounds_run_idx ON control_rounds(run_id, sent_at_ms, call_id);
CREATE TRIGGER control_rounds_own_call BEFORE INSERT ON control_rounds
  WHEN new.sent_text IS NULL OR NOT EXISTS (SELECT 1 FROM model_calls WHERE id = new.call_id AND run_id = new.run_id)
BEGIN
  SELECT RAISE(ABORT, 'a control round belongs to a call of its run');
END;
CREATE TRIGGER control_rounds_only_blank BEFORE UPDATE ON control_rounds
  WHEN new.sent_text IS NOT NULL
    OR (new.call_id, new.run_id, new.sent_digest, new.sent_at_ms)
      IS NOT (old.call_id, old.run_id, old.sent_digest, old.sent_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'a control round is immutable');
END;
CREATE TRIGGER control_rounds_stay BEFORE DELETE ON control_rounds
BEGIN
  SELECT RAISE(ABORT, 'control rounds are kept');
END;
CREATE TRIGGER model_calls_control_is_shown BEFORE UPDATE OF status ON model_calls
  WHEN new.status = 'dispatched' AND EXISTS (SELECT 1 FROM control_sessions WHERE run_id = new.run_id)
    AND NOT EXISTS (SELECT 1 FROM control_rounds WHERE call_id = new.id)
BEGIN
  SELECT RAISE(ABORT, 'what a control session sends must be kept');
END;

-- Satu langkah yang dipilih model, apa pun akhirnya.
CREATE TABLE control_steps (
  id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL REFERENCES control_sessions(run_id),
  ordinal INTEGER NOT NULL CHECK (ordinal BETWEEN 1 AND 60),
  action_key TEXT NOT NULL CHECK (action_key IN ('app.launch','window.focus','ui.read','ui.set_text','ui.invoke',
    'screen.read','screen.type','screen.press','screen.scroll','screen.tour','screen.reply')),
  step_json TEXT NOT NULL CHECK (json_valid(step_json)),
  step_digest TEXT NOT NULL CHECK (length(step_digest) = 64),
  status TEXT NOT NULL CHECK (status IN ('ready','waiting','allowed','declined','dispatching','shown','done',
    'unproven','failed','refused')),
  code TEXT,
  answer_proof_id TEXT UNIQUE REFERENCES presence_proofs(id),
  answered_at_ms INTEGER,
  seen_text TEXT,
  created_at_ms INTEGER NOT NULL,
  started_at_ms INTEGER,
  ended_at_ms INTEGER,
  UNIQUE (run_id, ordinal)
) STRICT;
CREATE UNIQUE INDEX control_steps_one_at_a_time_idx ON control_steps(run_id)
  WHERE status IN ('ready','waiting','allowed','dispatching','shown');
CREATE TRIGGER control_steps_start_fresh BEFORE INSERT ON control_steps
  WHEN new.status NOT IN ('ready','waiting','shown','refused')
    -- Sesi yang hanya menunjuk tidak punya langkah yang bisa dijalankan, dan sesi lain tidak punya yang ditunjuk.
    OR (new.status <> 'refused' AND (new.status = 'shown') IS NOT coalesce((
      SELECT json_extract(mandate_json, '$.manner') = 'points' FROM control_sessions WHERE run_id = new.run_id), 0))
    OR (new.action_key = 'screen.reply' AND new.status = 'ready')
    OR new.answer_proof_id IS NOT NULL OR new.started_at_ms IS NOT NULL OR new.seen_text IS NOT NULL
    OR coalesce((SELECT status FROM task_runs WHERE id = new.run_id), '') <> 'running'
BEGIN
  SELECT RAISE(ABORT, 'a control step starts in a running session');
END;
CREATE TRIGGER control_steps_follow_the_path BEFORE UPDATE OF status ON control_steps
  WHEN new.status <> old.status AND NOT (
    (old.status = 'ready' AND new.status IN ('dispatching','refused','failed'))
    OR (old.status = 'waiting' AND new.status IN ('allowed','declined','refused','failed'))
    OR (old.status = 'allowed' AND new.status IN ('dispatching','refused','failed'))
    OR (old.status = 'dispatching' AND new.status IN ('done','unproven','failed'))
    OR (old.status = 'shown' AND new.status IN ('done','unproven','refused','failed'))
  )
BEGIN
  SELECT RAISE(ABORT, 'a control step cannot skip a state');
END;
CREATE TRIGGER control_steps_need_an_answer BEFORE UPDATE OF status ON control_steps
  WHEN new.status = 'allowed' AND NOT EXISTS (
    SELECT 1 FROM presence_proofs p JOIN task_runs r ON r.id = new.run_id AND r.requested_by = p.principal_id
    WHERE p.id = new.answer_proof_id AND p.purpose = 'external_send' AND p.subject_id = new.id
      AND new.answered_at_ms >= p.verified_at_ms AND new.answered_at_ms < p.expires_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'this control step needs a confirmed answer');
END;
CREATE TRIGGER control_steps_dispatch_in_session BEFORE UPDATE OF status ON control_steps
  WHEN new.status = 'dispatching' AND NOT EXISTS (
    SELECT 1 FROM control_sessions s JOIN task_runs r ON r.id = s.run_id AND r.status = 'running'
    JOIN automation_targets t ON t.id = s.target_id AND t.enabled = 1
    JOIN workspace_members m ON m.principal_id = r.requested_by AND m.active = 1 AND m.role IN ('owner','admin')
    WHERE s.run_id = new.run_id AND new.started_at_ms BETWEEN s.approved_at_ms AND s.approved_at_ms + 1800000)
BEGIN
  SELECT RAISE(ABORT, 'a control step runs only inside its approved session');
END;
CREATE TRIGGER control_steps_keep_what_was_chosen
  BEFORE UPDATE OF id, run_id, ordinal, action_key, step_json, step_digest, created_at_ms ON control_steps
  WHEN new.step_json <> '{}'
    OR (new.id, new.run_id, new.ordinal, new.action_key, new.step_digest, new.created_at_ms)
      IS NOT (old.id, old.run_id, old.ordinal, old.action_key, old.step_digest, old.created_at_ms)
    OR NOT EXISTS (
      SELECT 1 FROM task_runs r JOIN tasks t ON t.id = r.task_id WHERE r.id = old.run_id AND t.deleted_at_ms IS NOT NULL)
BEGIN
  SELECT RAISE(ABORT, 'a control step is immutable');
END;
CREATE TRIGGER control_steps_keep_the_answer BEFORE UPDATE OF answer_proof_id, answered_at_ms ON control_steps
  WHEN old.answered_at_ms IS NOT NULL
BEGIN
  SELECT RAISE(ABORT, 'an answer is final');
END;
CREATE TRIGGER control_steps_stay BEFORE DELETE ON control_steps
BEGIN
  SELECT RAISE(ABORT, 'control steps are kept');
END;
