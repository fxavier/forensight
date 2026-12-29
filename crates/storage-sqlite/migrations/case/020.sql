-- O que quem examina marca e escreve num ficheiro selado, identificado ou não (docs/04-ERD.md). Com as regras de
-- `bookmark`, que é só de registos: aponta para `artifact`.
CREATE TABLE file_bookmark (
  id        INTEGER PRIMARY KEY,
  object_id TEXT NOT NULL REFERENCES evidence_object (id),
  -- Zero é «deixou de estar marcado».
  marked    INTEGER NOT NULL CHECK (marked IN (0, 1)),
  note      TEXT,
  by_id     TEXT NOT NULL,
  by_name   TEXT NOT NULL,
  at        TEXT NOT NULL,
  CHECK (marked = 1 OR note IS NULL)
) STRICT;

CREATE INDEX file_bookmark_object ON file_bookmark (object_id, id);

CREATE TRIGGER file_bookmark_no_update BEFORE UPDATE ON file_bookmark
BEGIN
  SELECT RAISE(ABORT, 'the history of a bookmark does not change');
END;

CREATE TRIGGER file_bookmark_no_delete BEFORE DELETE ON file_bookmark
BEGIN
  SELECT RAISE(ABORT, 'the history of a bookmark does not change');
END;

CREATE TRIGGER file_bookmark_once BEFORE INSERT ON file_bookmark
WHEN EXISTS (SELECT 1 FROM file_bookmark WHERE id = NEW.id)
BEGIN
  SELECT RAISE(ABORT, 'the history of a bookmark does not change');
END;
