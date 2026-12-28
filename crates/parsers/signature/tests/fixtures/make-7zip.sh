#!/bin/sh
# As amostras do 7-Zip a sério (23.01, o pacote `7zip` do Ubuntu 24.04). Só têm dados inventados. Com o Docker:
#
#     docker run --rm -v "$PWD":/w ubuntu:24.04 sh -c 'apt-get update && apt-get install -y 7zip && sh /w/make-7zip.sh /w'
set -e
cd "$1"
echo 'Uma nota inventada, para experimentar.' > nota.txt
echo 'Outra.' > outra.txt
# Com um só ficheiro, o 7-Zip deixa o cabeçalho às claras, e vê-se que o conteúdo está cifrado.
7z a -psegredo one-7zip.7z nota.txt
# Com dois, comprime-o.
7z a -psegredo two-7zip.7z nota.txt outra.txt
7z a -psegredo -mhe=on headers-7zip.7z nota.txt
# Duas pastas: a primeira às claras, com quatro métodos ligados uns aos outros, e a segunda cifrada.
7z a -mhc=off -mf=BCJ2 mixed-7zip.7z nota.txt
7z a -mhc=off -psegredo mixed-7zip.7z outra.txt
rm nota.txt outra.txt
