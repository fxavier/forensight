#!/bin/bash
# Cria os ficheiros sintéticos e copia-os para uma pasta NOVA do telemóvel, com o adb oficial.
# Não apaga nada, em lado nenhum. No fim, é o dono que apaga a pasta do telemóvel, se quiser.
set -euo pipefail
cd "$(dirname "$0")"
REMOTE=/sdcard/ForenSight-spike-002
ADB=${ADB:-adb}
if [ "$("$ADB" shell "[ -e $REMOTE ] && echo sim || echo nao" | tr -d '\r')" != nao ]; then
  echo "$REMOTE já existe no telemóvel: não se mexe nela."; exit 1
fi
free=$("$ADB" shell df -k /sdcard | tail -1 | awk '{print $4}')
if [ "$free" -lt $((7 * 1024 * 1024)) ]; then echo "São precisos 7 GB livres no telemóvel."; exit 1; fi
python3 -I - <<'P'
import hashlib, os
os.makedirs("ficheiros/lista", exist_ok=True)
names = [f"{i:05} " + ("relatório ção", "com espaço", "emoji 📷", "normal")[i % 4] + ".txt" for i in range(10_000)]
for name in names:
    open(f"ficheiros/lista/{name}", "w").write(name)
open("ficheiros/esperados.txt", "w").write("\n".join(names) + "\n")
digest = hashlib.sha256()
with open("ficheiros/grande.bin", "wb") as big:
    for _ in range(5 * 1024):
        block = os.urandom(1024 * 1024)
        big.write(block); digest.update(block)
open("ficheiros/grande.sha256", "w").write(digest.hexdigest())
P
"$ADB" shell mkdir "$REMOTE"
"$ADB" push ficheiros/lista "$REMOTE/lista" | tail -1
"$ADB" push ficheiros/grande.bin "$REMOTE/grande.bin" | tail -1
