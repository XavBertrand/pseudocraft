#!/usr/bin/env python3
"""Regenerate invented school-report fixtures; no real records are read."""
import argparse
import hashlib
from importlib.util import module_from_spec, spec_from_file_location
from io import BytesIO
import json
from pathlib import Path
import sys
import tempfile

from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[4]
FONT = REPO / "crates/anonym-service/assets/fonts/DejaVuSans.ttf"
sys.dont_write_bytecode = True
spec = spec_from_file_location("native_pdf_helpers", REPO / "tools/m5b-native-pdf/fixtures/generate.py")
native_pdf_helpers = module_from_spec(spec)
spec.loader.exec_module(native_pdf_helpers)
make_pdf, run, stream = native_pdf_helpers.make_pdf, native_pdf_helpers.run, native_pdf_helpers.stream

STUDENT = "Aliénor Virelande"
TEACHER = "Noémie Cendrelune"
ORG = "Collège fictif des Ormes Azurés"
INSTITUTION = f"Établissement : {ORG}"
ADDRESS = "38 rue des Fougères Bleues, 99000 Val-des-Nuages"
IDENTIFIER = "SCOL-0000472-X"
BIRTH = "10/09/2014"
REPORT = "05/03/2026"
AGE = 11
TABLE = (
    (("Français", "16,25", "N. Cendrelune"), ("Mathématiques", "15,50", TEACHER)),
    (("Histoire", "13,75", "CENDRELUNE Noémie"), ("Sciences", "17,00", "Mme Cendrelune")),
    (("Arts", "14,25", TEACHER), ("Sport", "18,50", "NOÉMIE CENDRELUNE")),
)
RASTER_LINES = ("ANNEXE NUMÉRISÉE", f"Élève : {STUDENT}", f"Identifiant élève : {IDENTIFIER}",
                "Observation : progression régulière.")


def jpeg(image):
    out = BytesIO()
    image.save(out, format="JPEG", quality=91, optimize=True)
    return stream(
        out.getvalue(), b"/Type /XObject /Subtype /Image /ColorSpace /DeviceGray "
        b"/BitsPerComponent 8 /Filter /DCTDecode /Width %d /Height %d" % image.size,
    )


def decoration():
    """A deliberately text-free raster ornament, drawn from simple geometry."""
    paper = Image.new("L", (48, 48), 255)
    ink = ImageDraw.Draw(paper)
    ink.ellipse((4, 4, 43, 43), fill=178)
    ink.polygon([(24, 7), (40, 24), (24, 40), (8, 24)], fill=108)
    ink.ellipse((19, 19, 29, 29), fill=234)
    return jpeg(paper)


def school_scan():
    paper = Image.new("L", (960, 310), 255)
    ink = ImageDraw.Draw(paper)
    font = ImageFont.truetype(str(FONT), 34)
    for i, line in enumerate(RASTER_LINES):
        ink.text((36, 25 + i * 58), line, font=font, fill=17)
    return jpeg(paper)


def native_pages():
    common = b"q 42 0 0 42 510 704 cm /Scan Do Q\n" + run(48, 742, INSTITUTION)
    first = (
        run(48, 698, "BULLETIN PÉDAGOGIQUE SYNTHÉTIQUE")
        + run(48, 655, f"Élève : {STUDENT}")
        + run(48, 628, f"Adresse : {ADDRESS}")
        + run(48, 601, f"Identifiant élève : {IDENTIFIER}")
        + run(48, 574, f"Date de naissance : {BIRTH}")
        + run(48, 547, f"Bulletin arrêté au {REPORT} ; âge : {AGE} ans")
        + run(48, 520, f"Professeure principale : {TEACHER}")
    )
    reminders = (first, run(48, 655, "VIRELANDE Aliénor") + run(48, 607, "Aliénor progresse."),
                 run(48, 655, "ALIÉNOR VIRELANDE") + run(48, 607, "Mme Cendrelune félicite Aliénor."))
    columns = (48, 248, 360)
    result = []
    for i, rows in enumerate(TABLE):
        text = run(48, 400, f"Résultats — partie {i + 1}")
        for y, row in zip((355, 310, 265), (("Matière", "Moyenne", "Enseignant"), *rows), strict=True):
            for x, cell in zip(columns, row, strict=True):
                text += run(x, y, cell)
        # This is a borderless table; its row/column coordinates are known.
        result.append((b"", common + reminders[i] + text + run(48, 45, f"Page {i + 1} sur 3")))
    return result


def build(output):
    output.mkdir(parents=True, exist_ok=True)
    native = native_pages()
    make_pdf("native-text-control.pdf", [(g, c.split(b"\n", 1)[1]) for g, c in native], output=output)
    make_pdf("native-decorated-table.pdf", native, decoration(), output=output)
    headings = run(48, 740, INSTITUTION) + run(48, 690, "Annexe au bulletin — texte natif")
    make_pdf("mixed-annex.pdf", [(b"", b"q 480 0 0 155 48 443 cm /Scan Do Q\n" + headings)],
             school_scan(), output=output)
    manifest = {
        "schema": 1,
        "files": {
            name: {"pages": pages, "sha256": hashlib.sha256((output / name).read_bytes()).hexdigest()}
            for name, pages in (
                ("native-text-control.pdf", 3), ("native-decorated-table.pdf", 3), ("mixed-annex.pdf", 1)
            )
        },
        "expected_native_equivalence": ["native-text-control.pdf", "native-decorated-table.pdf"],
        "table_header": ["Matière", "Moyenne", "Enseignant"],
        "table_rows_by_page": TABLE,
        "mixed_native_anchors": [INSTITUTION, "Annexe au bulletin — texte natif"],
        "mixed_raster_anchors": list(RASTER_LINES),
        "sensitive": {
            "student_cluster": [STUDENT, "VIRELANDE Aliénor", "ALIÉNOR VIRELANDE", "Aliénor"],
            "teacher_cluster": [TEACHER, "N. Cendrelune", "CENDRELUNE Noémie", "Mme Cendrelune",
                                "NOÉMIE CENDRELUNE"],
            "organization": ORG,
            "address": ADDRESS,
            "student_identifier": IDENTIFIER,
            "birth_date_dmy": BIRTH,
            "reference_date_dmy": REPORT,
            "age_at_reference": AGE,
        },
        "non_sensitive_controls": ["Français", "Matière", *[row[1] for rows in TABLE for row in rows],
                                   "Résultats", "progression régulière"],
    }
    (output / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n",
                                          encoding="utf-8", newline="\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare regenerated hashes")
    parser.add_argument("--output", type=Path, help="directory outside the source tree")
    args = parser.parse_args()
    if args.check:
        with tempfile.TemporaryDirectory() as tmp:
            result = Path(tmp)
            build(result)
            if (result / "manifest.json").read_bytes() != (HERE / "manifest.json").read_bytes():
                raise SystemExit("fixture hashes differ from the committed synthetic manifest")
        print("School-report fixtures and manifest match.")
    elif args.output is None or args.output.resolve().is_relative_to(REPO):
        parser.error("--output must be a directory outside the source tree")
    else:
        build(args.output)


if __name__ == "__main__":
    main()
