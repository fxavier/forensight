-- Anular uma importação feita por engano (docs/04-ERD.md). Uma migração publicada não muda.
-- É uma marca que se pode tirar, e não um estado; o que aconteceu fica na custódia.

ALTER TABLE ingest_session ADD COLUMN voided_by TEXT;
ALTER TABLE ingest_session ADD COLUMN voided_by_name TEXT;
ALTER TABLE ingest_session ADD COLUMN void_reason TEXT;
ALTER TABLE ingest_session ADD COLUMN voided_at TEXT
  CHECK ((voided_at IS NULL) = (voided_by IS NULL)
     AND (voided_at IS NULL) = (voided_by_name IS NULL)
     AND (voided_at IS NULL) = (void_reason IS NULL));
