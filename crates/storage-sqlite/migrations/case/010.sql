-- Conversas, grupos e ficheiros do WhatsApp (docs/04-ERD.md). Uma tabela nova, porque o SQLite não muda um
-- CHECK.

CREATE TABLE artifact_next (
  id               INTEGER PRIMARY KEY,
  job_number       INTEGER NOT NULL REFERENCES processing_job (number),
  -- De onde veio: o objeto, a página, a origem e o que lá estava escrito.
  row_id           INTEGER NOT NULL REFERENCES parsed_row (id),
  kind             TEXT NOT NULL CHECK (kind IN ('MESSAGE', 'CALL', 'MEMBER')),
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
  CHECK (text IS NULL OR text_unreadable = 0)
) STRICT;

INSERT INTO artifact_next (id, job_number, row_id, kind, lost, direction, state, recently_deleted, number, number_recovered,
  service, time_raw, time_ms, duration, text, text_unreadable)
SELECT id, job_number, row_id, kind, lost, direction, state, recently_deleted, number, number_recovered,
  service, time_raw, time_ms, duration, text, text_unreadable
FROM artifact;
DROP TABLE artifact;
ALTER TABLE artifact_next RENAME TO artifact;

-- Por data: cada página lê-se sem ordenar as outras.
CREATE INDEX artifact_time ON artifact (job_number, kind, lost, time_ms DESC, id);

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

-- O nome de um ficheiro sem a pasta, como o procura a mensagem que o tem. O `rtrim` tira do fim tudo o que não
-- é uma barra, e fica a pasta.
CREATE INDEX evidence_object_name ON evidence_object (
  replace(replace(source_path, '\', '/'), rtrim(replace(source_path, '\', '/'), replace(replace(source_path, '\', '/'), '/', '')), '')
);
CREATE INDEX backup_file_name ON backup_file (
  replace(replace(path, '\', '/'), rtrim(replace(path, '\', '/'), replace(replace(path, '\', '/'), '/', '')), '')
) WHERE lost = 0;
