"""Compara o que se leu com a verdade. Uso: pontuar.py <manifesto.json> <medida.jsonl>... [--mostrar]

As regras são as de CRITERIOS.md. Com mais do que uma medida, o tempo de cada imagem é a mediana, e as
saídas têm de ser iguais byte a byte.
"""
import json, math, re, statistics, sys, unicodedata
import numpy as np

ACENTOS = set("áàâãéêíóôõúüçÁÀÂÃÉÊÍÓÔÕÚÜÇ")


def limpar(t):
    return re.sub(r"\s+", " ", unicodedata.normalize("NFC", t)).strip()


def alinhar(verdade, lido):
    """Distância de Levenshtein e, dos acentos da verdade, quantos ficam iguais no alinhamento mínimo."""
    a, b = [ord(c) for c in verdade], np.array([ord(c) for c in lido], dtype=np.int32)
    d = np.zeros((len(a) + 1, len(b) + 1), dtype=np.int32)
    d[0] = np.arange(len(b) + 1)
    passos = np.arange(len(b) + 1)
    for i, c in enumerate(a, 1):
        linha = np.empty(len(b) + 1, dtype=np.int32)
        linha[0] = i
        linha[1:] = np.minimum(d[i - 1, 1:] + 1, d[i - 1, :-1] + (b != c))
        # As inserções vêm da esquerda: mínimo acumulado de (valor - posição).
        d[i] = np.minimum.accumulate(linha - passos) + passos
    i, j, certos, pares = len(a), len(b), 0, []
    while i and j:
        igual = a[i - 1] == b[j - 1]
        if d[i, j] == d[i - 1, j - 1] + (not igual):
            if igual:
                certos += verdade[i - 1] in ACENTOS
            elif verdade[i - 1] in ACENTOS:
                pares.append(verdade[i - 1] + "→" + lido[j - 1])
            i, j = i - 1, j - 1
        elif d[i, j] == d[i - 1, j] + 1:
            i -= 1
        else:
            j -= 1
    return int(d[-1, -1]), certos, pares


def p95(v):
    return sorted(v)[math.ceil(0.95 * len(v)) - 1]


def main():
    mostrar = "--mostrar" in sys.argv
    manifesto, *medidas = [a for a in sys.argv[1:] if a != "--mostrar"]
    fichas = {f["ficheiro"]: f for f in json.load(open(manifesto))["imagens"]}
    corridas = [[json.loads(l) for l in open(m)] for m in medidas]
    diferentes = [m[0]["ficheiro"] for m in zip(*corridas, strict=True) if len({(x["saida"], x["erro"]) for x in m}) > 1]
    grupos = {}
    for varias in zip(*corridas, strict=True):
        m, ficha = varias[0], fichas[varias[0]["ficheiro"]]
        texto = limpar("\n".join(l.split("\t")[2] for l in m["saida"].split("\n") if l)) if not m["erro"] else ""
        g = grupos.setdefault(m["grupo"], {"erros": 0, "letras": 0, "acentos": 0, "certos": 0, "tempo": [], "cpu": [], "memoria": 0, "falhas": [], "cer": [], "inventado": []})
        g["tempo"].append(statistics.median(x["segundos"] for x in varias))
        g["cpu"].append(statistics.median(x.get("processador", 0) for x in varias))
        g["memoria"] = max(g["memoria"], m["memoria"])
        if m["erro"]:
            g["falhas"].append((m["ficheiro"], m["erro"]))
        if m["grupo"] == "sem":
            n = sum(c.isalnum() for c in texto)
            if n >= 2:
                g["inventado"].append((m["ficheiro"], n, texto[:60]))
            continue
        verdade = limpar(ficha["verdade"])
        erros, certos, pares = alinhar(verdade, texto)
        g["erros"] += erros
        g["letras"] += len(verdade)
        g["acentos"] += sum(c in ACENTOS for c in verdade)
        g["certos"] += certos
        g["cer"].append((erros / len(verdade), m["ficheiro"]))
        if mostrar:
            print(f"\n### {m['ficheiro']} CER {erros / len(verdade):.3f} {pares[:12]}\nV: {verdade}\nL: {texto}")
    for nome, g in grupos.items():
        linha = f"{nome:10} n={len(g['tempo']):3} tempo mediana {statistics.median(g['tempo']):6.2f} p95 {p95(g['tempo']):6.2f} máx {max(g['tempo']):6.2f} s; processador mediana {statistics.median(g['cpu']):6.2f} p95 {p95(g['cpu']):6.2f} s; módulo {g['memoria'] / 2**20:4.0f} MiB"
        if g["letras"]:
            linha += f"; CER {100 * g['erros'] / g['letras']:5.2f}% ({g['erros']}/{g['letras']}); acentos {100 * g['certos'] / g['acentos']:5.1f}% ({g['certos']}/{g['acentos']}); pior {max(g['cer'])[1]} {100 * max(g['cer'])[0]:.1f}%"
        else:
            linha += f"; com texto inventado {len(g['inventado'])} {g['inventado']}"
        print(linha + (f"; FALHAS {len(g['falhas'])} {g['falhas'][:3]}" if g["falhas"] else ""))
    juntos = [grupos[g] for g in ("captura", "documento") if g in grupos]
    if juntos:
        print(f"acentos em capturas e documentos: {100 * sum(g['certos'] for g in juntos) / sum(g['acentos'] for g in juntos):.1f}%")
    print(f"corridas {len(corridas)}; imagens com saída diferente entre corridas: {len(diferentes)} {diferentes[:3]}")
    cargas = [float(x["carga"].strip("{} ").split()[0]) for c in corridas for x in c]
    print(f"carga da máquina (1 min): {min(cargas)} a {max(cargas)}, mediana {statistics.median(cargas)}")


main()
