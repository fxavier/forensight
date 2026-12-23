-- Reposição de contas (ADR-021). `credentials_issued_by` é quem criou a conta; quem a repôs junta-se
-- e nunca o substitui, senão quem a criou passava a poder verificar a chave (ADR-023).

CREATE TABLE account_reset (
  user_id  TEXT NOT NULL REFERENCES user (id),
  reset_by TEXT NOT NULL REFERENCES user (id) CHECK (reset_by <> user_id),
  PRIMARY KEY (user_id, reset_by)
) STRICT;

CREATE VIEW account_issuer (user_id, issuer_id) AS
  SELECT id, credentials_issued_by FROM user WHERE credentials_issued_by IS NOT NULL
  UNION
  SELECT user_id, reset_by FROM account_reset;

DROP TRIGGER user_key_verifier;
CREATE TRIGGER user_key_verifier BEFORE UPDATE OF verified_by ON user_key
WHEN EXISTS (SELECT 1 FROM account_issuer
  WHERE user_id = NEW.user_id AND issuer_id = NEW.verified_by)
BEGIN
  SELECT RAISE(ABORT, 'the issuer of an account cannot verify its key');
END;

CREATE TRIGGER account_reset_stays BEFORE DELETE ON account_reset
BEGIN
  SELECT RAISE(ABORT, 'who reset an account is never forgotten');
END;

CREATE TRIGGER account_reset_unchanged BEFORE UPDATE ON account_reset
BEGIN
  SELECT RAISE(ABORT, 'who reset an account is never forgotten');
END;
