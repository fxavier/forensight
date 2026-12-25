-- Data, local e câmara das imagens (docs/04-ERD.md). Uma análise pode ler muitas imagens de uma importação.

-- Uma tabela nova, porque o SQLite não muda uma chave nem um CHECK.
CREATE TABLE job_input_next (
  job_number INTEGER NOT NULL REFERENCES processing_job (number),
  -- `DATABASE` é também o de um ficheiro de texto.
  role       TEXT NOT NULL CHECK (role IN ('DATABASE', 'WAL', 'JOURNAL', 'IMAGE')),
  -- A ordem por que o parser as recebeu, a partir de zero. Só as imagens são mais do que uma.
  position   INTEGER NOT NULL CHECK (position >= 0 AND (position = 0 OR role = 'IMAGE')),
  object_id  TEXT NOT NULL REFERENCES evidence_object (id),
  PRIMARY KEY (job_number, role, position)
) STRICT, WITHOUT ROWID;

INSERT INTO job_input_next (job_number, role, position, object_id)
SELECT job_number, role, 0, object_id FROM job_input;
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

-- O que cada imagem diz de si própria. Tirada de `parsed_row`: pode sempre refazer-se a partir dela.
CREATE TABLE image (
  id           INTEGER PRIMARY KEY,
  job_number   INTEGER NOT NULL REFERENCES processing_job (number),
  object_id    TEXT NOT NULL REFERENCES evidence_object (id),
  -- O lugar em `job_input`. As tabelas do parser contam-no a partir de 1.
  position     INTEGER NOT NULL,
  -- `PARTIAL`: está estragada numa parte. `UNKNOWN`: não é uma imagem que se saiba ler, apesar do nome.
  -- `UNREADABLE`: não se conseguiu ler do cofre, e volta a pedir-se.
  state        TEXT NOT NULL CHECK (state IN ('READ', 'PARTIAL', 'UNKNOWN', 'UNREADABLE')),
  -- NULL se não se sabe.
  format       TEXT,
  -- Quantos campos tem o EXIF. Zero numa imagem lida é uma imagem sem EXIF.
  tags         INTEGER NOT NULL,
  -- A hora do relógio da câmara, como está na imagem, e de que campo veio. NULL é sempre «não o diz».
  taken_raw    TEXT,
  taken_kind   TEXT CHECK (taken_kind IN ('ORIGINAL', 'DIGITIZED', 'MODIFIED')),
  -- O fuso, se a câmara o disse. Só então se sabe a hora em UTC, em milissegundos desde 1970.
  taken_offset TEXT,
  taken_ms     INTEGER,
  -- A hora dos satélites, que é sempre UTC.
  gps_ms       INTEGER,
  -- Graus, com o sul e o oeste negativos, e metros.
  latitude     REAL,
  longitude    REAL,
  altitude     REAL,
  make         TEXT,
  model        TEXT,
  software     TEXT,
  CHECK ((taken_raw IS NULL) = (taken_kind IS NULL)),
  CHECK ((taken_offset IS NULL) = (taken_ms IS NULL)),
  CHECK (taken_ms IS NULL OR taken_raw IS NOT NULL),
  CHECK ((latitude IS NULL) = (longitude IS NULL))
) STRICT;

CREATE INDEX image_job ON image (job_number);
-- Para saber as que ainda não se leram.
CREATE INDEX image_object ON image (object_id, state);

CREATE TRIGGER image_no_update BEFORE UPDATE ON image
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER image_no_delete BEFORE DELETE ON image
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER image_once BEFORE INSERT ON image
WHEN NOT EXISTS (SELECT 1 FROM processing_job WHERE number = NEW.job_number AND status = 'RUNNING')
  OR EXISTS (SELECT 1 FROM image WHERE id = NEW.id)
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;
