-- Tempat tiap langkah ditandai sebentar di layar sebelum dikerjakan. Mati sampai orangnya menyalakannya.
ALTER TABLE device_settings ADD COLUMN is_calm INTEGER NOT NULL DEFAULT 0 CHECK (is_calm IN (0,1));
