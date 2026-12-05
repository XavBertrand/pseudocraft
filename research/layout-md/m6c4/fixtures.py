#!/usr/bin/env python3
"""Regenerate only synthetic M6A PDFs and independent M6C.4 fixtures."""
import argparse
import copy
import hashlib
import io
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from corpus import HEIGHT, WIDTH, cell_table, generate as m6a, page, render_source, scan
from PIL import Image, ImageDraw
from pypdf import PdfReader, PdfWriter
from pypdf.generic import RectangleObject
from reportlab.lib.utils import ImageReader
from reportlab.pdfgen.canvas import Canvas
from stress import generate as m6a_stress


def tensor(table):
    return {k: table[k] for k in ("bbox", "cells")}


def transformed_pdf(source, *, crop=None, rotation=0):
    writer = PdfWriter()
    writer.append_pages_from_reader(PdfReader(io.BytesIO(source)))
    page_obj = writer.pages[0]
    if crop is not None:
        page_obj.cropbox = RectangleObject(crop)
    if rotation:
        page_obj.rotate(rotation)
    out = io.BytesIO()
    writer.write(out)
    return out.getvalue()


def basic_table():
    return cell_table([
        ["Contrôle", "Valeur", "Note"], ["Axe azur", "75,83", "Mesure à froid"],
        ["Axe ambre", "-362,91", "Mesure à chaud"], ["Axe ocre", "518,44", ""],
    ], [158, 109, 180], [29, 34, 30, 34], x=63, y=191)


def mini_pdf(table, *, nested=False, mixed=False):
    """Same synthetic table at known coordinates, with optional Form or image."""
    out = io.BytesIO()
    canvas = Canvas(out, pagesize=(WIDTH, HEIGHT), invariant=1, pageCompression=1)
    canvas.setTitle("M6C.4 — document entièrement synthétique")
    canvas.setFont("Helvetica-Bold", 18)
    canvas.drawString(65, HEIGHT - 113, "Registre d'axes — exemple fictif")
    if nested:
        canvas.beginForm("m6c_inner", 0, 0, WIDTH, HEIGHT)
    lines = set()
    for c in table["cells"]:
        l, t, r, b = c["bbox"]
        lines.update(((l,t,r,t), (l,b,r,b), (l,t,l,b), (r,t,r,b)))
    canvas.setLineWidth(0.75)
    for l,t,r,b in sorted(lines):
        canvas.line(l,HEIGHT-t,r,HEIGHT-b)
    canvas.setFont("Helvetica", 11)
    for c in table["cells"]:
        l, t, _, _ = c["bbox"]
        if c["text"]:
            canvas.drawString(l+7, HEIGHT-t-17, c["text"])
    if nested:
        canvas.endForm()
        canvas.beginForm("m6c_outer", 0, 0, WIDTH, HEIGHT)
        canvas.saveState()
        # Nonzero local transforms cancel in page coordinates: extraction must
        # handle both matrices to recover the original position.
        canvas.translate(-11, 6)
        canvas.doForm("m6c_inner")
        canvas.restoreState()
        canvas.endForm()
        canvas.saveState()
        canvas.translate(11, -6)
        canvas.doForm("m6c_outer")
        canvas.restoreState()
    if mixed:
        with Image.new("RGB", (410, 85), "white") as image:
            draw = ImageDraw.Draw(image)
            draw.text((10,25), "ANNEXE RASTER 98314", fill="black", font_size=25)
            canvas.drawImage(ImageReader(image), 64, HEIGHT-456, width=205, height=42.5)
    canvas.showPage()
    canvas.save()
    return out.getvalue()


def transformed_table(table, *, origin=(0, 0), clockwise=0, height=HEIGHT):
    def bbox(box):
        x1,y1,x2,y2 = box
        x1,x2 = x1-origin[0],x2-origin[0]
        y1,y2 = y1-origin[1],y2-origin[1]
        if clockwise == 90:
            return [height-y2,x1,height-y1,x2]
        return [x1,y1,x2,y2]
    out = copy.deepcopy(tensor(table))
    out["bbox"] = bbox(out["bbox"])
    for c in out["cells"]:
        c["bbox"] = bbox(c["bbox"])
    return out


def test_page(kind, table, **extra):
    return dict(page=0, width=WIDTH, height=HEIGHT, raster=kind=="scanned",
                rotation=0, kind=kind, tables=[tensor(table)], **extra)


def write_case(target, tag, pdf, pages):
    name = f"{tag}.pdf"
    (target / name).write_bytes(pdf)
    return dict(id=tag, file=name, pages=pages)


def extra(target):
    table = basic_table()
    data = mini_pdf(table)
    crop = (36, 58, 572, 746)
    cropped = test_page("native", table, pdf_cropbox=list(crop))
    cropped.update(width=536, height=688)
    cropped["tables"] = [transformed_table(table, origin=(36,54))]
    # A portrait grid rotated as PDF metadata is sideways in the display.
    # Bbox is given in both frames; truth rows/columns remain those meant
    # by the author. Full abstention is safe pending frame normalization.
    rotated = test_page("native", table, pdf_declared_rotation=90)
    rotated.update(width=HEIGHT, height=WIDTH)
    rotated["tables"] = [transformed_table(table, clockwise=90)]
    rotated["upright_tables"] = [tensor(table)]
    extra_specs = [
        write_case(target, "m6c4_native_cropped", transformed_pdf(data,crop=crop), [cropped]),
        write_case(target, "m6c4_native_rotated", transformed_pdf(data,rotation=90), [rotated]),
        write_case(target, "m6c4_native_nested_forms", mini_pdf(table,nested=True), [test_page("native",table,nested_forms=2)]),
        write_case(target, "m6c4_mixed_same_page", mini_pdf(table,mixed=True), [
            test_page("mixed",table, literal_anchors=["ANNEXE RASTER 98314"])
        ]),
    ]
    doc = PdfWriter()
    doc.append(io.BytesIO(data))
    doc.append(io.BytesIO(scan(render_source([page("Registre d'axes — annexe scannée",[table])]),0)))
    output = io.BytesIO()
    doc.write(output)
    second = test_page("scanned",table)
    second["page"] = 1
    extra_specs.append(write_case(target,"m6c4_mixed_between_pages",output.getvalue(),[
        test_page("native",table), second
    ]))
    return extra_specs


def rotation_holdout(target):
    """Asymmetric authored table with independent PDF and logical coordinates."""
    crop = (73, 89, 537, 727)
    tx, ty, sx, sy = 113, 581, 1.17, 0.86
    table = cell_table([
        ["Épreuve", "Delta"],
        ["Arc violet", "-73,41"],
        ["Arc sable", "19,83"],
    ], [113, 94], [43, 61, 49], x=19, y=27)
    logical = copy.deepcopy(tensor(table))

    def logical_bbox(bbox):
        l, t, r, b = bbox
        ox, oy = tx - crop[0], crop[3] - ty
        return [ox + sx*l, oy + sy*t, ox + sx*r, oy + sy*b]

    logical["bbox"] = logical_bbox(logical["bbox"])
    for cell in logical["cells"]:
        cell["bbox"] = logical_bbox(cell["bbox"])

    def drawing(local_turn):
        out = io.BytesIO()
        canvas = Canvas(out, pagesize=(WIDTH, HEIGHT), invariant=1, pageCompression=1)
        canvas.saveState()
        canvas.translate(tx, ty)
        canvas.scale(sx, sy)
        canvas.setLineWidth(0.65)
        l, t, r, b = table["bbox"]
        rows = {c["bbox"][1] for c in table["cells"]} | {b}
        columns = {c["bbox"][0] for c in table["cells"]} | {r}
        for y in sorted(rows):
            canvas.line(l, -y, r, -y)
        for x in sorted(columns):
            canvas.line(x, -t, x, -b)
        canvas.setFont("Helvetica", 11)
        for cell in table["cells"]:
            l, t, _, b = cell["bbox"]
            if local_turn and (cell["row"], cell["col"]) == (1, 1):
                canvas.saveState()
                canvas.translate(l + 23, -b + 9)
                canvas.rotate(90)
                canvas.drawString(0, 0, cell["text"])
                canvas.restoreState()
            else:
                canvas.drawString(l + 8, -t - 24, cell["text"])
        canvas.restoreState()
        canvas.showPage()
        canvas.save()
        return out.getvalue()

    cases = []
    for turn, local_turn in [(0, False), (90, False), (180, False), (270, False), (270, True)]:
        expected = test_page(
            "native", table, pdf_cropbox=list(crop), pdf_declared_rotation=turn,
            geometry_expected="abstain" if local_turn else "exact",
        )
        expected.update(width=crop[2]-crop[0], height=crop[3]-crop[1], tables=[logical])
        case_id = "holdout_rotation_local_conflict" if local_turn else f"holdout_rotation_{turn:03d}"
        cases.append(write_case(
            target, case_id, transformed_pdf(drawing(local_turn), crop=crop, rotation=turn), [expected]
        ))
    return cases


def generate(target):
    target = Path(target)
    target.mkdir(parents=True, exist_ok=True)
    truth = m6a(target)
    for entry in truth:
        entry["cohort"] = "M6A"
        for p in entry["pages"]:
            p["kind"] = "scanned" if p["raster"] else "native"
    for entry in m6a_stress(target / "stress"):
        entry["cohort"] = "M6A-stress"
        entry["file"] = "stress/" + entry["file"]
        for p in entry["pages"]:
            p["kind"] = "scanned" if p["raster"] else "native"
        truth.append(entry)
    for entry in extra(target):
        entry["cohort"] = "M6C.4"
        truth.append(entry)
    for entry in rotation_holdout(target):
        entry["cohort"] = "M6C.4-orientation"
        truth.append(entry)
    for entry in truth:
        entry["sha256"] = hashlib.sha256((target / entry["file"]).read_bytes()).hexdigest()
    (target / "truth.json").write_text(json.dumps(truth, ensure_ascii=False, indent=2)+"\n", encoding="utf-8")
    return truth


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    truth = generate(args.out)
    print(f"{len(truth)} synthetic PDF documents, {sum(len(f['pages']) for f in truth)} pages")
