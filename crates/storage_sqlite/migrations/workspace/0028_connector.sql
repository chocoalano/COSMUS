-- Connectors: layanan lain yang dihubungkan orangnya lewat MCP. Tokennya hanya ada di vault OS.
CREATE TABLE connectors (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  address TEXT NOT NULL CHECK (address LIKE 'https://%'),
  sign_in TEXT NOT NULL CHECK (sign_in IN ('token','browser')),
  secret_ref TEXT NOT NULL UNIQUE,
  -- Naik setiap kali akunnya diganti, sehingga pekerjaan yang disetujui untuk akun lama berhenti.
  version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
  proof_id TEXT NOT NULL UNIQUE REFERENCES presence_proofs(id),
  -- Mengapa sekarang tidak bisa dipakai.
  trouble TEXT,
  left_out INTEGER NOT NULL DEFAULT 0 CHECK (left_out >= 0),
  tools_at_ms INTEGER,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  removed_at_ms INTEGER
) STRICT;
CREATE TRIGGER connectors_need_presence BEFORE INSERT ON connectors
  WHEN new.version <> 1 OR new.tools_at_ms IS NOT NULL OR new.removed_at_ms IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM presence_proofs p JOIN workspace_members m ON m.principal_id = p.principal_id AND m.active = 1
      AND m.role IN ('owner','admin')
    WHERE p.id = new.proof_id AND p.purpose = 'grant_target' AND p.subject_id = new.id
      AND new.created_at_ms >= p.verified_at_ms AND new.created_at_ms < p.expires_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'a connector needs a presence proof');
END;
CREATE TRIGGER connectors_keep_their_address
  BEFORE UPDATE OF id, address, sign_in, secret_ref, proof_id, created_at_ms ON connectors
BEGIN
  SELECT RAISE(ABORT, 'where a connector leads is immutable');
END;
CREATE TRIGGER connectors_version_goes_up BEFORE UPDATE OF version ON connectors
  WHEN new.version <= old.version
BEGIN
  SELECT RAISE(ABORT, 'a connector version only goes up');
END;
CREATE TRIGGER connectors_no_revival BEFORE UPDATE ON connectors
  WHEN old.removed_at_ms IS NOT NULL
BEGIN
  SELECT RAISE(ABORT, 'a removed connector stays removed');
END;
CREATE TRIGGER connectors_stay BEFORE DELETE ON connectors
BEGIN
  SELECT RAISE(ABORT, 'connectors are kept');
END;

-- Alat menurut servernya, dan pilihan orangnya. `chosen_digest` adalah sidik alat yang dilihatnya saat memilih.
CREATE TABLE connector_tools (
  connector_id TEXT NOT NULL REFERENCES connectors(id),
  name TEXT NOT NULL,
  ordinal INTEGER NOT NULL CHECK (ordinal >= 1),
  tool_json TEXT NOT NULL CHECK (json_valid(tool_json)),
  tool_digest TEXT NOT NULL CHECK (length(tool_digest) = 64),
  choice TEXT NOT NULL CHECK (choice IN ('off','ask','runs')),
  chosen_digest TEXT,
  proof_id TEXT REFERENCES presence_proofs(id),
  chosen_at_ms INTEGER,
  PRIMARY KEY (connector_id, name),
  CHECK (choice = 'off' OR chosen_digest IS tool_digest)
) STRICT;
CREATE TRIGGER connector_tools_start_quiet BEFORE INSERT ON connector_tools
  WHEN new.choice = 'runs'
    OR (new.choice = 'ask' AND (SELECT tools_at_ms FROM connectors WHERE id = new.connector_id) IS NOT NULL)
BEGIN
  SELECT RAISE(ABORT, 'a new tool waits for a choice');
END;
CREATE TRIGGER connector_tools_changed_is_off BEFORE UPDATE OF tool_json, tool_digest ON connector_tools
  WHEN new.choice <> 'off'
BEGIN
  SELECT RAISE(ABORT, 'a changed tool waits for a new choice');
END;
CREATE TRIGGER connector_tools_run_with_presence BEFORE UPDATE OF choice ON connector_tools
  WHEN new.choice = 'runs' AND old.choice <> 'runs' AND (
    json_extract(new.tool_json, '$.claims_to_read') IS NOT 1 OR NOT EXISTS (
      SELECT 1 FROM presence_proofs p JOIN workspace_members m ON m.principal_id = p.principal_id AND m.active = 1
        AND m.role IN ('owner','admin')
      WHERE p.id = new.proof_id AND p.purpose = 'grant_target' AND p.subject_id = new.connector_id
        AND new.chosen_at_ms >= p.verified_at_ms AND new.chosen_at_ms < p.expires_at_ms))
BEGIN
  SELECT RAISE(ABORT, 'a tool runs by itself only after a presence proof');
END;

-- Satu persetujuan untuk satu tujuan dengan beberapa connector. Runnya run tugas biasa, seperti di Kendali AI.
CREATE TABLE connector_missions (
  run_id TEXT PRIMARY KEY REFERENCES task_runs(id),
  mission_json TEXT NOT NULL CHECK (json_valid(mission_json)),
  mission_digest TEXT NOT NULL CHECK (length(mission_digest) = 64),
  proof_id TEXT NOT NULL UNIQUE REFERENCES presence_proofs(id),
  kill_switch_epoch INTEGER NOT NULL CHECK (kill_switch_epoch >= 0),
  approved_at_ms INTEGER NOT NULL,
  waited_ms INTEGER NOT NULL DEFAULT 0 CHECK (waited_ms >= 0)
) STRICT;
CREATE TRIGGER connector_missions_need_presence BEFORE INSERT ON connector_missions
  WHEN NOT EXISTS (
    SELECT 1 FROM task_runs r JOIN presence_proofs p ON p.id = new.proof_id
    JOIN workspace_members m ON m.principal_id = r.requested_by AND m.active = 1 AND m.role IN ('owner','admin')
    WHERE r.id = new.run_id AND r.status = 'queued' AND r.route IN ('gguf','cloud')
      AND (r.route = 'gguf' OR r.egress_digest = new.mission_digest)
      AND p.purpose = 'automation_run' AND p.subject_id = r.id AND p.principal_id = r.requested_by
      AND new.approved_at_ms >= p.verified_at_ms AND new.approved_at_ms < p.expires_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'work with connectors needs a confirmed approval');
END;
CREATE TRIGGER connector_missions_immutable
  BEFORE UPDATE OF run_id, mission_json, mission_digest, proof_id, kill_switch_epoch, approved_at_ms
  ON connector_missions
  WHEN new.mission_json <> '{}'
    OR (new.run_id, new.mission_digest, new.proof_id, new.kill_switch_epoch, new.approved_at_ms)
      IS NOT (old.run_id, old.mission_digest, old.proof_id, old.kill_switch_epoch, old.approved_at_ms)
    OR NOT EXISTS (
      SELECT 1 FROM task_runs r JOIN tasks t ON t.id = r.task_id WHERE r.id = old.run_id AND t.deleted_at_ms IS NOT NULL)
BEGIN
  SELECT RAISE(ABORT, 'work with connectors is immutable');
END;
CREATE TRIGGER connector_missions_stay BEFORE DELETE ON connector_missions
BEGIN
  SELECT RAISE(ABORT, 'work with connectors is kept');
END;

-- Yang dikirim ke model di satu putaran, supaya orangnya bisa melihat persis apa yang keluar.
CREATE TABLE connector_rounds (
  call_id TEXT PRIMARY KEY REFERENCES model_calls(id),
  run_id TEXT NOT NULL REFERENCES connector_missions(run_id),
  sent_digest TEXT NOT NULL CHECK (length(sent_digest) = 64),
  sent_text TEXT,
  sent_at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX connector_rounds_run_idx ON connector_rounds(run_id, sent_at_ms, call_id);
CREATE TRIGGER connector_rounds_own_call BEFORE INSERT ON connector_rounds
  WHEN new.sent_text IS NULL OR NOT EXISTS (SELECT 1 FROM model_calls WHERE id = new.call_id AND run_id = new.run_id)
BEGIN
  SELECT RAISE(ABORT, 'a connector round belongs to a call of its run');
END;
CREATE TRIGGER connector_rounds_only_blank BEFORE UPDATE ON connector_rounds
  WHEN new.sent_text IS NOT NULL
    OR (new.call_id, new.run_id, new.sent_digest, new.sent_at_ms)
      IS NOT (old.call_id, old.run_id, old.sent_digest, old.sent_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'a connector round is immutable');
END;
CREATE TRIGGER connector_rounds_stay BEFORE DELETE ON connector_rounds
BEGIN
  SELECT RAISE(ABORT, 'connector rounds are kept');
END;
CREATE TRIGGER model_calls_mission_is_shown BEFORE UPDATE OF status ON model_calls
  WHEN new.status = 'dispatched' AND EXISTS (SELECT 1 FROM connector_missions WHERE run_id = new.run_id)
    AND NOT EXISTS (SELECT 1 FROM connector_rounds WHERE call_id = new.id)
BEGIN
  SELECT RAISE(ABORT, 'what work with connectors sends must be kept');
END;

-- Satu panggilan yang dipilih model, apa pun akhirnya. `same_digest` sama untuk panggilan yang sama persis.
CREATE TABLE connector_calls (
  id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL REFERENCES connector_missions(run_id),
  ordinal INTEGER NOT NULL CHECK (ordinal BETWEEN 1 AND 60),
  connector_id TEXT NOT NULL REFERENCES connectors(id),
  tool TEXT NOT NULL,
  arguments_json TEXT NOT NULL CHECK (json_valid(arguments_json)),
  call_digest TEXT NOT NULL CHECK (length(call_digest) = 64),
  same_digest TEXT NOT NULL CHECK (length(same_digest) = 64),
  status TEXT NOT NULL CHECK (status IN ('ready','waiting','allowed','declined','sending','done','failed','unsure',
    'refused')),
  code TEXT,
  answer_proof_id TEXT UNIQUE REFERENCES presence_proofs(id),
  answered_at_ms INTEGER,
  reply_text TEXT,
  created_at_ms INTEGER NOT NULL,
  started_at_ms INTEGER,
  ended_at_ms INTEGER,
  UNIQUE (run_id, ordinal)
) STRICT;
CREATE UNIQUE INDEX connector_calls_one_at_a_time_idx ON connector_calls(run_id)
  WHERE status IN ('ready','waiting','allowed','sending');
CREATE INDEX connector_calls_same_idx ON connector_calls(same_digest) WHERE status = 'unsure';
CREATE TRIGGER connector_calls_start_fresh BEFORE INSERT ON connector_calls
  WHEN new.status NOT IN ('ready','waiting','refused')
    OR new.answer_proof_id IS NOT NULL OR new.started_at_ms IS NOT NULL OR new.reply_text IS NOT NULL
    OR coalesce((SELECT status FROM task_runs WHERE id = new.run_id), '') <> 'running'
BEGIN
  SELECT RAISE(ABORT, 'a call starts in running work');
END;
CREATE TRIGGER connector_calls_follow_the_path BEFORE UPDATE OF status ON connector_calls
  WHEN new.status <> old.status AND NOT (
    (old.status = 'ready' AND new.status IN ('sending','refused','failed'))
    OR (old.status = 'waiting' AND new.status IN ('allowed','declined','refused','failed'))
    OR (old.status = 'allowed' AND new.status IN ('sending','refused','failed'))
    OR (old.status = 'sending' AND new.status IN ('done','unsure','failed'))
  )
BEGIN
  SELECT RAISE(ABORT, 'a call cannot skip a state');
END;
CREATE TRIGGER connector_calls_need_an_answer BEFORE UPDATE OF status ON connector_calls
  WHEN new.status = 'allowed' AND NOT EXISTS (
    SELECT 1 FROM presence_proofs p JOIN task_runs r ON r.id = new.run_id AND r.requested_by = p.principal_id
    WHERE p.id = new.answer_proof_id AND p.purpose = 'external_send' AND p.subject_id = new.id
      AND new.answered_at_ms >= p.verified_at_ms AND new.answered_at_ms < p.expires_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'this call needs a confirmed answer');
END;
CREATE TRIGGER connector_calls_send_in_mission BEFORE UPDATE OF status ON connector_calls
  WHEN new.status = 'sending' AND NOT EXISTS (
    SELECT 1 FROM connector_missions s JOIN task_runs r ON r.id = s.run_id AND r.status = 'running'
    JOIN workspace_members m ON m.principal_id = r.requested_by AND m.active = 1 AND m.role IN ('owner','admin')
    JOIN json_each(s.mission_json, '$.doors') d ON json_extract(d.value, '$.id') = new.connector_id
    JOIN connectors c ON c.id = new.connector_id AND c.removed_at_ms IS NULL
      AND c.version = json_extract(d.value, '$.version')
    JOIN connector_tools t ON t.connector_id = c.id AND t.name = new.tool AND t.choice <> 'off'
    WHERE s.run_id = new.run_id AND new.started_at_ms BETWEEN s.approved_at_ms AND s.approved_at_ms + 1800000
      AND json_extract(s.mission_json, '$.calls') > (
        SELECT count(*) FROM connector_calls n WHERE n.run_id = new.run_id AND n.started_at_ms IS NOT NULL))
BEGIN
  SELECT RAISE(ABORT, 'a call is sent only inside its approved work');
END;
CREATE TRIGGER connector_calls_ask_first BEFORE UPDATE OF status ON connector_calls
  WHEN new.status = 'sending' AND old.status = 'ready' AND (
    NOT EXISTS (
      SELECT 1 FROM connector_tools WHERE connector_id = new.connector_id AND name = new.tool AND choice = 'runs')
    OR EXISTS (
      SELECT 1 FROM connector_calls n WHERE n.run_id = new.run_id AND n.connector_id <> new.connector_id
        AND n.status = 'done'))
BEGIN
  SELECT RAISE(ABORT, 'this call must be asked first');
END;
CREATE TRIGGER connector_calls_never_twice BEFORE UPDATE OF status ON connector_calls
  WHEN new.status = 'sending' AND EXISTS (
    SELECT 1 FROM connector_calls n WHERE n.run_id = new.run_id AND n.same_digest = new.same_digest
      AND n.status = 'unsure')
BEGIN
  SELECT RAISE(ABORT, 'a call that may have happened is not repeated');
END;
CREATE TRIGGER connector_calls_keep_what_was_chosen
  BEFORE UPDATE OF id, run_id, ordinal, connector_id, tool, arguments_json, call_digest, same_digest, created_at_ms
  ON connector_calls
  WHEN new.arguments_json <> '{}'
    OR (new.id, new.run_id, new.ordinal, new.connector_id, new.tool, new.call_digest, new.same_digest,
      new.created_at_ms)
      IS NOT (old.id, old.run_id, old.ordinal, old.connector_id, old.tool, old.call_digest, old.same_digest,
        old.created_at_ms)
    OR NOT EXISTS (
      SELECT 1 FROM task_runs r JOIN tasks t ON t.id = r.task_id WHERE r.id = old.run_id AND t.deleted_at_ms IS NOT NULL)
BEGIN
  SELECT RAISE(ABORT, 'a call is immutable');
END;
CREATE TRIGGER connector_calls_keep_the_answer BEFORE UPDATE OF answer_proof_id, answered_at_ms ON connector_calls
  WHEN old.answered_at_ms IS NOT NULL
BEGIN
  SELECT RAISE(ABORT, 'an answer is final');
END;
CREATE TRIGGER connector_calls_reply_only_goes BEFORE UPDATE OF reply_text ON connector_calls
  WHEN new.reply_text IS NOT NULL AND (old.status <> 'sending' OR new.status <> 'done')
BEGIN
  SELECT RAISE(ABORT, 'a reply is written once');
END;
CREATE TRIGGER connector_calls_stay BEFORE DELETE ON connector_calls
BEGIN
  SELECT RAISE(ABORT, 'calls are kept');
END;
