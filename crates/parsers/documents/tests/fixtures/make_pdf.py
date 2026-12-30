"""Faz os PDF de DOC-001 com programas que não são os nossos, e o que o PDFium lê em cada um.

Só num macOS, por causa do Quartz e do Chrome:
    uv run --no-project --no-build --with reportlab==5.2.0 --with fpdf2==2.9.0 --with pikepdf==10.13.0.post1 \
      --with pypdf==7.4.2 --with matplotlib==3.11.2 --with pypdfium2==5.16.1 --with pillow==13.0.0 \
      --with pyobjc-framework-CoreText==13.1 --with pyobjc-framework-Quartz==13.1 python -W ignore make_pdf.py

Tudo o que aqui está é inventado, e as letras são as do relatório (OFL). Cada `x.pdf.txt` é o que se espera de
`x.pdf`, no formato de `make.py`.
"""

import base64
import io
import pathlib
import subprocess
import tempfile

import CoreText
import fpdf
import matplotlib
import pikepdf
import pypdf
import pypdfium2
import Quartz
from Foundation import NSURL, NSAttributedString
from reportlab import rl_config
from reportlab.lib.pagesizes import A5
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.ttfonts import TTFont
from reportlab.pdfgen import canvas

matplotlib.use("pdf")
from matplotlib import pyplot

rl_config.invariant = 1
HERE = pathlib.Path(__file__).parent
FONT = next((HERE.parents[3] / "report-pdf" / "fonts").glob("*Regular.ttf"))
LINES = [
    "Relatório de situação: ação, coração, à, é, õ, ü e ç.",
    "O João pagou 1 500 MT à Ana & ao Rui <urgente> no «mercado».",
    "Símbolos € … – e o ofício final do fluxo.",
]
SECOND = "Segunda página, com o número +258 84 000 0000."
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"


def write(name, data, expected=None):
    """Guarda o PDF e o que o PDFium lê nele."""
    data = bytes(data)
    (HERE / name).write_bytes(data)
    if expected is None:
        document = pypdfium2.PdfDocument(data)
        expected = [page.get_textpage().get_text_range() for page in document]
    lines = []
    for number, text in enumerate(expected, 1):
        if text.strip():
            # O PDFium troca o hífen do fim de uma linha por este.
            lines += [f"== PAGE {number}", text.replace("\r\n", "\n").strip()]
    (HERE / f"{name}.txt").write_text("".join(f"{line}\n" for line in lines), encoding="utf-8")
    return data


def by_reportlab(font=None, encoding=None, scan=False, **options):
    pdfmetrics.registerFont(TTFont("Livre", str(FONT)))
    target = io.BytesIO()
    page = canvas.Canvas(target, pagesize=A5, **options)
    page.setTitle("Situação — março")
    page.setAuthor("Zé da Silva")
    if scan:
        page.drawImage(scan, 0, 0, *A5)
        page.showPage()
        page.save()
        return target.getvalue()
    if encoding:
        page.setFont("Helvetica", 11)
        pdfmetrics.registerFont(pdfmetrics.Font("Outra", "Helvetica", encoding))
        font = "Outra"
    text = page.beginText(40, 500)
    text.setFont(font, 11)
    for line in LINES:
        text.textLine(line)
    page.drawText(text)
    page.showPage()
    page.setFont(font, 11)
    page.drawString(40, 500, SECOND)
    page.showPage()
    page.save()
    return target.getvalue()


def by_fpdf():
    page = fpdf.FPDF(format="A5")
    page.set_creation_date(__import__("datetime").datetime(2026, 3, 14, 9, 26, 52, tzinfo=__import__("datetime").timezone.utc))
    page.set_title("Situação")
    page.add_font("Livre", fname=str(FONT))
    page.set_font("Livre", size=11)
    page.add_page()
    page.multi_cell(0, 6, "\n".join(LINES), align="J")
    page.add_page()
    # Uma tabela: as células estão afastadas, e não há espaços entre elas.
    with page.table(headings_style=fpdf.FontFace()) as table:
        for row in [("Nome", "Número"), ("Zé", "+258 84 000 0000")]:
            cells = table.row()
            for cell in row:
                cells.cell(cell)
    return page.output()


def by_quartz():
    CoreText.CTFontManagerRegisterFontsForURL(NSURL.fileURLWithPath_(str(FONT)), 1, None)
    descriptors = CoreText.CTFontManagerCreateFontDescriptorsFromURL(NSURL.fileURLWithPath_(str(FONT)))
    font = CoreText.CTFontCreateWithFontDescriptor(descriptors[0], 11, None)
    data = Quartz.CFDataCreateMutable(None, 0)
    box = Quartz.CGRectMake(0, 0, 420, 595)
    context = Quartz.CGPDFContextCreate(Quartz.CGDataConsumerCreateWithCFData(data), box, {"Title": "Situação"})
    for text in ["\n".join(LINES), SECOND]:
        Quartz.CGPDFContextBeginPage(context, None)
        styled = NSAttributedString.alloc().initWithString_attributes_(text, {CoreText.kCTFontAttributeName: font})
        setter = CoreText.CTFramesetterCreateWithAttributedString(styled)
        path = Quartz.CGPathCreateWithRect(Quartz.CGRectMake(40, 40, 340, 500), None)
        CoreText.CTFrameDraw(CoreText.CTFramesetterCreateFrame(setter, (0, 0), path, None), context)
        Quartz.CGPDFContextEndPage(context)
    Quartz.CGPDFContextClose(context)
    return bytes(data)


def by_chrome(folder):
    letters = base64.b64encode(FONT.read_bytes()).decode()
    body = "".join(f"<p>{line.replace('&', '&amp;').replace('<', '&lt;')}</p>" for line in LINES)
    source = folder / "a.html"
    source.write_text(
        f"""<html lang=pt><meta charset=utf-8><title>Situação</title><style>
        @font-face {{ font-family: Livre; src: url(data:font/ttf;base64,{letters}) }}
        body {{ font: 11pt Livre }} @page {{ size: A5 }}</style>
        {body}<table><tr><td>Nome<td>Número<tr><td>Zé<td>+258 84 000 0000</table>
        <p style="break-before: page">{SECOND}</p></html>""",
        encoding="utf-8",
    )
    target = folder / "a.pdf"
    options = ["--headless=new", "--disable-gpu", "--no-first-run", "--disable-background-networking"]
    own = [f"--user-data-dir={folder / 'perfil'}", "--no-pdf-header-footer", f"--print-to-pdf={target}"]
    subprocess.run([CHROME, *options, *own, source.as_uri()], check=True, capture_output=True, timeout=120)
    return target.read_bytes()


def by_matplotlib():
    """Letras desenhadas (Type 3), com os nomes delas."""
    pyplot.rcParams["pdf.fonttype"] = 3
    figure = pyplot.figure(figsize=(5, 2))
    for place, line in zip((0.8, 0.5, 0.2), LINES, strict=True):
        figure.text(0.02, place, line, fontsize=8)
    target = io.BytesIO()
    figure.savefig(target, metadata={"CreationDate": None, "Title": "Situação"})
    return target.getvalue()


def again(data, change=None, **options):
    target = io.BytesIO()
    with pikepdf.open(io.BytesIO(data)) as document:
        if change:
            change(document)
        document.save(target, deterministic_id="encryption" not in options, **options)
    return target.getvalue()


def without_map(document):
    for page in document.pages:
        for font in page.Resources.Font.values():
            if "/ToUnicode" in font:
                del font.ToUnicode


def changed(data):
    """Acrescenta ao fim, sem tocar no que lá estava: outro título, e uma terceira página."""
    writer = pypdf.PdfWriter(io.BytesIO(data), incremental=True)
    writer.add_metadata({"/Title": "Outro título"})
    writer.add_page(pypdf.PdfReader(io.BytesIO(data)).pages[1])
    target = io.BytesIO()
    writer.write(target)
    return target.getvalue()


with tempfile.TemporaryDirectory() as temporary:
    folder = pathlib.Path(temporary)
    plain = write("reportlab.pdf", by_reportlab("Livre"))
    # Sem letras no ficheiro, e sem larguras: são das que todos os leitores têm.
    basic = write("reportlab-winansi.pdf", by_reportlab(encoding="WinAnsiEncoding"))
    write("reportlab-macroman.pdf", by_reportlab(encoding="MacRomanEncoding"))
    embedded = write("fpdf2.pdf", by_fpdf())
    write("quartz.pdf", by_quartz())
    write("chrome.pdf", by_chrome(folder))
    write("matplotlib.pdf", by_matplotlib())
    pack = pikepdf.ObjectStreamMode.generate
    write("qpdf-fluxos.pdf", again(embedded, object_stream_mode=pack))
    write("qpdf-linear.pdf", again(basic, linearize=True, object_stream_mode=pack))
    write("pypdf-acrescentado.pdf", changed(plain))
    # Daqui para a frente não há texto que um programa possa dizer.
    write("sem-mapa.pdf", again(embedded, without_map), [])
    for name, keys in {"cifrado": ("dona", "segredo"), "cifrado-sem-pedir": ("dona", "")}.items():
        lock = pikepdf.Encryption(owner=keys[0], user=keys[1])
        write(f"{name}.pdf", again(basic, encryption=lock), [])
    from PIL import Image

    image = folder / "a.png"
    Image.new("L", (60, 80), 200).save(image)
    write("digitalizado.pdf", by_reportlab(scan=str(image)), [])
