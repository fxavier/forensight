# Prompts para a DF-017 e a DF-018

Um prompt por história, para colar numa sessão nova do Claude Code na raiz do repositório. A ordem é a de `docs/12-NATIVE-ANALYSIS.md`, secção 7. Os critérios de aceitação não se repetem aqui: a fonte é `backlog/README.md`.

O ADR-027 está aceite desde 2026-12-28.

## Regras comuns

Valem para todos os prompts, além do `.claude/CLAUDE.md`.

1. **Plano primeiro.** Lê o que o prompt indica e apresenta: ficheiros afetados, migração, contratos, riscos, testes e o que fica fora. Espera pela aprovação antes de escrever código.
2. **Âmbito.** Só a história pedida. O que descobrires a mais vai para uma lista no fim, não para o código.
3. **IPED.** Não abras o código-fonte dele nem de forks, e não copies assinaturas, expressões ou dados de teste. Usa especificações públicas e cita-as num comentário ao lado de cada assinatura.
4. **Bytes hostis só no WebAssembly.** Nem o broker nem a aplicação interpretam conteúdo. Nos parsers não há `unwrap`, `expect`, `panic` nem índices sem verificação, e cada ficheiro tem o seu orçamento.
5. **Nada em silêncio.** O que não se leu, foi cortado ou não se percebeu conta-se e chega ao ecrã.
6. **Migrações** só para a frente, com o número livre seguinte. Tabelas de resultados com os mesmos triggers das de `012.sql`: nada muda depois de o trabalho acabar.
7. **Comandos novos:** segue todas as ocorrências de `ReadImages` e `read_images` (comando, permissões, dispatcher, Tauri, tipos gerados, teste da tabela de permissões) e atualiza a tabela de `docs/07-SECURITY.md`, secção 3. `ADMIN` nunca vê conteúdo.
8. **Dependências:** justifica cada uma no plano (licença, manutenção, `unsafe`, tamanho do `.wasm`). O `cargo deny` tem de passar sem exceções novas.
9. **Ecrã:** segue `docs/11-UI.md`, com as peças de `ui.tsx` e as variáveis de `styles.css`, e atualiza a tabela da secção 5 dele. Usa `Records` e `Inspector` em vez de fazer outra grelha. O que ainda não existe não tem botão. Texto em português de Moçambique, em `messages.ts`. Nomes no código em inglês.
10. **Ficheiros de teste** sintéticos, feitos pelo teste ou por um script. Nunca dados reais.
11. **Fim:** todos os comandos da secção *Commands* do `CLAUDE.md` passam; `docs/04`, `05`, `06`, `07` e `08` atualizados no que mudou; no plano de testes, cada caso diz o que se testou e o que falta. Mostra o que mediste e não digas que algo funciona com dados reais se só usaste sintéticos.
12. **Git:** um ramo por história, a partir de `master`. Não faças push nem abras PR sem pedido.

---

## Prompt 1: DF-017.1, identificar pelo conteúdo

```text
Implementa a DF-017.1 (FR-037, FR-038; testes FILE-001 e FILE-002).

Lê primeiro: "Regras comuns" em backlog/PROMPTS-DF-017.md, a DF-017.1 em backlog/README.md,
docs/12-NATIVE-ANALYSIS.md (secção 4), o ADR-027, e docs/06-INTEGRATION-CONTRACTS.md (secção 9).

O modelo a seguir é o do EXIF, que já lê milhares de ficheiros num trabalho. Percorre-o de ponta a ponta:
- crates/parsers/exif/src/{main,lib}.rs
- crates/wasm-host/build.rs (PARSERS) e lib.rs (constantes, Limits)
- crates/protocol/src/parse.rs (Parser)
- apps/runtime/src/parse.rs (module, limits, place) e ingest.rs (os ramos de Parser::Exif: validação do pedido,
  e a fonte ilegível que chega vazia ao parser em vez de parar o trabalho)
- crates/app-services/src/session/{images,analyses}.rs
- crates/storage-sqlite/src/case_db/{images,analyses}.rs e migrations/case/012.sql

Constrói:
1. crates/parsers/signature. Uma linha por ficheiro: número, formato, sinal de cifra, prova, entropia da amostra, estado.
   Lê no máximo os primeiros 64 KiB e os últimos 128 KiB. O formato de saída é o de parser-sqlite::wire.
   - ZIP: pelo diretório central distingue APK, DOCX, XLSX, PPTX e ODF, e vê o bit 0 da cifra. Se ele não couber no
     que se leu, é ZIP, sem adivinhar mais.
   - OLE: procura "EncryptedPackage" (Office cifrado). PDF: /Encrypt no trailer ou na xref.
   - Entropia só decide POSSIBLE quando o formato é desconhecido.
2. Regras puras em crates/domain/processing/src/files.rs: categoria, MIME e comparação com o nome.
   O parser nunca recebe o nome. Um DOCX chamado .zip não é MISMATCH.
3. Migração: papel FILE em job_input, com várias posições, e a tabela dos resultados. Procura os sítios que filtram por
   'DATABASE' e 'IMAGE'.
4. Comando identify_files, por importação, para EXAMINER e LAB_MANAGER. Os lotes seguem-se sozinhos, como em Follow
   (analyses.rs), sem prender outras pessoas; cancelar pára todos. Custódia como em images_detail.
5. No ecrã da evidência: botão, progresso, e totais por categoria, extensão que não condiz e cifra.

Cuidados:
- Limits::for_input soma o tamanho das fontes: aqui só se lê uma parte. Cria limites próprios, por número de ficheiros.
- O progresso conta ficheiros, como já faz read_images em ingest.rs, e não bytes que nunca se vão ler.
- Um ficheiro de um backup cifrado de iPhone lê-se decifrado se o backup já foi aberto; se não, conta-se à parte.
- session/media.rs tem o seu próprio format(), que decide o que a janela toca. Não o alteres nesta história.

Testes: cada formato com o nome certo, errado e sem extensão; truncado em cada posição do cabeçalho; vazio;
aleatório; JPEG e MP4 nunca POSSIBLE; fuzzing com FUZZ_SIGNATURE, como FUZZ_EXIF; processos reais em
crates/test-support/broker/tests/import. Compara com o programa `file` sobre o mesmo corpus.

Mede com 100 000 ficheiros (teste ignored, como measure_many_images) e escreve o resultado em docs/12, secção 4.
Com esse número, recomenda se deve correr sozinha depois de uma extração. Não o faças: a decisão é do Xavier.
```

## Prompt 2: DF-017.2, catálogo, cópias e escolha do leitor

```text
Implementa a DF-017.2 (FR-039; testes FILE-003 e FILE-004). Precisa da DF-017.1.

Lê primeiro: "Regras comuns" em backlog/PROMPTS-DF-017.md, a DF-017.2 em backlog/README.md, docs/12 (secção 4),
o ADR-006 (sem deduplicação entre casos) e o ADR-010.

Constrói:
1. Comando list_files, com páginas e filtros (importação, categoria, parte do nome, MISMATCH, cifra, com cópias).
   O nome é o original, se se conhece (ORIGINAL em case_db/backups.rs). Diz quantos faltam identificar.
2. Cópias: mesmo hash_value e size_bytes no mesmo caso, sem as importações anuladas. Usa evidence_object_hash.
   Cada cópia mantém a linha e a origem. Para os ficheiros de um backup com keys, a resposta diz que não se comparam.
3. Escolha do leitor pelo conteúdo:
   - parser(name) em session/analyses.rs passa a receber também o formato identificado. Sem ele, decide o nome.
   - image_source em case_db/images.rs inclui as imagens que só o conteúdo revelou, e deixa de fora as que ele nega.
   - is_copy (crypt14, crypt15), content:// e o Manifest.db ficam como estão.
   - O evento ANALYSIS_STARTED ganha chosenBy: CONTENT ou NAME.
4. No ecrã, parte da bancada da Evidência (evidence.tsx), que já lista os ficheiros de uma importação: junta-lhe "todas as
   importações", os filtros, as etiquetas de formato e cifra, e as cópias no painel da direita. Não faças uma segunda lista
   de ficheiros noutro ecrã.

Cuidados:
- Repetir a identificação dá mais de uma linha por ficheiro: vale a última completa.
- Com 500 000 ficheiros, a primeira página em menos de 1 s. Mostra o EXPLAIN QUERY PLAN de cada filtro.
- Uma análise já feita não muda por se passar a conhecer o conteúdo.

Testes: base com nome .jpg; JPEG sem extensão em read_images; cópias em duas importações, com uma anulada; outro caso com
o mesmo ficheiro não aparece; REVIEWER vê e não analisa; ADMIN é recusado.
```

## Prompt 3: DF-017.3, marcar ficheiros e levá-los ao relatório

```text
Implementa a DF-017.3 (FR-040; teste BOOK-003). Precisa da DF-017.2.

Lê primeiro: "Regras comuns" em backlog/PROMPTS-DF-017.md, a DF-017.3 em backlog/README.md, docs/06 (secção 11),
session/{bookmarks,records,exports,packages}.rs, case_db/bookmarks.rs, migrations/case/016.sql,
crates/package-format/src/report.rs, crates/report-pdf e apps/verify.

Constrói:
1. Uma tabela de marcas de ficheiros, com as regras de bookmark: só cresce, vale a última, fora da custódia.
   Não alteres a tabela bookmark: ela aponta para artifact.
2. O comando: decide no plano entre alargar bookmark ou criar outro, e justifica. Só em casos abertos.
3. No relatório, uma lista de ficheiros marcados separada de records. reportVersion passa à versão seguinte.
   O verificador aceita a 1.1 e a nova, e recusa um campo novo num relatório que diz ser 1.1.
4. No PDF, uma secção própria. Nomes hostis seguem as regras de PDF-002. O conteúdo do ficheiro nunca aparece.
5. preview_export conta estas marcas e deteta mudanças nelas até ao fim da escrita, como faz com marks.

Cuidados:
- Um ficheiro de uma importação que ficou de fora não pode aparecer por nome, hash ou contagem.
- O mesmo relatório dá sempre os mesmos bytes (REPORT-002).
- Regenera os contratos e atualiza os exemplos.

Testes: ida e volta até ao forensight-verify com as duas versões e as variantes adulteradas; marca alterada depois da
pré-visualização; importação anulada; ficheiro não identificado marcado (formato null, e não inventado).
```

## Prompt 4: DF-017.4, texto de documentos e lista de arquivos

```text
Implementa a DF-017.4 (FR-041; testes DOC-001 e DOC-002). Precisa da DF-017.1.

Lê primeiro: "Regras comuns" em backlog/PROMPTS-DF-017.md, a DF-017.4 em backlog/README.md, docs/12 (secções 4 e 5),
o ADR-011 e docs/06 (secção 9).

Faz duas entregas, cada uma no seu ramo: primeiro ZIP, Office e texto simples; depois PDF.

Constrói:
1. crates/parsers/documents. Tabelas de saída: documentos, pedaços de texto (com página, folha ou diapositivo), metadados
   e entradas de arquivos.
2. ZIP com miniz_oxide, que já está no Cargo.lock. XML do Office: vê se o leitor de parsers/structured-text serve;
   não acrescentes outro sem o justificar.
3. PDF: avalia o lopdf compilado para wasm32-unknown-unknown (tamanho do módulo, memória com um PDF de 100 MiB, tabelas
   ToUnicode, acentos portugueses). Compara com escrever só a extração. Apresenta os números antes de escolher.
   O lopdf abre sozinho os PDF com palavra-passe vazia: se isso acontecer, o resultado tem de o dizer.
4. Limites próprios em wasm-host, com a memória que mediste, e um orçamento por ficheiro que acaba primeiro, com aviso.
5. Tabelas na case.db, comando read_documents por importação e em lotes, e o texto com a origem no pormenor do ficheiro.
   O texto mostra-se como texto, nunca como HTML.

Cuidados:
- Bombas: conta os bytes descomprimidos, e não acredites no tamanho que o arquivo declara. Entradas sobrepostas.
- Um nome de entrada é só texto a mostrar: nunca um caminho, com caracteres invisíveis à vista.
- XML sem entidades externas nem expansão. Referências circulares no PDF.
- Um arquivo dentro de outro lista-se e não se abre.
- O texto extraído é conteúdo: nunca em logs, e entra na procura de texto em claro de DB-001.

Testes: corpus feito por programas diferentes (LibreOffice, Word se houver, um gerador de PDF), comparado com uma
ferramenta independente; hostis de DOC-002; fuzzing com FUZZ_DOCUMENTS; um teste que falha se a comparação deixar de comparar.
Mede quanto cresce a case.db com 1 000 documentos.
```

## Prompt 5: DF-017.5, ficheiros na pesquisa e na timeline

```text
Implementa a DF-017.5 (FR-042; testes SEARCH-002 e TL-002). Precisa da DF-017.3 e da DF-017.4.

Lê primeiro: "Regras comuns" em backlog/PROMPTS-DF-017.md, a DF-017.5 em backlog/README.md, o ADR-018,
crates/app-services/src/session/search.rs inteiro, SearchInput, SearchView e FoundView em command.rs, e
apps/desktop/src/{search,records,inspector}.tsx.

Constrói:
1. FoundView passa a dizer o que é: registo, imagem, ficheiro ou documento, como união com etiqueta e sem campos opcionais que
   só servem a um tipo. O que se marca depende do tipo.
2. O texto procura-se com plain(), words() e has_all(), que já existem: as mesmas regras em todo o lado.
   De um documento mostra-se um excerto e a página, a folha ou o diapositivo.
3. Timeline: imagens com taken_ms ou gps_ms, e ficheiros com modifiedAtMs ou modified_ms do backup, com o tipo de data
   sempre à vista. Os ficheiros só entram se se pedir.
4. SearchView diz o que faltou: documentos por ler, cortados, cifrados e sem texto, e imagens com data e sem fuso.
   Estas podem ver-se numa lista própria, com a hora em bruto.

Cuidados:
- Nunca convertas a hora de uma imagem sem fuso com o fuso do telefone nem com o deste computador.
- Se taken_ms e gps_ms diferem, mostra os dois. Não escolhas em silêncio.
- Procurar por pessoa não se aplica a ficheiros: o ecrã di-lo, e não dá zero resultados sem explicação.
- A paginação ordena por data e por identificador: dois tipos podem ter o mesmo identificador.
- Os testes de SEARCH-001 e TL-001 continuam a passar sem se alterar o que esperam.
```

## Prompt 6: DF-017.6, pesquisa com 5 milhões de registos

```text
Trata a DF-017.6 (teste SEARCH-003). Começa por medir: pode não ser preciso código.

Lê primeiro: "Regras comuns" em backlog/PROMPTS-DF-017.md, a DF-017.6 em backlog/README.md, docs/04-ERD.md (Indexes),
docs/01-PRD.md (secção 8), crates/app-services/src/session/search.rs e https://sqlite.org/fts5.html (trigram).

Fase 1, medir. Um teste ignored que cria uma case.db cifrada com 5 milhões de mensagens sintéticas, com textos de tamanho
realista, acentos e emojis. Mede p50 e p95 a frio e a quente: timeline vazia, uma palavra rara, uma comum, uma pessoa e
duas letras. Regista máquina, sistema, versão e tamanho da base. PÁRA e mostra os números.

Fase 2, só se o p95 passar de 1 s e eu aprovar. Vê primeiro o que se ganha sem índice (ler menos colunas, parar mais
cedo). Se não chegar, um índice FTS5 trigram dentro da case.db:
- sobre o texto já passado por plain(), para que o índice e a leitura total usem a mesma regra;
- feito depois da análise, em lotes que se podem interromper, e nunca dentro da transação que grava a análise;
- só dá candidatos: has_all() confirma cada um;
- palavras com menos de 3 caracteres, e registos ainda sem índice, seguem pela leitura total.

Confirma que o SQLCipher compilado traz o FTS5. Mede também o tamanho e o tempo de construção.

Teste principal: para milhares de pesquisas geradas, o resultado com índice é igual ao da leitura total, também com o
índice a meio. DB-001 inclui as tabelas do índice. Atualiza docs/04-ERD.md, seja qual for o resultado.
```

## Prompt 7: DF-000.3, spike 003 de OCR

```text
Prepara o spike 003 (DF-000.3). Não escrevas código do produto.

Lê primeiro: "Regras comuns" em backlog/PROMPTS-DF-017.md, a DF-000.3 em backlog/README.md, docs/12 (secção 5), o ADR-011,
o ADR-025, e como o spike 001 foi organizado (CRITERIOS.md, RESULTADOS.md).

Passo 1: propõe spikes/003-ocr/CRITERIOS.md com limites numéricos para: erro por carácter em português com acentos
(capturas de ecrã, recibos fotografados, documentos), texto inventado em imagens sem texto, segundos e memória por imagem
dentro do Wasmtime, tamanho do modelo e determinismo. Inclui um controlo negativo. PÁRA: eu aprovo e congelo, com o
SHA-256 no ADR.

Passo 2, depois de aprovado: mede dentro do Wasmtime, sem WASI:
  a) ocrs e rten com o modelo por omissão (em princípio sem letras acentuadas: confirma);
  b) rten com o modelo latin do PP-OCRv5, convertido.
O Tesseract, nativo, mede-se só como referência. Imagens sintéticas ou com consentimento; nenhum recibo real.

Passo 3: RESULTADOS.md com os números, os desvios e as licenças do motor, do modelo e dos dados de treino, lidas na origem.
Se nada passar, a conclusão é essa. Escreve a proposta de ADR (Proposed) e só depois um plano para a DF-017.7.
```

## Prompt 8: DF-018.1, ligações entre pessoas

```text
Implementa a DF-018.1 (FR-044; teste LINK-001).

Lê primeiro: "Regras comuns" em backlog/PROMPTS-DF-017.md, a DF-018.1 em backlog/README.md, ARTIFACT em docs/04-ERD.md
(conversation, chat, recipients), list_conversations em docs/06, person_key em crates/domain/processing e a escolha da
análise mais completa em session/search.rs (places).

Constrói:
1. Regras puras em domain/processing: de registos vivos para ligações (de, para, aplicação, mensagens, chamadas, primeira,
   última). O dono do telefone é um nó por importação: duas importações podem ser dois telefones.
2. Comando list_links, com filtros por importação, aplicação e período, e os registos de cada ligação em páginas.
3. Um ecrã novo do caso, já que docs/11-UI.md diz que o mapa de ligações falta por não haver contagens. Primeiro a tabela, que serve o teclado e o leitor de ecrã; depois um desenho em SVG das ligações mais fortes, que diz
   quantas ficaram de fora. Sem biblioteca de grafos, a não ser que justifiques.
4. Frequência por dia e por hora, em UTC, com o aviso do desvio.

Cuidados:
- Uma base analisada duas vezes conta uma vez.
- Um grupo é um nó. Não ligues os membros entre si.
- Endereços @lid, conversas uncertain e números que faltam contam-se como "sem pessoa conhecida".
- Nenhum adjetivo no ecrã ("suspeito", "próximo"): só números.
```

## Prompt 9: DF-018.2, imagens parecidas

```text
Implementa a DF-018.2 (FR-045; teste SIM-001). Precisa da DF-017.2.

Lê primeiro: "Regras comuns" em backlog/PROMPTS-DF-017.md, a DF-018.2 em backlog/README.md, o ADR-025,
crates/parsers/image e apps/runtime/src/preview.rs.

No plano, mede e decide onde se calcula: no módulo que já converte a imagem, com uma saída de 8 bytes, para não
passar os pontos de cor pelo broker. Começa por um hash percetual simples (dHash de 64 bits); só passa a outro se os
erros medidos o exigirem. Guarda o algoritmo, a versão e o hash do módulo com cada valor.

Constrói: o cálculo em lotes, que se pode parar; o comando que dá as imagens mais próximas de uma; e no ecrã, a partir da
galeria (gallery.tsx), as cópias seguras do ADR-025, com a distância e a origem.

Cuidados: uma imagem lisa parece-se com todas as lisas, e tem de se assinalar; o limite de distância vem da medição; HEIC e
as que falharam contam-se; "parecida" nunca passa a "a mesma", que é o SHA-256 quem o diz.
```

## Prompt 10: DF-018.3, hashes conhecidos

```text
Implementa a DF-018.3 (FR-046; teste HASH-001). Precisa da DF-017.2.

Só SHA-256 (ADR-027). Não acrescentes MD5 nem SHA-1: uma lista com esses hashes é recusada, com a razão no ecrã.

Lê primeiro: "Regras comuns" em backlog/PROMPTS-DF-017.md, a DF-018.3 em backlog/README.md, install_licence (diálogo nativo) e
hash_value em case_db/imports.rs.

Constrói: importar um ficheiro de texto com um SHA-256 por linha para um caso, com nome e origem; lê-lo em fluxo, com
limites de tamanho e de linhas; guardar na case.db; evento de custódia com o SHA-256 da lista e as contagens; filtro no
catálogo; e no relatório, o nome da lista ao lado de cada ficheiro marcado que lá esteja.

Cuidados: a lista vem de fora e é hostil, mas é só hexadecimal: valida cada linha e não guardes o que não for. Uma lista
não se apaga, deixa de se usar. O ecrã diz "está na lista X", nunca o que o ficheiro é.
```
