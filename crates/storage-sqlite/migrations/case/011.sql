-- De onde veio cada linha recuperada de uma versão antiga, e o `-journal` que se leu (docs/04-ERD.md).

-- Onde estava a página antiga: na base, numa página que o `-wal` trocou, numa alteração anterior do `-wal`, numa que o telefone não confirmou, ou no
-- `-journal`. NULL se a linha estava nas páginas da base tal como ela se abre.
ALTER TABLE parsed_row ADD COLUMN version_place TEXT
  CHECK (version_place IS NULL
    OR (version_place IN ('BASE_REPLACED', 'WAL_OLD', 'WAL_UNCOMMITTED', 'JOURNAL') AND origin = 'RECOVERED'));
-- O byte desse ficheiro onde a página começa.
ALTER TABLE parsed_row ADD COLUMN version_offset INTEGER
  CHECK ((version_offset IS NULL) = (version_place IS NULL));

-- Se a análise procurou nessas versões antigas. As que já existem não procuraram.
ALTER TABLE processing_job ADD COLUMN versions_searched INTEGER NOT NULL DEFAULT 0
  CHECK (versions_searched IN (0, 1));

-- Uma tabela nova, porque o SQLite não muda um CHECK. `processing_job.journal` passa a dizer que veio um
-- `-journal` e que não se leu: já era assim nas análises que existem.
CREATE TABLE job_input_next (
  job_number INTEGER NOT NULL REFERENCES processing_job (number),
  role       TEXT NOT NULL CHECK (role IN ('DATABASE', 'WAL', 'JOURNAL')),
  object_id  TEXT NOT NULL REFERENCES evidence_object (id),
  PRIMARY KEY (job_number, role)
) STRICT, WITHOUT ROWID;

INSERT INTO job_input_next (job_number, role, object_id) SELECT job_number, role, object_id FROM job_input;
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
  OR EXISTS (SELECT 1 FROM job_input WHERE job_number = NEW.job_number AND role = NEW.role)
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;
