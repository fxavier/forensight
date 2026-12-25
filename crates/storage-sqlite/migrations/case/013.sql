-- Conversas (docs/04-ERD.md).

-- Igual em tudo o que o telefone mostrava junto: o endereço da conversa ou da pessoa (`=`), o número que o
-- Android lhe dá (`#`), uma conversa de que não se sabe o endereço (`~`), ou a pessoa de uma mensagem que não se
-- sabe em que conversa estava (`?`). NULL se não há nada disso, e em todas as das análises já feitas: `artifact_note`
-- tem `CONVERSATIONS` nas que o sabem.
ALTER TABLE artifact ADD COLUMN conversation TEXT;

-- A lista de conversas lê-se só daqui: ir buscar o número de cada mensagem à tabela demorava segundos. As pessoas de um grupo não são mensagens dele.
CREATE INDEX artifact_conversation ON artifact (job_number, conversation, lost, time_ms DESC, id DESC, kind,
  number, number_recovered, chat, chat_name, name)
WHERE kind <> 'MEMBER';
