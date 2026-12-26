CREATE TABLE device_settings (
  slot INTEGER PRIMARY KEY CHECK (slot = 1),
  lock_after_minutes INTEGER NOT NULL CHECK (lock_after_minutes BETWEEN 1 AND 60),
  theme TEXT NOT NULL CHECK (theme IN ('system','light','dark')),
  changed_by TEXT NOT NULL REFERENCES principals(id),
  updated_at_ms INTEGER NOT NULL
) STRICT;
