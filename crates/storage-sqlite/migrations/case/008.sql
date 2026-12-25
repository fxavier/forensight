-- Mensagens e chamadas (docs/04-ERD.md). Tiradas de `parsed_row`: podem sempre refazer-se a partir dela.

CREATE TABLE artifact (
  id               INTEGER PRIMARY KEY,
  job_number       INTEGER NOT NULL REFERENCES processing_job (number),
  -- De onde veio: o objeto, a página, a origem e o que lá estava escrito.
  row_id           INTEGER NOT NULL REFERENCES parsed_row (id),
  kind             TEXT NOT NULL CHECK (kind IN ('MESSAGE', 'CALL')),
  -- Como em `parsed_row`: nunca se mostra no meio das que estão na base.
  lost             INTEGER NOT NULL CHECK (lost IN (0, 1)),
  -- NULL é sempre «não se sabe».
  direction        TEXT CHECK (direction IN ('INCOMING', 'OUTGOING')),
  state            TEXT,
  -- Apagada no telefone, que ainda a guarda por uns dias.
  recently_deleted INTEGER NOT NULL CHECK (recently_deleted IN (0, 1)),
  number           TEXT,
  number_recovered INTEGER NOT NULL CHECK (number_recovered IN (0, 1)),
  service          TEXT,
  -- A data como está na base, e a mesma em milissegundos desde 1970, em UTC.
  time_raw         TEXT,
  time_ms          INTEGER,
  -- Segundos.
  duration         INTEGER,
  text             TEXT,
  -- Há um texto, mas num formato que não se conseguiu ler.
  text_unreadable  INTEGER NOT NULL CHECK (text_unreadable IN (0, 1)),
  CHECK (text IS NULL OR text_unreadable = 0)
) STRICT;

-- Por data: cada página lê-se sem ordenar as outras.
CREATE INDEX artifact_time ON artifact (job_number, kind, lost, time_ms DESC, id);

-- O que não se conseguiu tirar das linhas, ou se deixou de fora. `READ` diz que se procurou em todas:
-- sem ele, não se sabe se havia mais.
CREATE TABLE artifact_note (
  job_number INTEGER NOT NULL REFERENCES processing_job (number),
  code       TEXT NOT NULL,
  -- O nome da tabela, se for de uma.
  subject    TEXT NOT NULL,
  count      INTEGER NOT NULL,
  PRIMARY KEY (job_number, code, subject)
) STRICT, WITHOUT ROWID;

CREATE TRIGGER artifact_no_update BEFORE UPDATE ON artifact
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER artifact_no_delete BEFORE DELETE ON artifact
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER artifact_once BEFORE INSERT ON artifact
WHEN NOT EXISTS (SELECT 1 FROM processing_job WHERE number = NEW.job_number AND status = 'RUNNING')
  OR EXISTS (SELECT 1 FROM artifact WHERE id = NEW.id)
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER artifact_note_no_update BEFORE UPDATE ON artifact_note
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER artifact_note_no_delete BEFORE DELETE ON artifact_note
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER artifact_note_once BEFORE INSERT ON artifact_note
WHEN NOT EXISTS (SELECT 1 FROM processing_job WHERE number = NEW.job_number AND status = 'RUNNING')
  OR EXISTS (SELECT 1 FROM artifact_note
             WHERE job_number = NEW.job_number AND code = NEW.code AND subject = NEW.subject)
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;
