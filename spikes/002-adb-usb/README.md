# Spike 002 — ADB por USB sem servidor

Código **descartável**, que mede o cliente ADB do produto com um telefone verdadeiro. Os critérios estão em `CRITERIOS.md`, e o que se mediu em `RESULTADOS.md`.

O programa só lê. Do que não é do teste só mostra contagens.

## No macOS

1. Com o telefone ligado e a depuração USB autorizada: `./preparar.sh`. Usa o `adb` oficial, copia ficheiros sintéticos para uma pasta nova e não apaga nada.
2. `adb kill-server`, porque só um programa de cada vez pode usar o telefone.
3. A semente da chave, que nunca se publica: `openssl rand -hex 32 > spike.seed`
4. `cargo run --release -- ver`, e depois `spike.seed ligar`, `spike.seed listar ficheiros/esperados.txt`, `spike.seed ler $(cat ficheiros/grande.sha256)`, `spike.seed perguntas` ou `spike.seed cabo 10`.
5. A memória do C7: `/usr/bin/time -l` antes do `ler`, na linha «maximum resident set size».

## No Windows

O workflow `Spike 002` compila o programa. Descarrega-se `spike-002-windows-<commit>` para uma pasta e corre-se lá, como utilizador normal: `powershell -ExecutionPolicy Bypass -File windows.ps1 -Sha256 <resumo do ficheiro grande>`. Depois, `.\spike-002-adb-usb.exe spike.seed listar esperados.txt` e `cabo 10`.
