#!/usr/bin/env bash
# Tudo, do princípio ao fim. Uso: medir.sh <pasta de trabalho>   Demora horas: um só fio por corrida.
set -euo pipefail
aqui="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$1"; t="$(cd "$1" && pwd)"
py=(uv run -q --no-project --python 3.12 --with pillow==12.0.0 --with numpy==2.3.5 python)
"$aqui/modelos.sh" "$t/m"
for c in afinacao avaliacao; do
  [ -f "$t/corpus/$c/manifesto.json" ] || "${py[@]}" "$aqui/corpus/gerar.py" "$t/corpus/$c" "$c"
done
"$aqui/compilar.sh"
r="$aqui/target/release/ocr-runner"; w="$aqui/target/wasm32-unknown-unknown/release/ocr-guest.wasm"
"$r" importa "$w"
"$aqui/ler.sh" a "$t/m" "$t/corpus/avaliacao" "$t/a-1.jsonl"
for n in 1 2 3; do "$aqui/ler.sh" b "$t/m" "$t/corpus/avaliacao" "$t/b-$n.jsonl"; done
"${py[@]}" "$aqui/pontuar.py" "$t/corpus/avaliacao/manifesto.json" "$t/a-1.jsonl"
"${py[@]}" "$aqui/pontuar.py" "$t/corpus/avaliacao/manifesto.json" "$t"/b-[123].jsonl
"$aqui/estragar.sh" "$t" 500
