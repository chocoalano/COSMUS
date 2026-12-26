CREATE TABLE device_intro (
  slot INTEGER PRIMARY KEY CHECK (slot = 1),
  seen_at_ms INTEGER NOT NULL
) STRICT;
