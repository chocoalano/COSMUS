-- Tugas yang menulis laporan dari teks yang dibaca satu run. Teksnya tidak disalin ke sini, jadi ikut hilang saat
-- masa simpannya habis.
CREATE TABLE flow_reports (
  run_id TEXT PRIMARY KEY REFERENCES workflow_runs(id),
  task_id TEXT NOT NULL UNIQUE REFERENCES tasks(id),
  created_at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER flow_reports_only_of_succeeded_runs BEFORE INSERT ON flow_reports
WHEN NOT EXISTS (SELECT 1 FROM workflow_runs WHERE id = NEW.run_id AND status = 'succeeded')
BEGIN
  SELECT RAISE(ABORT, 'a report is written from a finished run');
END;
CREATE TRIGGER flow_reports_immutable BEFORE UPDATE ON flow_reports
BEGIN
  SELECT RAISE(ABORT, 'a report keeps its run');
END;
