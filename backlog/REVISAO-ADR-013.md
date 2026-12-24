# Revisão do ADR-013 no fim da fatia 0.1

**Estado:** decidido por Xavier em 2026-12-24, a partir de um rascunho do Claude. O ADR-013 pede as condições 1 a 3 verificadas por escrito; basta uma para reabrir a decisão sobre o control plane.

| Condição | O que se sabe | Reabre? |
|---|---|---|
| 1. Windows: a C10 falha em Windows real por causa da stack Rust e não há correção em 10 dias úteis | A C10 passou em Windows Server x64. O produto instalado faz o percurso completo em Windows Server 2025 x64, com o cofre de chaves do Windows, e em Windows 11 Pro x64 sem rede, e arranca em Windows 11 ARM64. Nenhuma falha encontrada veio do Rust: as duas do produto eram da configuração do WebView2. O Windows 10 não é suportado (ADR-019, alterado). | Até agora, não |
| 2. Prazo: mais de 12 dias no total, com mais de metade do desvio em domínio | 3,75 dias reais contra 8 estimados: 1,25 em domínio, contra 3, e 2,5 em resto, contra 5. Valores confirmados por Xavier, com o critério em [ESTIMATIVA-0.1.md](ESTIMATIVA-0.1.md). Falta somar o tempo do certificado. | Não |
| 3. Ecossistema: um requisito obrigatório do cliente não tem biblioteca Rust mantida nem pode ser isolado num processo auxiliar | Nenhum na 0.1. Ainda não há pedido do cliente sobre assinatura qualificada de relatórios. **Falta** confirmar com o cliente. | Até agora, não |

**Decisão:** mantém-se o ADR-013. Nenhuma das três condições se verifica.

**Ressalva:** a condição 3 volta a ser vista quando o cliente disser se exige assinatura digital qualificada nos relatórios. A fatia 0.1 não a tem.
