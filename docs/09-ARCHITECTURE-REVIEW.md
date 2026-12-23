# Revisão de arquitetura — ForenSight

**Data:** 2026-12-23
**Âmbito:** README, docs 01–08, `backlog/README.md`, `contracts/openapi.yaml`
**Estado:** proposta. As decisões abaixo prevalecem sobre o texto original desta revisão.

> **Atualização de 2026-12-23, após decisão:**
> - **Cliente:** polícia. **Mercado:** Moçambique. A secção 5 e o requisito FR-020 ficam sem efeito: o sistema não aplica leis ([ADR-020](03-ADRs.md)).
> - **Backend só em Rust** ([ADR-013](03-ADRs.md)). Onde esta revisão refere Java ou Spring como control plane, ler "núcleo de domínio em Rust". O bloqueador B5 e a recomendação da secção 4.1 ficam sem efeito.
> - **Aplicada na baseline 2.0.** Este documento fica como registo histórico: para o estado atual, consultar os documentos 01 a 08 e o backlog. As referências a ficheiros e secções dizem respeito à baseline 1.0, em `_historico/`.
> - **Spike 001** concluído, com Windows real pendente: `spikes/001-sqlite-wal-hostil/RESULTADOS.md`.

## 1. Veredicto

A baseline é sólida nos princípios: offline-first, sem bypass, `PARTIAL` como resultado legítimo, parsers tratados como fronteira de confiança. **Não está pronta para implementação.** Há cinco problemas que, se entrarem no código, obrigam a reescrever vault, ledger ou modelo de dados:

| # | Bloqueador | Secção |
|---|---|---|
| B1 | A gestão de chaves não suporta vários utilizadores, e o RBAC não tem efeito criptográfico | 2.1 |
| B2 | A cadeia de custódia não deteta truncagem nem rollback | 2.2 |
| B3 | A base SQLite guarda conteúdo extraído em claro | 2.3 |
| B4 | A máquina de estados autoriza antes de existir plano | 2.4 |
| B5 | A stack fixada (Spring Boot 3.x) já não tem suporte OSS | 2.5 |

O maior risco de **produto** é outro: o que o ADB autorizado extrai num Android atual é muito menos do que o PRD sugere (secção 3.1).

## 2. Bloqueadores

### 2.1 B1 — Chaves e multiutilizador

**Problema.** ADR-007 e `07-SECURITY` §4 protegem uma única vault key com o keystore do SO. O keystore está ligado à conta do SO, não ao utilizador da aplicação:

- Todos os operadores na mesma conta Windows: qualquer processo dessa conta desprotege a chave via DPAPI. RBAC e `CASE_MEMBER` são contornáveis lendo o disco.
- Operadores em contas diferentes: o segundo não consegue abrir o vault ([CryptProtectData](https://learn.microsoft.com/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata)).
- Reinstalação do SO ou perda do perfil: **perda definitiva da evidência**. A recuperação de chave está apenas como "definir antes de produção".

**Proposta.** Hierarquia por caso, com a membership imposta por criptografia:

```text
password ──Argon2id──► KEK_user ─┐
OS keystore (fator do dispositivo)┴─► chave privada do utilizador
                                          └─► CaseKey (embrulhada para cada membro)
chave pública de recuperação offline ─────► CaseKey (cópia de recuperação)
CaseKey ──HKDF──► K_vault ──► DEK por objeto ──► segmentos
              └─► K_db (base do caso)
```

- Um `ADMIN` gere contas sem ganhar acesso ao conteúdo.
- Destruir todas as cópias da `CaseKey` dá apagamento criptográfico por caso.
- A chave de recuperação é gerada no bootstrap, guardada fora da máquina e **testada** antes do primeiro caso real.

**Trade-off.** Mais complexo do que uma vault key única. Aceito-o porque migrar esta hierarquia com evidência real já selada é muito caro. **Limite:** remover um membro impede acessos futuros, mas não apaga chaves que ele já tenha obtido.

**Cifra de ficheiros grandes.** O ADR-007 fala em "nonce único por objeto". Uma operação AES-GCM está limitada a 2³⁹−256 bits, cerca de 64 GiB ([NIST SP 800-38D](https://csrc.nist.gov/pubs/sp/800/38/d/final)), e só autentica no fim. Fixar cifra segmentada (construção tipo STREAM, segmentos de 1 MiB, índice e marcador de último segmento autenticados). Usar uma construção existente, por exemplo [Tink Streaming AEAD](https://developers.google.com/tink/streaming-aead), nunca uma própria.

### 2.2 B2 — Ledger de custódia

**Problema.** Testei em SQLite o esquema proposto abaixo, que é mais forte do que o do ERD por já incluir sequência. Mesmo assim, a hash chain sozinha não chega:

| Ataque | Resultado |
|---|---|
| UPDATE/DELETE pela aplicação | bloqueado por trigger |
| Alterar um evento intermédio | detetado |
| Remover os triggers e apagar os últimos eventos | **não detetado: a chain valida como OK** |
| O mesmo, comparado com checkpoint externo | detetado |

Repor um backup antigo da base tem o mesmo efeito. Os checkpoints assinados ficam na mesma máquina, com a chave no mesmo keystore, por isso não protegem contra o insider do próprio threat model.

Faltam também: número de sequência (ordenar por `occurred_at` é ambíguo e depende do relógio), forma canónica do que é hashed, separação de domínio e a tabela de checkpoints.

**Proposta.**

```sql
CREATE TABLE custody_event (
  case_id     TEXT    NOT NULL,
  seq         INTEGER NOT NULL CHECK (seq >= 1),
  id          TEXT    NOT NULL UNIQUE,
  payload_jcs TEXT    NOT NULL,   -- JSON canónico, RFC 8785
  prev_hash   TEXT    NOT NULL,   -- 64 zeros no primeiro evento
  event_hash  TEXT    NOT NULL,   -- SHA-256("forensight/custody/v1\0" || JCS([case_id, seq, payload_jcs, prev_hash]))
  PRIMARY KEY (case_id, seq)
) STRICT;
```

- Triggers contra `UPDATE`, `DELETE` e inserções que quebrem `seq`/`prev_hash`. Evitam erros; a prova vem da chain com âncora.
- **Âncora externa obrigatória** em: selagem da sessão, exportação e fecho do caso. No mínimo `seq` + `event_hash` impressos no relatório e exportados em ficheiro assinado.
- Opcional: timestamp [RFC 3161](https://www.rfc-editor.org/rfc/rfc3161) por ficheiro de pedido, levado a uma máquina com rede. É compatível com air-gap.
- A garantia a declarar é: *"adulteração detetável até ao último checkpoint externo"*. Nada mais forte.

Canonicalização: [RFC 8785 (JCS)](https://www.rfc-editor.org/rfc/rfc8785).

### 2.3 B3 — SQLite em claro

**Problema.** `ARTIFACT.normalized_json` e o índice FTS5 contêm mensagens, contactos e localizações. O vault é cifrado; a base fica só em "protected application data directory". O release gate do `08-TEST-PLAN` §7 fala em vault e temporários, mas não na base. O ERD tenta compensar ao proibir a indexação de conteúdo pessoal, o que inutiliza o FR-013.

**Proposta.** Cifrar a base e indexar o conteúdo. Dividir em:

- `app.db`: utilizadores, dispositivos vistos, auditoria administrativa, índice mínimo de casos.
- `cases/<caseId>/case.db`: sessões, evidência, artefactos, FTS e custódia, cifrada com `K_db`.

Ganhos: arquivo e exportação de um caso inteiro, apagamento por caso, contenção de corrupção. **Custos:** pesquisa entre casos deixa de ser trivial (não está no MVP) e as migrações correm por base. Evitar transações entre as duas: com WAL, um commit sobre bases `ATTACH` não é atómico no conjunto ([SQLite](https://www.sqlite.org/lang_attach.html)). O driver JDBC com cifra tem de ser validado no spike.

### 2.4 B4 — Estados e autorização

**Problema.** O PRD §9 lista `DRAFT → AUTHORIZED → PLANNED`. Mas o grant está ligado ao `planHash`, e a DF-009.1 diz que o plano fica imutável após aprovação. Autorizar primeiro é aprovar algo que ainda não existe. Faltam ainda estados para cancelamento e crash.

**Proposta.**

```mermaid
stateDiagram-v2
  [*] --> DRAFT
  DRAFT --> PLANNED: plano congelado e hashed
  PLANNED --> DRAFT: alteração invalida o plano
  PLANNED --> AUTHORIZED: aprovação do planHash
  AUTHORIZED --> PLANNED: autorização expirada
  AUTHORIZED --> RUNNING: grant de uso único
  RUNNING --> COMPLETED
  RUNNING --> PARTIAL
  RUNNING --> FAILED
  RUNNING --> CANCELLING
  CANCELLING --> CANCELLED
  RUNNING --> INTERRUPTED: crash ou worker morto
  CANCELLING --> INTERRUPTED
  INTERRUPTED --> PARTIAL: reconciliação com objetos selados
  INTERRUPTED --> FAILED: reconciliação sem objetos
```

`INTERRUPTED` nunca passa a `COMPLETED`.

**Autorização como entidade**, não como `authorized_at`: tipo (ordem judicial, consentimento, política interna), referência, entidade emissora, emissão, **validade**, âmbito, documento anexo e respetivo hash. O sistema bloqueia aquisições fora de validade ou de âmbito. É relevante para Moçambique (secção 5). Permitir, por política, que o aprovador seja diferente do operador.

### 2.5 B5 — Versões

| Componente | Baseline | Proposta | Motivo |
|---|---|---|---|
| Spring Boot | 3.x | **4.2.x** | [3.5.16 foi a última release OSS](https://spring.io/blog/2026/06/25/spring-boot-3-5-16-available-now/) da linha 3.x; [4.2.0 saiu em novembro](https://spring.io/blog/2026/11/19/spring-boot-4-2-0-available-now/) |
| Java | 21 | **25 LTS** | Projeto novo, sem motivo para arrancar numa LTS anterior |

Evitar a 4.0: o suporte OSS termina este mês.

## 3. Lacunas de domínio forense

### 3.1 O que o ADB autorizado realmente extrai

Desde o Android 12, `adb backup` exclui os dados das apps com target API 31 ou superior, salvo se forem `debuggable` ([Android Developers](https://developer.android.com/about/versions/12/behavior-changes-12)). Expectativa honesta sem root:

| Fonte | Expectativa |
|---|---|
| Armazenamento partilhado (fotos, vídeos, documentos, downloads) | Sim |
| Propriedades, pacotes instalados, `dumpsys`, bugreport | Sim, varia por fabricante |
| SMS, chamadas, contactos por content providers | Incerto; **validar em laboratório** |
| Dados privados de apps (WhatsApp, Signal, etc.) | Não |
| Exportações feitas pelo próprio utilizador | Sim, via importação |

**Consequência.** Como aquisição pura, o 0.2 é modesto. O valor diferenciador inicial está em **importar, preservar, analisar e relatar com proveniência demonstrável**. O PRD deve publicar esta tabela.

**Decisão em falta (novo ADR):** um agente APK visível, consentido e removido no fim aumentaria a cobertura. O ADR-009 só proíbe instalação furtiva. Recomendo **não** incluir no 0.2 e decidir com dados do laboratório, porque altera o dispositivo.

### 3.2 Impacto no dispositivo

A baseline protege o artefacto depois de adquirido, mas não regista o que a aquisição muda no telefone: autorização da chave ADB, logs, ecrã ligado, possível cópia temporária. Adicionar `DEVICE_INTERACTION` com cada comando enviado, hora, código de saída e impacto conhecido. Incluir no J3 uma checklist de isolamento de rede contra remote wipe.

### 3.3 Tempo

A timeline depende de um facto que ninguém recolhe: o desvio do relógio do dispositivo. Registar no início e no fim da sessão a hora do dispositivo, o timezone, a hora da workstation, o método e a incerteza. Guardar por artefacto o valor original em bruto, a precisão e a origem do timezone. Nunca corrigir em silêncio.

### 3.4 Hash na origem

O hash atual nasce na ingestão. Quando existir `sha256sum` no dispositivo, calcular também na origem e comparar. Guardar `hash_origin = DEVICE_AND_HOST | HOST_ONLY`. Fecha parte da limitação que o próprio princípio 5 do README reconhece.

### 3.5 SQLite como evidência

O formato mais importante tem uma armadilha: abrir a base pode alterá-la. Quando a última ligação fecha, o SQLite faz checkpoint e apaga o WAL; e separar a base do WAL pode perder transações confirmadas ([sqlite.org/wal](https://www.sqlite.org/wal.html)). Requisitos novos:

- adquirir e tratar `db`, `-wal`, `-shm` e `-journal` como **um conjunto**;
- analisar sempre uma cópia descartável;
- distinguir registos vivos, registos só no WAL e registos recuperados de freelist, com rótulo de confiança;
- não usar `immutable=1` como atalho sem reportar que o WAL ficou de fora.

### 3.6 Normas e interoperabilidade

Nenhum documento referencia normas. Mapear requisitos para [ISO/IEC 27037](https://www.iso.org/standard/44381.html), ISO/IEC 27041–27043 e [NIST SP 800-101r1](https://csrc.nist.gov/pubs/sp/800/101/r1/final). Prever exportação em [CASE/UCO](https://caseontology.org/) no FR-019, e validação diferencial dos parsers contra ferramentas abertas (ALEAPP, Autopsy) e datasets públicos.

## 4. Arquitetura

### 4.1 Java + Rust + Python + Tauri

O ADR-004 é a decisão mais cara do projeto. Em desktop sem HTTP, o Spring Boot perde parte do que o justifica e acrescenta runtime, arranque, assinatura de binários nativos por plataforma e um salto extra de IPC.

| Opção | A favor | Contra |
|---|---|---|
| **A. Java + Rust, sem Python** | Domínio na tua stack mais forte; Modulith, migrações, relatórios | Dois runtimes, IPC, instalador maior |
| B. Só Rust | Um runtime, menos IPC, tecnicamente mais simples em desktop | Todo o domínio numa linguagem fora da tua stack principal |
| C. Java + Rust + Python (atual) | Bibliotecas de análise | Terceiro runtime sem nenhum FR que o exija |

**Decidido: B, pelo ADR-013.** Texto original, mantido como registo: *recomendação A, condicionada a um spike de duas semanas (DF-000).* Limites propostos, a ajustar no hardware mínimo:

- login disponível em ≤ 4 s (p95) a frio;
- ≤ 500 MB de RSS em repouso, no total;
- instalador ≤ 250 MB com runtime `jlink`;
- pacote assinado a arrancar em Windows limpo sem Java;
- `kill -9` no Java não deixa workers órfãos nem sessões `COMPLETED`.

Se falhar dois ou mais, mudar para B **antes** de escrever domínio.

### 4.2 Quem detém o vault

Os documentos contradizem-se: o C4 dá a chave ao Host e ao Java, mas quem escreve no vault é o Device Runtime e quem lê são os Workers. Ninguém diz como a chave lá chega. Além disso, o `ProcessBuilder` do Java só gere os três streams padrão, por isso não consegue passar descritores extra aos workers.

**Proposta:** um único binário Rust, `forensight-runtime`, com três modos.

```mermaid
flowchart LR
  UI[React] --> Host[Tauri Host]
  Host <-->|NDJSON| CP[Java Control Plane]
  CP -->|único escritor| DB[(app.db / case.db cifradas)]
  CP <-->|NDJSON| BR[Runtime: broker]
  BR -->|único com chaves| V[(Vault)]
  BR <-->|stream de bytes| ACQ[Runtime: worker de aquisição]
  BR <-->|stream de bytes| PAR[Runtime: worker de parsing]
  ACQ <-->|USB| D[Dispositivo]
```

- Só o broker tem chaves e acesso ao vault. Os workers recebem e devolvem bytes por pipes.
- O Java não precisa de assinar o grant: o pipe já autentica o par. Basta grant de uso único, ligado a `sessionId`, `planHash`, provider, dispositivo e expiração, com hash registado na custódia.
- Morte do pai: Job Objects no Windows, EOF em stdin e `PR_SET_PDEATHSIG` em Linux, EOF em macOS.

**Limite honesto:** malware a correr na mesma conta do SO continua a poder atacar estes processos.

### 4.3 Vault e selagem

- **Nome do objeto:** trocar o caminho derivado do SHA-256 por ID aleatório dentro do namespace do caso. O hash no nome permite confirmar a presença de ficheiros conhecidos sem decifrar, e a deduplicação entre casos impede o apagamento criptográfico.
- **Staging cifrado desde o primeiro byte.**
- **Atomicidade:** hoje há uma janela entre mover o ficheiro (passo 5) e marcar `sealed` (passo 8). Usar journal com passos idempotentes: `STAGING → HASHED → MOVED → SEALED`. Inserir a evidência e o evento de custódia **na mesma transação**. No arranque, reconciliar órfãos dos dois lados.
- **Durabilidade por SO:** `F_FULLFSYNC` em macOS e `MOVEFILE_WRITE_THROUGH` em Windows. `fsync` genérico não chega.
- **Verificação:** reler do disco, decifrar e recalcular; não reutilizar o hash calculado na escrita.

### 4.4 ADB contradiz "nenhuma porta TCP"

O ADR-005 e o plano de testes exigem zero sockets à escuta. O servidor `adb` oficial liga-se à porta local 5037 ([documentação](https://developer.android.com/tools/adb)), e qualquer processo local lhe pode dar ordens.

**Recomendação:** falar ADB diretamente por USB em Rust, avaliando a crate [`adb_client`](https://github.com/cocool97/adb_client), que suporta USB sem servidor. Validar no spike com três fabricantes e com drivers Windows. **Alternativa:** usar o binário oficial, registar a exceção num ADR e detetar conflito com um servidor já ativo.

### 4.5 Sandbox dos parsers

"Restricted child processes" não é implementável tal como está: cada SO tem mecanismos diferentes. **Recomendação:** compilar os parsers para WebAssembly e correr em [Wasmtime](https://docs.wasmtime.dev/security.html) dentro de um processo filho. Dá o mesmo modelo nos três SO: sem rede, sem filesystem, memória e instruções limitadas. **Trade-off:** menor desempenho e bibliotecas nativas a portar; medir com o parser SQLite no spike. Acrescentar mecanismos do SO como segunda camada no hardening.

### 4.6 Contratos

- **`openapi.yaml` descreve um transporte que o ADR-005 proíbe**, sem schemas e com `servers: http://127.0.0.1`. Substituir por JSON Schema como fonte única, com geração de tipos TS, Java e Rust.
- **Resultados de parsing não cabem no canal** de 1 MiB por mensagem quando há milhões de artefactos. O parser escreve um ficheiro derivado no vault e o Java importa-o em lotes.
- `acquisition.start` não transporta o grant, embora §4 o exija, e repete `scope`, que devia vir apenas do plano.
- `async fn` num trait não é compatível com `dyn`; o Provider Registry não compila como descrito. Usar `async-trait` ou um enum de providers.
- Falta definir backpressure, heartbeat, retoma por `sequence` e idempotência por `requestId`.
- Sem HTTP não há filtros do Spring Security: o contexto de identidade tem de ser imposto no dispatcher IPC. Testar que nenhum comando é executado sem sessão.

## 5. Enquadramento legal

*Não sou jurista; confirmar com advogado em cada jurisdição.*

- **Portugal.** O doc 07 cita a Lei 58/2019. Para autoridades competentes em matéria penal aplica-se a [Lei 59/2019](https://diariodarepublica.pt/dr/detalhe/lei/59-2019-123815983). O regime depende do cliente: polícia ou empresa privada.
- **Moçambique** não é mencionado. A Lei 14/2026 (Crimes Cibernéticos) está em vigor desde 29 de setembro. Segundo o [guia da PLMJ](https://www.plmj.com/xms/files/07_Guias_e_Manuais/2026/Regime_Juridico_da_Seguranca_Cibernetica.pdf):
  - art. 21.º: a pesquisa exige, em regra, despacho judiciário com validade máxima de 30 dias;
  - art. 22.º: apreensões pelo órgão de investigação criminal são validadas em 72 horas;
  - art. 8.º: criminaliza distribuir programas *destinados* a acesso ilegítimo, o que reforça o ADR-009.

  Os dois primeiros tornam-se requisitos: validade da autorização e alerta de prazo de validação, configuráveis por jurisdição.
- **UE, Cyber Resilience Act.** Se o produto for colocado no mercado da UE, é provável que esteja abrangido. A [notificação de vulnerabilidades exploradas](https://digital-strategy.ec.europa.eu/en/policies/cra-reporting) já se aplica desde 11 de setembro de 2026; o resto aplica-se a partir de 11 de dezembro de 2027. Criar processo de gestão de vulnerabilidades e período de suporte.

## 6. Inconsistências entre documentos

| Onde | Problema | Correção |
|---|---|---|
| Todos | "Desktop Forensics", `com.acme.forensics` | Unificar em ForenSight e package próprio |
| README | Refere `.claude/CLAUDE.md`, que não existe; a pasta também não é repositório git | Criar ambos antes do DF-001 |
| README §4 vs contratos §5 | 5 estados contra 8; `not_attempted` e `failed` não existem nos contratos | Separar *capability* de *resultado por item* |
| PRD §3/§10 vs §7/§12 | Relatório e timeline são objetivos do MVP, mas P1 e release 0.3 | Ver roadmap, secção 8 |
| FR-008 (P0) | Importação sem épico, comando, endpoint ou teste | Novo épico; é a base do 0.1 |
| FR-016, FR-018, FR-019 | FR-016 sem história própria; FR-018/019 sem épico | Adicionar ao backlog |
| FR-005, J1 | Finalidade e classificação não existem no ERD | Adicionar |
| ERD | `EVIDENCE_OBJECT` exige sessão e dispositivo; uma importação não tem dispositivo | Generalizar para `INGEST_SESSION` com `source_type` |
| ERD | Índice sobre `ACQUISITION_SESSION.created_at`, coluna inexistente | Adicionar coluna |
| ERD | Sem tabelas para plano, itens do plano, autorização, checkpoint, exportação, chaves embrulhadas ou journal | Adicionar; ACQ-003 não é persistível sem itens |
| C4 vs monorepo | `Proc → DB` no diagrama; o Java é a fonte de verdade nos textos | Só o Java escreve na base |
| CASE-001 | Testa reabertura de caso, não prevista no PRD | Definir a regra: reabrir exige motivo e evento |
| Contratos §2 | Sem login, logout, bloqueio, gestão de utilizadores, fecho de caso, importação ou listagem de evidência | Completar |
| DF-010 | Depende só de DF-005, mas o processamento gera custódia | Adicionar DF-006 |
| DF-012.1 | "Relatório reproduzível" com hora de geração | Reprodutível = JSON canónico sem hora de geração; o PDF é uma representação |
| Contratos §3 | Host regista crash do Java, mas a auditoria pertence ao Java | Journal local do Host, importado no arranque seguinte |

## 7. Requisitos a adicionar

| ID | Requisito | Prioridade |
|---|---|---|
| FR-020 | Autorização com validade, âmbito e documento; bloqueio fora de prazo | P0 |
| FR-021 | Resultado por item do plano, incluindo `NOT_ATTEMPTED` | P0 |
| FR-022 | Registo de interações com o dispositivo | P0 |
| FR-023 | Registo do desvio de relógio | P0 |
| FR-024 | Recuperação de chave offline, testada | P0 |
| FR-025 | Âncora externa da custódia | P0 |
| FR-026 | Backup e restauro de caso com verificação | P1 |
| FR-027 | Verificador independente do pacote exportado (CLI separada) | P1 |
| FR-028 | Bookmarks e notas do examinador, separados da evidência | P1 |
| NFR | Metas de desempenho em hardware mínimo definido: débito de ingestão, pesquisa com 5 M de artefactos, RAM máxima | P0 |

O FR-027 tem retorno alto: permite à outra parte verificar a evidência sem confiar no produto.

## 8. Roadmap proposto

O plano atual só junta vault, custódia e dispositivo no DF-009 e deixa assinatura e multiplataforma para o fim. Proponho validar risco primeiro e entregar uma fatia vertical sem USB.

| Fase | Conteúdo | Critério de saída |
|---|---|---|
| **DF-000 Spike** (2 semanas) | IPC e empacotamento Java; ADB por USB; cifra segmentada; parser SQLite em WASM; driver SQLite cifrado | Limites de 4.1 medidos; ADRs fechados |
| **0.1 Fatia vertical** | Login, caso, **importar ficheiro**, cifrar, selar, verificar, custódia ancorada, relatório JSON, verificador CLI | Matar o processo em cada passo da selagem nunca gera falso sucesso |
| **0.2 Android** | Descoberta, plano, autorização, aquisição, impacto, relógio | 3 fabricantes × 2 versões de Android no laboratório |
| **0.3 Análise** | Parsers, pesquisa, timeline, PDF | Comparação com ferramenta de referência |
| **0.4 Hardening** | macOS e Linux certificados, pentest, backup | Release gates do doc 08 |
| **1.0+** | iOS, CASE/UCO | — |

**Plataformas:** CI compila nos três SO desde o início, mas só **Windows x64** é certificado até 0.3. Para uma equipa pequena, certificar três SO em paralelo custa mais do que vale nesta fase. Confirmar com o primeiro cliente. **Assinatura e SBOM** entram no 0.1, não no fim.

## 9. ADRs

**Rever:** 005 (fim do OpenAPI, exceção ADB), 006 (sem nomes por hash, base por caso, cifra), 007 (hierarquia por caso, cifra segmentada), 010 (sequência, JCS, âncora), 011 (WASM).

**Criado:** 013 Rust em todo o backend local.

**Criar:** 014 broker único do vault · 015 recuperação de chaves · 016 transporte ADB · 017 agente Android visível · 018 modelo temporal · 019 plataforma certificada inicial.

## 10. Testes a adicionar

- `CUST-002` truncagem da cauda e rollback da base detetados por checkpoint externo.
- `KEY-001` não-membro não decifra um caso, mesmo com acesso ao disco.
- `KEY-002` recuperação completa numa máquina nova.
- `SEAL-001` matar o processo em cada transição do journal; reconciliação correta.
- `DB-001` nenhuma string conhecida da fixture aparece em claro no disco (bases, WAL, temporários, logs).
- `SQL-001` conjunto db+WAL mantém os hashes; registos só no WAL são reportados.
- `IPC-001` nenhum comando executa sem sessão autenticada.
- `PROC-003` morte do Java termina todos os workers.
- `AUTH-002` aquisição bloqueada com autorização expirada ou fora de âmbito.
- `TIME-001` desvio de relógio preservado e apresentado.

## 11. Decisões tomadas

1. **Cliente inicial:** polícia.
2. **Mercado inicial:** Moçambique.
3. **Backend:** Rust, sem spike comparativo com Java (ADR-013).
