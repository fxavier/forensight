-- O resumo de cada imagem, para as comparar (docs/04-ERD.md). Tirado de `parsed_row`: pode sempre refazer-se a partir
-- dela. O parser, a sua versão e o hash do módulo são os do trabalho.
CREATE TABLE image_likeness (
  id         INTEGER PRIMARY KEY,
  job_number INTEGER NOT NULL REFERENCES processing_job (number),
  object_id  TEXT NOT NULL REFERENCES evidence_object (id),
  -- O lugar em `job_input`. A tabela do parser conta-o a partir de 1.
  position   INTEGER NOT NULL CHECK (position >= 0),
  -- `FLAT`: quase toda da mesma cor, e parecia-se com todas as que também o são. `FAILED`: o parser parou nela.
  -- `UNREADABLE`: não se conseguiu ler do cofre, e volta a pedir-se. Só `READ` se compara.
  state      TEXT NOT NULL
             CHECK (state IN ('READ', 'FLAT', 'UNSUPPORTED', 'DAMAGED', 'TOO_LARGE', 'FAILED', 'UNREADABLE')),
  -- Só se comparam resumos do mesmo.
  algorithm  TEXT NOT NULL,
  -- Os 64 bits do resumo, num inteiro com sinal.
  hash       INTEGER,
  CHECK ((hash IS NULL) = (state <> 'READ'))
) STRICT;

-- Comparar lê só daqui: percorrem-se todos os resumos do caso.
CREATE INDEX image_likeness_job ON image_likeness (job_number, algorithm, state, hash);
-- Para saber as que faltam. Uma imagem que se leu não volta a ler-se.
CREATE UNIQUE INDEX image_likeness_object ON image_likeness (object_id, algorithm) WHERE state <> 'UNREADABLE';
CREATE INDEX image_likeness_unreadable ON image_likeness (object_id, algorithm) WHERE state = 'UNREADABLE';

CREATE TRIGGER image_likeness_no_update BEFORE UPDATE ON image_likeness
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER image_likeness_no_delete BEFORE DELETE ON image_likeness
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

-- `INSERT OR REPLACE` apagaria a linha sem disparar o trigger de DELETE.
CREATE TRIGGER image_likeness_once BEFORE INSERT ON image_likeness
WHEN NOT EXISTS (SELECT 1 FROM processing_job WHERE number = NEW.job_number AND status = 'RUNNING')
  OR EXISTS (SELECT 1 FROM image_likeness WHERE id = NEW.id)
  OR (NEW.state <> 'UNREADABLE'
      AND EXISTS (SELECT 1 FROM image_likeness
                  WHERE object_id = NEW.object_id AND algorithm = NEW.algorithm AND state <> 'UNREADABLE'))
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;
