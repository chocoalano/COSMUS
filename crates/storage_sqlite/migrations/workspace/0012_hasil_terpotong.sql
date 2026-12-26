-- Bagian jawaban yang sempat diterima sebelum runnya gagal. Terpisah dari `task_results`, sehingga tidak bisa
-- disetujui, menjadi bahan tugas lain, atau menjadi rencana.
CREATE TABLE task_partials (
  run_id TEXT PRIMARY KEY REFERENCES task_runs(id),
  partial_text TEXT NOT NULL CHECK (length(partial_text) > 0),
  created_at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER task_partials_only_of_failed_runs BEFORE INSERT ON task_partials
WHEN NOT EXISTS (SELECT 1 FROM task_runs WHERE id = NEW.run_id AND status = 'failed')
BEGIN
  SELECT RAISE(ABORT, 'partial text belongs to a failed run');
END;
CREATE TRIGGER task_partials_immutable BEFORE UPDATE ON task_partials
BEGIN
  SELECT RAISE(ABORT, 'partial text is immutable');
END;
