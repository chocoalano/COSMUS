ALTER TABLE model_profiles ADD COLUMN base_url TEXT CHECK (base_url IS NULL OR (
  provider_key = 'openai' AND length(base_url) <= 200 AND base_url GLOB 'https://[a-z0-9]*.[a-z]*'
  AND base_url NOT GLOB '*[^A-Za-z0-9:/._~-]*'));

CREATE TRIGGER model_profiles_address_stays BEFORE UPDATE OF base_url ON model_profiles
  WHEN new.base_url IS NOT old.base_url
BEGIN
  SELECT RAISE(ABORT, 'a connection keeps its address');
END;
