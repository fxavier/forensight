# Backlog — ForenSight

**Versão:** 2.1, alinhado com o ADR-013.
Prioridade: P0 = bloqueia o MVP (0.1 a 0.3); P1 = primeira release utilizável; P2 = evolução.

## Antes de começar

| Item | Responsável | Bloqueia |
|---|---|---|
| Lista dos modelos mais apreendidos, SO das workstations e hardware | Cliente | DF-009, metas de desempenho |
| Responsável pela chave de recuperação e pelos checkpoints | Cliente | Piloto |

## Estimativa da 0.1

Em [`ESTIMATIVA-0.1.md`](ESTIMATIVA-0.1.md), por história. Congelada em 2026-12-23: 8 dias, 3 de domínio e 5 de resto.

## Épicos e sequência

| Épico | Release | Prioridade | Objetivo | Dependências |
|---|---|---|---|---|
| DF-000 Spikes de risco | — | P0 | 001 parser e vault; 002 ADB por USB | — |
| DF-001 Fundação | 0.1 | P0 | Workspace, CI, limites entre crates, instalador assinado, SBOM | DF-000 (spike 001) |
| DF-002 Protocolo e supervisão | 0.1 | P0 | Broker, IPC, morte de processos | DF-001 |
| DF-003 Chaves e vault | 0.1 | P0 | Hierarquia, recuperação, cifra segmentada, journal | DF-002 |
| DF-004 Persistência e custódia | 0.1 | P0 | Bases cifradas, ledger, checkpoints | DF-003 |
| DF-005 Identidade e casos | 0.1 | P0 | Login, perfis, membership, ciclo do caso | DF-004 |
| DF-007 Importação e verificação | 0.1 | P0 | Ingestão sem dispositivo, selagem, reconciliação | DF-003, DF-005 |
| DF-008 Relatório JSON e verificador | 0.1 | P0 | Pacote, âncora externa, `forensight-verify` | DF-007 |
| DF-011 Análise | 0.2 | P0 | Sandbox, SQLite com recuperação, SMS, chamadas, WhatsApp, leitura de backups | DF-007 |
| DF-012 Organização | 0.2 | P0 | Conversas, contactos, timeline, pesquisa, notas | DF-011 |
| DF-009 Descoberta Android | 0.3 | P0 | Identificação e capacidades | DF-002, DF-000 (spike 002) |
| DF-010 Aquisição Android | 0.3 | P0 | Plano, aprovação, grant, itens, impacto, relógio | DF-007, DF-009 |
| DF-015 iOS e interoperabilidade | 0.3 | P0 | Backup de iPhone; CASE/UCO fica para 1.x | DF-010, DF-011 |
| DF-016 Licença | 0.3 | P0 | 30 dias experimentais e licença anual, sem Internet | DF-005 |
| DF-013 PDF e backup | 0.2 / 0.4 | P0 / P1 | Relatório PDF (0.2); backup e restauro (0.4) | DF-008, DF-012 |
| DF-017 Análise de ficheiros | 0.4 | P1 | Tipo pelo conteúdo, catálogo, documentos, pesquisa e relatório | DF-011, DF-012, DF-013 (PDF) |
| DF-018 Correlação | 1.x | P2 | Ligações, imagens parecidas, hashes conhecidos | DF-017 |
| DF-014 Hardening e plataformas | 0.4 | P1 | macOS, Linux, sandbox do SO, retenção, pentest | DF-010, DF-013; o pentest, também DF-017 |

**Ordem alterada em 2026-12-25 por Xavier:** análise, organização, extração Android, extração iPhone e licença.

A interface de cada épico é entregue com ele. Não há épico de UI separado. O ID DF-006 foi retirado na versão 2.1.

## DF-000 — Spikes de risco

### DF-000.1 Parser hostil e vault (spike 001)
- Estado: **aprovado** em Linux, macOS e Windows Server. Resultados em `spikes/001-sqlite-wal-hostil/RESULTADOS.md`.

### DF-000.2 ADB por USB sem servidor (spike 002)
**Aceitação**
- Critérios escritos e com hash registado antes do código.
- Autorização, listagem, leitura de ficheiros grandes e `sha256sum` em 3 fabricantes, a partir de Windows.
- Desligar o cabo a meio não bloqueia nem declara sucesso.
- Nenhuma porta TCP aberta.
- Decisão registada no ADR-016.

### DF-000.3 Texto em imagens (spike 003)
Só se o cliente quiser OCR. Antes do código, o Xavier congela os critérios em `spikes/003-ocr/CRITERIOS.md`.

- Estado: **medido em 2026-12-29; nenhum candidato passou.** Os critérios foram congelados por delegação do Xavier, e falta ele confirmá-los. Resultados em `spikes/003-ocr/RESULTADOS.md`; decisão proposta no ADR-028, à espera dele.

**Aceitação**
- Critérios escritos e com hash registado antes do código: erro por carácter em português, com acentos, em capturas de ecrã, recibos fotografados e documentos; tempo e memória por imagem.
- Motor em Rust dentro do Wasmtime, sem WASI, com pelo menos um modelo que conheça os acentos do português. O Tesseract mede-se só como comparação.
- Licença do motor, do modelo e dos dados de treino verificada e escrita.
- Decisão registada num ADR novo.

## DF-001 — Fundação

### DF-001.1 Workspace e CI
**Aceitação**
- Estrutura igual a `docs/05-MONOREPO.md`; `.claude/CLAUDE.md` atualizado com os comandos de build e teste.
- fmt, clippy, testes, `cargo-deny`, lint e typecheck de TypeScript na CI.
- Build em Windows, Linux e macOS; testes em Windows e Linux. Em macOS, só no branch principal ou a pedido.
- A CI falha se `domain/*` depender de Tauri, SQLite, Tokio ou `platform/*`.
- A CI falha se surgir `unsafe` fora das crates permitidas.
- A CI valida os exemplos de `contracts/` contra os schemas.

### DF-001.2 Instalador
**Aceitação**
- Instalador Windows assinado, SBOM e manifesto de componentes. Provado na CI com um certificado descartável.
- Instala e arranca numa máquina limpa sem rede. Provado na CI, em Windows Server x64 e em Windows 11 ARM.

**Passa para a validação final da 0.1 ([#21](https://github.com/fxavier/forensight/issues/21)), decidido por Xavier em 2026-12-24.** A 0.1 não se entrega sem:
- o instalador assinado com o certificado definitivo e a chave definitiva do manifesto;
- a prova em Windows 11 x64 limpo e sem rede. Feita em 2026-12-24, numa máquina virtual. O Windows 10 não é suportado (ADR-019, alterado no mesmo dia).

## DF-002 — Protocolo e supervisão

### DF-002.1 Biblioteca de protocolo
**Aceitação**
- JSON Schemas e tipos TypeScript gerados a partir de Rust; exemplos validados na CI.
- Tamanho máximo, sequência, versão, idempotência e backpressure testados.
- Fuzzing dos dois formatos de mensagem.

### DF-002.2 Ciclo de vida
**Aceitação**
- `hello`, heartbeat, deteção de morte nos dois sentidos.
- Matar a aplicação ou o broker não deixa processos órfãos em Windows.

## DF-003 — Chaves e vault

### DF-003.1 Hierarquia e recuperação
**Aceitação**
- Chave por caso, cifrada por membro e para a recuperação.
- Nenhum caso é criado antes de a recuperação ser testada.
- A chave de recuperação é gerada por um responsável de laboratório com chave verificada, nunca pelo administrador.
- Keystore indisponível falha de forma segura.

### DF-003.2 Objetos segmentados e journal
**Aceitação**
- Bit alterado, truncagem, troca e reordenação detetados.
- Memória constante com objetos de 100 GiB.
- Durabilidade por SO; matar o processo em cada passo converge após reinício.

## DF-004 — Persistência e custódia

### DF-004.1 Bases cifradas
**Aceitação**
- `app.db` e `case.db` cifradas; migrações só para a frente.
- Nenhum texto da fixture em claro no disco.

### DF-004.2 Ledger
**Aceitação**
- Sequência sem falhas, JCS, hash com separação de domínio, triggers.
- Mudança de estado e evento na mesma transação.
- Truncagem e rollback detetados com checkpoint externo.

## DF-005 — Identidade e casos

### DF-005.1 Autenticação
**Aceitação**
- Argon2id no broker, limitação de tentativas, bloqueio por inatividade, reautenticação.
- Sem credenciais por defeito; eventos auditados.
- Repor uma conta revoga a chave, termina as sessões e emite uma palavra-passe temporária de uso único, válida por 24 horas; as chaves novas só são geradas com a palavra-passe definitiva.
- A reposição não dá acesso a casos; qualquer membro do caso restaura o colega.
- Uma chave nova só recebe casos depois de verificada presencialmente por quem não criou nem repôs a conta.

### DF-005.2 Casos e permissões
**Aceitação**
- Criar, fechar, reabrir com motivo e arquivar.
- Mínimo de dois membros por caso, um deles responsável de laboratório.
- Referência, título e número de processo só em `case.db`; a lista mostra apenas os casos do próprio.
- Tabela perfil × comando (`07-SECURITY.md`, secção 3) testada por completo.
- O administrador não abre conteúdo; o revisor não altera nada.

## DF-007 — Importação e verificação

### DF-007.1 Importar
**Aceitação**
- Finalidade e referência da autorização em texto livre, opcionais e sem validação.
- Ficheiros e pastas, com descrição da origem; grupos `db`/`-wal`/`-shm` mantidos.
- Links simbólicos e caminhos inválidos rejeitados com aviso.
- Item ilegível gera `PARTIAL`, nunca omissão.
- Importação por engano anulada com motivo, sem apagar nada e com reversão.

### DF-007.2 Verificar
**Aceitação**
- Verificação por objeto e por caso; falha gera incidente visível e evento.

## DF-008 — Relatório JSON e verificador

### DF-008.1 Exportação
**Aceitação**
- Relatório e pacote de evidência, com seleção pelo utilizador e pré-visualização do que fica excluído.
- `report.json` idêntico para a mesma entrada.
- Checkpoint assinado em cada exportação; o relatório declara a última âncora e os eventos por ancorar.

### DF-008.2 `forensight-verify`
**Aceitação**
- Funciona sem o produto, sem rede e sem privilégios.
- Rejeita todas as variantes adulteradas e explica porquê em português.

## DF-009 — Descoberta Android

Feito em 2026-12-26, com a DF-010, antes de o spike 002 acabar: ver um telefone de cada vez, o que ele diz de si, os dois relógios e o que há em cada parte. Faltam a matriz de capacidades por modelo e a checklist de isolamento de rede.

**Aceitação**
- Descoberta não adquire nada; factos desconhecidos ficam `UNKNOWN`.
- Checklist de isolamento de rede antes da ligação.
- Capacidades com origem, versão e data de validação.

## DF-010 — Aquisição Android

### DF-010.1 Plano, aprovação e grant
**Aceitação**
- Finalidade e referência da autorização em texto livre, opcionais e sem validação.
- Plano imutável; alteração invalida a aprovação.
- Grant de uso único, ligado a sessão, plano, dispositivo e expiração.
- Política de aprovador diferente do operador.

### DF-010.2 Execução
**Aceitação**
- Armazenamento partilhado, propriedades, pacotes e bugreport.
- Resultado por item; interações e relógio registados.
- Hash no dispositivo comparado quando disponível.
- Sem bypass, exploit ou recolha oculta.

Feito em 2026-12-26: extrair por USB os ficheiros do armazenamento partilhado e dos cartões, e as respostas do Android sobre SMS, MMS, chamadas, contactos, propriedades e pacotes, com escolha por partes, plano confirmado, e análise das SMS, das chamadas e dos contactos. Falta:
- ler as MMS da resposta do telefone como mensagens, com os ficheiros delas;
- o bugreport, a comparação com o hash feito no telefone, o registo de cada interação e o relógio no fim;
- a aprovação por outra pessoa: por agora confirma quem extrai, como numa importação;
- provar em Windows e em telefones de outros fabricantes (spike 002).

Sem root, não saem as mensagens e chamadas já apagadas nem a pasta privada do WhatsApp.

## DF-011 — Análise

O spike 001 provou a leitura e a recuperação em bases sintéticas. Aqui faz-se o produto. Nada disto precisa de um telefone ligado: trabalha sobre evidência já selada.

### DF-011.1 Leitor de SQLite
**Aceitação**
- Interface e limites do spike 001 com qualidade de produto; o código do spike não é copiado sem revisão.
- Linhas vivas iguais às do SQLite oficial, com e sem WAL (`SQL-001`).
- Registos recuperados sempre rotulados, e a taxa de falsos medida em todas as fixtures (`SQL-002`).
- Nomes das colunas na saída. Uma linha que não se leu gera sempre um aviso.
- Fuzzing na CI.

### DF-011.2 Sandbox e trabalho de análise
**Aceitação**
- O parser corre em Wasmtime num processo próprio, só com `size`, `read_at` e `emit`.
- Cada registo guarda o objeto, a localização, a versão e o SHA-256 do módulo (`PROC-001`).
- Uma falha, um ciclo infinito ou o fim da memória não afetam a evidência nem a aplicação (`PROC-002`).
- Os resultados ficam cifrados na `case.db`, e a análise fica na custódia.

### DF-011.3 SMS e chamadas
**Aceitação**
- SMS e chamadas de Android e de iPhone: número, sentido, data, duração e texto.
- Uma versão de base desconhecida gera aviso; nunca dá uma lista vazia sem explicação.

### DF-011.4 WhatsApp
**Aceitação**
- Mensagens, grupos, participantes e chamadas, de Android e de iPhone.
- Cópias cifradas `crypt14` e `crypt15` abertas com a chave dada pelo utilizador. Sem chave, diz que a falta; nunca a tenta adivinhar.
- Imagens, vídeos e áudio ligados à mensagem. Um ficheiro que falta aparece como em falta.

### DF-011.5 Backup de iPhone
**Aceitação**
- Backup local, cifrado ou não, com a palavra-passe dada pelo utilizador.
- Os ficheiros aparecem com o nome e a pasta originais.

### DF-011.6 Dados apagados
**Aceitação**
- Registos em páginas livres, blocos livres, versões antigas do WAL e `-journal`.
- Mensagens presentes numa cópia antiga e ausentes da recente.
- Cada registo diz como foi recuperado. Nunca se mistura com os vivos nem se promete que a recuperação é completa.

### DF-011.7 JSON, XML, plist e EXIF
**Aceitação**
- O plist faz-se com a DF-011.5, que precisa dele. Data, local e câmara das imagens vêm do EXIF.
- Os mesmos limites, avisos e fuzzing do leitor de SQLite.

## DF-012 — Organização
**Aceitação**
- Conversas com imagens, vídeos e áudio, incluindo as MMS do Android, e contactos com os seus números.
- Timeline com valor bruto, timezone, precisão e desvio.
- Pesquisa de conteúdo na base cifrada do caso, com filtros por pessoa, data, aplicação e origem.
- Bookmarks e notas separados da evidência.
- Vivos e recuperados distinguem-se em todos os ecrãs e no relatório.

## DF-013 — PDF e backup
**Aceitação**
- PDF gerado a partir do `report.json`, com o respetivo hash.
- Backup restaurado e verificado noutra máquina.

## DF-014 — Hardening e plataformas
**Aceitação**
- macOS e Linux passam os testes de certificação.
- Sandbox do SO como segunda camada; retenção configurável.
- Pentest externo sem falhas críticas ou altas abertas.

## DF-015 — iOS e interoperabilidade
**Aceitação**
- Backup feito com o iPhone desbloqueado e o computador aceite no telefone. Apenas pairing, backups e serviços documentados.
- A palavra-passe do backup, e qualquer alteração dela no telefone, ficam registadas como interação.
- Exportação CASE/UCO validada com as ferramentas da comunidade.

Parte feita em 2026-12-26 (#86): extrair um iPhone por USB com um backup completo, selado ficheiro a ficheiro, e abri-lo como um importado; e a palavra-passe temporária, que traz as chamadas (ADR-026), posta e tirada pelo programa se quem extrai aceitar. Falta:
- provar com um iPhone verdadeiro, no macOS e no Windows, e saber que programa da Apple chega no Windows;
- a exportação CASE/UCO, que fica para 1.x.

## DF-016 — Licença

Regras no ADR-024.

**Aceitação**
- 30 dias de utilização completa sem licença. O ecrã diz quantos faltam.
- Depois, ou quando a licença anual expira, não se criam casos, importações nem extrações. Abrir, verificar, analisar o que já foi importado e exportar continua sempre possível.
- A licença é um ficheiro assinado, verificado sem Internet.
- Atrasar o relógio não prolonga o prazo.

## DF-017 — Análise de ficheiros

Decidida em 2026-12-28 (ADR-027), para a 0.4 e antes do pentest. Desenho, limites e ordem em `docs/12-NATIVE-ANALYSIS.md`; prompts em [`PROMPTS-DF-017.md`](PROMPTS-DF-017.md). Não bloqueia a 0.3.

### DF-017.1 Identificar pelo conteúdo
**Aceitação**
- Um parser em WebAssembly diz o formato de cada ficheiro selado de uma importação pelos bytes. O nome não entra nele. Muitos ficheiros por trabalho, e os lotes seguem-se sozinhos até ao fim ou até alguém parar.
- Reconhece JPEG, PNG, GIF, BMP, WebP, TIFF, HEIF e AVIF; MP4, MOV, 3GP, WebM, MP3, AAC, AMR, OGG, WAV, FLAC e CAF; PDF, DOCX, XLSX, PPTX, ODF, RTF e OLE; ZIP, APK, 7z, RAR, GZIP e TAR; SQLite, plist, JSON, XML e texto. O resto é `UNKNOWN`, e um ficheiro vazio é `EMPTY`.
- O nome comparado com o conteúdo dá `MATCH`, `MISMATCH`, `NO_EXTENSION` ou `UNKNOWN`. Uma extensão que o programa não conhece nunca é `MISMATCH`.
- A cifra dá `ENCRYPTED`, só com prova na estrutura e dizendo qual; `POSSIBLE`, num formato desconhecido com entropia alta; ou `NOT_SEEN`, que o ecrã nunca traduz por «não cifrado».
- De cada ficheiro leem-se no máximo os primeiros 64 KiB e os últimos 128 KiB.
- Os ficheiros de um backup cifrado de iPhone que ainda não se abriu não são analisados: contam-se à parte, com a razão.
- Um ficheiro alterado, em falta ou ilegível não pára os outros, e volta a pedir-se.
- Medido com 100 000 ficheiros: tempo, bytes lidos do cofre e memória, registados em `docs/12-NATIVE-ANALYSIS.md`.

### DF-017.2 Catálogo, cópias e escolha do leitor
**Aceitação**
- Lista paginada dos ficheiros do caso, com filtros por importação, categoria, nome, extensão que não condiz e cifra. Diz quantos ficheiros ainda não foram identificados.
- As cópias idênticas (mesmo SHA-256 e tamanho, no mesmo caso) veem-se juntas, cada uma com a sua origem. Nada se junta nem se esconde.
- Num backup cifrado de iPhone diz que as cópias não se podem encontrar.
- `start_processing` e `read_images` escolhem o leitor pelo conteúdo, se já se conhece, e pelo nome se não. A custódia diz qual dos dois decidiu. As cópias `crypt14` e `crypt15` continuam a escolher-se pelo nome.
- Uma base SQLite com o nome `foto.jpg` abre-se como base.
- Primeira página em menos de 1 s com 500 000 ficheiros.

### DF-017.3 Marcar ficheiros e levá-los ao relatório
**Aceitação**
- Marcar um ficheiro, com nota, segue as regras das marcas de registos: histórico que só cresce, fora da custódia, e caso aberto.
- O relatório JSON e o PDF têm os ficheiros marcados das importações escolhidas: nome, origem, SHA-256, tamanho, formato, se condiz com o nome, sinais de cifra, nota e autor.
- O PDF não mostra o conteúdo do ficheiro.
- `reportVersion` sobe, e o `forensight-verify` aceita a versão anterior e a nova.
- Uma marca mudada depois da pré-visualização pára a exportação (`BOOK-002`).

### DF-017.4 Texto de documentos e lista de arquivos
**Estado:** feita (PDF, DOCX, XLSX, PPTX, texto simples e lista dos ZIP). Falta experimentar com documentos de um telefone verdadeiro.

**Aceitação**
- Texto e metadados de PDF, DOCX, XLSX, PPTX e texto simples, com a página, a folha ou o diapositivo de cada pedaço.
- Lista do conteúdo de um ZIP: nome, tamanho, data em bruto, se está cifrado. Nada se escreve no disco com esses nomes, e um arquivo dentro de outro lista-se mas não se abre.
- Um PDF sem texto diz «sem texto, pode ser uma digitalização», e nunca que está vazio.
- Um documento com palavra-passe diz-se cifrado. O programa não tenta nenhuma, nem a vazia sem o dizer.
- O texto cortado por um limite é dito. Os limites são por ficheiro, e um ficheiro feito para os esgotar não afeta os outros.
- DOC, XLS, PPT, RTF e ODF ficam fora, e o ecrã di-lo.

### DF-017.5 Ficheiros na pesquisa e na timeline
**Aceitação**
- A pesquisa encontra palavras em nomes de ficheiros e no texto dos documentos, com as regras das mensagens (sem acentos nem maiúsculas, e dentro de palavras). Diz de onde vem cada resultado.
- Diz o que não se pôde procurar: documentos por ler, cortados, cifrados ou sem texto.
- A timeline junta, se se pedir, imagens com instante conhecido e ficheiros pela data de modificação, cada um com o tipo de data. Os ficheiros começam desligados.
- Uma imagem com data e sem fuso não entra na ordem: conta-se à parte e pode ver-se, com a hora em bruto.
- As mensagens e as chamadas dão os mesmos resultados de antes.

Feito em 2026-12-29, no comando `search_artifacts` e no ecrã Artefactos e pesquisa. A Linha do tempo e as Ligações continuam só com mensagens e chamadas. O autor e o título dos documentos não se procuram, e o ecrã di-lo. Só se experimentou com dados sintéticos.

### DF-017.6 Pesquisa com 5 milhões de registos
**Aceitação**
- Medir a pesquisa atual com 5 milhões de artefactos no hardware mínimo, ou num equivalente descrito. Meta do PRD: p95 até 1 s.
- Se cumprir, fica como está, e o resultado regista-se em `docs/04-ERD.md`.
- Se não cumprir, um índice dentro da `case.db`, feito depois da análise e sem a atrasar. Dá exatamente os mesmos resultados do que ler tudo, provado por comparação, incluindo palavras de 1 e 2 letras e emojis.
- Enquanto o índice não está completo, lê-se tudo: nunca faltam resultados sem se dizer.

Feito em 2026-12-29: a medição, o que se ganhava sem um índice e o índice (`docs/04-ERD.md`, *Search index*). Só escolhe o que se lê; quem decide é a comparação de sempre. **Com 1 milhão de mensagens, a meta cumpre-se nas palavras pouco comuns, nas pessoas e na timeline vazia; com 5 milhões e a frio, as palavras pouco comuns passam-na (p95 de 1,23 a 3,84 s). Não se cumpre nas palavras muito comuns nem nas de 1 e 2 letras,** que continuam a ler tudo. Falta medir no hardware mínimo e com dados reais.

### DF-017.7 Texto em imagens
Só começa com o spike 003 aprovado e um ADR próprio. **O spike não aprovou nenhum candidato:** não começa sem uma decisão do Xavier sobre o ADR-028. O que se faria está em `spikes/003-ocr/PLANO-DF-017.7.md`.

**Aceitação**
- Corre a pedido, sobre as imagens escolhidas, sem rede e sem descarregar modelos.
- O modelo vai dentro do executável, coberto pelo manifesto de componentes, e o seu hash fica com cada resultado.
- O texto aparece sempre como «leitura automática», com a confiança, e à parte do texto de documentos na pesquisa e no relatório.

## DF-018 — Correlação

Decidida em 2026-12-28 (ADR-027), para depois da 1.0. Depende da DF-017.2.

### DF-018.1 Ligações entre pessoas
Feito em 2026-12-28 (#100), antes da DF-017: o comando `list_links` e os ecrãs Ligações e Linha do tempo.

**Aceitação**
- Tabela e desenho de quem comunicou com quem, com o número de mensagens e de chamadas, a primeira e a última, por aplicação e período.
- As pessoas distinguem-se com as regras das conversas: nunca se juntam duas por um palpite.
- Estar no mesmo grupo não é uma ligação entre duas pessoas: mostra-se como ligação de cada uma ao grupo.
- Os registos recuperados ficam de fora e contam-se. Cada ligação abre os registos que a provam.
- As horas do dia dizem que são UTC, e que o desvio do relógio pode ser desconhecido (ADR-018).

### DF-018.2 Imagens parecidas
Feito em 2026-12-29: os comandos `compare_images` e `list_similar_images`, e as parecidas no pormenor de uma imagem. Falta medir com fotografias verdadeiras e num computador como os do cliente.

**Aceitação**
- A partir de uma imagem do caso, mostra as parecidas por ordem de distância. Diz «parecida», nunca «a mesma».
- Usa os pontos de cor do conversor isolado (ADR-025). As que ele não converte, como as HEIC, contam-se.
- Taxas de erro medidas com imagens reduzidas, recomprimidas e cortadas, e escritas na documentação.

### DF-018.3 Hashes conhecidos
Feito em 2026-12-29, com listas e ficheiros sintéticos: falta uma lista verdadeira. As decisões e as medições estão em `docs/12-NATIVE-ANALYSIS.md`.

**Aceitação**
- Importar uma lista de SHA-256 para um caso, pelo diálogo nativo, com nome e origem. O hash da lista fica na custódia.
- O catálogo mostra e filtra os ficheiros que estão numa lista. Uma coincidência diz o nome da lista, e nunca o que o ficheiro é.
- Uma linha que não é um SHA-256 é contada e dita. Uma lista de MD5 ou SHA-1 é recusada com a razão.
- Num backup cifrado de iPhone diz que não se pode comparar.

## Rastreabilidade

| Requisito | Épico | Testes |
|---|---|---|
| FR-001 | DF-005 | CASE-001, CASE-002, CASE-003 |
| FR-002 | DF-005 | AUTH-001, AUTH-002, AUTH-003, KEY-003, KEY-005, KEY-006, KEY-007 |
| FR-003 | DF-009 | DEVICE-001 |
| FR-004 | DF-009 | DEVICE-002 |
| FR-005 | DF-007, DF-010 | REPORT-001 |
| FR-006 | DF-010 | ACQ-001, ACQ-002 |
| FR-007 | DF-010 | ACQ-003, ACQ-005 |
| FR-008 | DF-007 | IMP-001 |
| FR-009 | DF-003, DF-007 | EVD-001, EVD-002, SEAL-001, SEAL-002 |
| FR-010 | DF-004 | CUST-001 |
| FR-011 | DF-003, DF-004 | KEY-001, DB-001 |
| FR-012 | DF-011 | PROC-001, PROC-002, SQL-001, SQL-002, SQL-003, IMG-001, TXT-001 |
| FR-013 | DF-012 | SEARCH-001 |
| FR-014 | DF-012 | TL-001 |
| FR-015 | DF-008, DF-013 | REPORT-001, REPORT-002, EXPORT-001, PDF-001, PDF-002 |
| FR-016 | DF-007 | EVD-003 |
| FR-017 | DF-015 | ACQ-006, IOS-001 |
| FR-018 | DF-014 | A definir |
| FR-019 | DF-015 | A definir |
| FR-021 | DF-010 | ACQ-003 |
| FR-022 | DF-010 | ACQ-004 |
| FR-023 | DF-010 | TIME-001 |
| FR-024 | DF-003 | KEY-002, KEY-004 |
| FR-025 | DF-004, DF-008 | CUST-002, CUST-003, CUST-004 |
| FR-026 | DF-013 | BACKUP-001 |
| FR-027 | DF-008 | EXPORT-002 |
| FR-028 | DF-012 | BOOK-001, BOOK-002 |
| FR-032 | DF-007 | IMP-002 |
| FR-033 | DF-011, DF-012 | ART-001, ART-002, ART-004, ART-005, VIEW-001, VIEW-002 |
| FR-034 | DF-011 | SQL-002, SQL-003, ART-003, REC-001 |
| FR-035 | DF-011, DF-015 | IOS-001 |
| FR-036 | DF-016 | LIC-001, LIC-002 |
| FR-037 | DF-017.1 | FILE-001 |
| FR-038 | DF-017.1 | FILE-002 |
| FR-039 | DF-017.2 | FILE-003, FILE-004 |
| FR-040 | DF-017.3 | BOOK-003 |
| FR-041 | DF-017.4 | DOC-001, DOC-002 |
| FR-042 | DF-017.5, DF-017.6 | SEARCH-002, SEARCH-003, TL-002 |
| FR-043 | DF-000.3, DF-017.7 | OCR-001 |
| FR-044 | DF-018.1 | LINK-001 |
| FR-045 | DF-018.2 | SIM-001 |
| FR-046 | DF-018.3 | HASH-001 |
| Não funcionais | DF-001, DF-002 | OFFLINE-001, IPC-001, PROC-003, INST-001, I18N-001 |

## Definition of Done

- Critérios de aceitação cumpridos, com testes automáticos.
- Impacto no threat model revisto.
- Sem dados sensíveis em logs.
- Alterações de contrato ou schema versionadas.
- Documentação e ADRs atualizados.
- Nenhuma alegação de suporte sem teste em laboratório.
- CI verde nas plataformas aplicáveis.
- Código revisto; `unsafe` novo justificado.
- Sem falhas de segurança críticas ou altas em aberto.
- Desvio face à estimativa registado, separando código de domínio do resto (condição 2 do ADR-013).
