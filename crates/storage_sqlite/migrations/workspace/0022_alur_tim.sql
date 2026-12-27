-- Alur satu tugas dari chat: perencana menerima, pelaksana mengerjakan, pemeriksa memeriksa, lalu menjadi hasil yang
-- diputuskan orangnya. Tugas tanpa baris di sini tetap dikerjakan satu agen.
CREATE TABLE crew_tasks (
  task_id TEXT PRIMARY KEY REFERENCES tasks(id),
  planner_id TEXT NOT NULL REFERENCES agents(id),
  checker_id TEXT NOT NULL REFERENCES agents(id),
  -- Agen yang disebut di perintahnya, bila bukan perencananya sendiri.
  told_id TEXT REFERENCES agents(id),
  planned_at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER crew_tasks_final BEFORE UPDATE ON crew_tasks
BEGIN
  SELECT RAISE(ABORT, 'a plan for a task is final');
END;

-- Pengerjaan yang memeriksa hasil pengerjaan lain di tugas yang sama. `outcome` kosong sampai putusannya ada.
CREATE TABLE check_runs (
  run_id TEXT PRIMARY KEY REFERENCES task_runs(id),
  work_run_id TEXT NOT NULL REFERENCES task_runs(id),
  outcome TEXT CHECK (outcome IN ('good','fix','unclear')),
  CHECK (run_id <> work_run_id)
) STRICT;
CREATE INDEX check_runs_work_idx ON check_runs(work_run_id);
CREATE TRIGGER check_runs_look_at_finished_work BEFORE INSERT ON check_runs
  WHEN new.outcome IS NOT NULL OR NOT EXISTS (
    SELECT 1 FROM task_runs c JOIN task_runs w ON w.task_id = c.task_id JOIN crew_tasks k ON k.task_id = c.task_id
    WHERE c.id = new.run_id AND w.id = new.work_run_id AND w.status = 'succeeded' AND w.agent_id <> c.agent_id
      AND NOT EXISTS (SELECT 1 FROM check_runs o WHERE o.run_id = w.id))
BEGIN
  SELECT RAISE(ABORT, 'a check looks at finished work of someone else');
END;
CREATE TRIGGER check_runs_decide_once BEFORE UPDATE ON check_runs
  WHEN old.outcome IS NOT NULL OR new.outcome IS NULL OR new.run_id <> old.run_id OR new.work_run_id <> old.work_run_id
    OR (SELECT status FROM task_runs WHERE id = new.run_id) <> 'succeeded'
BEGIN
  SELECT RAISE(ABORT, 'a verdict is given once, by a finished check');
END;

-- Hasil kerja, tanpa pemeriksaannya. Hanya ini yang bisa ditinjau orangnya.
CREATE VIEW work_results AS
  SELECT r.id, r.task_id, r.agent_id, r.requested_by, r.queued_at_ms, r.finished_at_ms FROM task_runs r
  WHERE r.status = 'succeeded' AND NOT EXISTS (SELECT 1 FROM check_runs c WHERE c.run_id = r.id);
CREATE TRIGGER task_reviews_are_about_work BEFORE INSERT ON task_reviews
  WHEN EXISTS (SELECT 1 FROM check_runs WHERE run_id = new.run_id)
BEGIN
  SELECT RAISE(ABORT, 'a person decides about the work, not about its check');
END;

DROP TRIGGER tasks_follow_the_path;
CREATE TRIGGER tasks_follow_the_path BEFORE UPDATE OF status ON tasks
  WHEN new.status <> old.status AND NOT (
    (old.status = 'draft' AND new.status IN ('ready','archived'))
    OR (old.status = 'ready' AND new.status IN ('draft','queued','archived'))
    OR (old.status = 'queued' AND new.status IN ('running','ready','revision_requested'))
    OR (old.status = 'running' AND new.status IN ('review','ready','revision_requested'))
    OR (old.status = 'review' AND new.status IN ('approved','revision_requested','archived'))
    OR (old.status = 'revision_requested' AND new.status IN ('queued','archived'))
    OR (old.status = 'approved' AND new.status = 'archived')
    -- Hasil yang tidak jadi diperiksa tetap sampai ke orangnya.
    OR (old.status IN ('ready','queued') AND new.status = 'review'
      AND EXISTS (SELECT 1 FROM crew_tasks k WHERE k.task_id = new.id)
      AND EXISTS (SELECT 1 FROM work_results w WHERE w.task_id = new.id
        AND NOT EXISTS (SELECT 1 FROM task_reviews v WHERE v.run_id = w.id)))
  )
BEGIN
  SELECT RAISE(ABORT, 'a task cannot skip a step');
END;
