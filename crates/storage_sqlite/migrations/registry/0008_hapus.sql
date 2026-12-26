-- Ruang kerja yang dihapus tetap tercatat tanpa nama. `cleared_at_ms` kosong berarti kunci atau filenya belum habis
-- dihapus, sehingga penghapusannya diselesaikan saat aplikasi dibuka lagi.
ALTER TABLE workspaces ADD COLUMN deleted_at_ms INTEGER;
ALTER TABLE workspaces ADD COLUMN cleared_at_ms INTEGER;
CREATE TRIGGER workspaces_deleted_are_closed BEFORE UPDATE ON workspaces
  WHEN new.deleted_at_ms IS NOT NULL AND (new.status <> 'archived' OR new.title <> '')
BEGIN
  SELECT RAISE(ABORT, 'a deleted workspace is closed and has no name');
END;
