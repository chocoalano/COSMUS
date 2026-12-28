-- Satu baris untuk tiap panduan awal yang sudah selesai di perangkat ini: persiapan wajib, dan tur menu.
CREATE TABLE device_guide (
  part TEXT PRIMARY KEY CHECK (part IN ('setup','tour')),
  done_at_ms INTEGER NOT NULL
) STRICT;
