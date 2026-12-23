-- Diretório dos casos (docs/04-ERD.md). A referência, o título e o número de processo só existem na
-- case.db de cada caso.

CREATE TABLE case_directory (
  id          TEXT PRIMARY KEY NOT NULL,
  case_number TEXT NOT NULL UNIQUE,
  status      TEXT NOT NULL CHECK (status IN ('OPEN', 'CLOSED', 'ARCHIVED')),
  created_at  TEXT NOT NULL
) STRICT;

-- Uma cópia da chave do caso por destinatário: um membro ou a chave de recuperação.
CREATE TABLE wrapped_case_key (
  case_id               TEXT NOT NULL REFERENCES case_directory (id),
  recipient_id          TEXT NOT NULL,
  recipient_kind        TEXT NOT NULL CHECK (recipient_kind IN ('USER', 'RECOVERY')),
  recipient_key_version INTEGER NOT NULL CHECK (recipient_key_version >= 1),
  key_version           INTEGER NOT NULL CHECK (key_version >= 1),
  wrapped_key           TEXT NOT NULL,
  granted_at            TEXT NOT NULL,
  revoked_at            TEXT,
  PRIMARY KEY (case_id, recipient_id, key_version)
) STRICT;

CREATE INDEX wrapped_case_key_recipient ON wrapped_case_key (recipient_id);
