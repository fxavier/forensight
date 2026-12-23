-- Chave de recuperação (ADR-015). A privada nunca aqui está.

CREATE TABLE recovery_recipient (
  id         TEXT PRIMARY KEY NOT NULL,
  public_key TEXT NOT NULL,
  created_by TEXT NOT NULL REFERENCES user (id),
  created_at TEXT NOT NULL,
  tested_at  TEXT
) STRICT;

-- Só há uma. Substituir uma chave testada exige cifrar de novo a chave de cada caso.
CREATE UNIQUE INDEX recovery_recipient_single ON recovery_recipient ((1));

CREATE TRIGGER recovery_recipient_tested_is_final BEFORE UPDATE ON recovery_recipient
WHEN OLD.tested_at IS NOT NULL
BEGIN
  SELECT RAISE(ABORT, 'a tested recovery key cannot be changed');
END;

CREATE TRIGGER recovery_recipient_tested_stays BEFORE DELETE ON recovery_recipient
WHEN OLD.tested_at IS NOT NULL
BEGIN
  SELECT RAISE(ABORT, 'a tested recovery key cannot be replaced');
END;
