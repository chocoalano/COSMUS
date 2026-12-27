-- Rekaman sesi Kendali AI: gambar jendela aplikasinya, hanya bila itu tertulis di persetujuannya. Isinya berkas tersegel di
-- folder `rekaman`, di luar database dan di luar cadangan. Barisnya ada sebelum berkasnya.
CREATE TABLE recording_settings (
  slot INTEGER PRIMARY KEY REFERENCES workspace_meta(slot),
  is_on INTEGER NOT NULL CHECK (is_on IN (0,1)),
  updated_at_ms INTEGER NOT NULL
) STRICT;
CREATE TABLE recording_frames (
  id TEXT PRIMARY KEY CHECK (length(id) = 36),
  run_id TEXT NOT NULL REFERENCES control_sessions(run_id),
  number INTEGER NOT NULL CHECK (number BETWEEN 1 AND 900),
  bytes INTEGER NOT NULL CHECK (bytes BETWEEN 1 AND 524288),
  at_ms INTEGER NOT NULL,
  UNIQUE (run_id, number)
) STRICT;
CREATE TRIGGER recording_frames_in_session BEFORE INSERT ON recording_frames
  WHEN NOT EXISTS (
      SELECT 1 FROM control_sessions s JOIN task_runs r ON r.id = s.run_id AND r.status = 'running'
      JOIN automation_targets t ON t.id = s.target_id AND t.enabled = 1
      WHERE s.run_id = new.run_id AND json_extract(s.mandate_json, '$.is_recorded') = 1
        AND new.at_ms BETWEEN s.approved_at_ms AND s.approved_at_ms + 1800000)
    OR new.bytes + (SELECT coalesce(sum(bytes), 0) FROM recording_frames WHERE run_id = new.run_id) > 67108864
BEGIN
  SELECT RAISE(ABORT, 'a picture is kept only inside a session that is recorded');
END;
CREATE TRIGGER recording_frames_fixed BEFORE UPDATE ON recording_frames
BEGIN
  SELECT RAISE(ABORT, 'a recorded picture is immutable');
END;
