-- Run yang berhenti di tengah dilanjutkan sebagai run baru, dengan persetujuan baru dan hanya berisi sisa langkahnya.
ALTER TABLE workflow_runs ADD COLUMN resumed_from TEXT REFERENCES workflow_runs(id);
-- Waktu kerja dihitung terpisah dari waktu menunggu keputusan orang.
ALTER TABLE workflow_runs ADD COLUMN active_ms INTEGER NOT NULL DEFAULT 0 CHECK (active_ms >= 0);
ALTER TABLE workflow_runs ADD COLUMN active_since_ms INTEGER;
ALTER TABLE workflow_runs ADD COLUMN waiting_since_ms INTEGER;
-- Alasan lanjutannya belum bisa disusun.
ALTER TABLE workflow_runs ADD COLUMN follow_code TEXT;
-- Nomor langkah di workflow-nya, yang tidak sama dengan urutannya di run lanjutan.
ALTER TABLE workflow_step_runs ADD COLUMN number INTEGER NOT NULL DEFAULT 1 CHECK (number BETWEEN 1 AND 20);
UPDATE workflow_runs SET waiting_since_ms = created_at_ms;
UPDATE workflow_step_runs SET number = ordinal;

CREATE UNIQUE INDEX workflow_runs_resumed_once_idx ON workflow_runs(resumed_from) WHERE resumed_from IS NOT NULL;
CREATE TRIGGER workflow_runs_resume_a_settled_run BEFORE INSERT ON workflow_runs
  WHEN new.resumed_from IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM workflow_runs r
    WHERE r.id = new.resumed_from AND r.workflow_version_id = new.workflow_version_id
      AND r.status IN ('succeeded','blocked','failed','cancelled')
      AND NOT EXISTS (
        SELECT 1 FROM workflow_step_runs s
        WHERE s.workflow_run_id = r.id AND s.status IN ('dispatching','needs_confirmation')
      )
  )
BEGIN
  SELECT RAISE(ABORT, 'only a settled run of the same version can be resumed');
END;
CREATE TRIGGER workflow_steps_never_repeat BEFORE INSERT ON workflow_step_runs
  WHEN EXISTS (
    SELECT 1 FROM workflow_runs r JOIN workflow_step_runs s ON s.workflow_run_id = r.resumed_from
    WHERE r.id = new.workflow_run_id
      AND ((s.status = 'verified' AND s.number >= new.number) OR (s.ordinal = 1 AND s.number > new.number))
  )
BEGIN
  SELECT RAISE(ABORT, 'a verified step is never repeated by a resumed run');
END;
CREATE TRIGGER workflow_steps_number_immutable BEFORE UPDATE OF number ON workflow_step_runs
BEGIN
  SELECT RAISE(ABORT, 'a step keeps its number');
END;
CREATE TRIGGER workflow_steps_evidence_final BEFORE UPDATE OF evidence_json ON workflow_step_runs
  WHEN old.status IN ('verified','failed','cancelled','blocked')
    AND new.evidence_json <> json_set(json_remove(old.evidence_json, '$.text'), '$.is_gone', json('true'))
BEGIN
  SELECT RAISE(ABORT, 'evidence only loses the text that was read');
END;

-- Usulan yang belum disetujui tidak memberi izin apa pun, jadi boleh menunggu melewati penghentian karena terkunci.
DROP TRIGGER workflow_runs_plan_immutable;
CREATE TRIGGER workflow_runs_plan_immutable
  BEFORE UPDATE OF id, workflow_version_id, origin, plan_json, plan_digest, policy_version, resumed_from ON workflow_runs
BEGIN
  SELECT RAISE(ABORT, 'a planned run is immutable');
END;
CREATE TRIGGER workflow_runs_epoch_follows_only_proposals BEFORE UPDATE OF kill_switch_epoch ON workflow_runs
  WHEN old.started_at_ms IS NOT NULL OR old.status <> 'pending_approval'
    OR new.kill_switch_epoch < old.kill_switch_epoch
    OR EXISTS (
      SELECT 1 FROM approval_requests
      WHERE workflow_run_id = old.id AND state IN ('pending','approved','consumed')
    )
BEGIN
  SELECT RAISE(ABORT, 'an approved run keeps the epoch of its approval');
END;

-- Yang dilihat model tidak bisa diubah, hanya dihapus sesudah masa simpannya.
DROP TRIGGER plan_offers_immutable;
CREATE TRIGGER plan_offers_immutable BEFORE UPDATE ON plan_offers
  WHEN new.task_id <> old.task_id OR new.target_id <> old.target_id OR new.created_at_ms <> old.created_at_ms
    OR new.offer_json <> '{}' OR new.material <> '-'
BEGIN
  SELECT RAISE(ABORT, 'what the model saw is immutable');
END;
