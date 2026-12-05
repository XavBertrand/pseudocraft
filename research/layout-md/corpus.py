#!/usr/bin/env python3
"""Generate public, entirely invented PDF fixtures and cell-level ground truth.

Coordinates in truth.json are PDF points, from the top left of an upright
page. Raster rotation is the clockwise transform applied to the pixels, not
PDF /Rotate metadata. No document is read from disk except generated files.
"""

import argparse
import io
import json
from pathlib import Path

import pypdfium2 as pdfium
from PIL import Image
from reportlab.lib import colors
from reportlab.lib.utils import ImageReader
from reportlab.pdfbase.pdfmetrics import stringWidth
from reportlab.pdfgen import canvas


WIDTH = 600
HEIGHT = 800


def cell_table(rows, widths, heights, *, x=44, y=182, ruled=True, merges=()):
    """Build cells independently of the extractor's geometry or OCR."""
    if len(rows) != len(heights) or any(len(row) != len(widths) for row in rows):
        raise ValueError("table shape")
    xs, ys = [x], [y]
    for width in widths:
        xs.append(xs[-1] + width)
    for height in heights:
        ys.append(ys[-1] + height)
    if xs[-1] > WIDTH - 28 or ys[-1] > HEIGHT - 70:
        raise ValueError("table does not fit the fixture page")
    spans = {}
    covered = set()
    for r, c, rs, cs in merges:
        area = {(i, j) for i in range(r, r + rs) for j in range(c, c + cs)}
        if not area or covered & area or r + rs > len(rows) or c + cs > len(widths):
            raise ValueError("bad fixture span")
        if any(rows[i][j] for i, j in area - {(r, c)}):
            raise ValueError("a covered cell would discard text")
        spans[r, c] = (rs, cs)
        covered.update(area)
    cells = []
    for r, row in enumerate(rows):
        for c, value in enumerate(row):
            if (r, c) in covered and (r, c) not in spans:
                continue
            rs, cs = spans.get((r, c), (1, 1))
            cells.append(
                dict(row=r, col=c, rowspan=rs, colspan=cs,
                     bbox=[xs[c], ys[r], xs[c + cs], ys[r + rs]], text=value)
            )
    return dict(bbox=[xs[0], ys[0], xs[-1], ys[-1]], cells=cells, ruled=ruled)


def page(title, tables=(), *, notes=(), footer="Données de démonstration entièrement fictives."):
    return dict(title=title, tables=list(tables), notes=list(notes), footer=footer)


def render_source(page_specs):
    stream = io.BytesIO()
    doc = canvas.Canvas(stream, pagesize=(WIDTH, HEIGHT), invariant=1, pageCompression=1)
    doc.setTitle("M6A — fixture synthétique")
    for spec in page_specs:
        doc.setFillColor(colors.black)
        doc.setFont("Helvetica-Bold", 18)
        doc.drawString(44, HEIGHT - 64, spec["title"])
        doc.setFont("Helvetica", 11)
        for x, y, value in spec["notes"]:
            doc.drawString(x, HEIGHT - y, value)
        for table in spec["tables"]:
            doc.setLineWidth(0.75)
            doc.setStrokeColor(colors.HexColor("#333333"))
            if table["ruled"]:
                # Draw each shared boundary once; a span deliberately has
                # no interior line crossing it.
                segments = set()
                for cell in table["cells"]:
                    x0, y0, x1, y1 = cell["bbox"]
                    segments.update(((x0, y0, x1, y0), (x0, y1, x1, y1),
                                     (x0, y0, x0, y1), (x1, y0, x1, y1)))
                for x0, y0, x1, y1 in sorted(segments):
                    doc.line(x0, HEIGHT-y0, x1, HEIGHT-y1)
            for cell in table["cells"]:
                x0, y0, x1, y1 = cell["bbox"]
                font = "Helvetica-Bold" if cell["row"] == 0 else "Helvetica"
                doc.setFont(font, 11)
                for n, line in enumerate(cell["text"].splitlines()):
                    baseline = y0 + 17 + 14*n
                    if baseline > y1 - 4 or stringWidth(line, font, 11) > x1 - x0 - 14:
                        raise ValueError(f"text does not fit generator cell: {line!r}")
                    doc.drawString(x0 + 7, HEIGHT - baseline, line)
        doc.setFont("Helvetica-Oblique", 9)
        doc.drawString(44, 46, spec["footer"])
        doc.showPage()
    doc.save()
    return stream.getvalue()


def scan(source, angle, *, dpi=200):
    """Make true raster-only pages, preserving the point-to-pixel aspect ratio."""
    stream = io.BytesIO()
    doc = canvas.Canvas(stream, invariant=1, pageCompression=1)
    pdf = pdfium.PdfDocument(source)
    try:
        for index in range(len(pdf)):
            p = pdf[index]
            bitmap = p.render(scale=dpi/72)
            try:
                base = bitmap.to_pil().convert("RGB")
                image = base if angle == 0 else base.rotate(-angle, expand=True)
                iw, ih = (HEIGHT, WIDTH) if angle in (90, 270) else (WIDTH, HEIGHT)
                doc.setPageSize((iw, ih))
                doc.drawImage(ImageReader(image), 0, 0, width=iw, height=ih)
                doc.showPage()
                if image is not base:
                    image.close()
                base.close()
            finally:
                bitmap.close()
                p.close()
    finally:
        pdf.close()
    doc.save()
    return stream.getvalue()


def specifications():
    invoice = page("Facture fictive FAC-701", [cell_table([
        ["Désignation", "Quantité", "Prix unitaire", "Montant"],
        ["Équerre azur", "17", "42,31 EUR", "719,27 EUR"],
        ["Carton moka", "29", "7,62 EUR", "220,98 EUR"],
        ["Kit cuivre", "43", "9,17 EUR", "394,31 EUR"],
    ], [182, 91, 115, 124], [30, 30, 30, 30], y=175)],
                   notes=[(44, 100, "Référence de contrôle EXT-701, hors du tableau.")])
    salary = page("Bulletin fictif B-811", [cell_table([
        ["Rubrique", "Base", "Taux", "Montant"],
        ["Salaire de base", "148,21", "18,23", "2701,87"],
        ["Prime d'essai", "2,37", "31,45", "74,54"],
        ["Retenue fictive", "3,94", "12,79", "-50,39"],
        ["Net de démonstration", "", "", "2726,02"],
    ], [194, 99, 99, 120], [31, 31, 31, 31, 31], ruled=False, y=190)],
                  notes=[(44, 101, "Établissement fictif ATELIER ZÉRO. Aucun salarié réel.")])
    merged = page("Registre fictif à en-têtes groupés", [cell_table([
        ["Période", "Montants cumulés", "", "Observation"],
        ["", "Entrées", "Sorties", ""],
        ["Lot R-A", "903,14", "217,36", "Contrôle manuel\nsur deux lignes"],
        ["Lot R-B", "811,42", "319,78", "Aucun écart"],
        ["Lot R-C", "745,58", "126,89", "Estimation\nhors simulation"],
    ], [108, 112, 112, 180], [30, 28, 48, 32, 48],
        merges=[(0, 0, 2, 1), (0, 1, 1, 2), (0, 3, 2, 1)], y=174)])
    bank1 = page("Relevé de simulation REL-913 (1/2)", [cell_table([
        ["Date", "Libellé", "Débit", "Crédit"],
        ["03/02/2099", "Ajustement alpha", "", "811,13"],
        ["04/02/2099", "Opération bêta", "219,64", ""],
        ["06/02/2099", "Lot gamma", "", "93,72"],
        ["08/02/2099", "Report physique", "56,08", ""],
    ], [105, 199, 100, 108], [27, 35, 29, 38, 29], ruled=False, y=185)])
    bank2 = page("Relevé de simulation REL-913 (2/2)", [cell_table([
        ["Date", "Libellé", "Débit", "Crédit"],
        ["09/02/2099", "Ajustement delta", "", "376,83"],
        ["11/02/2099", "Lot epsilon", "239,81", ""],
        ["13/02/2099", "Clôture simulée", "", "17,93"],
    ], [105, 199, 100, 108], [27, 30, 42, 30], ruled=False, y=174)],
                 footer="Fin de la simulation. Les en-têtes sont répétés volontairement.")
    negative = page("Note fictive, deux colonnes de prose", notes=[
        (44, 162, "Le lot de démonstration est prêt."),
        (314, 162, "Lire cette colonne après la première."),
        (44, 181, "Ce paragraphe explique la méthode."),
        (314, 181, "Le paragraphe se poursuit ici."),
        (44, 204, "Aucun total ne figure dans cette note."),
        (314, 204, "Une seule ligne contient le nombre 517."),
        (44, 227, "Ces colonnes ne sont pas un tableau."),
        (314, 227, "Fin de la deuxième colonne."),
    ])
    pair = page("Deux tableaux indépendants", [
        cell_table([["Pièce", "Qté"], ["Pastille azur", "351"], ["Pastille ocre", "551"]],
                   [144, 71], [26, 29, 29], y=173),
        cell_table([["Code", "Montant"], ["SERIE-A7", "60,31"], ["SERIE-A8", "96,74"]],
                   [118, 92], [27, 32, 33], x=339, y=181),
    ])
    return [
        ("native_invoice_ruled", [invoice], None),
        ("native_salary_borderless", [salary], None),
        ("native_merged_multiline", [merged], None),
        ("native_bank_multipage", [bank1, bank2], None),
        ("native_prose_negative", [negative], None),
        ("native_two_tables", [pair], None),
        ("scan_invoice_ruled", [invoice], 0),
        ("scan_salary_borderless", [salary], 0),
        ("scan_merged_turned90", [merged], 90),
        ("scan_invoice_turned180", [invoice], 180),
        ("scan_bank_turned270", [bank1], 270),
    ]


def generate(destination):
    destination.mkdir(parents=True, exist_ok=True)
    truth = []
    for tag, specs, angle in specifications():
        source = render_source(specs)
        filename = f"{tag}.pdf"
        (destination / filename).write_bytes(source if angle is None else scan(source, angle))
        pages = []
        for n, spec in enumerate(specs):
            pages.append(dict(
                page=n, width=WIDTH, height=HEIGHT, raster=angle is not None, rotation=angle or 0,
                tables=[{k: t[k] for k in ("bbox", "cells")} for t in spec["tables"]],
            ))
        truth.append(dict(id=tag, file=filename, pages=pages))
    (destination / "truth.json").write_text(
        json.dumps(truth, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    return truth


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    truth = generate(args.out)
    pages = [p for d in truth for p in d["pages"]]
    cells = [c for p in pages for t in p["tables"] for c in t["cells"]]
    print(f"{len(truth)} PDFs, {len(pages)} pages, {len(cells)} ground-truth cells")


if __name__ == "__main__":
    main()
