# PRD — ForenSight

**Versão:** 2.1
**Data:** 2026-12-23
**Estado:** Baseline para MVP, sujeita às condições do README
**Primeiro cliente:** polícia (órgão de investigação criminal), Moçambique

## 1. Resumo executivo

ForenSight é uma aplicação desktop para aquisição autorizada, preservação, processamento e análise de evidência digital de smartphones. Opera localmente, sem cloud, com armazenamento cifrado e cadeia de custódia verificável por terceiros.

O MVP não pretende igualar as ferramentas comerciais em aquisição avançada. O valor inicial está em **importar, adquirir pelo que é suportado, preservar, analisar e relatar com proveniência demonstrável**.

**Fronteira do sistema:** o ForenSight extrai dados, analisa-os e cria relatórios. Não interpreta nem aplica leis, não valida autorizações e não controla prazos legais. Essas decisões são humanas e ficam fora do produto.

## 2. Problema

Equipas de investigação necessitam de:
- trabalhar com dados sensíveis sem os enviar para cloud;
- preservar evidência original e demonstrar a sua integridade a terceiros;
- operar com conectividade limitada, energia instável e hardware modesto;
- conhecer previamente as capacidades e limitações de cada método de aquisição.

## 3. Objetivos e métricas

### Objetivos do MVP (0.1 + 0.2)
- Importar ficheiros, backups e exportações com hash, cifra e custódia.
- Registar operador, âmbito, finalidade e referência da autorização, em texto livre.
- Identificar dispositivos Android e mostrar capacidades observadas sem iniciar aquisição.
- Adquirir Android por ADB previamente ativado e autorizado, com plano aprovado, progresso, cancelamento e resultado por item.
- Selar evidência num repositório local cifrado e verificá-la posteriormente.
- Produzir relatório JSON com metodologia, limitações, hashes e custódia, verificável por uma ferramenta independente.

### Objetivos da 0.3
- Analisar SQLite (com WAL), JSON, XML, plist e EXIF.
- Pesquisar artefactos, construir timeline e gerar relatório PDF.

### Métricas de qualidade
- 100% das aquisições com operador identificado e plano aprovado.
- 100% dos objetos ingeridos com hash e proveniência.
- 100% das alterações de estado relevantes na custódia ou na auditoria.
- Zero chamadas de rede externas em operação.
- Zero modificação do conteúdo original preservado.
- Zero omissões silenciosas: tudo o que não foi lido gera aviso.
- Taxa de sucesso de aquisição por combinação exata de dispositivo/OS/método.

## 4. Não objetivos do MVP

- Desbloquear dispositivos ou contornar PIN, biometria, Activation Lock, FRP ou equivalentes.
- Explorar vulnerabilidades, usar exploits ou instalar componentes furtivos.
- Prometer full-file-system ou physical acquisition.
- Garantir a recuperação de dados eliminados.
- Aceder a contas ou dados na cloud a partir do dispositivo.
- Intercetar comunicações.
- Interpretar ou aplicar leis, validar autorizações ou controlar prazos legais.
- Sincronização cloud, servidor central ou gestão remota de casos.
- Reconhecimento facial ou classificação automática por ML.
- Suporte de todos os modelos e versões.

### O que a aquisição Android consegue sem root

| Fonte | Expectativa |
|---|---|
| Armazenamento partilhado (fotos, vídeos, documentos, downloads) | Sim |
| Propriedades, pacotes instalados, `dumpsys`, bugreport | Sim, varia por fabricante |
| SMS, chamadas e contactos por content providers | Incerto; validar em laboratório |
| Dados privados de apps (WhatsApp, Signal, etc.) | Não |
| Exportações feitas pelo utilizador ou titular | Sim, por importação |

Desde o Android 12, `adb backup` exclui os dados das apps com target API 31 ou superior, salvo se forem `debuggable` ([Android Developers](https://developer.android.com/about/versions/12/behavior-changes-12)). Esta tabela deve acompanhar o material comercial.

## 5. Personas

1. **Operador forense:** cria casos, adquire e importa.
2. **Examinador:** analisa artefactos e produz relatórios.
3. **Responsável de laboratório:** aprova planos, controla acessos e gere retenção.
4. **Revisor/auditor:** consulta evidência, custódia e relatórios sem alterar nada.
5. **Administrador de workstation:** instala, atualiza e gere contas, **sem acesso ao conteúdo dos casos**.

Destinatários fora do sistema: quem recebe os relatórios e pacotes exportados, com o verificador independente.

## 6. Jornadas principais

### J1 — Criar caso
1. O operador autentica-se localmente.
2. Cria o caso com referência, descrição, número de processo opcional e classificação.
3. O sistema gera identificador imutável, chave do caso e evento de custódia inicial.

### J2 — Importar evidência
1. O operador seleciona ficheiros ou uma pasta e descreve a origem.
2. O sistema cifra, calcula hash, sela e regista a custódia.

### J3 — Descobrir dispositivo
1. O operador isola o dispositivo da rede, segundo a checklist, e liga-o por USB.
2. O sistema mostra apenas os metadados disponibilizados pela interface autorizada e as capacidades observadas.
3. Nenhuma aquisição começa automaticamente.

### J4 — Planear, aprovar e adquirir
1. O operador associa dispositivo e caso, escolhe método e âmbito e, se quiser, indica finalidade e referência da autorização.
2. O sistema gera um plano imutável com hash.
3. O plano é aprovado. Por política, o aprovador pode ter de ser diferente do operador.
4. O sistema regista o desvio do relógio e executa, registando cada interação com o dispositivo.
5. Cada item recebe um resultado explícito. A evidência é selada.

### J5 — Analisar
1. O examinador seleciona evidência; o processamento corre em sandbox sobre bytes só de leitura.
2. Artefactos ficam ligados ao objeto e à localização de origem.

### J6 — Relatar e exportar
1. O utilizador escolhe relatório ou pacote de evidência e seleciona o que incluir.
2. O sistema mostra o conteúdo incluído e excluído.
3. A exportação exige reautenticação e cria uma âncora externa da custódia.

## 7. Requisitos funcionais

| ID | Requisito | Prioridade | Release |
|---|---|---|---|
| FR-001 | Criar, consultar, fechar, reabrir com motivo e arquivar casos | P0 | 0.1 |
| FR-002 | Autenticação local e perfis Operator, Examiner, Lab Manager, Reviewer, Admin | P0 | 0.1 |
| FR-003 | Descoberta de dispositivo sem aquisição automática | P0 | 0.2 |
| FR-004 | Matriz de capacidades e compatibilidade versionada | P0 | 0.2 |
| FR-005 | Registo de operador, âmbito, finalidade e referência da autorização (texto livre, sem validação) | P0 | 0.1 |
| FR-006 | Plano de aquisição imutável, aprovado antes da execução | P0 | 0.2 |
| FR-007 | Aquisição Android por métodos autorizados suportados | P0 | 0.2 |
| FR-008 | Importação de backups, exportações e ficheiros | P0 | 0.1 |
| FR-009 | Hash SHA-256, staging cifrado e preservação imutável | P0 | 0.1 |
| FR-010 | Cadeia de custódia append-only com sequência por caso | P0 | 0.1 |
| FR-011 | Cifra do vault e das bases, com chaves por caso | P0 | 0.1 |
| FR-012 | Análise de SQLite com WAL, JSON, XML, plist e EXIF | P1 | 0.3 |
| FR-013 | Pesquisa e filtros de artefactos, incluindo conteúdo | P1 | 0.3 |
| FR-014 | Timeline com timezone, precisão, desvio e origem explícitos | P1 | 0.3 |
| FR-015 | Relatório: JSON canónico (P0, 0.1) e PDF (P1, 0.3) | P0/P1 | 0.1/0.3 |
| FR-016 | Verificação de integridade on-demand | P0 | 0.1 |
| FR-017 | Aquisição iOS por pairing/backups/serviços suportados | P2 | 1.x |
| FR-018 | Gestão de políticas e retenção | P2 | 0.4 |
| FR-019 | Exportação interoperável em CASE/UCO | P2 | 1.x |
| FR-021 | Resultado por item do plano, incluindo `NOT_ATTEMPTED` | P0 | 0.2 |
| FR-022 | Registo de todas as interações com o dispositivo e impacto conhecido | P0 | 0.2 |
| FR-023 | Registo do desvio de relógio no início e no fim da sessão | P0 | 0.2 |
| FR-024 | Recuperação de chave offline, testada no bootstrap | P0 | 0.1 |
| FR-025 | Âncora externa da custódia em selagem de sessão, exportação e fecho | P0 | 0.1 |
| FR-026 | Backup e restauro de caso com verificação | P1 | 0.3 |
| FR-027 | Verificador independente do pacote exportado (CLI separada) | P0 | 0.1 |
| FR-028 | Bookmarks e notas do examinador, separados da evidência | P1 | 0.3 |

Os IDs FR-020, FR-029, FR-030 e FR-031 foram retirados na versão 2.1 e não são reutilizados.

## 8. Requisitos não funcionais

- **Offline:** todas as funções sem Internet; sem telemetria.
- **Segurança:** least privilege, cifra autenticada, RBAC imposto também pelas chaves, auditabilidade.
- **Integridade:** originais imutáveis; versões de parser registadas; custódia verificável fora do produto.
- **Portabilidade:** domínio independente do SO, da UI e do armazenamento.
- **Resiliência:** falha de energia em qualquer ponto nunca produz falso sucesso; retoma quando o método o permitir.
- **Idioma:** interface e relatórios em português de Moçambique; textos externalizados.
- **Acessibilidade:** teclado, contraste e labels semânticos.
- **Observabilidade:** logs estruturados locais, correlação por caso/sessão/job, sem conteúdo sensível.

### Metas de desempenho

Valores propostos, a confirmar com o hardware do cliente. Hardware mínimo assumido: 4 núcleos, 8 GB de RAM, SSD.

| Métrica | Meta | Referência |
|---|---|---|
| Ingestão (hash + cifra) | ≥ 150 MiB/s | Por medir no hardware mínimo |
| Parsing SQLite ponta a ponta | ≥ 50 MiB/s | 60–80 MiB/s no spike 001, em 2 vCPU, cache quente |
| RAM total em repouso | ≤ 400 MB | Por medir |
| RAM de um worker de parsing | ≤ 256 MiB | 29 MiB no spike 001 |
| Arranque até ao login (p95, a frio) | ≤ 3 s | Por medir |
| Pesquisa com 5 M de artefactos (p95) | ≤ 1 s | Por medir |

## 9. Regras de domínio

- Um `Case` não é apagado por utilizadores normais. Reabrir exige motivo e evento de custódia.
- `EvidenceObject` é imutável depois de selado.
- Uma sessão de ingestão é `IMPORT` ou `ACQUISITION`. Só a segunda exige dispositivo e plano.
- Estados: `DRAFT → PLANNED → AUTHORIZED → RUNNING → COMPLETED | PARTIAL | FAILED | CANCELLED`, com `CANCELLING` e `INTERRUPTED`. Diagrama no `04-ERD.md`.
- A autorização incide sobre o hash do plano. Alterar o plano invalida a aprovação.
- `INTERRUPTED` nunca passa a `COMPLETED`.
- `PARTIAL` é um resultado válido e distinto de `COMPLETED`.
- O utilizador decide o que entra num relatório ou pacote. O que ficar excluído é declarado.
- Timestamps guardam o valor original em bruto, UTC calculado, origem do timezone e precisão. Nenhuma correção é silenciosa.
- Resultados de parser são derivados; nunca alteram a evidência original.

## 10. Critérios de aceitação do MVP

1. Instalação limpa e execução offline em Windows 10/11 x64.
2. Criar utilizadores e caso; um não-membro não decifra o caso, mesmo com acesso ao disco.
3. Recuperar o acesso a um caso numa máquina nova com a chave offline.
4. Importar ficheiro, selar, verificar e exportar; o verificador independente confirma o pacote.
5. Matar o processo em cada passo da selagem sem produzir falso sucesso.
6. Bloquear aquisição sem plano aprovado ou fora do âmbito do plano.
7. Ligar Android com ADB autorizado; mostrar identificação e capacidades, sem adquirir.
8. Executar aquisição de amostra; apresentar resultado por item, erros, limitações, interações e desvio de relógio.
9. Interromper a aquisição e recuperar a sessão como parcial ou falhada.
10. Detetar truncagem e rollback da custódia com um checkpoint externo.
11. Confirmar ausência de tráfego externo e de portas TCP à escuta.

## 11. Pressupostos e riscos

| Risco | Mitigação |
|---|---|
| ADB extrai pouco em Androids recentes | Tabela da secção 4; foco em importação e proveniência; ADR-017 |
| Domínio em Rust fora da stack principal | Condições de reabertura do ADR-013 |
| Drivers USB variam por fabricante | Spike 002; matriz de laboratório |
| Falta de telefones representativos do mercado local | Obter junto do cliente a lista dos modelos mais apreendidos |
| Uso fora do enquadramento legal aplicável | Responsabilidade do cliente; fora do âmbito do sistema |

## 12. Release strategy

| Release | Conteúdo |
|---|---|
| **0.1** | Login, caso, importação, vault, custódia ancorada, relatório JSON, verificador |
| **0.2** | Descoberta e aquisição Android. Fecha o MVP e permite piloto controlado |
| **0.3** | Parsers, pesquisa, timeline, PDF, backup de caso |
| **0.4** | macOS e Linux certificados, retenção, pentest externo |
| **1.0** | Estabilidade, documentação operacional, validação independente |
| **1.x** | iOS, CASE/UCO |

Assinatura do instalador e SBOM existem desde a 0.1.
