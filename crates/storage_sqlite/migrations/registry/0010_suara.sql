-- Hasil tugas yang didikte dibacakan begitu siap. Mati sampai orangnya menyalakannya.
ALTER TABLE device_settings ADD COLUMN reads_dictated INTEGER NOT NULL DEFAULT 0 CHECK (reads_dictated IN (0,1));
