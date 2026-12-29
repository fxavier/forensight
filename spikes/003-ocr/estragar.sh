#!/usr/bin/env bash
# Imagens truncadas, alteradas e ao acaso, e os três limites. Uso: estragar.sh <pasta de trabalho> <quantas>
set -euo pipefail
aqui="$(cd "$(dirname "$0")" && pwd)"
"$aqui/target/release/ocr-runner" estragar "$aqui/target/wasm32-unknown-unknown/release/ocr-guest.wasm" \
  "candidato=b $("$aqui/ler.sh" opcoes)" "$1/m/pp-det.onnx" "$1/m/pp-rec-latin.onnx" "$1/m/alfabeto.txt" "$1/corpus/afinacao" "$2"
