-- Contactos (docs/04-ERD.md). Uma tabela nova, porque o SQLite não muda um CHECK; e a dos ficheiros também, porque
-- aponta para ela.

CREATE TABLE artifact_next (
  id               INTEGER PRIMARY KEY,
  job_number       INTEGER NOT NULL REFERENCES processing_job (number),
  -- De onde veio: o objeto, a página, a origem e o que lá estava escrito.
  row_id           INTEGER NOT NULL REFERENCES parsed_row (id),
  kind             TEXT NOT NULL CHECK (kind IN ('MESSAGE', 'CALL', 'MEMBER', 'CONTACT')),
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
  -- O endereço e o nome da conversa ou do grupo, e o nome da pessoa.
  chat             TEXT,
  chat_name        TEXT,
  name             TEXT,
  video            INTEGER CHECK (video IN (0, 1)),
  -- O ficheiro da mensagem, como a aplicação o descreve. Se está no caso, vê-se quando se mostra: pode
  -- ser importado depois. NULL se a mensagem não tem ficheiro.
  media_kind       TEXT,
  media_path       TEXT,
  media_name       TEXT,
  media_caption    TEXT,
  media_mime       TEXT,
  media_size       INTEGER,
  -- Em hexadecimal.
  media_sha256     TEXT,
  media_recovered  INTEGER NOT NULL DEFAULT 0 CHECK (media_recovered IN (0, 1)),
  -- O que é igual em tudo o que o telefone mostrava junto. Num contacto, o endereço escrito de uma só maneira.
  conversation     TEXT,
  subject          TEXT,
  -- Quem recebeu uma mensagem que não foi só para este telefone.
  recipients       TEXT,
  -- `RECOVERED`: o texto só está em linhas apagadas. `PARTIAL`: pode faltar uma parte. `UNKNOWN`: não se encontrou
  -- onde ele estaria, e não se sabe se havia um.
  text_note        TEXT CHECK (text_note IN ('RECOVERED', 'PARTIAL', 'UNKNOWN')),
  CHECK (text IS NULL OR text_unreadable = 0)
) STRICT;

INSERT INTO artifact_next (id, job_number, row_id, kind, lost, direction, state, recently_deleted, number, number_recovered,
  service, time_raw, time_ms, duration, text, text_unreadable, chat, chat_name, name, video, media_kind, media_path,
  media_name, media_caption, media_mime, media_size, media_sha256, media_recovered, conversation, subject, recipients,
  text_note)
SELECT id, job_number, row_id, kind, lost, direction, state, recently_deleted, number, number_recovered,
  service, time_raw, time_ms, duration, text, text_unreadable, chat, chat_name, name, video, media_kind, media_path,
  media_name, media_caption, media_mime, media_size, media_sha256, media_recovered, conversation, subject, recipients,
  text_note
FROM artifact;

CREATE TABLE artifact_file_next (
  artifact_id INTEGER NOT NULL REFERENCES artifact_next (id),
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

INSERT INTO artifact_file_next (artifact_id, position, kind, path, name, caption, mime, size, sha256, recovered)
SELECT artifact_id, position, kind, path, name, caption, mime, size, sha256, recovered FROM artifact_file;
DROP TABLE artifact_file;
DROP TABLE artifact;
ALTER TABLE artifact_next RENAME TO artifact;
ALTER TABLE artifact_file_next RENAME TO artifact_file;

-- Por data: cada página lê-se sem ordenar as outras.
CREATE INDEX artifact_time ON artifact (job_number, kind, lost, time_ms DESC, id);

-- As pessoas de um grupo e os contactos não são mensagens de uma conversa.
CREATE INDEX artifact_conversation ON artifact (job_number, conversation, lost, time_ms DESC, id DESC, kind,
  number, number_recovered, chat, chat_name, name, recipients)
WHERE kind IN ('MESSAGE', 'CALL');

-- O nome de um número.
CREATE INDEX artifact_contact ON artifact (conversation) WHERE kind = 'CONTACT';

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
