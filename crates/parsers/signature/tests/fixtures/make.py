"""Faz os ficheiros de amostra com programas a sério, num macOS. Só tem dados inventados.

    python3 -m venv v && v/bin/pip install py7zr msoffcrypto-tool pypdf cryptography
    v/bin/python make.py <pasta vazia>

Os que não estão aqui (RAR, MP3, AMR, WebM, OGG…) são construídos no teste, a partir das normas: não há
programa livre que escreva RAR, e os outros não vêm com o sistema. Cada vez que corre dá bytes diferentes (sais,
datas); o que se espera deles não muda.
"""

import math
import pathlib
import plistlib
import sqlite3
import struct
import subprocess
import sys
import wave

import msoffcrypto.format.ooxml
import py7zr
import pypdf

out = pathlib.Path(sys.argv[1]).resolve()
work = out / "work"
work.mkdir(parents=True)


def run(*command):
    subprocess.run([str(part) for part in command], check=True, cwd=work, stdout=subprocess.DEVNULL)


text = work / "nota.txt"
text.write_text("Uma nota inventada, para experimentar.\n")

# Info-ZIP e libarchive (bsdtar).
run("/usr/bin/zip", "-q", "-X", out / "plain.zip", "nota.txt")
run("/usr/bin/zip", "-q", "-X", "-P", "segredo", out / "crypto.zip", "nota.txt")
aes = ["--format", "zip", "--options", "zip:encryption=aes256", "--passphrase", "segredo"]
run("/usr/bin/bsdtar", "-c", "-f", out / "aes.zip", *aes, "nota.txt")
run("/usr/bin/bsdtar", "-c", "-f", out / "plain.7z", "--format", "7zip", "nota.txt")
run("/usr/bin/bsdtar", "-c", "-f", out / "ustar.tar", "--format", "ustar", "-b", "1", "nota.txt")
run("/bin/sh", "-c", "gzip -c nota.txt > nota.gz && bzip2 -k nota.txt")
(work / "nota.gz").rename(out / "nota.gz")
(work / "nota.txt.bz2").rename(out / "nota.bz2")

# py7zr: só o conteúdo cifrado, e também o cabeçalho.
for name, headers in [("content.7z", False), ("headers.7z", True)]:
    with py7zr.SevenZipFile(out / name, "w", password="segredo", header_encryption=headers) as file:
        file.write(text, "nota.txt")

# O editor de texto do macOS: um .doc a sério é OLE.
for kind in ["doc", "docx", "odt", "rtf"]:
    run("/usr/bin/textutil", "-convert", kind, "-output", out / f"nota.{kind}", "nota.txt")

# msoffcrypto-tool: cifra «agile», como a do Office.
with open(out / "nota.docx", "rb") as plain, open(out / "encrypted.docx", "wb") as encrypted:
    msoffcrypto.format.ooxml.OOXMLFile(plain).encrypt("segredo", encrypted)

# pypdf.
for name, algorithm in [("plain.pdf", None), ("rc4.pdf", "RC4-128"), ("aes.pdf", "AES-256")]:
    writer = pypdf.PdfWriter()
    writer.add_blank_page(100, 100)
    if algorithm:
        writer.encrypt("segredo", algorithm=algorithm)
    writer.write(out / name)

plist = {"nome": "inventado", "lista": [1, 2.5, True]}
(out / "binary.plist").write_bytes(plistlib.dumps(plist, fmt=plistlib.FMT_BINARY))
(out / "xml.plist").write_bytes(plistlib.dumps(plist))

database = sqlite3.connect(out / "base.db")
database.execute("PRAGMA page_size = 512")
database.execute("CREATE TABLE nota (texto TEXT)")
database.commit()
database.close()

# Áudio dos programas da Apple, a partir de um som feito aqui.
for name, container, codec, rate, count in [
    ("som.wav", None, None, 8000, 200),
    ("som.aac", "adts", "aac", 8000, 1200),
    ("som.m4a", "m4af", "aac", 8000, 1200),
    ("som.3gp", "3gpp", "aac", 8000, 1200),
    ("som.caf", "caff", "ima4", 8000, 1200),
    ("som.flac", "flac", "flac", 44100, 5000),
]:
    source = work / f"{name}.wav"
    with wave.open(str(source), "wb") as file:
        file.setnchannels(1)
        file.setsampwidth(2)
        file.setframerate(rate)
        tone = (int(8000 * math.sin(at / 4)) for at in range(count))
        file.writeframes(b"".join(struct.pack("<h", value) for value in tone))
    if container:
        run("/usr/bin/afconvert", "-f", container, "-d", codec, source, out / name)
    else:
        source.rename(out / name)

# Imagens do sips, a partir da que os testes do EXIF já têm.
photo = pathlib.Path(__file__).resolve().parents[3] / "exif/tests/fixtures/plain.jpg"
for name, kind in [("cor.gif", "gif"), ("cor.bmp", "bmp"), ("cor.jp2", "jp2")]:
    run("/usr/bin/sips", "-s", "format", kind, photo, "--out", out / name)

for path in work.iterdir():
    path.unlink()
work.rmdir()
