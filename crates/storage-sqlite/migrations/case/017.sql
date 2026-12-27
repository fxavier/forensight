-- A palavra-passe temporária do backup de um iPhone (ADR-026). Guarda-se antes de ser posta no telefone: se tudo parar a
-- seguir, ainda se consegue tirar, e abrir o que veio. `PREPARED` é não se saber se chegou a ser posta.
CREATE TABLE backup_password (
  session_id TEXT PRIMARY KEY NOT NULL REFERENCES ingest_session (id),
  password   TEXT NOT NULL,
  state      TEXT NOT NULL DEFAULT 'PREPARED' CHECK (state IN ('PREPARED', 'SET', 'NOT_SET', 'REMOVED', 'LEFT'))
) STRICT;

CREATE TRIGGER backup_password_stays BEFORE DELETE ON backup_password
BEGIN
  SELECT RAISE(ABORT, 'a backup password is never deleted');
END;

CREATE TRIGGER backup_password_same BEFORE UPDATE OF session_id, password ON backup_password
BEGIN
  SELECT RAISE(ABORT, 'a backup password does not change');
END;
