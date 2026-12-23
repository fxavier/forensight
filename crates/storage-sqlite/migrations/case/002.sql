-- Importações e evidência (docs/04-ERD.md). Uma migração publicada não muda.

CREATE TABLE ingest_session (
  id                      TEXT PRIMARY KEY NOT NULL,
  source_type             TEXT NOT NULL CHECK (source_type IN ('IMPORT', 'ACQUISITION')),
  source_description      TEXT NOT NULL,
  -- Texto livre, nunca interpretado (ADR-020).
  purpose                 TEXT,
  authorization_reference TEXT,
  operator_id             TEXT NOT NULL,
  -- Como na custódia: tem de se ler sem a app.db.
  operator_name           TEXT NOT NULL,
  status                  TEXT NOT NULL CHECK (status IN ('READY', 'RUNNING', 'COMPLETED', 'PARTIAL',
                            'FAILED', 'CANCELLING', 'CANCELLED', 'INTERRUPTED')),
  created_at              TEXT NOT NULL,
  started_at              TEXT,
  finished_at             TEXT
) STRICT;

CREATE INDEX ingest_session_created ON ingest_session (created_at);

CREATE TABLE plan (
  id               TEXT PRIMARY KEY NOT NULL,
  session_id       TEXT NOT NULL UNIQUE REFERENCES ingest_session (id),
  plan_jcs         TEXT NOT NULL,
  plan_hash        TEXT NOT NULL UNIQUE,
  provider_id      TEXT NOT NULL,
  provider_version TEXT NOT NULL
) STRICT;

CREATE TABLE plan_item (
  id              TEXT PRIMARY KEY NOT NULL,
  plan_id         TEXT NOT NULL REFERENCES plan (id),
  position        INTEGER NOT NULL,
  descriptor_json TEXT NOT NULL,
  outcome         TEXT NOT NULL DEFAULT 'NOT_ATTEMPTED' CHECK (outcome IN ('ACQUIRED', 'PARTIAL',
                    'NOT_AVAILABLE', 'PERMISSION_DENIED', 'FAILED', 'CANCELLED', 'NOT_ATTEMPTED')),
  reason_code     TEXT,
  UNIQUE (plan_id, position)
) STRICT;

CREATE TABLE plan_clearance (
  id                TEXT PRIMARY KEY NOT NULL,
  plan_hash         TEXT NOT NULL REFERENCES plan (plan_hash),
  -- Uma importação é confirmada por quem a faz: nunca é uma aprovação de terceiros.
  kind              TEXT NOT NULL CHECK (kind IN ('APPROVED', 'CONFIRMED')),
  cleared_by        TEXT NOT NULL,
  cleared_at        TEXT NOT NULL,
  expires_at        TEXT NOT NULL,
  grant_hash        TEXT NOT NULL UNIQUE,
  grant_consumed_at TEXT
) STRICT;

-- Uma linha só aparece quando o objeto está pronto: os passos anteriores estão no journal do cofre.
CREATE TABLE evidence_object (
  id               TEXT PRIMARY KEY NOT NULL,
  session_id       TEXT NOT NULL REFERENCES ingest_session (id),
  plan_item_id     TEXT NOT NULL REFERENCES plan_item (id),
  source_path      TEXT NOT NULL,
  hash_algorithm   TEXT NOT NULL CHECK (hash_algorithm = 'SHA-256'),
  -- Só pode faltar num objeto em quarentena: o que se leu do disco não é de confiança.
  hash_value       TEXT,
  hash_origin      TEXT NOT NULL CHECK (hash_origin IN ('DEVICE_AND_HOST', 'HOST_ONLY')),
  size_bytes       INTEGER,
  key_version      INTEGER NOT NULL,
  state            TEXT NOT NULL CHECK (state IN ('SEALED', 'QUARANTINED')),
  acquired_at      TEXT NOT NULL,
  CHECK (state = 'QUARANTINED' OR (hash_value IS NOT NULL AND size_bytes IS NOT NULL))
) STRICT;

CREATE INDEX evidence_object_session ON evidence_object (session_id, acquired_at);
CREATE INDEX evidence_object_hash ON evidence_object (hash_value);
CREATE UNIQUE INDEX evidence_object_item ON evidence_object (plan_item_id);

-- EVD-002: o que foi selado não muda. Os triggers evitam enganos; a prova está na custódia.
CREATE TRIGGER evidence_object_no_update BEFORE UPDATE ON evidence_object
BEGIN
  SELECT RAISE(ABORT, 'evidence is immutable');
END;

CREATE TRIGGER evidence_object_no_delete BEFORE DELETE ON evidence_object
BEGIN
  SELECT RAISE(ABORT, 'evidence is immutable');
END;

-- `INSERT OR REPLACE` apagaria a linha sem disparar o trigger de DELETE.
CREATE TRIGGER evidence_object_no_replace BEFORE INSERT ON evidence_object
WHEN EXISTS (SELECT 1 FROM evidence_object WHERE id = NEW.id OR plan_item_id = NEW.plan_item_id)
BEGIN
  SELECT RAISE(ABORT, 'evidence is immutable');
END;

CREATE TRIGGER plan_no_update BEFORE UPDATE ON plan
BEGIN
  SELECT RAISE(ABORT, 'a cleared plan is immutable');
END;

CREATE TRIGGER plan_no_delete BEFORE DELETE ON plan
BEGIN
  SELECT RAISE(ABORT, 'a cleared plan is immutable');
END;

CREATE TRIGGER plan_item_no_change BEFORE UPDATE ON plan_item
WHEN NEW.id <> OLD.id OR NEW.plan_id <> OLD.plan_id OR NEW.position <> OLD.position
  OR NEW.descriptor_json <> OLD.descriptor_json OR OLD.outcome = 'ACQUIRED'
BEGIN
  SELECT RAISE(ABORT, 'a cleared plan is immutable');
END;

CREATE TRIGGER plan_item_no_delete BEFORE DELETE ON plan_item
BEGIN
  SELECT RAISE(ABORT, 'a cleared plan is immutable');
END;

CREATE TRIGGER plan_clearance_once BEFORE UPDATE ON plan_clearance
WHEN OLD.grant_consumed_at IS NOT NULL OR NEW.id <> OLD.id OR NEW.plan_hash <> OLD.plan_hash
  OR NEW.kind <> OLD.kind OR NEW.cleared_by <> OLD.cleared_by OR NEW.cleared_at <> OLD.cleared_at
  OR NEW.expires_at <> OLD.expires_at OR NEW.grant_hash <> OLD.grant_hash
BEGIN
  SELECT RAISE(ABORT, 'a clearance is used once');
END;

CREATE TRIGGER plan_clearance_no_delete BEFORE DELETE ON plan_clearance
BEGIN
  SELECT RAISE(ABORT, 'a clearance is used once');
END;
