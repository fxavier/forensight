-- O que quem examina marca e escreve (docs/04-ERD.md). À parte da evidência e das análises: nada delas aponta para
-- aqui. Só se acrescenta: vale a última de cada registo, e as outras dizem quem mudou o quê.
CREATE TABLE bookmark (
  id          INTEGER PRIMARY KEY,
  artifact_id INTEGER NOT NULL REFERENCES artifact (id),
  -- Zero é «deixou de estar marcado».
  marked      INTEGER NOT NULL CHECK (marked IN (0, 1)),
  note        TEXT,
  by_id       TEXT NOT NULL,
  by_name     TEXT NOT NULL,
  at          TEXT NOT NULL,
  CHECK (marked = 1 OR note IS NULL)
) STRICT;

CREATE INDEX bookmark_artifact ON bookmark (artifact_id, id);

CREATE TRIGGER bookmark_no_update BEFORE UPDATE ON bookmark
BEGIN
  SELECT RAISE(ABORT, 'the history of a bookmark does not change');
END;

CREATE TRIGGER bookmark_no_delete BEFORE DELETE ON bookmark
BEGIN
  SELECT RAISE(ABORT, 'the history of a bookmark does not change');
END;

CREATE TRIGGER bookmark_once BEFORE INSERT ON bookmark
WHEN EXISTS (SELECT 1 FROM bookmark WHERE id = NEW.id)
BEGIN
  SELECT RAISE(ABORT, 'the history of a bookmark does not change');
END;
