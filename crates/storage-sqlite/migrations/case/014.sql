-- MMS do Android (docs/04-ERD.md): o assunto, e os ficheiros de uma mensagem com vários.

ALTER TABLE artifact ADD COLUMN subject TEXT;
-- Quem recebeu uma mensagem que não foi só para este telefone.
ALTER TABLE artifact ADD COLUMN recipients TEXT;
-- `RECOVERED`: o texto só está em linhas apagadas. `PARTIAL`: falta uma parte. `UNKNOWN`: não se encontrou onde
-- ele estaria, e não se sabe se havia um.
ALTER TABLE artifact ADD COLUMN text_note TEXT CHECK (text_note IN ('RECOVERED', 'PARTIAL', 'UNKNOWN'));

-- Também com quem a recebeu: é uma das pessoas da conversa.
DROP INDEX artifact_conversation;
CREATE INDEX artifact_conversation ON artifact (job_number, conversation, lost, time_ms DESC, id DESC, kind,
  number, number_recovered, chat, chat_name, name, recipients)
WHERE kind <> 'MEMBER';

-- Os que vêm depois do primeiro, que está em `artifact`. As colunas são as mesmas.
CREATE TABLE artifact_file (
  artifact_id INTEGER NOT NULL REFERENCES artifact (id),
  position    INTEGER NOT NULL CHECK (position > 0),
  kind        TEXT NOT NULL,
  path        TEXT,
  name        TEXT,
  caption     TEXT,
  mime        TEXT,
  size        INTEGER,
  sha256      TEXT,
  recovered   INTEGER NOT NULL CHECK (recovered IN (0, 1)),
  PRIMARY KEY (artifact_id, position)
) STRICT, WITHOUT ROWID;

CREATE TRIGGER artifact_file_no_update BEFORE UPDATE ON artifact_file
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER artifact_file_no_delete BEFORE DELETE ON artifact_file
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER artifact_file_once BEFORE INSERT ON artifact_file
WHEN NOT EXISTS (SELECT 1 FROM artifact AS a JOIN processing_job AS j ON j.number = a.job_number
                 WHERE a.id = NEW.artifact_id AND j.status = 'RUNNING')
  OR EXISTS (SELECT 1 FROM artifact_file
             WHERE artifact_id = NEW.artifact_id AND position = NEW.position)
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;
