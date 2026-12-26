-- Peran agen. Instruksi kerjanya ikut dikirim ke model, dan tidak memberi izin apa pun.
CREATE TABLE agent_roles (
  role_key TEXT PRIMARY KEY,
  display_name TEXT NOT NULL CHECK (length(trim(display_name)) > 0),
  description TEXT NOT NULL,
  work_instructions TEXT NOT NULL,
  version INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
  archived_at_ms INTEGER,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX agent_roles_name_idx ON agent_roles(display_name COLLATE NOCASE) WHERE archived_at_ms IS NULL;
-- Agen yang dikeluarkan tetap punya baris, supaya tugas dan run lamanya tetap menyebut namanya.
ALTER TABLE agents ADD COLUMN archived_at_ms INTEGER CHECK (archived_at_ms IS NULL OR active = 0);
