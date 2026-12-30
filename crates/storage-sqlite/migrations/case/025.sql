-- Um índice do que se pode procurar (docs/04-ERD.md, «Search index»). Não é evidência nem prova: tira-se todo de
-- `artifact` e de `parsed_row`, só serve para saber o que vale a pena ler, e pode apagar-se e fazer-se outra vez.

-- Até onde vai o índice de cada análise. Só serve uma que chegou ao fim.
CREATE TABLE search_index (
  job_number  INTEGER PRIMARY KEY REFERENCES processing_job (number),
  -- A maneira de escrever o texto antes de o indexar. Se o programa já usa outra, o índice não serve.
  rule        INTEGER NOT NULL,
  -- Os `id` que lhe pertencem, e o último que já lá está: de `artifact`, ou de `parsed_row` se são documentos.
  first_id    INTEGER NOT NULL,
  last_id     INTEGER NOT NULL,
  through     INTEGER NOT NULL,
  -- O fim dos últimos pedaços de texto do documento que ficou a meio, para uma palavra que continue no seguinte.
  tails       TEXT,
  CHECK (through >= first_id - 1 AND through <= last_id)
) STRICT;

-- De quem são os registos: cada combinação de endereços e nomes, uma vez por análise.
CREATE TABLE search_party (
  id         INTEGER PRIMARY KEY,
  job_number INTEGER NOT NULL REFERENCES processing_job (number),
  kind       TEXT NOT NULL,
  lost       INTEGER NOT NULL CHECK (lost IN (0, 1)),
  outgoing   INTEGER NOT NULL CHECK (outgoing IN (0, 1)),
  number     TEXT,
  chat       TEXT,
  recipients TEXT,
  name       TEXT,
  chat_name  TEXT
) STRICT;

-- Com tudo o que se compara: numa base estragada, o mesmo número pode ter milhares de nomes, e cada registo lia-os todos.
CREATE INDEX search_party_number ON search_party (job_number, number, chat, name, recipients, chat_name);

CREATE TABLE search_record (
  party_id    INTEGER NOT NULL REFERENCES search_party (id),
  artifact_id INTEGER NOT NULL REFERENCES artifact (id),
  time_ms     INTEGER,
  -- Falta-lhe texto, ou pode faltar: conta-se mesmo que não se encontre nele a palavra.
  incomplete  INTEGER NOT NULL CHECK (incomplete IN (0, 1)),
  PRIMARY KEY (party_id, artifact_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX search_record_incomplete ON search_record (artifact_id) WHERE incomplete = 1;

-- O texto não fica cá outra vez, só onde está cada três letras. O `rowid` é o `id` em `artifact` ou em `parsed_row`.
CREATE VIRTUAL TABLE search_artifact USING fts5(
  text, content = '', columnsize = 0, detail = full, tokenize = 'trigram case_sensitive 1'
);
CREATE VIRTUAL TABLE search_document USING fts5(
  text, content = '', columnsize = 0, detail = full, tokenize = 'trigram case_sensitive 1'
);
