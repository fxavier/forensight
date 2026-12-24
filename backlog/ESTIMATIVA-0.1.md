# Estimativa da release 0.1

Condição 2 do ADR-013. **Congelada em 2026-12-23,** antes do DF-001: a coluna "dias estimados" não se altera. Âmbito acrescentado depois entra em linhas novas e não conta como desvio.

São dias de trabalho de Xavier (decidir, rever e testar), com agentes a escrever o código. Total e distribuição propostos pelo Claude e aceites por Xavier. Não inclui a espera pelo certificado de assinatura.

O tipo é o predominante em cada história. **Domínio** é o código em `crates/domain` e `crates/app-services`, com os seus testes; tudo o mais, incluindo a interface, é **resto**.

**Limite da condição 2:** mais de 12 dias no total, com mais de metade do desvio em domínio.

| História | Tipo | Dias estimados | Dias reais |
|---|---|--:|--:|
| DF-001.1 Workspace e CI | resto | 0,5 | 0,25 |
| DF-001.2 Instalador | resto | 0,75 | 0,25 |
| DF-002.1 Biblioteca de protocolo | resto | 0,5 | 0,25 |
| DF-002.2 Ciclo de vida | resto | 0,5 | 0,25 |
| DF-003.1 Hierarquia e recuperação | resto | 0,5 | 0,25 |
| DF-003.2 Objetos segmentados e journal | resto | 0,75 | 0,25 |
| DF-004.1 Bases cifradas | resto | 0,5 | 0,25 |
| DF-004.2 Ledger | domínio | 0,5 | 0,25 |
| DF-005.1 Autenticação | domínio | 0,75 | 0,25 |
| DF-005.2 Casos e permissões | domínio | 0,75 | 0,25 |
| DF-007.1 Importar | domínio | 0,5 | 0,25 |
| DF-007.2 Verificar | resto | 0,25 | 0,25 |
| DF-008.1 Exportação | domínio | 0,5 | 0,25 |
| DF-008.2 `forensight-verify` | resto | 0,75 | 0,25 |
| Validação final (#21), linha acrescentada em 2026-12-24 | resto | sem estimativa | 0,25 |
| **Total** | 3 domínio + 5 resto | **8** | **3,75** (1,25 domínio + 2,5 resto) |

## Notas sobre os dias reais

- **Critério:** Xavier confirmou os valores em 2026-12-24, história a história, a partir de propostas do Claude baseadas nas horas do git e nas decisões registadas. Não houve registo de horas durante o trabalho. Cada valor é o tempo de Xavier, não o dos agentes, arredondado para cima ao quarto de dia: 0,25 quer dizer até 2 horas. O total é por isso um limite superior, e não serve para comparar histórias entre si.
- **Validação final:** já fazia parte da fatia, sem linha própria, e por isso conta no total. Não inclui o tempo que falta gastar com o certificado.
- **Condição 2:** não se verifica. O total está abaixo dos 12 dias e abaixo do estimado, em domínio e em resto.
- **DF-001.1:** 0,25, arredondado para cima ao quarto de dia. No git, vai do congelamento da estimativa (2026-12-23 14:57) ao último commit (15:26); contando a revisão até às 16:29, são cerca de 1h30. Corrigir se a CI ou a revisão exigirem mais trabalho antes do merge.
