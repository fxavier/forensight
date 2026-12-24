-- Ficheiros que só fazem sentido juntos: uma base SQLite e os seus `-wal`, `-shm` e `-journal`.
-- Uma migração publicada não muda.

ALTER TABLE evidence_object ADD COLUMN object_group_id TEXT;
CREATE INDEX evidence_object_group ON evidence_object (object_group_id);
