# Backlog — ForenSight

**Versão:** 2.1, alinhado com o ADR-013.
Prioridade: P0 = bloqueia o MVP (0.1 + 0.2); P1 = primeira release utilizável; P2 = evolução.

## Antes de começar

| Item | Responsável | Bloqueia |
|---|---|---|
| Confirmação do ADR-019 | Cliente | Certificação |
| Lista dos modelos mais apreendidos, SO das workstations e hardware | Cliente | DF-009, metas de desempenho |
| Responsável pela chave de recuperação e pelos checkpoints | Cliente | Piloto |

## Estimativa da 0.1

Condição 2 do ADR-013. Valores em dias de trabalho, preenchidos por Xavier e congelados antes do DF-001. **Domínio** é o código em `crates/domain` e `crates/app-services`, com os seus testes; tudo o resto, incluindo a interface, é **resto**. Âmbito acrescentado depois de congelar entra em linhas novas e não conta como desvio.

**Congelada em:** 2026-12-23. São 8 dias de trabalho de Xavier (decidir, rever e testar), com agentes a escrever o código; valor proposto pelo Claude e aceite por Xavier. Não inclui a espera pelo certificado de assinatura. Estimada só no total: as linhas por história servem para registar os valores reais.

**Limite da condição 2:** mais de 12 dias no total, com mais de metade do desvio em domínio.

| História | Definido em 2026-12-23 | Domínio, estimado | Resto, estimado | Domínio, real | Resto, real |
|---|---|--:|--:|--:|--:|
| DF-001.1 Workspace e CI | — | | | | |
| DF-001.2 Instalador | — | | | | |
| DF-002.1 Biblioteca de protocolo | — | | | | |
| DF-002.2 Ciclo de vida | — | | | | |
| DF-003.1 Hierarquia e recuperação | Chaves verificadas, restauro de membros | | | | |
| DF-003.2 Objetos segmentados e journal | — | | | | |
| DF-004.1 Bases cifradas | Número de caso neutro em `app.db` | | | | |
| DF-004.2 Ledger | Ancoragem declarada, eventos por ancorar | | | | |
| DF-005.1 Autenticação | Reposição de conta, verificação de chaves | | | | |
| DF-005.2 Casos e permissões | Tabela de permissões, mínimo de dois membros, visibilidade | | | | |
| DF-007.1 Importar | Confirmação do plano, anulação | | | | |
| DF-007.2 Verificar | — | | | | |
| DF-008.1 Exportação | Relatório declara anulações e eventos por ancorar | | | | |
| DF-008.2 `forensight-verify` | — | | | | |
| **Total** | | **3** | **5** | | |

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
| DF-009 Descoberta Android | 0.2 | P0 | Identificação e capacidades | DF-002, DF-000 (spike 002) |
| DF-010 Aquisição Android | 0.2 | P0 | Plano, aprovação, grant, itens, impacto, relógio | DF-007, DF-009 |
| DF-011 Processamento | 0.3 | P1 | Sandbox e parsers | DF-007 |
| DF-012 Pesquisa e timeline | 0.3 | P1 | FTS, filtros, tempo, notas | DF-011 |
| DF-013 PDF e backup | 0.3 | P1 | Relatório PDF, backup e restauro | DF-008, DF-012 |
| DF-014 Hardening e plataformas | 0.4 | P1 | macOS, Linux, sandbox do SO, retenção, pentest | DF-010, DF-013 |
| DF-015 iOS e interoperabilidade | 1.x | P2 | Pairing/backups, CASE/UCO | DF-010, DF-011 |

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

## DF-001 — Fundação

### DF-001.1 Workspace e CI
**Aceitação**
- Estrutura igual a `docs/05-MONOREPO.md`; `.claude/CLAUDE.md` atualizado com os comandos de build e teste.
- fmt, clippy, testes, `cargo-deny`, lint e typecheck de TypeScript na CI.
- Build em Windows, Linux e macOS; testes em Windows e Linux.
- A CI falha se `domain/*` depender de Tauri, SQLite, Tokio ou `platform/*`.
- A CI falha se surgir `unsafe` fora das crates permitidas.

### DF-001.2 Instalador
**Aceitação**
- Instalador Windows assinado, SBOM e manifesto de componentes.
- Instala e arranca numa máquina limpa sem rede.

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

## DF-011 — Processamento
**Aceitação**
- Interface e limites do spike 001 reimplementados com qualidade de produto; o código do spike não é copiado sem revisão.
- SQLite com WAL e `-journal`, JSON, XML, plist e EXIF.
- Origem de cada registo sempre visível.
- Fuzzing guiado por cobertura na CI.

## DF-012 — Pesquisa e timeline
**Aceitação**
- Pesquisa de conteúdo na base cifrada do caso.
- Timeline com valor bruto, timezone, precisão e desvio.
- Bookmarks e notas separados da evidência.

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
- Apenas pairing, backups e serviços documentados.
- Exportação CASE/UCO validada com as ferramentas da comunidade.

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
| FR-012 | DF-011 | PROC-001, PROC-002, SQL-001, SQL-002 |
| FR-013 | DF-012 | SEARCH-001 |
| FR-014 | DF-012 | TL-001 |
| FR-015 | DF-008, DF-013 | REPORT-001, REPORT-002, EXPORT-001 |
| FR-016 | DF-007 | EVD-003 |
| FR-017 | DF-015 | A definir |
| FR-018 | DF-014 | A definir |
| FR-019 | DF-015 | A definir |
| FR-021 | DF-010 | ACQ-003 |
| FR-022 | DF-010 | ACQ-004 |
| FR-023 | DF-010 | TIME-001 |
| FR-024 | DF-003 | KEY-002, KEY-004 |
| FR-025 | DF-004, DF-008 | CUST-002, CUST-003, CUST-004 |
| FR-026 | DF-013 | BACKUP-001 |
| FR-027 | DF-008 | EXPORT-002 |
| FR-028 | DF-012 | A definir |
| FR-032 | DF-007 | IMP-002 |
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
