-- Verificações da evidência e o que elas encontraram (docs/04-ERD.md). Uma migração publicada não muda.

-- Uma linha por verificação acabada, seja como for. Enquanto corre, só está na memória da aplicação.
CREATE TABLE verification (
  id               TEXT PRIMARY KEY NOT NULL,
  -- NULL se foi todo o caso.
  object_id        TEXT REFERENCES evidence_object (id),
  result           TEXT NOT NULL CHECK (result IN ('COMPLETED', 'CANCELLED', 'INTERRUPTED')),
  total            INTEGER NOT NULL,
  checked          INTEGER NOT NULL,
  failed           INTEGER NOT NULL,
  -- Objetos em quarentena, que ficam de fora: já se sabe que não são o que se leu.
  quarantined      INTEGER NOT NULL,
  verified_by      TEXT NOT NULL,
  verified_by_name TEXT NOT NULL,
  started_at       TEXT NOT NULL,
  finished_at      TEXT NOT NULL,
  CHECK (failed <= checked AND checked <= total),
  -- Só está completa se chegou a todos.
  CHECK ((result = 'COMPLETED') = (checked = total))
) STRICT;

CREATE INDEX verification_finished ON verification (finished_at);

-- Um objeto que não estava como foi selado. Fica à vista mesmo que depois volte a passar.
CREATE TABLE integrity_incident (
  id               TEXT PRIMARY KEY NOT NULL,
  -- Sem referência: a verificação só é escrita quando acaba.
  verification_id  TEXT NOT NULL,
  object_id        TEXT NOT NULL REFERENCES evidence_object (id),
  reason_code      TEXT NOT NULL CHECK (reason_code IN ('ALTERED', 'MISSING', 'UNREADABLE')),
  detected_by_name TEXT NOT NULL,
  detected_at      TEXT NOT NULL,
  UNIQUE (verification_id, object_id)
) STRICT;

CREATE INDEX integrity_incident_object ON integrity_incident (object_id, detected_at);

CREATE TRIGGER verification_no_update BEFORE UPDATE ON verification
BEGIN
  SELECT RAISE(ABORT, 'verification is append-only');
END;

CREATE TRIGGER verification_no_delete BEFORE DELETE ON verification
BEGIN
  SELECT RAISE(ABORT, 'verification is append-only');
END;

-- `INSERT OR REPLACE` apagaria a linha sem disparar o trigger de DELETE.
CREATE TRIGGER verification_no_replace BEFORE INSERT ON verification
WHEN EXISTS (SELECT 1 FROM verification WHERE id = NEW.id)
BEGIN
  SELECT RAISE(ABORT, 'verification is append-only');
END;

CREATE TRIGGER integrity_incident_no_update BEFORE UPDATE ON integrity_incident
BEGIN
  SELECT RAISE(ABORT, 'integrity_incident is append-only');
END;

CREATE TRIGGER integrity_incident_no_delete BEFORE DELETE ON integrity_incident
BEGIN
  SELECT RAISE(ABORT, 'integrity_incident is append-only');
END;

CREATE TRIGGER integrity_incident_no_replace BEFORE INSERT ON integrity_incident
WHEN EXISTS (SELECT 1 FROM integrity_incident WHERE id = NEW.id
  OR (verification_id = NEW.verification_id AND object_id = NEW.object_id))
BEGIN
  SELECT RAISE(ABORT, 'integrity_incident is append-only');
END;
