CREATE TABLE model_load_checks (
  model_id TEXT PRIMARY KEY REFERENCES model_files(id) ON DELETE CASCADE,
  runtime_build TEXT NOT NULL,
  backend TEXT NOT NULL CHECK (backend IN ('cpu')),
  context_tokens INTEGER NOT NULL CHECK (context_tokens BETWEEN 256 AND 32768),
  error_code TEXT,
  load_ms INTEGER CHECK (load_ms >= 0),
  checked_at_ms INTEGER NOT NULL,
  CHECK ((error_code IS NULL) = (load_ms IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX model_transfers_live_idx ON model_transfers(source_kind, source_locator_json)
  WHERE state IN ('queued','running','paused','verifying');
ALTER TABLE device_settings ADD COLUMN unload_model_after_minutes INTEGER NOT NULL DEFAULT 5
  CHECK (unload_model_after_minutes BETWEEN 1 AND 60);
