-- O que cada ficheiro é, pelos bytes (docs/04-ERD.md). Uma análise pode ler muitos ficheiros de uma importação.

-- Uma tabela nova, porque o SQLite não muda uma chave nem um CHECK.
CREATE TABLE job_input_next (
  job_number INTEGER NOT NULL REFERENCES processing_job (number),
  -- `DATABASE` é também o de um ficheiro de texto.
  role       TEXT NOT NULL CHECK (role IN ('DATABASE', 'WAL', 'JOURNAL', 'IMAGE', 'FILE')),
  -- A ordem por que o parser as recebeu, a partir de zero. Só as imagens (`IMAGE`) e os ficheiros por
  -- identificar (`FILE`) são mais do que um.
  position   INTEGER NOT NULL CHECK (position >= 0 AND (position = 0 OR role IN ('IMAGE', 'FILE'))),
  object_id  TEXT NOT NULL REFERENCES evidence_object (id),
  PRIMARY KEY (job_number, role, position)
) STRICT, WITHOUT ROWID;

INSERT INTO job_input_next (job_number, role, position, object_id)
SELECT job_number, role, position, object_id FROM job_input;
DROP TABLE job_input;
ALTER TABLE job_input_next RENAME TO job_input;

CREATE INDEX job_input_object ON job_input (object_id);

CREATE TRIGGER job_input_no_update BEFORE UPDATE ON job_input
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER job_input_no_delete BEFORE DELETE ON job_input
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER job_input_once BEFORE INSERT ON job_input
WHEN NOT EXISTS (SELECT 1 FROM processing_job WHERE number = NEW.job_number AND status = 'RUNNING')
  OR EXISTS (SELECT 1 FROM job_input
             WHERE job_number = NEW.job_number AND role = NEW.role AND position = NEW.position)
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

-- Tirada de `parsed_row`: pode sempre refazer-se a partir dela. A categoria e o MIME saem do formato.
CREATE TABLE file_identity (
  id         INTEGER PRIMARY KEY,
  job_number INTEGER NOT NULL REFERENCES processing_job (number),
  object_id  TEXT NOT NULL REFERENCES evidence_object (id),
  -- O lugar em `job_input`. A tabela do parser conta-o a partir de 1.
  position   INTEGER NOT NULL CHECK (position >= 0),
  -- `PARTIAL`: reconheceu-se, mas falta uma parte, ou ela não cabe no que se lê. `UNREADABLE`: não se conseguiu
  -- ler do cofre, e volta a pedir-se.
  state      TEXT NOT NULL CHECK (state IN ('READ', 'PARTIAL', 'UNREADABLE')),
  -- `UNKNOWN` se não se reconheceu, `EMPTY` se não tem nada. NULL se não se leu.
  format     TEXT,
  encryption TEXT NOT NULL CHECK (encryption IN ('ENCRYPTED', 'POSSIBLE', 'NOT_SEEN')),
  -- O que o prova, na estrutura do ficheiro.
  proof      TEXT,
  -- Milésimos de bit por byte. NULL se não se mediu.
  entropy    INTEGER CHECK (entropy BETWEEN 0 AND 8000),
  -- Com o nome que se conhecia ao identificar.
  name_match TEXT NOT NULL CHECK (name_match IN ('MATCH', 'MISMATCH', 'NO_EXTENSION', 'UNKNOWN')),
  CHECK ((format IS NULL) = (state = 'UNREADABLE')),
  CHECK ((encryption = 'ENCRYPTED') = (proof IS NOT NULL)),
  CHECK (encryption <> 'POSSIBLE' OR format IS 'UNKNOWN'),
  CHECK (encryption = 'NOT_SEEN' OR state <> 'UNREADABLE')
) STRICT;

-- Os totais leem-se só daqui.
CREATE INDEX file_identity_job ON file_identity (job_number, format, name_match, encryption, state);
-- Para saber os que ainda não se identificaram.
CREATE INDEX file_identity_object ON file_identity (object_id, state);

CREATE TRIGGER file_identity_no_update BEFORE UPDATE ON file_identity
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER file_identity_no_delete BEFORE DELETE ON file_identity
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER file_identity_once BEFORE INSERT ON file_identity
WHEN NOT EXISTS (SELECT 1 FROM processing_job WHERE number = NEW.job_number AND status = 'RUNNING')
  OR EXISTS (SELECT 1 FROM file_identity WHERE id = NEW.id)
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;
