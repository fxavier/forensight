# Spike 002 — ADB por USB sem servidor

Código **descartável**. Os critérios estão em `CRITERIOS.md`, e o que se mediu ficará em `RESULTADOS.md`.

1. Com o telemóvel ligado e a depuração USB autorizada: `./preparar.sh`. Usa o `adb` oficial, copia ficheiros sintéticos para uma pasta nova e não apaga nada.
2. `adb kill-server`, porque só um programa de cada vez pode usar o telemóvel.
3. A chave, que nunca se publica: `openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out spike.key`
4. `cargo run --release -- spike.key ligar`, e depois `listar`, `ler` ou `mapa`.

O programa só lê. O `mapa` conta dentro do telemóvel, e só os números passam para o computador.
