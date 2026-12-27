-- Hasil yang disetujui orangnya menjadi satu dokumen di proyeknya, dan ikut terhapus bersama tugasnya.
CREATE TABLE learned_documents (
  document_id TEXT PRIMARY KEY REFERENCES documents(id),
  task_id TEXT NOT NULL UNIQUE REFERENCES tasks(id)
) STRICT;
CREATE TRIGGER learned_documents_need_approval BEFORE INSERT ON learned_documents
  WHEN NOT EXISTS (
    SELECT 1 FROM task_reviews v JOIN documents d ON d.id = new.document_id
    JOIN tasks t ON t.id = v.task_id AND t.project_id = d.project_id
    WHERE v.task_id = new.task_id AND v.decision = 'approved')
BEGIN
  SELECT RAISE(ABORT, 'only approved work becomes knowledge');
END;
CREATE TRIGGER learned_documents_final BEFORE UPDATE ON learned_documents
BEGIN
  SELECT RAISE(ABORT, 'where knowledge came from is final');
END;
CREATE TRIGGER learned_documents_stay BEFORE DELETE ON learned_documents
BEGIN
  SELECT RAISE(ABORT, 'where knowledge came from is kept');
END;

-- Tanpa baris berarti nilai bawaannya, yaitu menyala.
CREATE TABLE knowledge_settings (
  slot INTEGER PRIMARY KEY CHECK (slot = 1),
  recalls INTEGER NOT NULL CHECK (recalls IN (0,1)),
  updated_at_ms INTEGER NOT NULL
) STRICT;
