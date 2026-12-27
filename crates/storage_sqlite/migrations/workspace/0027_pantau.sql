-- Pantau layar: satu bukti kehadiran untuk satu tempat, satu syarat, dan satu batas waktu. Yang disimpan dari jendelanya
-- hanya baris yang cocok.
CREATE TABLE vigils (
  id TEXT PRIMARY KEY,
  target_id TEXT NOT NULL REFERENCES automation_targets(id),
  requested_by TEXT NOT NULL REFERENCES workspace_members(principal_id),
  vigil_json TEXT NOT NULL CHECK (json_valid(vigil_json)),
  vigil_digest TEXT NOT NULL CHECK (length(vigil_digest) = 64),
  proof_id TEXT NOT NULL UNIQUE REFERENCES presence_proofs(id),
  stop_epoch INTEGER NOT NULL CHECK (stop_epoch >= 0),
  status TEXT NOT NULL CHECK (status IN ('watching','met','expired','stopped')),
  -- Mengapa sekarang tidak terlihat, atau mengapa berhenti.
  code TEXT,
  looks INTEGER NOT NULL DEFAULT 0 CHECK (looks >= 0),
  seen_text TEXT,
  started_at_ms INTEGER NOT NULL,
  ends_at_ms INTEGER NOT NULL,
  looked_at_ms INTEGER,
  ended_at_ms INTEGER,
  CHECK (ends_at_ms > started_at_ms AND ends_at_ms <= started_at_ms + 28800000),
  CHECK ((status = 'watching') = (ended_at_ms IS NULL)),
  CHECK (seen_text IS NULL OR status = 'met')
) STRICT;
CREATE INDEX vigils_recent_idx ON vigils(status, started_at_ms DESC, id);
CREATE TRIGGER vigils_need_presence BEFORE INSERT ON vigils
  WHEN new.status <> 'watching' OR new.looks <> 0 OR new.looked_at_ms IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM presence_proofs p JOIN workspace_members m ON m.principal_id = p.principal_id AND m.active = 1
      AND m.role IN ('owner','admin')
    JOIN automation_targets t ON t.id = new.target_id AND t.enabled = 1
    WHERE p.id = new.proof_id AND p.purpose = 'automation_run' AND p.subject_id = new.id
      AND p.principal_id = new.requested_by
      AND new.started_at_ms >= p.verified_at_ms AND new.started_at_ms < p.expires_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'watching a window needs a confirmed approval');
END;
CREATE TRIGGER vigils_only_read BEFORE INSERT ON vigils
  WHEN coalesce(json_extract(new.vigil_json, '$.action.key'), '') NOT IN ('ui.read','screen.read')
BEGIN
  SELECT RAISE(ABORT, 'a watched place is only read');
END;
CREATE TRIGGER vigils_few_at_once BEFORE INSERT ON vigils
  WHEN (SELECT count(*) FROM vigils WHERE status = 'watching') >= 3
BEGIN
  SELECT RAISE(ABORT, 'too many windows are watched');
END;
CREATE TRIGGER vigils_immutable
  BEFORE UPDATE OF id, target_id, requested_by, vigil_json, vigil_digest, proof_id, stop_epoch, started_at_ms, ends_at_ms
  ON vigils
BEGIN
  SELECT RAISE(ABORT, 'what was approved to watch is immutable');
END;
CREATE TRIGGER vigils_look_while_allowed BEFORE UPDATE OF looks, looked_at_ms ON vigils
  WHEN old.status <> 'watching' OR new.looks <> old.looks + 1 OR new.looked_at_ms IS NULL
    OR new.looked_at_ms < old.started_at_ms OR new.looked_at_ms >= old.ends_at_ms
    OR NOT EXISTS (SELECT 1 FROM automation_targets WHERE id = old.target_id AND enabled = 1)
    OR NOT EXISTS (SELECT 1 FROM workspace_members WHERE principal_id = old.requested_by AND active = 1
      AND role IN ('owner','admin'))
BEGIN
  SELECT RAISE(ABORT, 'a window is looked at only while its approval lasts');
END;
CREATE TRIGGER vigils_end_once BEFORE UPDATE OF status, ended_at_ms, code ON vigils
  WHEN old.status <> 'watching'
BEGIN
  SELECT RAISE(ABORT, 'a watch ends once');
END;
CREATE TRIGGER vigils_meet_after_a_look BEFORE UPDATE OF status ON vigils
  WHEN new.status = 'met' AND old.looks = 0
BEGIN
  SELECT RAISE(ABORT, 'nothing was seen yet');
END;
CREATE TRIGGER vigils_text_only_goes BEFORE UPDATE OF seen_text ON vigils
  WHEN old.status <> 'watching' AND new.seen_text IS NOT NULL
BEGIN
  SELECT RAISE(ABORT, 'the matching line is written once');
END;
CREATE TRIGGER vigils_stay BEFORE DELETE ON vigils
BEGIN
  SELECT RAISE(ABORT, 'approved watches are kept');
END;

-- Kabar tentang pantauan ikut sumber COSMUS yang sudah menyala, karena hanya ada sesudah orangnya memulainya sendiri.
UPDATE notification_sources
  SET policy_json = json_insert(policy_json, '$.categories[#]', 'vigil.met', '$.categories[#]', 'vigil.ended')
  WHERE source_key = 'cosmus';
