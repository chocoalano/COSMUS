-- Sebuah jadwal hanya membuat run workflow yang menunggu persetujuan, atau tugas yang dikerjakan di perangkat ini.
CREATE TABLE schedules (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  created_by TEXT NOT NULL REFERENCES workspace_members(principal_id),
  kind TEXT NOT NULL CHECK (kind IN ('workflow','task')),
  workflow_id TEXT REFERENCES automation_workflows(id),
  title TEXT NOT NULL,
  work_json TEXT NOT NULL CHECK (json_valid(work_json)),
  timing TEXT NOT NULL CHECK (length(timing) BETWEEN 1 AND 100),
  catches_up INTEGER NOT NULL CHECK (catches_up IN (0,1)),
  state TEXT NOT NULL CHECK (state IN ('active','paused','ended','removed')),
  next_due_ms INTEGER,
  version INTEGER NOT NULL DEFAULT 1,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  CHECK ((kind = 'workflow') = (workflow_id IS NOT NULL)),
  CHECK ((state = 'active') = (next_due_ms IS NOT NULL)),
  CHECK (state <> 'removed' OR (title = '' AND work_json = '{}'))
) STRICT;
CREATE INDEX schedules_due_idx ON schedules(next_due_ms) WHERE state = 'active';
CREATE INDEX schedules_project_idx ON schedules(project_id, state);

-- Satu baris untuk tiap saat yang tiba, ditulis bersama yang dibuatnya. Saat yang sama tidak bisa dipakai dua kali.
CREATE TABLE schedule_fires (
  schedule_id TEXT NOT NULL REFERENCES schedules(id),
  due_at_ms INTEGER NOT NULL,
  decided_at_ms INTEGER NOT NULL,
  outcome TEXT NOT NULL CHECK (outcome IN ('proposed','started','drafted','missed','skipped','failed')),
  code TEXT,
  earlier INTEGER NOT NULL DEFAULT 0 CHECK (earlier >= 0),
  workflow_run_id TEXT UNIQUE REFERENCES workflow_runs(id),
  task_id TEXT UNIQUE REFERENCES tasks(id),
  PRIMARY KEY (schedule_id, due_at_ms),
  CHECK (decided_at_ms >= due_at_ms),
  CHECK ((outcome = 'proposed') = (workflow_run_id IS NOT NULL)),
  CHECK ((outcome IN ('started','drafted')) = (task_id IS NOT NULL)),
  CHECK ((outcome IN ('proposed','started')) = (code IS NULL))
) STRICT;

CREATE TRIGGER schedules_keep_their_owner BEFORE UPDATE OF id, project_id, created_by, kind, workflow_id ON schedules
BEGIN
  SELECT RAISE(ABORT, 'a schedule acts for the member who made it');
END;
CREATE TRIGGER schedules_stay_removed BEFORE UPDATE ON schedules WHEN old.state = 'removed'
BEGIN
  SELECT RAISE(ABORT, 'a removed schedule stays removed');
END;
CREATE TRIGGER schedules_never_look_back BEFORE UPDATE OF next_due_ms ON schedules
  WHEN EXISTS (SELECT 1 FROM schedule_fires WHERE schedule_id = old.id AND due_at_ms >= new.next_due_ms)
BEGIN
  SELECT RAISE(ABORT, 'a schedule never returns to a moment it has used');
END;
CREATE TRIGGER schedule_fires_only_when_due BEFORE INSERT ON schedule_fires
  WHEN NOT EXISTS (
    SELECT 1 FROM schedules WHERE id = new.schedule_id AND state = 'active' AND next_due_ms <= new.due_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'only an active schedule can fire, and only when it is due');
END;
CREATE TRIGGER schedule_fires_only_propose BEFORE INSERT ON schedule_fires
  WHEN new.workflow_run_id IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM workflow_runs r JOIN workflow_versions v ON v.id = r.workflow_version_id
    JOIN schedules s ON s.workflow_id = v.workflow_id AND s.created_by = r.requested_by
    WHERE r.id = new.workflow_run_id AND s.id = new.schedule_id AND r.status = 'pending_approval'
      AND r.started_at_ms IS NULL)
BEGIN
  SELECT RAISE(ABORT, 'a schedule only proposes a run of its own workflow');
END;
CREATE TRIGGER schedule_fires_stay_local BEFORE INSERT ON schedule_fires
  WHEN new.task_id IS NOT NULL AND (
    NOT EXISTS (
      SELECT 1 FROM tasks t JOIN schedules s ON s.project_id = t.project_id AND s.kind = 'task'
      WHERE t.id = new.task_id AND s.id = new.schedule_id)
    OR EXISTS (SELECT 1 FROM task_runs WHERE task_id = new.task_id AND route = 'cloud'))
BEGIN
  SELECT RAISE(ABORT, 'a schedule only starts work that stays on this device');
END;
CREATE TRIGGER schedule_fires_immutable BEFORE UPDATE ON schedule_fires
BEGIN
  SELECT RAISE(ABORT, 'what a schedule did is immutable');
END;
CREATE TRIGGER schedule_fires_keep_the_last BEFORE DELETE ON schedule_fires
  WHEN old.due_at_ms = (SELECT max(due_at_ms) FROM schedule_fires WHERE schedule_id = old.schedule_id)
BEGIN
  SELECT RAISE(ABORT, 'the last moment a schedule used is kept');
END;

-- Tugas yang boleh mulai sendiri begitu semua prasyaratnya disetujui, atas nama anggota yang mengizinkannya.
ALTER TABLE tasks ADD COLUMN starts_for TEXT REFERENCES workspace_members(principal_id);
CREATE INDEX tasks_starting_idx ON tasks(status) WHERE starts_for IS NOT NULL;
