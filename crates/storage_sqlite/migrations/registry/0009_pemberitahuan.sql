-- Pemberitahuan OS dan lencana Dock hanya berisi jumlah. Suaranya pilihan tersendiri.
ALTER TABLE device_settings ADD COLUMN notifies INTEGER NOT NULL DEFAULT 1 CHECK (notifies IN (0,1));
ALTER TABLE device_settings ADD COLUMN notify_sound INTEGER NOT NULL DEFAULT 0 CHECK (notify_sound IN (0,1));
