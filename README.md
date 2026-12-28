# ForenSight

Plataforma desktop, offline, de aquisição autorizada e análise forense de dispositivos móveis. Primeiro cliente: polícia, em Moçambique.

**Baseline:** 2.1, 2026-12-23
**Estado:** documentação alinhada com o ADR-013 (backend em Rust). Spike 001 aprovado em Linux, macOS e Windows Server. Em aberto: spike 002 (ADR-016).

## Decisões de produto

- Desktop standalone, offline-first, sem dependência de cloud.
- Plataforma certificada até à 0.3: **Windows 11 x64**. macOS e Linux compilam na CI e são certificados na 0.4 (ADR-019).
- UI: Tauri 2 + React + TypeScript.
- Backend local: **Rust**, num workspace modular. Sem JVM; Python fora do MVP.
- Chaves e vault num processo separado (*broker*); parsers em WebAssembly.
- Storage: vault cifrado por objeto e SQLite cifrado por caso.
- Android primeiro; iOS numa fase posterior, por interfaces autorizadas e documentadas.
- Âmbito: extrair, analisar e relatar. O sistema não interpreta nem aplica leis; isso cabe às pessoas que o usam.
- Desbloqueio, bypass e exploração de vulnerabilidades não fazem parte do produto.

## Documentos

| Documento | Conteúdo |
|---|---|
| `docs/01-PRD.md` | Visão, personas, requisitos, critérios de aceitação e exclusões |
| `docs/02-C4.md` | Contexto, containers, componentes e deployment |
| `docs/03-ADRs.md` | Decisões arquiteturais e consequências |
| `docs/04-ERD.md` | Modelo relacional e regras de integridade |
| `docs/05-MONOREPO.md` | Estrutura de código, ownership e convenções |
| `docs/06-INTEGRATION-CONTRACTS.md` | Contratos UI/núcleo e IPC entre processos |
| `docs/07-SECURITY.md` | Threat model, chaves e custódia |
| `docs/08-TEST-PLAN.md` | Estratégia e matriz de testes |
| `docs/10-RELEASE.md` | Como publicar uma versão: chaves, certificado, instalador e provas |
| `docs/12-NATIVE-ANALYSIS.md` | Análise de ficheiros: o que falta face ao IPED, desenho e ordem |
| `docs/09-ARCHITECTURE-REVIEW.md` | Revisão que originou a baseline 2.0 (registo histórico) |
| `backlog/README.md` | Épicos, histórias, rastreabilidade e Definition of Done |
| `backlog/PROMPTS-DF-017.md` | Prompts para implementar a DF-017 e a DF-018 |
| `contracts/` | JSON Schemas e exemplos validados |
| `spikes/` | Experiências descartáveis e respetivos resultados |
| `docs/_historico/` | Baseline anterior |

`.claude/CLAUDE.md` contém as instruções para o Claude Code. Inclui os comandos de build, lint e teste.

## Princípios não negociáveis

1. Nunca modificar o artefacto original depois de adquirido.
2. Cada aquisição exige âmbito, plano aprovado, operador identificado e registo de custódia.
3. Não alegar que um método extrai dados que não foram efetivamente adquiridos.
4. Separar a **capacidade** de um método (`NOT_SUPPORTED`, `PERMISSION_DENIED`...) do **resultado** de cada item (`ACQUIRED`, `FAILED`, `NOT_ATTEMPTED`...).
5. O hash comprova a estabilidade do objeto a partir do momento em que foi calculado; não prova, isoladamente, a integridade do processo anterior.
6. Parsers processam dados hostis e correm isolados, com limites de CPU, memória e tempo.
7. Nenhum dado de evidência sai da máquina sem uma ação explícita e auditada.
8. Compatibilidade é declarada por modelo, versão do SO, estado de bloqueio, interface e método.
9. Um registo recuperado de espaço livre é um indício: aparece sempre rotulado e nunca misturado com os vivos.
10. A garantia da custódia é "adulteração detetável até ao último checkpoint externo". Nada mais forte.

## Como iniciar o trabalho

1. Continuar pela ordem do backlog, com a estimativa em `backlog/ESTIMATIVA-0.1.md`. Antes de cada épico: plano, ficheiros afetados, riscos e testes.

## Aviso de âmbito

Este pacote define uma ferramenta legítima de investigação digital. Não contém técnicas para contornar bloqueios, explorar vulnerabilidades, extrair dados sem autorização ou neutralizar mecanismos de segurança dos fabricantes.
# forensight
