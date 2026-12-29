-- O catálogo dos ficheiros (docs/04-ERD.md): o que falta para percorrer centenas de milhares.

-- Os ficheiros selados de cada importação, com o caminho para se procurar nele. O tamanho diz quais os vazios, que
-- mesmo num backup cifrado se podem comparar.
CREATE INDEX evidence_object_sealed ON evidence_object (session_id, source_path, size_bytes) WHERE state = 'SEALED';

-- As cópias idênticas ficam juntas: o mesmo SHA-256 e o mesmo tamanho. Só quem está selado tem um hash de confiança, e
-- era só desses que se procurava.
DROP INDEX evidence_object_hash;
CREATE INDEX evidence_object_hash ON evidence_object (hash_value, size_bytes, session_id) WHERE state = 'SEALED';

-- Um ficheiro que já se tinha identificado voltou a sê-lo: vale a última vez. Assim só esses se procuram.
ALTER TABLE file_identity ADD COLUMN again INTEGER NOT NULL DEFAULT 0 CHECK (again IN (0, 1));
DROP TRIGGER file_identity_no_update;
UPDATE file_identity SET again = 1
WHERE format IS NOT NULL
  AND EXISTS (SELECT 1 FROM file_identity AS old
              WHERE old.object_id = file_identity.object_id AND old.state <> 'UNREADABLE' AND old.id < file_identity.id);
CREATE TRIGGER file_identity_no_update BEFORE UPDATE ON file_identity
BEGIN
  SELECT RAISE(ABORT, 'a finished analysis does not change');
END;
CREATE INDEX file_identity_again ON file_identity (object_id) WHERE again = 1;
