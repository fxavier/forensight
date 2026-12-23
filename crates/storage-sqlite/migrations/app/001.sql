-- Contas, chaves, limite de tentativas e auditoria (docs/04-ERD.md). Uma migração publicada não muda.

CREATE TABLE user (
  id           TEXT PRIMARY KEY NOT NULL,
  username     TEXT NOT NULL UNIQUE,
  display_name TEXT NOT NULL,
  role         TEXT NOT NULL CHECK (role IN ('ADMIN', 'LAB_MANAGER', 'OPERATOR', 'EXAMINER', 'REVIEWER')),
  enabled      INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
  created_at   TEXT NOT NULL
) STRICT;

CREATE TABLE user_key (
  user_id             TEXT NOT NULL REFERENCES user (id),
  version             INTEGER NOT NULL CHECK (version >= 1),
  public_key          TEXT NOT NULL,
  wrapped_private_key TEXT NOT NULL,
  kdf_params          TEXT NOT NULL,
  created_at          TEXT NOT NULL,
  revoked_at          TEXT,
  PRIMARY KEY (user_id, version)
) STRICT;

-- Uma conta só tem uma chave em uso.
CREATE UNIQUE INDEX user_key_in_use ON user_key (user_id) WHERE revoked_at IS NULL;

-- Só existe enquanto houver falhas seguidas. A hora está em milissegundos desde 1970, em UTC.
CREATE TABLE login_throttle (
  user_id         TEXT PRIMARY KEY NOT NULL REFERENCES user (id),
  failures        INTEGER NOT NULL CHECK (failures >= 1),
  last_failure_at INTEGER NOT NULL
) STRICT;

CREATE TABLE audit_event (
  seq         INTEGER PRIMARY KEY NOT NULL,
  actor_id    TEXT REFERENCES user (id),
  action      TEXT NOT NULL,
  target_type TEXT,
  target_id   TEXT,
  payload_jcs TEXT NOT NULL,
  prev_hash   TEXT NOT NULL,
  event_hash  TEXT NOT NULL,
  occurred_at TEXT NOT NULL
) STRICT;

CREATE TRIGGER audit_event_no_update BEFORE UPDATE ON audit_event
BEGIN
  SELECT RAISE(ABORT, 'audit_event is append-only');
END;

CREATE TRIGGER audit_event_no_delete BEFORE DELETE ON audit_event
BEGIN
  SELECT RAISE(ABORT, 'audit_event is append-only');
END;

CREATE TRIGGER audit_event_chain BEFORE INSERT ON audit_event
WHEN NEW.seq IS NOT (SELECT COALESCE(MAX(seq), 0) + 1 FROM audit_event)
  OR NEW.prev_hash IS NOT COALESCE(
    (SELECT event_hash FROM audit_event ORDER BY seq DESC LIMIT 1),
    'sha256:0000000000000000000000000000000000000000000000000000000000000000')
BEGIN
  SELECT RAISE(ABORT, 'audit_event chain is broken');
END;
