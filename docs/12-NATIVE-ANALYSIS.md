# Análise de ficheiros com o IPED como referência

**Data:** 2026-12-28
**Estado:** aprovado por Xavier em 2026-12-28 (ADR-027). A DF-017.1, a DF-017.2, a DF-017.3, a DF-017.4 e a DF-018.3 estão implementadas; o resto da DF-017 está por implementar
**Origem:** documento «Descrição detalhada», de 2026-12-28, que propõe um «Forensight Native Analysis Engine»

Este documento corrige essa proposta à luz do código e dos ADRs que já existem. Os critérios de aceitação estão em `backlog/README.md` (DF-017 e DF-018) e os prompts em `backlog/PROMPTS-DF-017.md`.

## 1. Conclusão

A direção está certa: não integrar o IPED, manter tudo em Rust e usá-lo só como referência. **O motor proposto não se deve criar, porque já existe com outro nome:** parsers em WebAssembly (`crates/parsers`), execução com limites (`crates/wasm-host`), regras puras (`crates/domain/processing`) e trabalhos com custódia (`crates/app-services`). Uma camada `crates/analysis/*` duplicava-o.

O que falta é outra coisa: **o produto lê bases de dados e imagens, mas não conhece os outros ficheiros.** Escolhe o leitor pelo nome, não abre documentos nem arquivos, e só leva ao relatório mensagens, chamadas e contactos. É isso que a DF-017 resolve.

## 2. Correções à proposta

| Na proposta | Problema | Decisão |
|---|---|---|
| Substituir o ADR-026 | O ADR-026 é a extração de iPhone por backup, e está aceite | ADR-027 |
| Rever a decisão de integrar o IPED como `AnalysisProvider` | Essa decisão não está em nenhum ADR deste repositório | Nada a substituir |
| Criar `docs/08-NATIVE-ANALYSIS-ENGINE.md` | O 08 é o plano de testes | Este documento, 12 |
| ADR no estado *Accepted* | Só o Xavier aceita um ADR (`docs/agents/domain.md`) | Proposto, e aceite por ele em 2026-12-28 |
| Oito crates em `analysis/` e três em `analysis-support/` | Duplica `parsers`, `domain/processing` e `app-services` | Um parser novo por família de formatos; as regras ficam em `domain/processing` |
| Resultados derivados no cofre | O contrato diz o contrário (`06`, secção 9): duplicava o disco, e podem refazer-se | Ficam na `case.db` cifrada |
| Indexação de texto como P1, com motor a escolher | O FTS5 já foi medido e posto de lado (`04`, *Indexes*) | Medido com 5 milhões de registos (DF-017.6): é preciso, e faz-se depois da DF-017.5 |
| Tesseract | É código nativo; os parsers correm em WebAssembly sem WASI (ADR-011) | Spike 003 antes de escolher |
| Reaproveitar o Exhume | Licença GPL (secção 5) | Rejeitado |
| Carving em P2 | Nenhum método do produto traz espaço livre do telefone; a recuperação dentro do SQLite já existe | Fora, com condição de reabertura (secção 6) |
| Reconhecimento facial e entidades em P3 | O PRD exclui reconhecimento facial e classificação por ML (secção 4) | Fora do plano |
| 42 a 64 dias | Conta trabalho já feito, e não segue o método de `ESTIMATIVA-0.1.md` | Só tamanhos relativos; a estimativa congela-se antes de cada épico |

## 3. O que já existe e o que falta

| Funcionalidade | Hoje | Falta | História |
|---|---|---|---|
| Hash | SHA-256 de cada objeto ao selar, e verificação | Nada | — |
| Tipo real do ficheiro | Todos os ficheiros, pelos bytes, a pedido (`identify_files`) | Nada: também escolhe o leitor | DF-017.1, DF-017.2 |
| Deteção de cifra | Backups de iPhone, cópias do WhatsApp, ZIP, 7z, RAR, PDF, Office e ODF, com prova; «possível» nos desconhecidos | 7z com cabeçalhos comprimidos | DF-017.1 |
| Duplicados | As cópias idênticas de cada ficheiro, com a origem (`list_files`) | Nada | DF-017.2 |
| Metadados | EXIF, com GPS e câmara; PDF, DOCX, XLSX e PPTX | XMP | DF-017.4 |
| Arquivos ZIP | Lista do conteúdo, a pedido (`read_documents`) | Nada | DF-017.4 |
| Texto de documentos | JSON, XML e plist; PDF, DOCX, XLSX, PPTX e texto simples, a pedido (`read_documents`) | O que está em imagens, porque não se faz OCR | DF-017.4 |
| Pesquisa | Mensagens, chamadas e contactos, com filtros; nomes de ficheiros e texto dos documentos | Nada | DF-017.5 |
| Timeline | Mensagens e chamadas (a pesquisa sem texto); imagens e ficheiros, se se pedirem | Nada | DF-017.5 |
| Miniaturas | Cópia segura de cada imagem (ADR-025) | HEIC, já conhecido | — |
| OCR | Nada | O spike 003 reprovou os dois candidatos (ADR-028, `Proposed`) | DF-017.7 |
| Grafo de comunicação | Ligações e frequência, com `list_links` (#100) | Nada | DF-018.1, feita |
| Imagens semelhantes | As parecidas com uma imagem em todo o caso, a pedido (`compare_images`, `list_similar_images`) | HEIC, já conhecido | DF-018.2, feita |
| Hashes conhecidos | Comparar com listas de SHA-256 trazidas para o caso (`add_hash_list`, `list_files`). **A proposta não o refere** | Nada | DF-018.3 |
| Marcar ficheiros e levá-los ao relatório | Registos e ficheiros, com nota, no `.json` e no PDF (`bookmark`, `bookmark_file`). **A proposta não o refere** | Nada | DF-017.3 |

## 4. Desenho

```text
UI ─► app-services ─► broker ─► worker + Wasmtime ─► parser .wasm
         │  ▲            (bytes autenticados, um segmento de 1 MiB de cada vez)
         │  └── domain/processing: o que a saída quer dizer (puro)
         └────► case.db: resultados, com objeto, módulo e versão + custódia
```

O caminho é o de `read_images`, que já lê milhares de ficheiros num só trabalho. Cada história reutiliza-o.

**Regras que não mudam:**
1. A interface só dá identificadores. Quem abre o cofre é o broker, e o worker não recebe chaves nem nomes.
2. Um resultado aponta sempre para o objeto, a versão e o SHA-256 do módulo (`PROC-001`).
3. O que não se leu é dito e contado. Nunca há uma lista vazia sem explicação.
4. Um ficheiro estragado não pára os outros.
5. O início e o fim de cada trabalho ficam na custódia. Ver não fica.
6. Uma importação anulada desaparece de todos os ecrãs novos.

**Crates novas:** `crates/parsers/signature` (DF-017.1) e `crates/parsers/documents` (DF-017.4). A do OCR não se faz: o spike 003 reprovou os dois candidatos.

### Limites que o ecrã tem de dizer

- **Backup cifrado de iPhone.** O hash selado é o do ficheiro cifrado, e cada ficheiro tem a sua chave. Duas fotografias iguais têm hashes diferentes: cópias e hashes conhecidos não se encontram ali por SHA-256.
- **Cifra.** Só há certeza com prova na estrutura do ficheiro. Entropia alta num formato desconhecido é «possível». A ausência de sinais nunca é «não cifrado». Num ficheiro lido em parte (um 7z com os cabeçalhos comprimidos, por exemplo), nem isso se sabe.
- **Data de um ficheiro.** É a do sistema de ficheiros de onde veio, e muda com uma cópia. Não prova quando o conteúdo foi criado.
- **Data de uma imagem sem fuso.** Não tem instante em UTC (ADR-018). Não se assume o fuso do telefone nem o deste computador.
- **OCR.** É uma leitura feita por uma máquina, com erros. Nunca se mistura com texto do ficheiro.

### Custo a vigiar

O cofre autentica segmentos inteiros. Ler o princípio de um ficheiro custa até 1 MiB, e o fim de um ZIP ou PDF grande até mais 2 MiB. Com 100 000 fotografias, são dezenas de GiB.

**Medido em 2026-12-28 (DF-017.1)**, com 100 000 ficheiros sintéticos de 20 lotes (9,4 GiB, só 4% acima de 1 MiB), em release, num Mac com i9-9880H, 16 GB e SSD, com outra análise a ocupar um núcleo:

| O quê | Resultado |
|---|---|
| Tempo total | 2 min 12 s, cerca de 1,3 ms por ficheiro |
| Lido do cofre | entre 12,9 e 14,9 GiB (calculado) |
| Memória máxima | broker 91 MiB, worker 21 MiB |
| `case.db` | mais 38 MiB, cerca de 400 bytes por ficheiro |
| `list_evidence` no fim | 1,8 a 1,9 s |

- **Um telefone verdadeiro tem ficheiros maiores.** Um ficheiro acima de 1 MiB custa cerca de 5,5 ms, e um pequeno 0,9 ms (medido à parte, com 2 000). Com 40% de ficheiros grandes, 100 000 devem levar uns 4 a 5 minutos. É uma estimativa.
- **Medido em 2026-12-29 com um telefone verdadeiro** (Galaxy A51, 26 987 ficheiros identificados), em `tauri dev`: cerca de 1 h 30. Não era o disco nem o parser: a decifração do cofre compilava-se no broker, que em desenvolvimento não é otimizado. Passou para funções concretas da crate `vault`, e 1 500 ficheiros sintéticos (974 MiB, 20% acima de 1 MiB) desceram de 130 s para 7 s, também em desenvolvimento. Falta repetir com os ficheiros do telefone, e medir a versão final com eles.
- **Falta medir** num disco mecânico, em Windows, num computador básico como os do cliente, e com um backup de iPhone cifrado grande. Num disco mecânico, cada ficheiro obriga a cabeça do disco a mover-se, e pode levar muito mais.

**Medido em 2026-12-29 (DF-017.2)**, a lista de ficheiros (`list_files`) com 500 000 ficheiros sintéticos numa `case.db` cifrada, em release, no mesmo Mac, com outros trabalhos a correr. Cada valor é o de abrir a base e ler a primeira página, com o total e quantos falta identificar. Em «pastas» há três importações com caminhos do telefone; em «backup», um backup cifrado de iPhone já aberto, com o nome de cada ficheiro noutra tabela.

| Filtro | Pastas | Backup | Índice |
|---|---|---|---|
| Nenhum | 0,52 s | 0,33 s | `evidence_object_sealed` |
| Importação | 0,32 s | 0,32 s | `evidence_object_sealed` |
| Tipo (57% dos ficheiros) | 1,20 s | 1,01 s | `file_identity_job` |
| Extensão diferente | 0,69 s | 0,60 s | `file_identity_job` |
| Cifra | 0,58 s | 0,60 s | `file_identity_job` |
| Cópias idênticas | 0,83 s | 0,94 s | `evidence_object_hash` |
| Nome | 0,82 a 0,90 s | 2,87 a 2,96 s | `evidence_object_sealed`; num backup, lê também os nomes todos |
| Tipo, cópias e nome juntos | 1,86 s | 3,80 s | os três |

- A primeira página da lista fica abaixo de 1 s. Com filtros, **passam de 1 s o do tipo, quando apanha mais de metade dos ficheiros, e o do nome num backup de iPhone.** Com 200 000 ficheiros, uma versão quase igual ficou toda abaixo de 1,04 s.
- Nenhum filtro lê a tabela dos objetos inteira: um teste compara o `EXPLAIN QUERY PLAN` de cada um. Os índices novos ocupam uns 100 MiB com 500 000 ficheiros de caminhos compridos.
- **Com o filtro das cópias contam-se também os ficheiros que não se podem comparar,** o que a tabela ainda não tinha. Sem backups de iPhone não custa nada. Num backup cifrado com 500 000 ficheiros junta uns 0,6 s de processador aos 0,7 s de procurar as cópias, e o pedido todo leva 1,7 a 2,2 s de processador: **aí passa do alvo de 1 s** (3,2 a 8,1 s de relógio, com o Mac carregado e pouca memória livre; nessa passagem o do nome num backup também foi pior do que na tabela, uns 10 s). Cresce com o número de ficheiros do backup. **Falta repetir a tabela toda com a máquina livre.**
- **O disco conta muito.** Noutra passagem, com mais trabalhos a usá-lo, a primeira leitura depois de criar a base levou 2,6 s (pastas) e 3,8 s (backup), e a página seguinte 0,63 s e 0,45 s. O alvo de 1 s cumpriu-se só com a máquina mais livre.
- A memória do SQLite não se aumentou: essa outra passagem tinha 8 MiB em vez dos 2 MiB de origem, e não se viu ganho.
- **Falta medir** num computador como os do cliente, com disco mecânico.
- **Contar as imagens de uma importação**, que `list_evidence` faz sempre, medido na mesma base cifrada com 100 000 ficheiros e o Mac muito carregado. «Antes» é a consulta de antes da DF-017.2 (`73b7370`), só pelo nome. O tempo de processador é o que melhor se compara.

  | Importação | Antes | Agora |
  |---|---|---|
  | Pasta, identificada | 0,42 a 0,57 s (0,41 a 0,48 s de processador) | 0,37 a 0,99 s (0,34 a 0,50 s) |
  | Pasta, por identificar | 0,46 a 0,47 s (0,43 s) | 0,62 a 0,63 s (0,57 s) |
  | Backup cifrado, identificado | 8,7 a 15,5 s (7,7 a 8,6 s) | 2,2 a 5,4 s (1,4 a 1,8 s) |
  | Backup cifrado, por identificar | 10,4 a 18,5 s (8,2 a 9,1 s) | 11,1 a 12,9 s (8,4 a 8,5 s) |

  O que se identificou conta-se pelo conteúdo, e só se percorrem os ficheiros da importação se faltar identificar algum. **Um backup cifrado grande por identificar continua lento, como já era:** o nome de cada ficheiro procura-se noutra tabela.
- O índice novo dos selados está pela ordem do caminho, que num backup é um hash. Quem lê as linhas todas de uma importação vai pela ordem em que entraram: por ele, os totais de um backup por abrir com 100 000 ficheiros levavam 12 s, e assim levam 0,6 s.

**Medido em 2026-12-29 (DF-017.4)**, com 1 000 documentos sintéticos (400 DOCX, 200 XLSX, 100 PPTX, 200 de texto e 100 ZIP; 36 MiB, com 26 MiB de texto), em release, no mesmo Mac, com muito mais trabalho a correr nele:

| O quê | Resultado |
|---|---|
| Tempo total | 16 a 22 s, em 5 lotes |
| Memória máxima | broker 10 a 74 MiB, worker 28 MiB |
| `case.db` | mais 30 MiB: cerca de 1,2 vezes o texto, e 31 KiB por documento |
| Um documento normal, no Wasmtime | uns milhões de instruções, 1 a 2 ms, 2 MiB |
| O pior que se fez para isto | 14 mil milhões de instruções, 8,5 s; com um PDF, 42 a 56 MiB, sozinho ou com outros a seguir; o limite é de 50 mil milhões e 30 s por ficheiro, e 64 MiB |
| Módulo | 370 kB, com o PDF |

- **O texto guarda-se uma só vez,** nas linhas do parser, e nunca mais de 4 MiB por ficheiro. Contam o texto, os nomes e cada linha, para que milhões de linhas quase vazias também acabem no limite.
- **A memória também tem um limite do parser, de 32 MiB a servir ao mesmo tempo,** que se vê de cada vez que se faz trabalho. Interpretado, um PDF ocupa muito mais do que no ficheiro, e não se consegue contar tudo o que fica guardado: dois feitos para isso esgotavam os 64 MiB, perdia-se o que já se tinha lido, e oito seguidos paravam o trabalho. Assim, corta-se e diz-se. O módulo conta o que reserva e liberta (`parser_api::Counted`), porque o tamanho dele nunca diminui: por ele, um ficheiro que o enchesse tirava lugar aos seguintes. O que falta para os 64 MiB é para o que se faz entre duas perguntas e para o espaço que fica partido. Por isso nada de grande se transforma de uma vez: de um texto de um PDF fora das páginas, ou entre parênteses, e de uma célula lê-se até 1 MiB, e o resto corta-se e diz-se; e o texto sai em pedaços de 256 KiB, porque trocar o que não é UTF-8 o faz crescer três vezes.
- **Quem percorre bytes cobra-os nesse momento, mesmo que já se tenham cobrado ao ler:** o que se guarda uma vez pode percorrer-se milhares. O nome de um campo de cima lê-se por cada anotação dele, e um texto compara-se em cada maneira de o escrever. Só o que sai não conta aqui, porque tem o seu limite e não se pode perder quando o trabalho acaba.
- **O que se descomprime conta ao sair e ao entrar,** e cada bloco do DEFLATE também: fazer as tabelas de um bloco vazio, de 10 bits, leva umas 80 mil instruções.
- **Falta medir** com documentos de um telefone verdadeiro, em Windows e num computador básico.

**O que a leitura de documentos ainda não faz (DF-017.4), e o ecrã diz:**
- Texto simples fora de UTF-8 e de UTF-16 com marca. Em Windows-1252 fica «não reconhecido», contado à parte, porque adivinhar a codificação trocaria letras.
- As caixas de texto e os cabeçalhos e rodapés de impressão de um XLSX.
- Um símbolo de uma fonte como a Wingdings (`w:sym`): fica «�» no lugar dele, porque o ficheiro não diz que letra é.
- Um documento do Office com partes escritas de várias maneiras (`Choice` e `Fallback`): se dizem o mesmo, lê-se uma vez; se não, leem-se todas, porque não se sabe qual o programa mostrou, e o ecrã diz que pode ser assim.
- Um pacote com dois documentos (de Word e de Excel, por exemplo): lê-se o que as relações dizem, e diz-se que há outro.
- Num PDF:
  - O texto que está em imagens. Não se faz OCR, e de um lido por inteiro e sem texto diz-se que pode ser digitalizado: também pode estar em branco ou só ter desenhos.
  - Letras que o ficheiro não diz quais são: fontes com uma codificação que só existe dentro delas (as do TeX sem mapa, por exemplo) ou que não se conhece (`MacExpertEncoding`), ou com um mapa de caracteres asiáticos que não vem no ficheiro. Fica «�», o ficheiro diz-se estragado, e nunca se adivinha.
  - A ordem de leitura. O texto sai pela ordem em que se desenha: colunas podem vir misturadas, e o árabe pode vir ao contrário.
  - Ficheiros anexos, formulários XFA, metadados XMP, o texto alternativo (`ActualText`) e o que uma versão mais nova do mesmo ficheiro substituiu.
  - Assinaturas digitais: lê-se o que lá está escrito (quem, porquê, onde e quando), e não se verifica se são válidas.
  - Outro PDF acrescentado ao fim: contam-se os bytes a mais depois do fim do último, e se o fim acrescentado aponta para a tabela do primeiro não sobra nenhum.
  - O que está escondido lê-se como o resto, sem se dizer que está escondido.

**Medido em 2026-12-29 (DF-018.2)**, as imagens parecidas, com o resumo `DHASH64-2`. **Tudo com imagens geradas no computador, nenhuma verdadeira:** 1 000 de cada um de sete tipos, cada uma com 15 mudanças. São «cenas» (formas e manchas de todos os tamanhos, com textura, como uma fotografia), «conversas» (balões de mensagens), «folhas» (linhas de texto), «autocolantes» (3 a 7 formas sobre transparente), «objetos» (um pequeno sobre branco), «paredes» (luz de um lado só) e «lisas». O resumo é um dHash de 64 bits, e a distância são os bits diferentes. Com o limite escolhido, 10:

| Mudança | Cenas | Conversas | Folhas | Autocolantes |
|---|---|---|---|---|
| JPEG 85 / 50 / 20 | 100 / 100 / 100% | 100 / 100 / 100% | 100 / 100 / 100% | 100 / 99,9 / 99,4% |
| Reduzida a 50% / 25% | 100 / 100% | 100 / 96,1% | 99,6 / 18,5% | 99,2 / 97,9% |
| Mais clara / mais contraste | 100 / 100% | 99,7 / 99,5% | 100 / 100% | 95,8 / 96,9% |
| Cortada 2% / 5% / 10% / 20% | 100 / 98,4 / 46,9 / 0,3% | 95,2 / 56,7 / 3,6 / 0% | 22,8 / 0 / 0 / 0% | 98,9 / 98,6 / 94,3 / 44,8% |
| Rodada 2 / 5 / 90 graus | 99,8 / 71,9 / 0% | 7,6 / 0,1 / 0% | 0 / 0 / 1,6% | 89,5 / 36,5 / 1,4% |
| Ao espelho | 0% | 0% | 24,5% | 9,5% |
| **Pares de imagens diferentes que passam por parecidas** | **0,000%** | **0,002%** | **51,4%** | **2,9%** |
| Ficam sem resumo (`FLAT`) | 0% | 0% | 0% | 28,5% |

As percentagens são das imagens que têm resumo; uma cópia que o perde conta como não encontrada. As 1 000 lisas, as 1 000 paredes e os 1 000 objetos ficaram todos sem resumo, de propósito.

O limite saiu daqui:

| Até | 4 | 6 | 8 | **10** | 12 | 14 | 16 |
|---|---|---|---|---|---|---|---|
| Cenas diferentes que passam | 0% | 0% | 0% | **0%** | 0% | 0,003% | 0,022% |
| Conversas diferentes que passam | 0% | 0% | 0% | **0,002%** | 0,011% | 0,073% | 0,389% |
| Autocolantes diferentes que passam | 0,022% | 0,155% | 0,815% | **2,912%** | 8,005% | 17,830% | 32,772% |
| Cenas cortadas 5% que se encontram | 36,3% | 71,6% | 92,5% | **98,4%** | 99,9% | 100% | 100% |
| Cenas cortadas 10% que se encontram | 0,9% | 6,5% | 21,8% | **46,9%** | 70,4% | 88,0% | 97,1% |
| Cenas rodadas 2 graus que se encontram | 68,9% | 93,5% | 99,5% | **99,8%** | 100% | 100% | 100% |

**O que é liso.** Células vizinhas iguais dão bits a zero, e as imagens com muitas pareciam-se todas. Só há resumo se, das 64 vizinhas, pelo menos 20 diferirem 2 níveis de cinzento ou mais, e pelo menos 4 clarearem e 4 escurecerem. Antes (`DHASH64-1`) só se via a diferença entre a célula mais clara e a mais escura. Pares diferentes que passavam até 10, com 300 imagens de cada tipo:

| | Antes | Agora |
|---|---|---|
| Objeto sobre branco | 77,6% | nenhum tem resumo |
| Parede com luz de um lado | 49,8% | nenhuma tem resumo |
| Autocolantes | 5,2% | 2,7% (ficam 204 dos 300) |
| Cenas | 0% | 0% (ficam as 300) |

Pedir mais de 20 vizinhas tirava o resumo a mais autocolantes e pouco baixava os enganos deles; com 16 ainda ficavam objetos sobre branco. Contar a partir de 3 níveis em vez de 2 quase não muda nada.

- **O limite continua em 10.** Só pelas cenas podia ser 12, que não deixa passar nenhuma e encontra 70% das cortadas 10%, em vez de 47%. Mas de 10 para 12 os enganos entre conversas passam de 0,002% para 0,011% (de 2 para 11 por pesquisa, em 100 000), e os dos autocolantes de 2,9% para 8,0%. Sem fotografias verdadeiras medidas, não se alarga.
- Nenhum dos 499 500 pares de cenas passou, mas são imagens inventadas: não quer dizer que com fotografias não haja enganos. Com as mesmas cenas sem textura (gradientes com formas lisas), 0,004% dos pares passavam e 3,2% ficavam sem resumo.
- **Páginas de texto parecem-se todas.** Metade dos pares de folhas diferentes passa, com qualquer limite que ainda encontre as cópias. **Os autocolantes também se confundem.** O ecrã avisa das duas coisas.
- **Uma imagem lisa não se encontra por aqui**, e isso inclui um objeto pequeno sobre branco. Conta-se e diz-se; a cópia exata encontra-se na Evidência, com «Cópias idênticas».
- **Outros casos**, medidos pela revisão independente com geradores dela: conversas com 1 a 4 mensagens são quase todas lisas (97 a 100%); com 6 mensagens são-no 26% em fundo escuro e 72% em claro; com 12, nenhuma. Fotografias quase pretas (brilho até 0,07) são lisas. Retratos com o mesmo enquadramento contra uma parede lisa podem confundir-se: 44% dos pares, num gerador simples.
- Um corte grande, uma rotação de 90 graus e o espelho quase não se encontram. O ecrã di-lo.
- **Um JPEG cortado** a meio não tem resumo: conta como estragado. O leitor pinta de cinzento o que falta, e dois diferentes cortados cedo pareciam-se. Vê-se se o ficheiro chega à marca do fim. Um JPEG estragado no meio, mas com a marca do fim, não se deteta. A cópia para o ecrã continua a mostrar o que houver.
- **GIF e BMP como origem ficam de fora.** Resumem-se e aparecem entre as parecidas de outra, mas não se pode partir deles: as parecidas pedem-se no pormenor de uma imagem do ecrã «Imagens», que só tem as que se leem para o EXIF.

O resumo calcula-se no módulo WebAssembly das imagens, uma imagem de cada vez com memória nova, até 200 mil milhões de instruções. Em release, no mesmo Mac, com outros trabalhos a correr:

| Imagem | Tempo | Instruções | Memória máxima do processo |
|---|---|---|---|
| JPEG 640 de lado | 11 a 26 ms | 0,1 mil milhões | 54 MiB |
| JPEG 1600 × 1200 | 0,10 s | 0,7 mil milhões | não medida |
| JPEG 12 MP | 0,66 a 0,99 s | 5,5 mil milhões | 87 MiB |
| PNG 12 MP | 0,60 a 1,34 s | 4,8 mil milhões | 107 MiB |
| JPEG 50 MP | 4,1 s | 20,5 mil milhões | 228 MiB |
| JPEG 108 MP | 4,9 a 10,3 s | 43,2 mil milhões | 436 MiB |

A memória é a de um processo de teste que compila o módulo e lê uma só imagem. A de cada imagem não pode passar de 512 MiB no WebAssembly.

- **É lento.** 10 000 fotografias de 12 MP devem levar umas 2,8 horas, e 100 000 mais de um dia (calculado). Por isso só corre a pedido, em lotes de até 1 000 que se podem parar e retomar. O que já se resumiu guarda-se de 5 em 5 segundos: parar, fechar ou matar a aplicação só perde o resto. A mesma cena deu o mesmo resumo em todos os tamanhos e formatos medidos.
- **Procurar as parecidas é rápido sem índice próprio.** Numa `case.db` cifrada com 100 000 resumos, comparar uma imagem com todas leva 0,2 a 0,3 s (1,1 s da primeira vez depois de escrever a base), e contar o que falta 1,1 a 1,2 s: o que custa é a contagem, não a comparação. Por isso só se conta com a primeira página. Escolher um lote de 1 000 levou até 1,3 s.
- **Falta medir** com fotografias verdadeiras, a memória do worker verdadeiro num trabalho longo, um backup de iPhone cifrado grande, e um computador como os do cliente.

**Recomendação:** correr sozinha depois de uma extração, a seguir à análise de contactos, SMS e chamadas, e podendo parar-se. O tempo é pequeno ao lado do da extração. **Antes de a ligar, medir num computador como os do cliente,** porque enquanto corre não se pode importar nem analisar outra coisa. A decisão é do Xavier; por agora só corre a pedido.

**Alternativa rejeitada:** identificar durante a selagem, no broker, quando os bytes já passam por ele. Seria quase grátis, mas punha o processo das chaves a interpretar bytes hostis (ADR-011, ADR-022). Reabre-se se a medição for inaceitável no hardware mínimo.

Só corre um trabalho de cada vez, em qualquer caso (`IMPORT_RUNNING`). Um trabalho longo atrasa os outros, e por isso tem de se poder parar sem perder o que já leu.

### Listas de hashes (DF-018.3)

Decidido em 2026-12-29, ao implementar:

- **A lista lê-se na aplicação, em fluxo,** como a licença e os pontos de controlo, e não num processo à parte. Só se aceitam 64 algarismos hexadecimais por linha; o resto conta-se e não se guarda.
- **Basta uma linha com o tamanho de MD5, SHA-1, SHA-224, SHA-384 ou SHA-512 para recusar a lista inteira.** Contá-la como inválida deixava pensar que a lista tinha servido. Uma linha com o hash e o nome do ficheiro não serve, e conta-se: o formato é um hash por linha.
- **Cabem 2 milhões de linhas e 256 MiB.** Acima disso recusa-se, e nunca se corta. Uma lista maior divide-se em várias.
- **Junta listas quem analisa** (perito e responsável do laboratório): a lista é um meio de análise, e não evidência. Quem vê o caso vê as listas. Não precisa de licença.
- **O número de ficheiros que coincidem não fica na custódia,** porque um relatório a mostra inteira, e isso dizia o que há nas importações que ficaram de fora.
- **O relatório passou à versão 1.3.** Diz todas as listas em uso, e em quais está cada ficheiro marcado. O verificador confirma que são as da custódia, mas não que o ficheiro está na lista: os hashes dela não vão no pacote.
- Se um ficheiro está numa lista procura-se de cada vez, e não se guarda: assim vale também para o que se importar depois.

**Medido em 2026-12-29,** com hashes gerados e 100 000 ficheiros sintéticos, um em cada dez na lista, numa `case.db` cifrada, em release, no mesmo Mac e com ele muito carregado:

| | 1 milhão de hashes | 2 milhões |
|---|---|---|
| Ler o ficheiro da lista | 1,3 s (61 MiB) | 1,4 s (123 MiB) |
| Memória máxima a ler | 33 MiB | 63 MiB |
| Guardar no caso | 7,5 s | 15,9 s |
| Disco | 42 MiB, e outros 42 MiB no WAL enquanto se guarda | 85 MiB e 85 MiB |
| Primeira página do catálogo com o filtro | 0,63 a 0,64 s | 1,03 a 1,05 s |
| Mil ficheiros com o filtro | 0,79 s | 1,31 s |

- Sem filtro, a primeira página leva 0,05 s, já com as listas de cada ficheiro.
- Enquanto se guarda uma lista, os outros pedidos esperam.
- **Com 2 milhões de hashes, o filtro passa um pouco do alvo de 1 s.** Falta medir com 500 000 ficheiros, com várias listas grandes e num computador como os do cliente, com disco mecânico.
- Falta uma lista verdadeira: só se usaram listas geradas.

## 5. Dependências avaliadas

Consultado em 2026-12-28. Confirmar versão e licença ao adicionar; o `cargo deny` decide.

| Opção | Factos | Decisão |
|---|---|---|
| [IPED](https://github.com/sepinf-inc/IPED) | GPL-3.0, em Java | Só referência, e comparador externo em testes |
| [Exhume](https://docs.rs/exhume_filesystem/latest/exhume_filesystem/) | `exhume_filesystem` 0.7.0 é GPL-3.0-only; a 0.5.0 já era GPL | **Rejeitado.** O `deny.toml` também o recusa |
| [Omniparse](https://docs.rs/omniparse) | Só Rust, MIT ou Apache-2.0 na 0.2; cobre PDF, Office, ODF e ZIP, e traz muitos formatos que não se usam | Não adotar. Serve de comparador em testes |
| [lopdf](https://github.com/J-F-Liu/lopdf) | MIT, só Rust; abre sozinho os PDF cifrados com palavra-passe vazia | **Não adotado.** O PDF lê-se com código próprio (abaixo) |
| `miniz_oxide` | Já está no `Cargo.lock` | Para o ZIP e o PDF |
| [forensic-rs](https://docs.rs/crate/forensic-rs/latest) | MIT; uma estrutura para ferramentas de análise, com outro modelo | Não adotar: duplica `parser-api` |
| [ocrs](https://github.com/robertknight/ocrs) | MIT/Apache-2.0; o projeto diz que está em pré-lançamento. O alfabeto por omissão do modelo, [segundo outra crate que o usa](https://docs.rs/crate/rlx-ocr/0.2.4/source/src/config.rs), não tem letras acentuadas | **Reprovado no spike 003:** confirmou-se, e nenhuma letra acentuada se leu |
| [PP-OCRv5 latin](https://paddlepaddle.github.io/PaddleOCR/main/en/version3.x/algorithm/PP-OCRv5/PP-OCRv5_multi_languages.html) | Inclui português; 84,7% de exatidão nos testes do autor; o PaddleOCR é Apache-2.0 | **Reprovado no spike 003**, com o motor `rten`: lê bem o português, mas demora demais e os dados de treino não estão declarados |
| Tantivy | Motor de pesquisa com ficheiros próprios no disco | Não adotar: esses ficheiros teriam de ser cifrados (`07`, secção 7) |
| [FTS5 trigram](https://sqlite.org/fts5.html) | Encontra pedaços de palavras, com um mínimo de 3 caracteres; fica dentro da `case.db` cifrada | Primeiro candidato, se a medição o exigir |

### PDF: `lopdf` ou código próprio

Medido em 2026-12-29, com o `lopdf` 0.48.0 sem as funcionalidades opcionais, os dois compilados para `wasm32` e a correr no Wasmtime com os limites do produto (64 MiB). O corpus são 14 PDF sintéticos de sete programas (ReportLab, fpdf2, matplotlib, Quartz, Chrome, qpdf e pypdf), comparados com o que o PDFium lê.

| | `lopdf` | Próprio |
|---|---|---|
| Módulo | 1 658 kB, só para o PDF | 370 kB, com o Office, o texto e o ZIP (155 kB antes do PDF) |
| Dependências | 58 crates, e uma origem de números aleatórios escrita à mão para compilar | Nenhuma nova; o `Cargo.lock` não muda |
| Licença e avisos | MIT. RUSTSEC-2026-0187 (pilha esgotada por listas dentro de listas), corrigido na 0.42 | — |
| Memória | O ficheiro inteiro, mais o que se descomprime | Só o que se pede: 2 MiB num normal, 42 a 56 MiB no pior |
| Um PDF normal | 1 a 9 milhões de instruções | 1 a 9 milhões de instruções |
| Bomba de 200 MiB num fluxo | Esgota a memória | Corta aos 8 MiB, e di-lo |
| 300 000 objetos vazios (13 MB) | Esgota a memória | 13 MiB |
| Ficheiro de 75 MB sem tabela | Não cabe na memória | Procura até ao limite de trabalho, em 2 MiB |
| Os piores PDF feitos para isto | Três esgotam a memória, e nos outros desiste cedo sem texto | 12 mil milhões de instruções; o limite é de 50 mil milhões |
| Cifrado com palavra-passe vazia | Abre sem dizer nada | Diz que está cifrado, e não o abre |
| Fonte sem mapa para Unicode | Inventa letras | «�», e diz-se |
| Texto do corpus | Perde o «€» em MacRoman, parte linhas nas ligaduras e erra espaços | Igual ao PDFium em todos |

**Escolha:** código próprio. O `lopdf` falha em três critérios que não se negoceiam (cifrados, letras inventadas e memória), e corrigi-los era escrever à mesma a parte difícil, que são as fontes e os espaços. A escolha é fácil de desfazer: o parser é um módulo com o mesmo formato de saída, e nada fora de `crates/parsers/documents/src/pdf` a conhece. Por isso não tem ADR.

Fora do repositório, compararam-se também 400 PDF públicos de teste do pdf.js, quase todos feitos para falhar. Nos em que o PDFium vê texto e o nosso não vê nenhum, o nosso diz sempre que ficou alguma coisa por perceber. As outras diferenças que se viram são notas e campos que só o nosso lê, a ordem, e letras desconhecidas.

### Uso do IPED sem copiar

- Permitido: documentação pública, lista de funcionalidades, e correr o programa à parte para comparar resultados.
- Proibido: abrir o código-fonte dele para implementar algo aqui, traduzir classes, ou copiar listas de assinaturas, expressões ou dados de teste. **Vale também para os agentes:** os prompts dizem-no.
- Cada assinatura cita a especificação pública de onde veio.
- Isto reduz o risco, mas não é um parecer jurídico. Convém uma revisão de licenças por um advogado antes da venda.

## 6. Fora do plano

| O quê | Porquê | O que o reabre |
|---|---|---|
| Carving de espaço livre | A extração por ADB e por backup não traz esse espaço | Importar imagens completas de armazenamento, com um ADR próprio |
| Ficheiros de dentro de um ZIP como evidência selada | Exige objetos derivados, com selagem, custódia e exportação próprias | Um caso real em que a lista e o texto não cheguem |
| Reconhecimento facial, nomes de entidades | Excluídos pelo PRD | Decisão do Xavier e alteração do PRD |
| Transcrição de áudio | Modelos grandes, e línguas de Moçambique por avaliar | Pedido do cliente, depois do OCR |
| Paridade com o IPED | Outro produto, para discos de computador | — |

## 7. Ordem e condições

**Primeiro, fechar a 0.3.** O que falta nela vale mais para o piloto do que qualquer funcionalidade daqui:
- nenhum iPhone verdadeiro foi testado (DF-015);
- faltam outros dois fabricantes de Android e um Windows real (spike 002);
- faltam a comparação de hashes, o registo de cada interação e o relógio no fim (`ACQ-004`, `ACQ-005`, `TIME-001`);
- falta o certificado definitivo do instalador (#21).

Depois:

| Ordem | História | Tamanho | Depende de |
|---|---|---|---|
| 1 | DF-017.1 Identificar pelo conteúdo | M | ADR-027 |
| 2 | DF-017.2 Catálogo, cópias e escolha do leitor | M | 017.1 |
| 3 | DF-017.3 Marcar ficheiros e levá-los ao relatório | M | 017.2 |
| 4 | DF-017.4 Texto de documentos e lista de arquivos | L | 017.1 |
| 5 | DF-017.5 Ficheiros na pesquisa e na timeline | L | 017.3, 017.4 |
| 6 | DF-017.6 Pesquisa com 5 milhões de registos | S a M | A medição está feita; o índice, 017.5 |
| 7 | DF-000.3 Spike 003 e DF-017.7 OCR | M + M | Critérios congelados pelo Xavier |
| 8 | DF-018.2 Semelhantes; DF-018.3 Hashes | M cada | 017.2 |

As histórias 1 a 6 cabem na 0.4, **antes do pentest externo**: cada parser novo é superfície de ataque, e deve ser testado nele.

## 8. Riscos

| Risco | Mitigação |
|---|---|
| Identificar 100 000 ficheiros demora demais | Medido (secção 4): minutos num SSD; falta um disco mecânico. Pode parar-se e continuar |
| Bombas de descompressão, PDF feitos para bloquear | Limites do Wasmtime, orçamento próprio por ficheiro, fuzzing de 1 milhão de casos por release |
| A `case.db` cresce com o texto dos documentos | Limite por ficheiro, dito no ecrã; medido (secção 4): 1,2 vezes o texto |
| Dizer «cifrado» ou «extensão falsa» sem razão | Só com prova estrutural; os casos comuns (`.jpg` que é WebP) são testes |
| Aumento do âmbito antes do piloto | Nada daqui bloqueia a 0.3 |

## 9. Decisões

Tomadas pelo Xavier em 2026-12-28:
1. O ADR-027 está aceite.
2. A DF-017 (1 a 6) entra na 0.4, antes do pentest externo.
3. O SHA-256 mantém-se como único hash. Listas em MD5 ou SHA-1 são recusadas, com a razão.

Por tomar:
- Confirmar os critérios do spike 003, congelados por delegação, e decidir o ADR-028 (`spikes/003-ocr/RESULTADOS.md`): deixar o OCR de fora, ou aceitar mais tempo por imagem e um modelo com dados de treino por declarar.
- Saber se o cliente tem listas de hashes em SHA-256. Sem elas, a DF-018.3 não tem uso.
