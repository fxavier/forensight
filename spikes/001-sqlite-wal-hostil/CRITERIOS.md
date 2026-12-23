# Spike 001 — critérios de aprovação

**Escrito antes de qualquer código.** O SHA-256 deste ficheiro fica registado no ADR-013. Depois de congelado não é editado; desvios vão para `RESULTADOS.md`.

## Pergunta

Conseguimos, em Rust, ler uma base SQLite + WAL hostil a partir de um vault cifrado, dentro de uma sandbox, sem alterar a evidência, com memória limitada e sem omissões silenciosas?

## Porque é o caso mais arriscado

- SQLite é o formato dominante em smartphones e o conteúdo é controlado por quem é investigado.
- Junta os três argumentos a favor de Rust: memória, baixo nível e parsing binário.
- Se falhar, muda o desenho do vault, dos workers e do modelo de artefactos.

Fora do spike: ADB por USB (exige telefones; spike 002), keystore do SO, interface, ledger.

## Critérios

| ID | Critério | Limite | Tipo |
|---|---|---|---|
| C1 | Linhas vivas iguais às do SQLite oficial, em páginas de 512 a 65536 bytes, UTF-8/UTF-16, overflow, auto-vacuum e `WITHOUT ROWID` | 100%. Estrutura não suportada tem de gerar aviso; omissão silenciosa reprova | Eliminatório |
| C2 | WAL: linhas só no WAL identificadas; frames não confirmados ou com checksum/salt inválido nunca aparecem como vivos | 100% | Eliminatório |
| C3 | SHA-256 de `db`, `-wal` e `-shm` igual antes e depois | 100% | Eliminatório |
| C4 | Registos apagados em páginas da freelist (`secure_delete=OFF`) recuperados e rotulados | ≥ 95% recuperados; 0 apresentados como vivos; ≤ 1% de falsos | Condicional |
| C5 | Entradas mutadas sem panic, sem overflow aritmético e sem exceder 1 s cada | ≥ 1 000 000 nativas e ≥ 10 000 na sandbox; 0 falhas | Eliminatório |
| C6 | Guest malicioso contido: ciclo infinito, alocação sem limite, abrir ficheiro, abrir socket, ler fora da memória. O host continua operacional | 5 em 5 | Eliminatório |
| C7 | Memória com base de 1 GiB lida do vault cifrado | RSS máximo do processo ≤ 256 MiB; memória do guest ≤ 64 MiB | Condicional |
| C8 | Débito ponta a ponta (decifrar + sandbox + parsing) na mesma base | ≥ 50 MiB/s e ≤ 3× o tempo nativo | Condicional |
| C9 | Vault: bit alterado, truncagem, troca de segmentos, segmento de outro objeto, cabeçalho alterado | 100% detetado; nenhum byte não autenticado chega ao parser | Eliminatório |
| C10 | Windows x64: compila e passa os mesmos testes em Windows real | Tudo verde | Eliminatório para fechar a arquitetura |
| C11 | `unsafe` no código próprio | 0 no parser e no vault; só permitido na ligação guest-host, documentado | Condicional |

## Regra de decisão

- **Aprovado:** todos os eliminatórios passam e, no máximo, um condicional falha com correção identificada.
- **Aprovado com pendentes:** nada falhou, mas há critérios por executar. A arquitetura não fecha até serem executados.
- **Reprovado:** um eliminatório falha. O primeiro passo é trocar a estratégia do parser (SQLite oficial em C compilado para WebAssembly), não a linguagem do projeto.

## Orçamento: 5 dias

| Dia | Trabalho |
|---|---|
| 1 | Fixtures com verdade conhecida; vault segmentado (C9) |
| 2 | Parser de páginas, registos e overflow (C1, C3) |
| 3 | WAL e registos apagados (C2, C4) |
| 4 | Sandbox e contenção (C6, C11); fuzzing (C5) |
| 5 | Memória, débito, Windows (C7, C8, C10); decisão |
