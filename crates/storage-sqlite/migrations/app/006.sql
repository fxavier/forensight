-- Licença (ADR-024). O identificador não é secreto: vai no pedido de licença, e escreve-se à mão.
-- Os 30 dias contam-se da primeira conta, que já cá está.

CREATE TABLE installation (
  only_one    INTEGER PRIMARY KEY CHECK (only_one = 1),
  id          TEXT NOT NULL,
  -- A hora mais tardia que a aplicação já viu, em milissegundos desde 1970. Nunca recua.
  latest_seen INTEGER NOT NULL DEFAULT 0,
  -- O ficheiro da licença, tal como veio: a assinatura confirma-se sempre que a base abre.
  licence     TEXT
) STRICT;

INSERT INTO installation (only_one, id) VALUES (1,
  hex(randomblob(2)) || '-' || hex(randomblob(2)) || '-' || hex(randomblob(2)) || '-' ||
  hex(randomblob(2)) || '-' || hex(randomblob(2)));

CREATE TRIGGER installation_time_only_advances BEFORE UPDATE OF latest_seen ON installation
WHEN NEW.latest_seen < OLD.latest_seen
BEGIN
  SELECT RAISE(ABORT, 'the latest time seen never goes back');
END;

CREATE TRIGGER installation_unchanged BEFORE UPDATE OF only_one, id ON installation
BEGIN
  SELECT RAISE(ABORT, 'the installation keeps its identifier');
END;

CREATE TRIGGER installation_stays BEFORE DELETE ON installation
BEGIN
  SELECT RAISE(ABORT, 'the installation keeps its identifier');
END;
