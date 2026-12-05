#!/usr/bin/env python3
"""Independent M6A holdout with deliberately difficult synthetic layouts.

Truth boxes remain in the upright 600 x 800 pt coordinate system; yaw is
positive for a physical clockwise turn about the page centre, in degrees.
Nothing from the main corpus or private documents is reused as page content.
"""
import argparse
import io
import json
from pathlib import Path

import pypdfium2 as pdfium
from PIL import Image, ImageDraw
from reportlab.lib.utils import ImageReader
from reportlab.pdfgen import canvas

from corpus import HEIGHT, WIDTH, cell_table, page, render_source


def erased_divider(source, table):
    """Make one divider discontinuous, without touching any text glyphs."""
    # The furthest-right internal divider has a ~7pt text inset on each
    # right-hand cell; erase only its central strip, not a row boundary.
    x = table["cells"][2]["bbox"][2]
    pdf = pdfium.PdfDocument(source)
    p = pdf[0]
    bitmap = p.render(scale=3)
    try:
        base = bitmap.to_pil().convert("RGB")
        draw = ImageDraw.Draw(base)
        for cell in (c for c in table["cells"] if c["col"] == 2 and c["row"] >= 1):
            _, y0, _, y1 = cell["bbox"]
            for top in range(y0 + 2, y1 - 4, 8):
                draw.rectangle((3*(x-1), 3*top, 3*(x+1), 3*min(top+4, y1-2)), fill="white")
        return base
    finally:
        bitmap.close()
        p.close()
        pdf.close()


def image_page(image, yaw):
    result = io.BytesIO()
    doc = canvas.Canvas(result, pagesize=(WIDTH, HEIGHT), invariant=1, pageCompression=1)
    tilted = image.rotate(-yaw, resample=Image.Resampling.BICUBIC,
                          expand=False, fillcolor="white") if yaw else image
    try:
        doc.drawImage(ImageReader(tilted), 0, 0, WIDTH, HEIGHT)
        doc.showPage()
        doc.save()
    finally:
        if tilted is not image:
            tilted.close()
    return result.getvalue()


def cases():
    skew_rows = [
        ["Référence", "Valeur", "Solde", "Observation"],
        ["AX-31", "169,48", "614,72", "Provisoire"],
        ["BZ-74", "287,15", "331,19", "Écart à examiner"],
        ["CQ-09", "418,92", "52,61", "Étalonnage"],
        ["DU-62", "705,63", "91,47", "Conforme"],
    ]
    broken = cell_table(skew_rows, [108, 108, 101, 194], [37, 40, 45, 37, 47], x=54, y=181)
    skew = cell_table([
        ["Objet", "Pièces", "Avoir"],
        ["Moteur fictif", "27", "812,91"],
        ["Boîtier cobalt", "63", "45,17"],
        ["Anneau ivoire", "82", "309,58"],
        ["Vis amarante", "54", "672,13"],
    ], [209, 137, 167], [36, 34, 41, 38, 40], x=40, y=229)
    borderless = cell_table([
        ["Code", "Description", "Quantité", "Contrôle"],
        ["R-99", "Capteur à blanc\nDeuxième mesure", "", "607,91"],
        ["T-38", "", "73", "Attente"],
        ["U-82", "Lecteur synthétique", "54", ""],
        ["V-71", "Support rouge\nÉprouvette", "18", "519,64"],
    ], [102, 188, 96, 114], [27, 55, 33, 38, 53], x=48, y=192, ruled=False)
    negative = page("Bordereau de démonstration", notes=[
        (48, 172, "Document"), (233, 172, "Révision"), (400, 172, "Diffusion"),
        (48, 193, "Exemple 23"), (233, 193, "Édition 70"), (400, 193, "Brouillon"),
        (48, 221, "Repère"), (233, 221, "Source"), (400, 221, "Nature"),
        (48, 243, "Essai 49"), (233, 243, "Simulation"), (400, 243, "Note courte"),
        (48, 316, "Ces champs indépendants constituent un formulaire, pas un tableau."),
    ])
    return [
        ("stress_scan_skew3", page("Inventaire de simulation", [skew]), 3.0, False),
        ("stress_scan_interrupted_rule", page("Registre fictif à trait effacé", [broken]), 0.0, True),
        ("stress_native_sparse_multiline", page("Fournitures de contrôle fictives", [borderless]), None, False),
        ("stress_native_form_negative", negative, None, False),
    ]


def generate(destination):
    destination = Path(destination)
    destination.mkdir(parents=True, exist_ok=True)
    truth = []
    for tag, spec, yaw, broken in cases():
        source = render_source([spec])
        raster = yaw is not None
        if raster:
            if broken:
                image = erased_divider(source, spec["tables"][0])
            else:
                pdoc = pdfium.PdfDocument(source)
                p = pdoc[0]
                bitmap = p.render(scale=3)
                try:
                    image = bitmap.to_pil().convert("RGB")
                finally:
                    bitmap.close()
                    p.close()
                    pdoc.close()
            try:
                source = image_page(image, yaw)
            finally:
                image.close()
        filename = f"{tag}.pdf"
        (destination / filename).write_bytes(source)
        truth.append(dict(id=tag, file=filename, pages=[dict(
            page=0, width=WIDTH, height=HEIGHT, raster=raster, rotation=0,
            stress=True, yaw=yaw or 0.0,
            tables=[{k: t[k] for k in ("bbox", "cells")} for t in spec["tables"]],
        )]))
    (destination / "truth.json").write_text(
        json.dumps(truth, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    return truth


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    generate(args.out)
