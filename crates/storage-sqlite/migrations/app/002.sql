-- Palavras-passe temporárias e verificação presencial de chaves (ADR-021).

ALTER TABLE user ADD COLUMN temp_password_verifier TEXT;
-- Milissegundos desde 1970, em UTC. Só existe com o verificador.
ALTER TABLE user ADD COLUMN temp_password_expires_at INTEGER
  CHECK ((temp_password_expires_at IS NULL) = (temp_password_verifier IS NULL));
-- Quem criou ou repôs a conta. NULL só na primeira conta.
ALTER TABLE user ADD COLUMN credentials_issued_by TEXT REFERENCES user (id);

ALTER TABLE user_key ADD COLUMN verified_by TEXT REFERENCES user (id) CHECK (verified_by <> user_id);
ALTER TABLE user_key ADD COLUMN verified_at TEXT
  CHECK ((verified_at IS NULL) = (verified_by IS NULL));

-- KEY-006: segunda barreira para a mudança que o produto faz. As outras regras estão na aplicação.
CREATE TRIGGER user_key_verifier BEFORE UPDATE OF verified_by ON user_key
WHEN NEW.verified_by IS NOT NULL
  AND NEW.verified_by IS (SELECT credentials_issued_by FROM user WHERE id = NEW.user_id)
BEGIN
  SELECT RAISE(ABORT, 'the issuer of an account cannot verify its key');
END;
