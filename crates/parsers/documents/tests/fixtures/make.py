"""Faz o corpus de DOC-001 com programas que não são os nossos, e o que outro programa lê em cada ficheiro.

Só num macOS, por causa do `textutil`, do `ditto` e do `zip`:
    uv run --no-project --with python-docx==1.2.0 --with openpyxl==3.1.5 --with xlsxwriter==3.2.9 \
      --with python-pptx==1.0.2 --with python-calamine==0.12.0 python -W ignore make.py

Tudo o que aqui está é inventado. Cada `x.txt` é o que se espera de `x`: uma linha `== tipo parte nome` antes do
texto de cada parte, lido por um programa que não escreveu o ficheiro, menos no PPTX (só há um que se use).
Num ZIP, uma linha por entrada, como o `zipinfo` a vê.
"""

import datetime
import pathlib
import subprocess
import tempfile
import zipfile

import docx
import openpyxl
import pptx
import python_calamine
import xlsxwriter
from openpyxl.utils.datetime import to_excel

HERE = pathlib.Path(__file__).parent
WHEN = datetime.datetime(2026, 3, 14, 9, 26, 52)
PARAGRAPHS = [
    "Relatório de situação: ação, coração, à, é, õ, ü e ç.",
    "O João pagou 1 500 MT à Ana & ao Rui <urgente> no «mercado».",
    "Emojis 🚓👍🏽 e símbolos € £ … ficam.",
]


def write(name, parts):
    lines = []
    # Uma folha vazia não tem texto nenhum.
    for kind, part, title, text in (part for part in parts if part[3].strip()):
        lines += [f"== {kind} {part} {title}".rstrip(), text.strip()]
    (HERE / f"{name}.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")


def textutil(path):
    command = ["textutil", "-convert", "txt", "-encoding", "UTF-8", "-stdout", str(path)]
    return subprocess.run(command, check=True, capture_output=True).stdout.decode("utf-8")


def docx_by_textutil(folder):
    html = "".join(f"<p>{p.replace('&', '&amp;').replace('<', '&lt;')}</p>" for p in PARAGRAPHS)
    source = folder / "a.html"
    table = "<table><tr><td>Nome</td><td>Número</td></tr><tr><td>Zé</td><td>+258 84 000 0000</td></tr></table>"
    page = f'<html><head><meta charset="utf-8"><title>Situação</title></head><body><h1>Título</h1>{html}{table}</body></html>'
    source.write_text(page, encoding="utf-8")
    target = HERE / "textutil.docx"
    subprocess.run(["textutil", "-convert", "docx", "-output", str(target), str(source)], check=True)
    document = docx.Document(str(target))
    text = []
    for block in document.iter_inner_content():
        if hasattr(block, "text"):
            text.append(block.text)
        else:
            text += [cell.text for row in block.rows for cell in row.cells]
    write("textutil.docx", [("PAGE", 0, "", "\n".join(text))])


def docx_by_python():
    document = docx.Document()
    section = document.sections[0]
    section.header.paragraphs[0].text = "Cabeçalho da secção"
    section.footer.paragraphs[0].text = "Rodapé da secção"
    document.add_heading("Primeira página", 1)
    for paragraph in PARAGRAPHS:
        document.add_paragraph(paragraph)
    first = document.add_paragraph("Coluna\tseguinte\nlinha nova")
    document.add_page_break()
    document.add_heading("Segunda página", 1)
    table = document.add_table(2, 2)
    for index, text in enumerate(["a1", "b1", "a2", "b2 ção"]):
        table.cell(index // 2, index % 2).text = text
    document.add_comment(first.runs, text="Confirmar com o João", author="Inês Mondlane", initials="IM")
    core = document.core_properties
    core.author, core.title, core.last_modified_by = "Ana Macuácua", "Relatório", "Rui"
    core.created = core.modified = WHEN
    document.save(HERE / "python.docx")
    # O `textutil` não diz as páginas: a quebra é um carácter de mudança de página, ou nada.
    body = textutil(HERE / "python.docx")
    at = body.index("Segunda página")
    write("python.docx", [
        ("PAGE", 1, "", body[:at]),
        ("PAGE", 2, "", body[at:]),
        ("HEADER", 0, "", "Cabeçalho da secção"),
        ("FOOTER", 0, "", "Rodapé da secção"),
        ("COMMENT", 0, "Inês Mondlane", "Confirmar com o João"),
    ])


def shown(value):
    if isinstance(value, bool):
        return str(value).upper()
    if isinstance(value, (datetime.date, datetime.datetime)):
        value = to_excel(value)
    if isinstance(value, float) and value.is_integer():
        value = int(value)
    return str(value)


def sheets(name, comments=()):
    book = python_calamine.CalamineWorkbook.from_path(str(HERE / name))
    parts = []
    for number, title in enumerate(book.sheet_names, 1):
        rows = book.get_sheet_by_name(title).to_python()
        rows = ["\t".join(shown(value) for value in row if value != "") for row in rows]
        parts.append(("SHEET", number, title, "\n".join(rows)))
        parts += [("COMMENT", number, title, text) for on, text in comments if on == number]
    write(name, parts)


def xlsx_by_openpyxl():
    book = openpyxl.Workbook()
    sheet = book.active
    sheet.title = "Pagamentos & ação"
    sheet.append(["Nome", "Valor", "Data", "Pago"])
    sheet.append(["Zé Mário", 1500.5, WHEN.date(), True])
    sheet.append(["Ana", 0.1, None, False])
    sheet["A2"].comment = openpyxl.comments.Comment("Ver o recibo", "Rui")
    other = book.create_sheet("Segunda")
    other["C7"] = "sozinha & só"
    other["C7"].number_format = "@"
    book.properties.creator, book.properties.created = "Ana Macuácua", WHEN
    book.save(HERE / "openpyxl.xlsx")
    sheets("openpyxl.xlsx", [(1, "Ver o recibo")])


def xlsx_by_xlsxwriter():
    book = xlsxwriter.Workbook(str(HERE / "xlsxwriter.xlsx"))
    book.set_properties({"title": "Contas", "author": "Rui", "created": WHEN})
    sheet = book.add_worksheet("Janeiro")
    bold = book.add_format({"bold": True})
    sheet.write_row(0, 0, ["Descrição", "Total"])
    sheet.write_rich_string(1, 0, "Texto ", bold, "às partes", " aqui")
    sheet.write_formula(1, 1, "=1+2", None, 3)
    sheet.write_formula(2, 0, '="a"&"b"', None, "ab")
    sheet.write_number(3, 0, 258840000000)
    sheet.write_string(4, 0, "  com espaços  ")
    book.add_worksheet("Vazia")
    book.add_worksheet("Março").write_string(0, 0, "fim")
    book.close()
    sheets("xlsxwriter.xlsx")


def pptx_by_python():
    show = pptx.Presentation()
    layout = show.slide_layouts[1]
    for title, body, notes in [("Início ação", "ponto um\nponto dois", "Dizer olá à Inês"), ("Fim", "último", None)]:
        slide = show.slides.add_slide(layout)
        slide.shapes.title.text = title
        slide.placeholders[1].text = body
        if notes:
            slide.notes_slide.notes_text_frame.text = notes
    cells = show.slides[1].shapes.add_table(1, 2, 0, 0, 1_000_000, 500_000).table
    cells.cell(0, 0).text, cells.cell(0, 1).text = "célula A", "célula B"
    show.core_properties.author, show.core_properties.created = "Ana Macuácua", WHEN
    show.save(HERE / "python.pptx")
    # A segunda passa para primeiro lugar: a ordem é a da apresentação, e não a dos nomes dos ficheiros.
    show = pptx.Presentation(HERE / "python.pptx")
    order = show.slides._sldIdLst
    order.insert(0, order[1])
    show.save(HERE / "python.pptx")
    parts = []
    for number, slide in enumerate(pptx.Presentation(HERE / "python.pptx").slides, 1):
        text = []
        for shape in slide.shapes:
            if shape.has_text_frame:
                text.append(shape.text_frame.text)
            elif shape.has_table:
                text += [cell.text for row in shape.table.rows for cell in row.cells]
        parts.append(("SLIDE", number, "", "\n".join(text)))
        if slide.has_notes_slide:
            text = slide.notes_slide.notes_text_frame.text
            parts.append(("SLIDE_NOTES", number, "", text))
    write("python.pptx", parts)


def listed(name):
    """Tamanho, tamanho guardado, data, se está cifrado (maiúscula no `zipinfo`) e nome."""
    lines = []
    with zipfile.ZipFile(HERE / name) as archive:
        # O `zip` e o `ditto` escrevem UTF-8 sem o dizerem, e o `zipfile` lê-o como CP437.
        names = [
            entry.filename if entry.flag_bits & 0x800 else entry.filename.encode("cp437").decode("utf-8")
            for entry in archive.infolist()
        ]
    out = subprocess.run(["zipinfo", "-lT", str(HERE / name)], check=True, capture_output=True).stdout
    found = [line.split(None, 9) for line in out.decode("utf-8", "replace").splitlines()[2:-1]]
    for parts, own in zip(found, names, strict=True):
        [_, _, _, size, kind, packed, _, when, *_] = parts
        when = datetime.datetime.strptime(when, "%Y%m%d.%H%M%S")
        # O `zipinfo` troca letras no nome: esse vem do `zipfile`.
        lines.append(f"{size} {packed} {when:%Y-%m-%d %H:%M:%S} {int(kind[0].isupper())} {own}")
    (HERE / f"{name}.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")


def zips(folder):
    source = folder / "pasta"
    (source / "ação").mkdir(parents=True)
    (source / "ação" / "notas.txt").write_text("texto " * 200, encoding="utf-8")
    (source / "vazio.txt").write_text("")
    (source / "dentro.zip").write_bytes(b"PK\x05\x06" + b"\0" * 18)
    for path in [*source.rglob("*"), source]:
        subprocess.run(["touch", "-t", "202603140926.52", str(path)], check=True)
    makers = {
        "infozip.zip": ["zip", "-qrX"],
        "infozip-cifrado.zip": ["zip", "-qrX", "-P", "segredo"],
        "libarchive.zip": ["bsdtar", "--format", "zip", "-cf"],
    }
    for name, command in makers.items():
        (HERE / name).unlink(missing_ok=True)
        subprocess.run([*command, str(HERE / name), "pasta"], check=True, cwd=folder)
        listed(name)
    subprocess.run(["ditto", "-c", "-k", "--norsrc", str(source), str(HERE / "ditto.zip")], check=True)
    listed("ditto.zip")
    with zipfile.ZipFile(HERE / "python.zip", "w") as archive:
        for name, method in [("a.txt", zipfile.ZIP_STORED), ("../fora/ção.txt", zipfile.ZIP_DEFLATED), ("/etc/x", 0)]:
            entry = zipfile.ZipInfo(name, WHEN.timetuple()[:6])
            entry.compress_type = method
            archive.writestr(entry, "conteúdo " * 50)
    listed("python.zip")


with tempfile.TemporaryDirectory() as temporary:
    folder = pathlib.Path(temporary)
    docx_by_textutil(folder)
    docx_by_python()
    xlsx_by_openpyxl()
    xlsx_by_xlsxwriter()
    pptx_by_python()
    zips(folder)
