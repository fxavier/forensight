-- O que uma pesquisa em milhões de registos não precisa de voltar a ler (docs/04-ERD.md, «Indexes»).

-- As poucas linhas cortadas. Sem isto, para dizer que falta texto a um registo lia-se a linha de cada um.
CREATE INDEX parsed_row_truncated ON parsed_row (id) WHERE truncated = 1;

-- Quantos registos uma análise acabada tem de cada tipo. Já não mudam: não é preciso voltar a contá-los. Numa que não
-- acabou não há nada aqui, e contam-se.
CREATE TABLE artifact_total (
  job_number INTEGER NOT NULL REFERENCES processing_job (number),
  kind       TEXT NOT NULL,
  lost       INTEGER NOT NULL CHECK (lost IN (0, 1)),
  count      INTEGER NOT NULL CHECK (count > 0),
  PRIMARY KEY (job_number, kind, lost)
) STRICT, WITHOUT ROWID;

INSERT INTO artifact_total (job_number, kind, lost, count)
SELECT a.job_number, a.kind, a.lost, COUNT(*)
FROM artifact AS a JOIN processing_job AS j ON j.number = a.job_number AND j.status <> 'RUNNING'
GROUP BY a.job_number, a.kind, a.lost;

CREATE TRIGGER artifact_total_no_update BEFORE UPDATE ON artifact_total
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER artifact_total_no_delete BEFORE DELETE ON artifact_total
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;

CREATE TRIGGER artifact_total_once BEFORE INSERT ON artifact_total
WHEN NOT EXISTS (SELECT 1 FROM processing_job WHERE number = NEW.job_number AND status = 'RUNNING')
  OR EXISTS (SELECT 1 FROM artifact_total
             WHERE job_number = NEW.job_number AND kind = NEW.kind AND lost = NEW.lost)
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;
