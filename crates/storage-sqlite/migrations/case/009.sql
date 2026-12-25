-- Backups de iPhone (docs/04-ERD.md). Tirados de `parsed_row`, como as mensagens.

CREATE TABLE backup (
  job_number  INTEGER PRIMARY KEY REFERENCES processing_job (number),
  -- O `Manifest.plist`.
  manifest_id TEXT NOT NULL REFERENCES evidence_object (id),
  -- As chaves do backup, cifradas para o broker. NULL se não está cifrado. A palavra-passe não se guarda.
  keys        TEXT
) STRICT;

-- As pastas não entram: não têm conteúdo, e estão nas linhas da tabela `Files`.
CREATE TABLE backup_file (
  id          INTEGER PRIMARY KEY,
  job_number  INTEGER NOT NULL REFERENCES backup (job_number),
  row_id      INTEGER NOT NULL REFERENCES parsed_row (id),
  -- Como em `parsed_row`: nunca se mostra no meio dos que estão no backup.
  lost        INTEGER NOT NULL CHECK (lost IN (0, 1)),
  -- A aplicação, ou a parte do telefone, a que pertence.
  domain      TEXT NOT NULL,
  path        TEXT NOT NULL,
  -- Os dois, como se procuram: sem maiúsculas nem acentos.
  folded      TEXT NOT NULL,
  -- NULL se o ficheiro não está selado na mesma importação.
  object_id   TEXT REFERENCES evidence_object (id),
  -- Como estavam no telefone. NULL se não se conseguiu saber.
  size_bytes  INTEGER,
  modified_ms INTEGER,
  -- A chave do ficheiro, cifrada com uma das do backup.
  file_key    BLOB
) STRICT;

CREATE INDEX backup_file_path ON backup_file (job_number, lost, domain, path, id);
CREATE INDEX backup_file_object ON backup_file (object_id) WHERE object_id IS NOT NULL;

CREATE TRIGGER backup_no_update BEFORE UPDATE ON backup
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER backup_no_delete BEFORE DELETE ON backup
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER backup_once BEFORE INSERT ON backup
WHEN NOT EXISTS (SELECT 1 FROM processing_job WHERE number = NEW.job_number AND status = 'RUNNING')
  OR EXISTS (SELECT 1 FROM backup WHERE job_number = NEW.job_number)
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER backup_file_no_update BEFORE UPDATE ON backup_file
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER backup_file_no_delete BEFORE DELETE ON backup_file
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER backup_file_once BEFORE INSERT ON backup_file
WHEN NOT EXISTS (SELECT 1 FROM processing_job WHERE number = NEW.job_number AND status = 'RUNNING')
  OR EXISTS (SELECT 1 FROM backup_file WHERE id = NEW.id)
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;
