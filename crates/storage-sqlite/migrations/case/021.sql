-- O que se leu de cada documento, e o que há dentro de cada ZIP (docs/04-ERD.md).

-- Tirada de `parsed_row`, onde fica o texto, uma só vez: aqui só se diz em que linhas está.
CREATE TABLE document (
  id         INTEGER PRIMARY KEY,
  job_number INTEGER NOT NULL REFERENCES processing_job (number),
  object_id  TEXT NOT NULL REFERENCES evidence_object (id),
  -- O lugar em `job_input`, com o papel `FILE`. A tabela do parser conta-o a partir de 1.
  position   INTEGER NOT NULL CHECK (position >= 0),
  -- `ENCRYPTED`: precisa de uma palavra-passe, e nenhuma se tenta. `UNREADABLE`: não se conseguiu ler do cofre, e
  -- volta a pedir-se.
  state      TEXT NOT NULL CHECK (state IN ('READ', 'ENCRYPTED', 'UNREADABLE')),
  -- O PDF ainda não se lê. Já cabe aqui para não se ter de refazer a tabela por ele.
  format     TEXT CHECK (format IN ('DOCX', 'XLSX', 'PPTX', 'PDF', 'ZIP', 'TEXT')),
  -- Chegou-se a um limite; uma parte não se percebeu; há entradas do ZIP nos mesmos bytes.
  cut        INTEGER NOT NULL CHECK (cut IN (0, 1)),
  damaged    INTEGER NOT NULL CHECK (damaged IN (0, 1)),
  overlaps   INTEGER NOT NULL CHECK (overlaps IN (0, 1)),
  -- Os caracteres que saíram: nenhum é não ter texto.
  letters    INTEGER NOT NULL CHECK (letters >= 0),
  -- As páginas, folhas ou diapositivos. NULL se não os há, ou se o documento não diz onde as páginas acabam.
  parts      INTEGER CHECK (parts >= 0),
  -- O que se listou de um ZIP.
  entries    INTEGER NOT NULL CHECK (entries >= 0),
  -- As linhas dele em `parsed_row` são as deste trabalho com o `id` entre estes dois, sem os contar.
  rows_after INTEGER NOT NULL CHECK (rows_after >= 0),
  rows_until INTEGER NOT NULL CHECK (rows_until > rows_after),
  CHECK ((format IS NULL) = (state = 'UNREADABLE')),
  UNIQUE (job_number, position)
) STRICT;

-- Os totais leem-se só daqui.
CREATE INDEX document_job ON document (job_number, state, format, cut, damaged, overlaps, letters);
CREATE INDEX document_object ON document (object_id, state);

CREATE TRIGGER document_no_update BEFORE UPDATE ON document
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER document_no_delete BEFORE DELETE ON document
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER document_once BEFORE INSERT ON document
WHEN NOT EXISTS (SELECT 1 FROM processing_job WHERE number = NEW.job_number AND status = 'RUNNING')
  OR EXISTS (SELECT 1 FROM document
             WHERE id = NEW.id OR job_number = NEW.job_number AND position = NEW.position)
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;
