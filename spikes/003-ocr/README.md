# Spike 003 — texto em imagens

Código **descartável** que responde a uma pergunta. Não é a base do produto. Os modelos e as imagens não estão no repositório.

`CRITERIOS.md`, SHA-256 `f482ca45ed29013a3edc9e77072b2be5c3be85b0b37a91e98269d21086fb751c`, congelado por delegação do Xavier em 2026-12-29, por confirmar por ele.

| Ficheiro | Conteúdo |
|---|---|
| `CRITERIOS.md` | Critérios, congelados antes do código |
| `RESULTADOS.md` | Medições, desvios, licenças e decisão |
| `corpus/` | Gera as imagens sintéticas e a verdade, com sementes fixas |
| `modelos.sh` | Descarrega os modelos para fora do repositório e confirma o SHA-256 |
| `guest/` | O leitor, compilado para WebAssembly, sem WASI |
| `runner/` | O anfitrião em Wasmtime, com as opções do produto; mede e estraga entradas |
| `sem-js*/` | Tira do módulo as importações de JavaScript que a `wasm-bindgen` lá deixa |
| `pontuar.py` | Compara com a verdade, pelas regras dos critérios |
| `medir.sh` | Tudo, do princípio ao fim |

Só macOS: as letras das imagens são as do sistema. Requer rustup e `uv`. Uso: `./medir.sh <pasta de trabalho>`.
