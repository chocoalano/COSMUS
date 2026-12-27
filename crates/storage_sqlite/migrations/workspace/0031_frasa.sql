-- Frasa singkat: beberapa kata yang mewakili tulisan yang lebih panjang. Garis miring di awal ditolak di kedua sisinya,
-- supaya frasa tidak pernah menjadi perintah chat.
CREATE TABLE phrases (
  id TEXT PRIMARY KEY CHECK (length(id) = 36),
  folded TEXT NOT NULL UNIQUE CHECK (length(folded) BETWEEN 2 AND 80 AND folded = trim(folded) AND folded NOT LIKE '/%'),
  phrase TEXT NOT NULL CHECK (length(phrase) BETWEEN 2 AND 80 AND phrase = trim(phrase) AND phrase NOT LIKE '/%'),
  meaning TEXT NOT NULL CHECK (
    length(meaning) BETWEEN 1 AND 2000 AND meaning = trim(meaning, char(9,10,13,32)) AND meaning NOT LIKE '/%'),
  updated_at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER phrases_few BEFORE INSERT ON phrases
  WHEN (SELECT count(*) FROM phrases) >= 50 AND NOT EXISTS (SELECT 1 FROM phrases WHERE folded = new.folded)
BEGIN
  SELECT RAISE(ABORT, 'too many phrases');
END;
