-- Tugas lama tidak punya tenggat, dan prioritasnya biasa.
ALTER TABLE tasks ADD COLUMN due_on TEXT CHECK (due_on IS NULL OR due_on = date(due_on));
ALTER TABLE tasks ADD COLUMN priority TEXT NOT NULL DEFAULT 'normal' CHECK (priority IN ('high','normal','low'));
