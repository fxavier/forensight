#!/usr/bin/env bash
# Uma corrida. Uso: ler.sh a|b <pasta dos modelos> <pasta das imagens> <saida.jsonl>
# As opções do B escolheram-se só com o conjunto de afinação, antes de ler o de avaliação. OPCOES muda-as.
set -euo pipefail
aqui="$(cd "$(dirname "$0")" && pwd)"
r="$aqui/target/release/ocr-runner"; w="$aqui/target/wasm32-unknown-unknown/release/ocr-guest.wasm"
OPCOES="${OPCOES:-detecao=pp lado=960 limiar=0.3 limiar_caixa=0.6 folga=1.5 corte=0.5 minimo=160}"
[ "$1" = opcoes ] && { echo "$OPCOES"; exit; }
case "$1" in
  a) det=ocrs-det rec=ocrs-rec ;;
  b) rec=pp-rec-latin; det=pp-det; [[ "$OPCOES" == *detecao=ocrs* ]] && det=ocrs-det ;;
esac
/usr/bin/time -l "$r" medir "$w" "candidato=$1 $OPCOES" "$2/$det.onnx" "$2/$rec.onnx" "$2/alfabeto.txt" "$3" "$4" 2>&1 |
  grep -E "compilado|maximum resident|Error"
