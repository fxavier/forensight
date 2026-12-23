-- Um caso, os seus membros e a custódia (docs/04-ERD.md). Uma migração publicada não muda.

CREATE TABLE case_info (
  id             TEXT PRIMARY KEY NOT NULL,
  case_number    TEXT NOT NULL,
  reference      TEXT NOT NULL,
  process_number TEXT,
  title          TEXT NOT NULL,
  classification TEXT NOT NULL,
  status         TEXT NOT NULL CHECK (status IN ('OPEN', 'CLOSED', 'ARCHIVED')),
  created_at     TEXT NOT NULL
) STRICT;

CREATE UNIQUE INDEX case_info_single ON case_info ((1));

-- Quem consta como membro. O acesso vem da cópia da chave, na app.db.
CREATE TABLE case_member (
  user_id  TEXT PRIMARY KEY NOT NULL,
  added_at TEXT NOT NULL
) STRICT;

CREATE TABLE custody_event (
  seq         INTEGER PRIMARY KEY NOT NULL,
  -- Lido do conteúdo, que o hash cobre: os dois nunca divergem.
  id          TEXT GENERATED ALWAYS AS (json_extract(payload_jcs, '$.id')) VIRTUAL NOT NULL,
  payload_jcs TEXT NOT NULL,
  prev_hash   TEXT NOT NULL,
  event_hash  TEXT NOT NULL
) STRICT;

CREATE UNIQUE INDEX custody_event_id ON custody_event (id);

CREATE TRIGGER custody_event_no_update BEFORE UPDATE ON custody_event
BEGIN
  SELECT RAISE(ABORT, 'custody_event is append-only');
END;

CREATE TRIGGER custody_event_no_delete BEFORE DELETE ON custody_event
BEGIN
  SELECT RAISE(ABORT, 'custody_event is append-only');
END;

CREATE TRIGGER custody_event_chain BEFORE INSERT ON custody_event
WHEN NEW.seq IS NOT (SELECT COALESCE(MAX(seq), 0) + 1 FROM custody_event)
  OR NEW.prev_hash IS NOT COALESCE(
    (SELECT event_hash FROM custody_event ORDER BY seq DESC LIMIT 1),
    'sha256:0000000000000000000000000000000000000000000000000000000000000000')
  -- `INSERT OR REPLACE` apagaria o evento repetido sem disparar o trigger de DELETE.
  OR EXISTS (SELECT 1 FROM custody_event WHERE id = json_extract(NEW.payload_jcs, '$.id'))
BEGIN
  SELECT RAISE(ABORT, 'custody_event chain is broken');
END;
