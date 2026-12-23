# Spike 001 — SQLite + WAL hostil

Código **descartável** que responde a uma pergunta. Não é a base do produto.

| Ficheiro | Conteúdo |
|---|---|
| `CRITERIOS.md` | Critérios, congelados antes do código |
| `RESULTADOS.md` | Medições, erros encontrados e limites |
| `crates/sqlite-evidence` | Parser; sem dependências, `unsafe` proibido |
| `crates/vault` | Cifra segmentada (STREAM sobre AES-256-GCM); `unsafe` proibido |
| `crates/guest` | Parser compilado para WebAssembly, sem WASI |
| `crates/runner` | Sandbox Wasmtime, comparação, fuzzing e medições |
| `fixtures/*.py` | Geração das bases e da verdade pelo SQLite oficial |

- Linux/macOS: `./testar.sh`
- Windows: `powershell -ExecutionPolicy Bypass -File testar-windows.ps1`

Requer rustup e Python 3. As fixtures ocupam cerca de 270 MiB e são geradas localmente.
