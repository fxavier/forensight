-- Análises da evidência e o que os parsers leram (docs/04-ERD.md). Uma migração publicada não muda.
-- Nada disto é evidência: pode refazer-se a partir do objeto selado, com o mesmo módulo.

CREATE TABLE processing_job (
  -- Curto, porque se repete em cada linha lida.
  number             INTEGER PRIMARY KEY,
  id                 TEXT NOT NULL UNIQUE,
  -- `RUNNING` numa análise que já não corre: a aplicação foi morta a meio.
  status             TEXT NOT NULL CHECK (status IN ('RUNNING', 'COMPLETED', 'INCOMPLETE')),
  -- Porque ficou incompleta.
  stop_reason        TEXT,
  parser_name        TEXT NOT NULL,
  parser_version     TEXT NOT NULL,
  parser_module_hash TEXT NOT NULL,
  -- `UNAVAILABLE`: havia um WAL, mas não está selado. Faltam as alterações mais recentes.
  wal                TEXT NOT NULL CHECK (wal IN ('NONE', 'INCLUDED', 'UNAVAILABLE')),
  -- Veio também um `-journal` com conteúdo, que não se lê.
  journal            INTEGER NOT NULL CHECK (journal IN (0, 1)),
  -- O que o parser contou, só se chegou ao fim. Os avisos incluem os que ele não mostrou um a um.
  row_count          INTEGER,
  warning_count      INTEGER,
  -- SHA-256 de tudo o que o parser entregou: a mesma análise dá sempre o mesmo.
  output_hash        TEXT,
  started_by         TEXT NOT NULL,
  started_by_name    TEXT NOT NULL,
  started_at         TEXT NOT NULL,
  finished_at        TEXT,
  CHECK ((status = 'RUNNING') = (finished_at IS NULL)),
  CHECK ((status = 'INCOMPLETE') = (stop_reason IS NOT NULL)),
  CHECK (status <> 'COMPLETED' OR (row_count IS NOT NULL AND warning_count IS NOT NULL
    AND output_hash IS NOT NULL))
) STRICT;

CREATE TABLE job_input (
  job_number INTEGER NOT NULL REFERENCES processing_job (number),
  role       TEXT NOT NULL CHECK (role IN ('DATABASE', 'WAL')),
  object_id  TEXT NOT NULL REFERENCES evidence_object (id),
  PRIMARY KEY (job_number, role)
) STRICT, WITHOUT ROWID;

CREATE INDEX job_input_object ON job_input (object_id);

CREATE TABLE parsed_table (
  job_number   INTEGER NOT NULL REFERENCES processing_job (number),
  position     INTEGER NOT NULL,
  name         TEXT NOT NULL,
  -- Como era antes do WAL.
  previous     INTEGER NOT NULL CHECK (previous IN (0, 1)),
  -- NULL se não se percebeu a declaração.
  columns_json TEXT,
  PRIMARY KEY (job_number, position)
) STRICT, WITHOUT ROWID;

CREATE TABLE parsed_row (
  id             INTEGER PRIMARY KEY,
  job_number     INTEGER NOT NULL REFERENCES processing_job (number),
  -- NULL numa linha recuperada que não se sabe de que tabela é.
  table_position INTEGER,
  origin         TEXT NOT NULL
    CHECK (origin IN ('LIVE', 'WAL_ONLY', 'WAL_MODIFIED', 'SUPERSEDED', 'RECOVERED')),
  row_number     INTEGER,
  page           INTEGER NOT NULL,
  page_offset    INTEGER NOT NULL,
  truncated      INTEGER NOT NULL CHECK (truncated IN (0, 1)),
  -- No formato do parser, sem perder nada: `parser-sqlite`, `wire`.
  content        BLOB NOT NULL,
  -- Não está na base tal como ela se abre: nunca se mostra no meio das que estão.
  lost           INTEGER NOT NULL GENERATED ALWAYS AS (origin IN ('SUPERSEDED', 'RECOVERED')) STORED,
  -- Uma linha viva tem sempre a sua tabela.
  CHECK (table_position IS NOT NULL OR origin IN ('SUPERSEDED', 'RECOVERED'))
) STRICT;

-- Acaba no `id`: cada página de linhas lê-se sem ordenar as outras.
CREATE INDEX parsed_row_table ON parsed_row (job_number, table_position, lost);
-- Para saber se uma linha recuperada é uma cópia antiga de uma que ainda existe.
CREATE INDEX parsed_row_number ON parsed_row (job_number, table_position, row_number)
  WHERE lost = 0;

CREATE TABLE parser_warning (
  id             INTEGER PRIMARY KEY,
  job_number     INTEGER NOT NULL REFERENCES processing_job (number),
  code           TEXT NOT NULL,
  table_position INTEGER,
  page           INTEGER NOT NULL,
  detail         INTEGER NOT NULL
) STRICT;

CREATE INDEX parser_warning_job ON parser_warning (job_number, code);

CREATE TRIGGER processing_job_once BEFORE UPDATE ON processing_job
WHEN OLD.status <> 'RUNNING' OR NEW.number <> OLD.number OR NEW.id <> OLD.id
  OR NEW.parser_name <> OLD.parser_name OR NEW.parser_version <> OLD.parser_version
  OR NEW.parser_module_hash <> OLD.parser_module_hash OR NEW.wal <> OLD.wal
  OR NEW.journal <> OLD.journal
  OR NEW.started_by <> OLD.started_by OR NEW.started_by_name <> OLD.started_by_name
  OR NEW.started_at <> OLD.started_at
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER processing_job_no_delete BEFORE DELETE ON processing_job
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

-- `INSERT OR REPLACE` apagaria a linha sem disparar o trigger de DELETE.
CREATE TRIGGER processing_job_no_replace BEFORE INSERT ON processing_job
WHEN EXISTS (SELECT 1 FROM processing_job WHERE id = NEW.id OR number = NEW.number)
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER job_input_no_update BEFORE UPDATE ON job_input
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER job_input_no_delete BEFORE DELETE ON job_input
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER parsed_table_no_update BEFORE UPDATE ON parsed_table
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER parsed_table_no_delete BEFORE DELETE ON parsed_table
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER parsed_row_no_update BEFORE UPDATE ON parsed_row
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER parsed_row_no_delete BEFORE DELETE ON parsed_row
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER parser_warning_no_update BEFORE UPDATE ON parser_warning
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER parser_warning_no_delete BEFORE DELETE ON parser_warning
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

-- Só entra o que uma análise a correr leu, e sem trocar o que já está.
CREATE TRIGGER job_input_once BEFORE INSERT ON job_input
WHEN NOT EXISTS (SELECT 1 FROM processing_job WHERE number = NEW.job_number AND status = 'RUNNING')
  OR EXISTS (SELECT 1 FROM job_input WHERE job_number = NEW.job_number AND role = NEW.role)
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER parsed_table_once BEFORE INSERT ON parsed_table
WHEN NOT EXISTS (SELECT 1 FROM processing_job WHERE number = NEW.job_number AND status = 'RUNNING')
  OR EXISTS (SELECT 1 FROM parsed_table WHERE job_number = NEW.job_number AND position = NEW.position)
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER parsed_row_once BEFORE INSERT ON parsed_row
WHEN NOT EXISTS (SELECT 1 FROM processing_job WHERE number = NEW.job_number AND status = 'RUNNING')
  OR EXISTS (SELECT 1 FROM parsed_row WHERE id = NEW.id)
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER parser_warning_once BEFORE INSERT ON parser_warning
WHEN NOT EXISTS (SELECT 1 FROM processing_job WHERE number = NEW.job_number AND status = 'RUNNING')
  OR EXISTS (SELECT 1 FROM parser_warning WHERE id = NEW.id)
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;
