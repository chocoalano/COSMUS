CREATE TABLE installation (
    slot INTEGER PRIMARY KEY CHECK (slot = 1),
    id TEXT NOT NULL CHECK (length(id) = 36),
    created_at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE participant (
    slot INTEGER PRIMARY KEY CHECK (slot = 1),
    id TEXT NOT NULL CHECK (id <> ''),
    name TEXT NOT NULL CHECK (name <> ''),
    organization TEXT,
    capacity TEXT,
    updated_at_ms INTEGER NOT NULL,
    CHECK ((organization IS NULL) = (capacity IS NULL))
) STRICT;

-- Keputusan beserta naskah yang ditampilkan saat itu dan PDF-nya. Tidak pernah diubah.
CREATE TABLE consents (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    participant_id TEXT NOT NULL,
    name TEXT NOT NULL,
    organization TEXT,
    capacity TEXT,
    decision TEXT NOT NULL CHECK (decision IN ('accepted', 'declined')),
    decided_at_ms INTEGER NOT NULL,
    terms_version TEXT NOT NULL,
    terms_effective TEXT NOT NULL,
    terms_text TEXT NOT NULL,
    privacy_version TEXT NOT NULL,
    privacy_effective TEXT NOT NULL,
    privacy_text TEXT NOT NULL,
    app_version TEXT NOT NULL,
    record_sha256 TEXT NOT NULL CHECK (length(record_sha256) = 64),
    pdf BLOB NOT NULL CHECK (length(pdf) > 0),
    pdf_sha256 TEXT NOT NULL CHECK (length(pdf_sha256) = 64)
) STRICT;

CREATE TRIGGER consents_are_final BEFORE UPDATE ON consents
BEGIN SELECT RAISE(ABORT, 'consents are append only'); END;
CREATE TRIGGER consents_stay BEFORE DELETE ON consents
BEGIN SELECT RAISE(ABORT, 'consents are append only'); END;

-- ID peserta sudah tercetak di buktinya.
CREATE TRIGGER participant_keeps_id BEFORE UPDATE OF id ON participant
WHEN NEW.id <> OLD.id AND EXISTS (SELECT 1 FROM consents WHERE participant_id = OLD.id AND decision = 'accepted')
BEGIN SELECT RAISE(ABORT, 'participant id is already on a proof'); END;

CREATE TABLE deliveries (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    consent_id TEXT NOT NULL REFERENCES consents (id),
    step TEXT NOT NULL CHECK (step IN ('saved', 'save_failed', 'chat_opened', 'chat_failed')),
    at_ms INTEGER NOT NULL
) STRICT;

CREATE TRIGGER deliveries_are_final BEFORE UPDATE ON deliveries
BEGIN SELECT RAISE(ABORT, 'deliveries are append only'); END;

-- Kodenya hanya ada di vault OS.
CREATE TABLE licenses (
    id TEXT PRIMARY KEY,
    consent_id TEXT NOT NULL REFERENCES consents (id),
    starts_at_ms INTEGER NOT NULL,
    expires_at_ms INTEGER NOT NULL CHECK (expires_at_ms > starts_at_ms),
    issued_at_ms INTEGER NOT NULL,
    activated_at_ms INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('active', 'ended')),
    reason TEXT,
    ended_at_ms INTEGER,
    -- Kapan vault terbukti kosong setelah lisensinya berakhir.
    erased_at_ms INTEGER,
    CHECK ((state = 'ended') = (ended_at_ms IS NOT NULL)),
    CHECK ((state = 'ended') = (reason IS NOT NULL)),
    CHECK (erased_at_ms IS NULL OR state = 'ended')
) STRICT;

CREATE UNIQUE INDEX licenses_one_active ON licenses (state) WHERE state = 'active';

CREATE TRIGGER licenses_never_revive BEFORE UPDATE ON licenses
WHEN OLD.state = 'ended' AND (NEW.state <> 'ended' OR NEW.ended_at_ms <> OLD.ended_at_ms OR NEW.reason <> OLD.reason)
BEGIN SELECT RAISE(ABORT, 'an ended license stays ended'); END;
CREATE TRIGGER licenses_keep_terms
BEFORE UPDATE OF id, consent_id, starts_at_ms, expires_at_ms, issued_at_ms, activated_at_ms ON licenses
BEGIN SELECT RAISE(ABORT, 'license terms are final'); END;
CREATE TRIGGER licenses_stay BEFORE DELETE ON licenses
BEGIN SELECT RAISE(ABORT, 'licenses are kept'); END;
