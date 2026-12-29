-- Listas de hashes conhecidos (docs/04-ERD.md). São de quem as trouxe para o caso, e não são evidência: dizem que um
-- hash está numa lista, e nunca o que o ficheiro é.
CREATE TABLE hash_list (
  number         INTEGER PRIMARY KEY,
  id             TEXT NOT NULL UNIQUE,
  name           TEXT NOT NULL,
  version        TEXT,
  origin         TEXT NOT NULL,
  -- Do ficheiro que se escolheu, tal como estava.
  sha256         TEXT NOT NULL,
  size_bytes     INTEGER NOT NULL,
  -- Hashes diferentes, e as linhas que não contam: repetidas, ou que não são um SHA-256.
  hash_count     INTEGER NOT NULL CHECK (hash_count > 0),
  repeated_count INTEGER NOT NULL,
  invalid_count  INTEGER NOT NULL,
  added_by       TEXT NOT NULL,
  added_by_name  TEXT NOT NULL,
  added_at       TEXT NOT NULL,
  -- Uma lista não se apaga: deixa de se usar. Quem o fez, e quando, está na custódia.
  used           INTEGER NOT NULL DEFAULT 1 CHECK (used IN (0, 1))
) STRICT;

CREATE UNIQUE INDEX hash_list_name ON hash_list (name, ifnull(version, ''));

-- A linha da lista escreve-se depois dos hashes dela, na mesma transação: a partir daí já não entra nenhum.
CREATE TABLE hash_list_entry (
  list_number INTEGER NOT NULL REFERENCES hash_list (number) DEFERRABLE INITIALLY DEFERRED,
  hash        BLOB NOT NULL CHECK (length(hash) = 32),
  PRIMARY KEY (list_number, hash)
) STRICT, WITHOUT ROWID;

CREATE TRIGGER hash_list_no_update BEFORE UPDATE OF number, id, name, version, origin, sha256, size_bytes, hash_count,
  repeated_count, invalid_count, added_by, added_by_name, added_at ON hash_list
BEGIN
  SELECT RAISE(ABORT, 'a hash list does not change');
END;

CREATE TRIGGER hash_list_no_delete BEFORE DELETE ON hash_list
BEGIN
  SELECT RAISE(ABORT, 'a hash list does not change');
END;

CREATE TRIGGER hash_list_once BEFORE INSERT ON hash_list
WHEN EXISTS (SELECT 1 FROM hash_list WHERE number = NEW.number OR id = NEW.id
             OR (name = NEW.name AND version IS NEW.version))
BEGIN
  SELECT RAISE(ABORT, 'a hash list does not change');
END;

CREATE TRIGGER hash_list_entry_once BEFORE INSERT ON hash_list_entry
WHEN EXISTS (SELECT 1 FROM hash_list WHERE number = NEW.list_number)
BEGIN
  SELECT RAISE(ABORT, 'a hash list does not change');
END;

CREATE TRIGGER hash_list_entry_no_update BEFORE UPDATE ON hash_list_entry
BEGIN
  SELECT RAISE(ABORT, 'a hash list does not change');
END;

CREATE TRIGGER hash_list_entry_no_delete BEFORE DELETE ON hash_list_entry
BEGIN
  SELECT RAISE(ABORT, 'a hash list does not change');
END;
