-- Penanda sambungan workspace ini pernah disimpan di vault OS. Bila penandanya kemudian hilang, sambungannya tidak bisa
-- dipastikan.
CREATE TABLE continuity (
  slot INTEGER PRIMARY KEY CHECK (slot = 1),
  anchored_at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER continuity_stays BEFORE DELETE ON continuity
BEGIN
  SELECT RAISE(ABORT, 'the continuity marker stays');
END;
