# Spike 001 — resultados

**Data:** 2026-12-23
**Decisão pela regra congelada:** **aprovado com pendentes.** Nada falhou; a C10 falta em Windows real. A arquitetura não fecha até lá.
**Critérios:** `CRITERIOS.md`, SHA-256 `bafad1aab8c92bdb49b1f380f1a0c3d98a7dd8e78c57061c3698d6f5ff75bf07`, inalterado desde antes do código.
**Tempo:** o trabalho ficou feito numa sessão, em menos de uma hora, e não em 5 dias. O resto do orçamento deve ir para o que está em "O que isto não prova".

## Medições

| ID | Limite | Medido | Estado |
|---|---|---|---|
| C1 | 100% das linhas vivas | 79 321 de 79 321 linhas em 49 bases; nativo e sandbox com saída idêntica | Passa |
| C2 | 100% | Todas as linhas com o rótulo certo: só no WAL, alterada, substituída; não confirmados, checksum e salt inválidos nunca vivos | Passa |
| C3 | 100% | Nenhum ficheiro alterado; SHA-256 da base de 1 GiB igual antes e depois | Passa |
| C4 | ≥ 95%, 0 vivos, ≤ 1% falsos | 56 467 de 56 650 (99,68%); 0 vivos; 1 falso em 57 023 | Passa |
| C5 | ≥ 1 M nativas, ≥ 10 000 na sandbox | 2 005 000 nativas e 30 000 na sandbox, com a versão corrigida; 0 falhas; pior caso 102 ms | Passa |
| C6 | 5 em 5 | 5 em 5; mais `emit` fora da memória e saída malformada. O host analisou uma base completa após cada ataque | Passa |
| C7 | RSS ≤ 256 MiB, guest ≤ 64 MiB | RSS 29 MiB; guest inferior a 2 MiB | Passa |
| C8 | ≥ 50 MiB/s, ≤ 3× nativo | 60 a 80 MiB/s com cache quente; 1,0 a 1,15× o nativo. Uma leitura a frio deu 23 MiB/s | Passa |
| C9 | 100% | 730 adulterações detetadas, incluindo todos os bits do cabeçalho; nenhum byte por autenticar é devolvido | Passa |
| C10 | Windows real | Compila para `x86_64-pc-windows-gnu`; com a versão corrigida, 9 em 9 testes, 49 bases, 100 000 entradas nativas e 10 000 na sandbox passam **em Wine** | **Pendente** |
| C11 | 0 no parser e no vault | 0, imposto por `forbid(unsafe_code)`; 4 usos no guest, na ligação ao host | Passa |

Ambiente: 2 vCPU Xeon 2,3 GHz, Linux x64, Rust 1.97, Wasmtime 48.0.12, SQLite 3.55.0 como referência. Base de 1018 MiB sintética, com cache de disco quente.

## Erros que o spike apanhou

1. **O recuperador fabricava registos.** Com os critérios originais a C4 já passava, mas em bases UTF-16 sem apagados surgiam até 336 registos falsos: quase qualquer par de bytes é UTF-16 válido. Corrigido com peso estatístico mínimo e âncora no cabeçalho de *freeblock*. Acrescentei fixtures UTF-16 e com ruído, mais exigentes do que o critério.
2. **Esgotamento de memória.** Um WAL hostil anunciava milhões de páginas e o parser reservava centenas de MiB. A sandbox conteve-o; a causa foi corrigida e o caso limitado.
3. **Custo desproporcionado.** Entradas de 200 KB demoravam até 8 s em nativo.

Os três aconteceram em Rust seguro. A linguagem elimina corrupção de memória, **não** erros de lógica nem negação de serviço. Sandbox, limites e fuzzing continuam obrigatórios.

## Correção posterior: registos inventados em páginas de 64 KiB

A execução em macOS mostrou 169 registos recuperados em `wal-only-65536`, uma base sem apagados. **168 eram inventados.** O script de pontuação só cobria as bases `live-*` e `deleted-*`, por isso o relatório inicial não o indicava.

- **Causa:** em páginas de 64 KiB, texto ASCII normal satisfaz o cabeçalho de *freeblock* usado como âncora.
- **Correção:** o registo tem agora de terminar onde o bloco livre termina.
- **Efeito:** 168 passam a 0, com menos 2 registos verdadeiros em 56 650. Testes, fuzzing e medições foram repetidos.
- **Resto conhecido:** 14 fragmentos sem origem em 2 736 recuperados das bases `wal-*`, todos em `sqlite_sequence`.
- **Regra para o produto:** pontuar os recuperados em **todas** as fixtures, não apenas nas de apagados.

## macOS

Mac Intel, Rust 1.97.0, versão corrigida: 9 em 9 testes, 49 bases sem diferenças e os mesmos números do Linux, incluindo 56 467 de 56 650 recuperados e 1 falso. Fuzzing em macOS por confirmar.

## O que isto não prova

- **Telefones reais.** Todas as bases são sintéticas.
- **Apagados em páginas ainda em uso:** cerca de 38 de 350 (11%) recuperados. Não prometer esta capacidade.
- **Ainda há falsos possíveis.** Um registo recuperado é um indício, tem de aparecer sempre rotulado e nunca misturado com os vivos.
- **Journal clássico (`-journal`)** e versões antigas dentro do WAL: não tratados. A cauda antiga é declarada em aviso, mas não extraída.
- **Colunas criadas por `ALTER TABLE`:** aparecem como ausentes, sem inventar o valor por defeito.
- **Fuzzing guiado por cobertura:** o usado é por mutação consciente do formato. Acrescentar `cargo-fuzz` na CI.
- **ADB por USB, keystore do SO, base da aplicação cifrada, assinatura do instalador.**

## Próximos passos

1. Correr `.github/workflows/spike-001.yml`, que executa `testar-windows.ps1` em Windows Server. O script ainda não foi executado em Windows. Instalador, USB e DPAPI exigem depois Windows 10/11.
2. Repetir com bases de telefones de teste, com consentimento, comparadas com uma segunda ferramenta.
3. Spike 002: ADB por USB sem servidor, em três fabricantes, com critérios escritos antes.
