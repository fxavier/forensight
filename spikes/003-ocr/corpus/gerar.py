"""Faz as imagens sintéticas e a verdade. Uso: gerar.py <pasta> afinacao|avaliacao

Cada imagem tem a sua semente, tirada do nome: a mesma máquina com as mesmas versões dá os mesmos bytes.
As letras são as do macOS; o SHA-256 de cada uma e de cada imagem fica em `manifesto.json`.
"""
import hashlib, io, json, math, random, sys, unicodedata
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont, features
import textos as T

S = "/System/Library/Fonts/"
X = S + "Supplemental/"
FONTES = {
    "sans": [(X + "Arial.ttf", 0), (S + "Helvetica.ttc", 0), (X + "Verdana.ttf", 0), (X + "Tahoma.ttf", 0),
             (X + "Trebuchet MS.ttf", 0), (S + "SFNS.ttf", 0)],
    "serif": [(X + "Times New Roman.ttf", 0), (X + "Georgia.ttf", 0)],
    "mono": [(X + "Courier New Bold.ttf", 0), (S + "Menlo.ttc", 0), (X + "Andale Mono.ttf", 0)],
    "bold": [(X + "Arial Bold.ttf", 0), (X + "Verdana Bold.ttf", 0), (X + "Times New Roman Bold.ttf", 0)],
}


class Sorteio(random.Random):
    """Sorteia só da metade das frases que é deste conjunto."""

    def __init__(self, nome, conjunto):
        super().__init__(int.from_bytes(hashlib.sha256(nome.encode()).digest()[:8], "big"))
        self.metade = 0 if conjunto == "afinacao" else 1

    def de(self, lista):
        return self.choice(lista[self.metade::2])

    def varias(self, lista, n):
        meus = lista[self.metade::2]
        return self.sample(meus, min(n, len(meus)))

    def valor(self):
        v = self.choice([self.randint(15, 990), self.randint(1000, 98000)])
        return f"{v:,}".replace(",", ".") + f",{self.choice([0, 50, 25, 90]):02d}"

    def hora(self):
        return f"{self.randint(6, 22)}:{self.randint(0, 59):02d}"

    def frase(self, texto):
        return texto.format(h=self.hora(), v=self.valor(), l=self.de(T.LUGARES), n=self.de(T.PESSOAS), p=self.randint(12, 98),
                            d=self.randint(5, 90), t=f"8{self.randint(2, 7)} {self.randint(0, 999):03d} {self.randint(0, 9999):04d}")

    def fonte(self, tipo, tamanho):
        caminho, indice = self.choice(FONTES[tipo])
        return ImageFont.truetype(caminho, tamanho, index=indice, layout_engine=ImageFont.Layout.BASIC)


def partir(texto, fonte, largura):
    linhas, atual = [], ""
    for palavra in texto.split(" "):
        tentativa = f"{atual} {palavra}".strip()
        if fonte.getlength(tentativa) <= largura or not atual:
            atual = tentativa
        else:
            linhas.append(atual)
            atual = palavra
    return linhas + [atual]


def captura(r):
    escuro = r.random() < 0.4
    fundo, letra, fraca, caixa, minha = ((18, 20, 24), (235, 235, 238), (150, 155, 162), (38, 42, 48), (0, 82, 68)) if escuro else \
        ((250, 250, 252), (20, 22, 26), (105, 110, 118), (232, 234, 238), (212, 245, 208))
    im = Image.new("RGB", (1080, 2340), fundo)
    d = ImageDraw.Draw(im)
    verdade = []
    familia, indice = r.choice(FONTES["sans"])
    f = lambda t: ImageFont.truetype(familia, t, index=indice, layout_engine=ImageFont.Layout.BASIC)
    corpo = r.choice([36, 40, 44, 50])
    hora, bateria = r.hora(), f"{r.randint(5, 100)}%"
    d.text((56, 30), hora, font=f(34), fill=letra)
    d.text((1010, 30), bateria, font=f(34), fill=letra, anchor="ra")
    verdade.append(f"{hora} {bateria}")
    tipo = r.choice(["conversa", "conversa", "definicoes", "movimentos"])
    y = 130
    if tipo == "conversa":
        nome = r.de(T.PESSOAS)
        d.ellipse((60, y - 10, 150, y + 80), fill=(120, 140, 200))
        d.text((190, y), nome, font=f(48), fill=letra)
        verdade.append(nome)
        y += 150
        while True:
            fonte, pequena = f(corpo), f(28)
            linhas = [l for frase in r.varias(T.CONVERSA, r.choice([1, 1, 2])) for l in [r.frase(frase)]]
            linhas = partir(" ".join(linhas), fonte, 700)
            alto = len(linhas) * int(corpo * 1.35) + 74
            if y + alto > 2280:
                break
            largo = max(fonte.getlength(l) for l in linhas) + 60
            x = 1040 - max(largo, 200) if r.random() < 0.5 else 40
            d.rounded_rectangle((x, y, x + max(largo, 200), y + alto), 28, fill=minha if x > 40 else caixa)
            for i, l in enumerate(linhas):
                d.text((x + 30, y + 18 + i * int(corpo * 1.35)), l, font=fonte, fill=letra)
                verdade.append(l)
            h = r.hora()
            d.text((x + max(largo, 200) - 26, y + alto - 44), h, font=pequena, fill=fraca, anchor="ra")
            verdade.append(h)
            y += alto + r.choice([14, 26, 40])
    elif tipo == "definicoes":
        d.text((60, y), "Definições", font=f(72), fill=letra)
        verdade.append("Definições")
        y += 170
        for titulo, resto in r.varias(T.DEFINICOES, 8):
            resto = r.frase(resto)
            d.ellipse((60, y + 6, 124, y + 70), outline=fraca, width=5)
            d.text((180, y), titulo, font=f(corpo), fill=letra)
            d.text((180, y + int(corpo * 1.4)), resto, font=f(32), fill=fraca)
            verdade += [titulo, resto]
            y += 220
    else:
        d.text((60, y), "Últimos movimentos", font=f(60), fill=letra)
        verdade.append("Últimos movimentos")
        y += 150
        for _ in range(12):
            titulo, valor = r.frase(r.de(T.MOVIMENTOS)), r.choice("+-") + r.valor() + " MT"
            fonte = f(36)
            d.text((60, y), titulo, font=fonte, fill=letra)
            d.text((1020, y), valor, font=fonte, fill=(40, 160, 90) if valor[0] == "+" else letra, anchor="ra")
            data = f"{r.randint(1, 28):02d}/{r.randint(1, 12):02d}/2026 {r.hora()}"
            d.text((60, y + 56), data, font=f(28), fill=fraca)
            verdade += [f"{titulo} {valor}", data]
            d.line((60, y + 120, 1020, y + 120), fill=caixa, width=2)
            y += 170
    return im, verdade, "png" if r.random() < 0.5 else "jpg"


def recibo(r):
    np_r = np.random.default_rng(r.getrandbits(32))
    lados = 1100
    letra = r.choice([34, 38, 42])
    fonte = r.fonte("mono" if r.random() < 0.6 else "sans", letra)
    cima = r.fonte("bold", 52)
    papel = Image.new("L", (lados, 2600), 246)
    d = ImageDraw.Draw(papel)
    verdade, y = [], 50
    passo = int(letra * 1.5)

    def centro(t, fo=fonte):
        nonlocal y
        d.text((lados / 2, y), t, font=fo, fill=28, anchor="ma")
        verdade.append(t)
        y += int(passo * (1.5 if fo is cima else 1))

    def linha(a, b):
        nonlocal y
        d.text((50, y), a, font=fonte, fill=28)
        d.text((lados - 50, y), b, font=fonte, fill=28, anchor="ra")
        verdade.append(f"{a} {b}")
        y += passo

    def risco():
        nonlocal y
        d.line((50, y + 12, lados - 50, y + 12), fill=60, width=3)
        y += 34

    centro(r.de(T.LOJAS), cima)
    centro(r.de(T.RUAS))
    centro(f"NUIT {r.randint(100000000, 499999999)}")
    centro(f"Tel. 8{r.randint(2, 7)} {r.randint(0, 999):03d} {r.randint(0, 9999):04d}")
    risco()
    linha(f"Fatura n.º {r.randint(1000, 99999)}", f"{r.randint(1, 28):02d}/{r.randint(1, 12):02d}/2026 {r.hora()}")
    risco()
    total = 0
    for artigo in r.varias(T.ARTIGOS, r.randint(6, 12)):
        preco = r.randint(500, 95000)
        total += preco
        linha(f"{r.randint(1, 4)} x {artigo}", f"{preco // 100},{preco % 100:02d}")
    risco()
    linha("Subtotal", f"{total // 100},{total % 100:02d}")
    linha("IVA (16%) incluído", f"{total * 16 // 11600},{total * 16 // 116 % 100:02d}")
    linha("TOTAL MT", f"{total // 100},{total % 100:02d}")
    risco()
    centro("Pagamento: " + r.choice(["numerário", "cartão de débito", "carteira móvel"]))
    centro(r.choice(["Obrigado pela preferência!", "Volte sempre. Não há devolução sem talão."]))
    papel = papel.crop((0, 0, lados, y + 60))

    # A «fotografia»: papel sobre uma mesa, com perspetiva, rotação, sombra, desfoque e ruído.
    L, A = 3000, 4000
    escala = min(r.uniform(0.72, 0.86) * L / lados, 0.86 * A / papel.height)
    w, h = lados * escala / 2, papel.height * escala / 2
    a = math.radians(r.uniform(-5, 5))
    cantos = []
    for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
        px, py = sx * w * r.uniform(0.97, 1.0), sy * h * r.uniform(0.97, 1.0)
        cantos.append((L / 2 + px * math.cos(a) - py * math.sin(a), A / 2 + px * math.sin(a) + py * math.cos(a)))
    origem = [(0, 0), (lados, 0), (lados, papel.height), (0, papel.height)]
    m, v = [], []
    for (dx, dy), (ox, oy) in zip(cantos, origem):
        m += [[dx, dy, 1, 0, 0, 0, -ox * dx, -ox * dy], [0, 0, 0, dx, dy, 1, -oy * dx, -oy * dy]]
        v += [ox, oy]
    coef = np.linalg.solve(np.array(m), np.array(v))
    folha = papel.transform((L, A), Image.Transform.PERSPECTIVE, coef, Image.Resampling.BICUBIC, fillcolor=0)
    mascara = Image.new("L", papel.size, 255).transform((L, A), Image.Transform.PERSPECTIVE, coef, Image.Resampling.BILINEAR, fillcolor=0)
    yy, xx = np.mgrid[0:A, 0:L].astype(np.float32)
    mesa = r.randint(55, 130) + 14 * np.sin(xx / r.uniform(40, 120) + yy / r.uniform(300, 900)) + 8 * np.sin(yy / r.uniform(15, 60))
    m = np.asarray(mascara, np.float32) / 255
    img = np.asarray(folha, np.float32) * m + mesa * (1 - m)
    ang, corte = r.uniform(0, 2 * math.pi), r.uniform(-500, 500)
    dist = (xx - L / 2) * math.cos(ang) + (yy - A / 2) * math.sin(ang) - corte
    img *= 1 - r.uniform(0.25, 0.5) / (1 + np.exp(-dist / r.uniform(40, 400)))
    img *= 1 - 0.2 * (((xx - L / 2) / L) ** 2 + ((yy - A / 2) / A) ** 2)
    cor = np.stack([img * 1.02, img * 0.99, img * r.uniform(0.86, 0.95)], -1)
    im = Image.fromarray(np.clip(cor, 0, 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(r.uniform(0.8, 2.2)))
    ruido = np_r.normal(0, r.uniform(3, 9), (A, L, 1)).astype(np.float32)
    return Image.fromarray(np.clip(np.asarray(im, np.float32) + ruido, 0, 255).astype(np.uint8)), verdade, "jpg"


def documento(r):
    np_r = np.random.default_rng(r.getrandbits(32))
    L, A, M = 1654, 2339, 180
    im = Image.new("L", (L, A), 250)
    d = ImageDraw.Draw(im)
    corpo = r.choice([28, 31, 34])
    fonte = r.fonte("serif" if r.random() < 0.6 else "sans", corpo)
    verdade, y, passo = [], 170, int(corpo * 1.45)
    titulo = r.de(T.TITULOS)
    d.text((L / 2, y), titulo, font=r.fonte("bold", 46), fill=20, anchor="ma")
    verdade.append(titulo)
    y += 120
    for _ in range(r.randint(4, 6)):
        paragrafo = " ".join(r.frase(t) for t in r.varias(T.PROSA, r.randint(2, 4)))
        for l in partir(paragrafo, fonte, L - 2 * M):
            d.text((M, y), l, font=fonte, fill=25)
            verdade.append(l)
            y += passo
        y += passo // 2
    fim = f"{r.de(T.LUGARES)}, {r.randint(1, 28)} de {r.choice(['janeiro', 'março', 'junho', 'dezembro'])} de 2026"
    d.text((M, y + 20), fim, font=fonte, fill=25)
    verdade.append(fim)
    d.text((L - M, A - 130), "Página 1", font=fonte, fill=60, anchor="ra")
    verdade.append("Página 1")
    im = im.rotate(r.uniform(-0.6, 0.6), Image.Resampling.BICUBIC, fillcolor=250).filter(ImageFilter.GaussianBlur(r.uniform(0.2, 0.8)))
    img = np.asarray(im, np.float32) + np_r.normal(0, r.uniform(1, 6), (A, L)) - r.uniform(0, 14)
    return Image.fromarray(np.clip(img, 0, 255).astype(np.uint8)).convert("RGB"), verdade, "jpg"


def sem_texto(r, n):
    np_r = np.random.default_rng(r.getrandbits(32))
    L, A = r.choice([(1080, 2340), (1600, 1200), (3000, 4000)])
    yy, xx = np.mgrid[0:A, 0:L].astype(np.float32)
    c = [np.array([r.randint(0, 255) for _ in range(3)], np.float32) for _ in range(4)]
    tipo = ["liso", "gradiente", "ruido", "ruido_grosso", "ondas", "formas", "riscas", "grelha", "paisagem", "tijolos"][n % 10]
    if tipo == "liso":
        img = np.broadcast_to(c[0], (A, L, 3)) + np_r.normal(0, 2, (A, L, 1))
    elif tipo == "gradiente":
        t = (xx / L * r.random() + yy / A)[..., None] / 2
        img = c[0] * (1 - t) + c[1] * t
    elif tipo == "ruido":
        img = np_r.integers(0, 256, (A, L, 3)).astype(np.float32)
    elif tipo == "ruido_grosso":
        k = r.choice([8, 20, 60])
        g = Image.fromarray(np_r.integers(0, 256, (A // k + 1, L // k + 1, 3), dtype=np.uint8))
        img = np.asarray(g.resize((L, A), Image.Resampling.BICUBIC), np.float32)
    elif tipo == "ondas":
        img = 128 + 60 * np.sin(xx / r.uniform(5, 60) + 3 * np.sin(yy / r.uniform(30, 200)))[..., None] + np_r.normal(0, 8, (A, L, 3))
    else:
        im = Image.new("RGB", (L, A), tuple(int(v) for v in c[0]))
        d = ImageDraw.Draw(im)
        if tipo == "formas":
            for _ in range(r.randint(8, 60)):
                x, y, s = r.randint(0, L), r.randint(0, A), r.randint(12, L // 4)
                cor = tuple(r.randint(0, 255) for _ in range(3))
                r.choice([lambda: d.ellipse((x, y, x + s, y + s), fill=cor), lambda: d.rectangle((x, y, x + s, y + s // 2), outline=cor, width=6),
                          lambda: d.polygon([(x, y), (x + s, y), (x + s // 2, y + s)], fill=cor)])()
        elif tipo == "riscas":
            passo = r.randint(14, 120)
            for y in range(0, A, passo):
                d.line((0, y, L, y + r.randint(-200, 200) * (n % 20 > 9)), fill=tuple(int(v) for v in c[1]), width=max(3, passo // 4))
        elif tipo == "grelha":
            passo = r.randint(30, 160)
            for x in range(0, L, passo):
                d.line((x, 0, x, A), fill=tuple(int(v) for v in c[1]), width=4)
            for y in range(0, A, passo):
                d.line((0, y, L, y), fill=tuple(int(v) for v in c[1]), width=4)
        elif tipo == "paisagem":
            d.rectangle((0, 0, L, A // 2), fill=(140, 190, 235))
            d.ellipse((L // 6, A // 10, L // 6 + 220, A // 10 + 220), fill=(255, 240, 170))
            for k in range(5):
                topo = A * (0.35 + 0.1 * k)
                pontos = [(x, topo + 90 * math.sin(x / r.uniform(150, 260) + k)) for x in range(0, L + 60, 60)]
                d.polygon(pontos + [(L, A), (0, A)], fill=(60 + 12 * k, 110 + 14 * k, 60))
            for _ in range(80):
                x, y = r.randint(0, L), r.randint(A // 2, A)
                d.line((x, y, x + r.randint(-8, 8), y - r.randint(30, 160)), fill=(70, 50, 30), width=r.randint(3, 14))
        else:
            h = r.randint(40, 120)
            for j, y in enumerate(range(0, A, h)):
                for x in range(-h * (j % 2), L, 2 * h):
                    t = r.randint(-18, 18)
                    d.rectangle((x + 4, y + 4, x + 2 * h - 4, y + h - 4), fill=(165 + t, 80 + t, 60 + t))
        img = np.asarray(im, np.float32) + np_r.normal(0, r.uniform(0, 6), (A, L, 1))
    return Image.fromarray(np.clip(img, 0, 255).astype(np.uint8)), [], "png" if n % 3 == 0 and L < 2000 else "jpg"


def main():
    pasta, conjunto = Path(sys.argv[1]), sys.argv[2]
    quantas = {"captura": 10, "recibo": 10, "documento": 10, "sem": 10} if conjunto == "afinacao" else \
        {"captura": 40, "recibo": 40, "documento": 40, "sem": 60}
    pasta.mkdir(parents=True, exist_ok=True)
    fichas = []
    for grupo, total in quantas.items():
        for n in range(total):
            nome = f"{conjunto}-{grupo}-{n:02d}"
            r = Sorteio(nome, conjunto)
            im, verdade, ext = sem_texto(r, n) if grupo == "sem" else {"captura": captura, "recibo": recibo, "documento": documento}[grupo](r)
            dados = io.BytesIO()
            im.save(dados, "PNG") if ext == "png" else im.save(dados, "JPEG", quality=r.randint(60, 92))
            (pasta / f"{nome}.{ext}").write_bytes(dados.getvalue())
            fichas.append({"ficheiro": f"{nome}.{ext}", "grupo": grupo, "sha256": hashlib.sha256(dados.getvalue()).hexdigest(),
                           "largura": im.width, "altura": im.height, "verdade": unicodedata.normalize("NFC", "\n".join(verdade))})
    fontes = {c: hashlib.sha256(Path(c).read_bytes()).hexdigest() for l in FONTES.values() for c, _ in l}
    versoes = {"python": sys.version.split()[0], "numpy": np.__version__, "pillow": Image.__version__ if hasattr(Image, "__version__") else "",
               "freetype": features.version("freetype2"), "jpeg": features.version("jpg")}
    manifesto = {"versoes": versoes, "fontes": fontes, "imagens": fichas}
    (pasta / "manifesto.json").write_text(json.dumps(manifesto, ensure_ascii=False, indent=1))
    print(conjunto, len(fichas), "imagens")


main()
