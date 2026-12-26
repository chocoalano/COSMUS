-- Penghentian oleh orang mengakhiri semua run. Penghentian karena aplikasi terkunci atau baru dibuka hanya mencabut
-- persetujuannya. `called_epoch` adalah epoch terakhir yang mengakhiri semuanya.
ALTER TABLE automation_kill_switch ADD COLUMN called_epoch INTEGER NOT NULL DEFAULT 1;
ALTER TABLE automation_kill_switch ADD COLUMN is_called INTEGER NOT NULL DEFAULT 0 CHECK (is_called IN (0,1));
UPDATE automation_kill_switch SET called_epoch = epoch + 1, is_called = engaged, epoch = epoch + 1;
CREATE TRIGGER kill_switch_call_stays BEFORE UPDATE ON automation_kill_switch
  WHEN new.called_epoch < old.called_epoch OR new.called_epoch > new.epoch
    OR (old.is_called = 1 AND new.is_called = 0 AND new.engaged = 1)
BEGIN
  SELECT RAISE(ABORT, 'a call to stop holds until automation is released');
END;
