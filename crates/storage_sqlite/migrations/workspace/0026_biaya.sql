-- Biaya model cloud. Satuannya sepersejuta dolar AS. Harga dan batasnya diisi orangnya dengan bukti kehadiran, karena
-- mengubahnya bisa membuat lebih banyak permintaan berbayar keluar.
CREATE TABLE model_prices (
  profile_id TEXT PRIMARY KEY REFERENCES model_profiles(id),
  input_micros INTEGER NOT NULL CHECK (input_micros BETWEEN 0 AND 10000000000),
  output_micros INTEGER NOT NULL CHECK (output_micros BETWEEN 0 AND 10000000000),
  proof_id TEXT NOT NULL UNIQUE REFERENCES presence_proofs(id),
  set_at_ms INTEGER NOT NULL
) STRICT;
CREATE TRIGGER model_prices_need_presence BEFORE INSERT ON model_prices
  WHEN NOT EXISTS (
    SELECT 1 FROM presence_proofs p JOIN workspace_members m ON m.principal_id = p.principal_id
    WHERE p.id = new.proof_id AND p.purpose = 'enable_cloud' AND p.subject_id = new.profile_id
      AND m.active = 1 AND m.role IN ('owner','admin')
      AND new.set_at_ms >= p.verified_at_ms AND new.set_at_ms < p.expires_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'a price needs a presence proof for this connection');
END;
CREATE TRIGGER model_prices_change_with_presence BEFORE UPDATE ON model_prices
  WHEN new.profile_id <> old.profile_id OR new.proof_id = old.proof_id OR NOT EXISTS (
    SELECT 1 FROM presence_proofs p JOIN workspace_members m ON m.principal_id = p.principal_id
    WHERE p.id = new.proof_id AND p.purpose = 'enable_cloud' AND p.subject_id = new.profile_id
      AND m.active = 1 AND m.role IN ('owner','admin')
      AND new.set_at_ms >= p.verified_at_ms AND new.set_at_ms < p.expires_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'a new price needs a new presence proof');
END;

CREATE TABLE cost_limits (
  slot INTEGER PRIMARY KEY CHECK (slot = 1),
  daily_micros INTEGER CHECK (daily_micros BETWEEN 1 AND 1000000000000),
  monthly_micros INTEGER CHECK (monthly_micros BETWEEN 1 AND 1000000000000),
  proof_id TEXT NOT NULL UNIQUE REFERENCES presence_proofs(id),
  set_at_ms INTEGER NOT NULL,
  CHECK (daily_micros IS NULL OR monthly_micros IS NULL OR daily_micros <= monthly_micros)
) STRICT;
CREATE TRIGGER cost_limits_need_presence BEFORE INSERT ON cost_limits
  WHEN NOT EXISTS (
    SELECT 1 FROM presence_proofs p JOIN workspace_members m ON m.principal_id = p.principal_id
    WHERE p.id = new.proof_id AND p.purpose = 'enable_cloud' AND p.subject_id = 'cost_limits'
      AND m.active = 1 AND m.role IN ('owner','admin')
      AND new.set_at_ms >= p.verified_at_ms AND new.set_at_ms < p.expires_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'cost limits need a presence proof');
END;
CREATE TRIGGER cost_limits_change_with_presence BEFORE UPDATE ON cost_limits
  WHEN new.proof_id = old.proof_id OR NOT EXISTS (
    SELECT 1 FROM presence_proofs p JOIN workspace_members m ON m.principal_id = p.principal_id
    WHERE p.id = new.proof_id AND p.purpose = 'enable_cloud' AND p.subject_id = 'cost_limits'
      AND m.active = 1 AND m.role IN ('owner','admin')
      AND new.set_at_ms >= p.verified_at_ms AND new.set_at_ms < p.expires_at_ms)
BEGIN
  SELECT RAISE(ABORT, 'new cost limits need a new presence proof');
END;
CREATE TRIGGER cost_limits_stay BEFORE DELETE ON cost_limits
BEGIN
  SELECT RAISE(ABORT, 'cost limits are changed, not removed');
END;

-- Satu baris untuk tiap panggilan cloud, ditulis sebelum isinya keluar. Selama pemakaiannya belum dilaporkan, yang
-- dihitung adalah cadangannya. Harganya disalin, supaya perubahan harga tidak mengubah yang sudah lewat.
CREATE TABLE call_costs (
  call_id TEXT PRIMARY KEY REFERENCES model_calls(id),
  input_micros INTEGER NOT NULL CHECK (input_micros >= 0),
  output_micros INTEGER NOT NULL CHECK (output_micros >= 0),
  reserved_micros INTEGER NOT NULL CHECK (reserved_micros BETWEEN 0 AND 1000000000000),
  actual_micros INTEGER CHECK (actual_micros BETWEEN 0 AND 1000000000000),
  reserved_at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX call_costs_time_idx ON call_costs(reserved_at_ms);
CREATE TRIGGER call_costs_settle_once BEFORE UPDATE ON call_costs
  WHEN (new.call_id, new.input_micros, new.output_micros, new.reserved_micros, new.reserved_at_ms)
      IS NOT (old.call_id, old.input_micros, old.output_micros, old.reserved_micros, old.reserved_at_ms)
    OR old.actual_micros IS NOT NULL
    OR NOT EXISTS (SELECT 1 FROM usage_receipts WHERE call_id = old.call_id)
BEGIN
  SELECT RAISE(ABORT, 'a cost changes once, when its usage is reported');
END;
CREATE TRIGGER call_costs_stay BEFORE DELETE ON call_costs
BEGIN
  SELECT RAISE(ABORT, 'costs are kept');
END;
CREATE TRIGGER model_calls_cloud_needs_cost BEFORE UPDATE OF status ON model_calls
  WHEN new.status = 'dispatched'
    AND (SELECT route FROM task_runs WHERE id = new.run_id) = 'cloud'
    AND NOT EXISTS (SELECT 1 FROM call_costs WHERE call_id = new.id)
BEGIN
  SELECT RAISE(ABORT, 'cloud dispatch requires a reserved cost');
END;
