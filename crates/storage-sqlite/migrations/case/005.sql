-- Checkpoints da custódia (docs/04-ERD.md). Uma migração publicada não muda.

-- O que o broker assinou. Não muda o caso, por isso não tem um evento próprio: a assinatura é a prova.
CREATE TABLE checkpoint (
  id          TEXT PRIMARY KEY NOT NULL,
  custody_seq INTEGER NOT NULL UNIQUE REFERENCES custody_event (seq),
  event_hash  TEXT NOT NULL,
  public_key  TEXT NOT NULL,
  signature   TEXT NOT NULL,
  created_at  TEXT NOT NULL
) STRICT;

-- Alguém declarou que guardou o checkpoint fora da máquina. O sistema não o consegue confirmar.
CREATE TABLE checkpoint_anchor (
  checkpoint_id    TEXT PRIMARY KEY NOT NULL REFERENCES checkpoint (id),
  location         TEXT NOT NULL,
  anchored_by      TEXT NOT NULL,
  anchored_by_name TEXT NOT NULL,
  anchored_at      TEXT NOT NULL
) STRICT;

CREATE TRIGGER checkpoint_no_update BEFORE UPDATE ON checkpoint
BEGIN
  SELECT RAISE(ABORT, 'checkpoint is append-only');
END;

CREATE TRIGGER checkpoint_no_delete BEFORE DELETE ON checkpoint
BEGIN
  SELECT RAISE(ABORT, 'checkpoint is append-only');
END;

-- `INSERT OR REPLACE` apagaria a linha sem disparar o trigger de DELETE.
CREATE TRIGGER checkpoint_no_replace BEFORE INSERT ON checkpoint
WHEN EXISTS (SELECT 1 FROM checkpoint WHERE id = NEW.id OR custody_seq = NEW.custody_seq)
  -- Só de um evento que existe, com o hash que ele tem.
  OR NOT EXISTS (SELECT 1 FROM custody_event
                 WHERE seq = NEW.custody_seq AND event_hash = NEW.event_hash)
BEGIN
  SELECT RAISE(ABORT, 'checkpoint is append-only');
END;

CREATE TRIGGER checkpoint_anchor_no_update BEFORE UPDATE ON checkpoint_anchor
BEGIN
  SELECT RAISE(ABORT, 'checkpoint_anchor is append-only');
END;

CREATE TRIGGER checkpoint_anchor_no_delete BEFORE DELETE ON checkpoint_anchor
BEGIN
  SELECT RAISE(ABORT, 'checkpoint_anchor is append-only');
END;

CREATE TRIGGER checkpoint_anchor_no_replace BEFORE INSERT ON checkpoint_anchor
WHEN EXISTS (SELECT 1 FROM checkpoint_anchor WHERE checkpoint_id = NEW.checkpoint_id)
BEGIN
  SELECT RAISE(ABORT, 'checkpoint_anchor is append-only');
END;
