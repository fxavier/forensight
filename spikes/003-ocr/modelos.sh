#!/usr/bin/env bash
# Descarrega os modelos para uma pasta fora do repositório e confirma o SHA-256. Uso: modelos.sh <pasta>
# Não há conversão: o autor do PP-OCRv5 publica-o em ONNX, e o rten lê ONNX.
set -euo pipefail
aqui="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$1"; cd "$1"
hf=https://huggingface.co/PaddlePaddle
det=e6f4fa85f00e168c862bc462aebca69eef9b3d3d
rec=89d3a50e2c27e2e7cceeab0e944c25c807d5db4f
curl -fsSL -o ocrs-det.onnx https://ocrs-models.s3-accelerate.amazonaws.com/text-detection.onnx
curl -fsSL -o ocrs-rec.onnx https://ocrs-models.s3-accelerate.amazonaws.com/text-recognition.onnx
curl -fsSL -o pp-det.onnx "$hf/PP-OCRv5_mobile_det_onnx/resolve/$det/inference.onnx"
curl -fsSL -o pp-rec-latin.onnx "$hf/latin_PP-OCRv5_mobile_rec_onnx/resolve/$rec/inference.onnx"
curl -fsSL -o pp-rec-latin.yml "$hf/latin_PP-OCRv5_mobile_rec_onnx/resolve/$rec/inference.yml"
# O alfabeto vem nas opções do modelo: um símbolo por linha.
uv run -q --no-project --python 3.12 --with pyyaml==6.0.3 python -I -c '
import yaml
simbolos = yaml.safe_load(open("pp-rec-latin.yml", encoding="utf8"))["PostProcess"]["character_dict"]
open("alfabeto.txt", "w", encoding="utf8").write("".join(f"{s}\n" for s in simbolos))
print(len(simbolos), "símbolos; faltam do português:", [c for c in "áàâãéêíóôõúüçÁÀÂÃÉÊÍÓÔÕÚÜÇºª«»–—“”’•" if c not in simbolos])'
shasum -a 256 -c "$aqui/modelos.sha256"
