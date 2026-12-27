-- Agen coding yang bekerja lewat COSMUS. Barisnya hanya sambungan yang boleh meminta. Yang menyetujui tiap sesinya tetap
-- orangnya, dengan bukti kehadiran.
CREATE TABLE guests (
  id TEXT PRIMARY KEY CHECK (length(id) = 36),
  name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 40),
  added_by TEXT NOT NULL REFERENCES workspace_members(principal_id),
  added_at_ms INTEGER NOT NULL,
  seen_at_ms INTEGER,
  removed_at_ms INTEGER
) STRICT;
CREATE UNIQUE INDEX guests_name_idx ON guests(name COLLATE NOCASE) WHERE removed_at_ms IS NULL;
CREATE TRIGGER guests_need_an_admin BEFORE INSERT ON guests
  WHEN new.seen_at_ms IS NOT NULL OR new.removed_at_ms IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM workspace_members WHERE principal_id = new.added_by AND active = 1 AND role IN ('owner','admin'))
BEGIN
  SELECT RAISE(ABORT, 'only an admin connects a coding agent');
END;
CREATE TRIGGER guests_few_at_once BEFORE INSERT ON guests
  WHEN (SELECT count(*) FROM guests WHERE removed_at_ms IS NULL) >= 5
BEGIN
  SELECT RAISE(ABORT, 'too many coding agents are connected');
END;
CREATE TRIGGER guests_only_end BEFORE UPDATE ON guests
  WHEN old.removed_at_ms IS NOT NULL
    OR (new.id, new.name, new.added_by, new.added_at_ms) IS NOT (old.id, old.name, old.added_by, old.added_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'a removed connection stays removed');
END;
CREATE TRIGGER guests_stay BEFORE DELETE ON guests
BEGIN
  SELECT RAISE(ABORT, 'connections of coding agents are kept');
END;

-- Sesi Kendali AI yang langkahnya dipilih agen itu. Runnya tidak memanggil model apa pun.
ALTER TABLE control_sessions ADD COLUMN guest_id TEXT REFERENCES guests(id);
DROP TRIGGER control_sessions_need_presence;
CREATE TRIGGER control_sessions_need_presence BEFORE INSERT ON control_sessions
  WHEN new.guest_id IS NOT json_extract(new.mandate_json, '$.guest') OR NOT EXISTS (
    SELECT 1 FROM task_runs r JOIN presence_proofs p ON p.id = new.proof_id
    JOIN workspace_members m ON m.principal_id = r.requested_by AND m.active = 1 AND m.role IN ('owner','admin')
    WHERE r.id = new.run_id AND r.status = 'queued'
      AND ((new.guest_id IS NULL AND (r.route = 'gguf' OR (r.route = 'cloud' AND r.egress_digest = new.mandate_digest)))
        OR (r.route = 'rules' AND EXISTS (SELECT 1 FROM guests WHERE id = new.guest_id AND removed_at_ms IS NULL)))
      AND p.purpose = 'automation_run' AND p.subject_id = r.id AND p.principal_id = r.requested_by
      AND new.approved_at_ms >= p.verified_at_ms AND new.approved_at_ms < p.expires_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'a control session needs a confirmed approval');
END;
CREATE TRIGGER control_sessions_keep_the_guest BEFORE UPDATE OF guest_id ON control_sessions
BEGIN
  SELECT RAISE(ABORT, 'a control session keeps its agent');
END;
DROP TRIGGER control_steps_dispatch_in_session;
CREATE TRIGGER control_steps_dispatch_in_session BEFORE UPDATE OF status ON control_steps
  WHEN new.status = 'dispatching' AND NOT EXISTS (
    SELECT 1 FROM control_sessions s JOIN task_runs r ON r.id = s.run_id AND r.status = 'running'
    JOIN automation_targets t ON t.id = s.target_id AND t.enabled = 1
    JOIN workspace_members m ON m.principal_id = r.requested_by AND m.active = 1 AND m.role IN ('owner','admin')
    WHERE s.run_id = new.run_id AND new.started_at_ms BETWEEN s.approved_at_ms AND s.approved_at_ms + 1800000
      AND (s.guest_id IS NULL OR EXISTS (SELECT 1 FROM guests WHERE id = s.guest_id AND removed_at_ms IS NULL)))
BEGIN
  SELECT RAISE(ABORT, 'a control step runs only inside its approved session');
END;

-- Tulisan yang diserahkan ke agen itu, supaya orangnya bisa melihat persis apa yang keluar.
CREATE TABLE guest_handoffs (
  id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL REFERENCES control_sessions(run_id),
  sent_digest TEXT NOT NULL CHECK (length(sent_digest) = 64),
  sent_text TEXT,
  sent_at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX guest_handoffs_run_idx ON guest_handoffs(run_id, sent_at_ms, id);
CREATE TRIGGER guest_handoffs_in_session BEFORE INSERT ON guest_handoffs
  WHEN new.sent_text IS NULL OR (SELECT count(*) FROM guest_handoffs WHERE run_id = new.run_id) >= 20
    OR NOT EXISTS (
      SELECT 1 FROM control_sessions s JOIN guests g ON g.id = s.guest_id AND g.removed_at_ms IS NULL
      JOIN task_runs r ON r.id = s.run_id AND r.status = 'running'
      JOIN automation_targets t ON t.id = s.target_id AND t.enabled = 1
      WHERE s.run_id = new.run_id AND new.sent_at_ms BETWEEN s.approved_at_ms AND s.approved_at_ms + 1800000)
BEGIN
  SELECT RAISE(ABORT, 'text is handed over only inside an approved session');
END;
CREATE TRIGGER guest_handoffs_only_blank BEFORE UPDATE ON guest_handoffs
  WHEN new.sent_text IS NOT NULL
    OR (new.id, new.run_id, new.sent_digest, new.sent_at_ms) IS NOT (old.id, old.run_id, old.sent_digest, old.sent_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'what was handed over is immutable');
END;
CREATE TRIGGER guest_handoffs_stay BEFORE DELETE ON guest_handoffs
BEGIN
  SELECT RAISE(ABORT, 'what was handed over is kept');
END;
