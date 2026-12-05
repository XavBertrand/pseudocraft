#!/usr/bin/env python3
"""Build a deterministic synthetic OCR review corpus; never reads source PDFs."""
import argparse
from dataclasses import dataclass
import hashlib
from io import BytesIO
import json
from pathlib import Path
import tempfile

from PIL import Image, ImageDraw, ImageFilter, ImageFont

HERE = Path(__file__).resolve().parent
FONT = HERE.parents[2] / "assets/fonts/DejaVuSans.ttf"
W, H = 720, 960
PDF_W, PDF_H = 360, 480
METADATA = "FIXTURE_ONLY_PRIVATE_BASE_METADATA"
PRINTED = (
    "FICHE DE SUIVI",
    "Nom : Lila Verne",
    "Date : 28 février 2026",
    "Référence : FIC-0427",
    "Montant : 321,40 euros",
)

@dataclass(frozen=True)
class Page:
    printed: tuple[str, ...]
    native: tuple[str, ...] = ()
    signed: bool = False
    degraded: bool = False
    rotation: int = 0


def raster(page: Page) -> Image.Image:
    height = H - 144 if page.native else H
    paper = Image.new("L", (W, height), 246 if page.degraded else 255)
    ink = ImageDraw.Draw(paper)
    body = ImageFont.truetype(str(FONT), 34)
    for i, line in enumerate(page.printed):
        ink.text((58, 105 + i * 74), line, font=body, fill=143 if page.degraded else 12)
    if page.signed:
        # Drawn from invented strokes, never based on a real person's handwriting.
        ink.line(
            [(78, 550), (64, 562), (90, 547), (100, 565), (119, 540),
             (130, 560), (145, 548), (155, 565), (194, 548), (213, 561)],
            fill=29, width=3, joint="curve",
        )
        ink.line(
            [(105, 641), (116, 602), (130, 596), (138, 620), (118, 650),
             (149, 628), (188, 631), (210, 609), (239, 632), (293, 615)],
            fill=34, width=4, joint="curve",
        )
        ink.arc((108, 590, 236, 669), start=140, end=356, fill=34, width=3)
    if page.degraded:
        # Weaken part of the last lines without introducing a hidden text layer.
        ink.rectangle((405, 318, 560, 414), fill=233)
        for y in range(10, height, 23):
            ink.line((0, y, W, y + 4), fill=220, width=2)
        paper = paper.resize((240, 320), Image.Resampling.BILINEAR)
        paper = paper.resize((W, height), Image.Resampling.BILINEAR).filter(
            ImageFilter.GaussianBlur(radius=1.6)
        )
    if page.rotation:
        # Intentionally rotate the raster, not its PDF page metadata.
        paper = paper.rotate(-page.rotation, expand=True, fillcolor=255)
    return paper


def stream(payload: bytes, metadata: bytes = b"") -> bytes:
    return b"<< /Length " + str(len(payload)).encode("ascii") + b" " + metadata + (
        b" >>\nstream\n" + payload + b"\nendstream"
    )


def pdf_string(text: str) -> bytes:
    escaped = text.encode("cp1252").replace(b"\\", b"\\\\")
    return b"(" + escaped.replace(b"(", b"\\(").replace(b")", b"\\)") + b")"


def write_pdf(pages: tuple[Page, ...]) -> bytes:
    sources = {
        1: b"<< /Type /Catalog /Pages 2 0 R >>",
        3: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        4: b"<< /Author " + pdf_string(METADATA) + b" /Title (Synthetic OCR review fixture) >>",
    }
    page_refs = []
    for index, page in enumerate(pages):
        page_id = 5 + 3 * index
        page_refs.append(f"{page_id} 0 R")
        image_id = page_id + 1
        content_id = page_id + 2
        image = raster(page)
        blob = BytesIO()
        image.save(blob, format="JPEG", quality=30 if page.degraded else 90, optimize=True)
        sources[image_id] = stream(
            blob.getvalue(),
            (f"/Type /XObject /Subtype /Image /ColorSpace /DeviceGray /BitsPerComponent 8 "
             f"/Width {image.width} /Height {image.height} /Filter /DCTDecode").encode("ascii"),
        )
        page_w, page_h = (PDF_H, PDF_W) if page.rotation else (PDF_W, PDF_H)
        image_h = page_h - (72 if page.native else 0)
        commands = f"q {page_w} 0 0 {image_h} 0 0 cm /Scan Do Q\n".encode("ascii")
        for i, line in enumerate(page.native):
            commands += f"BT /F1 14 Tf 29 {page_h - 34 - i * 18} Td ".encode("ascii")
            commands += pdf_string(line) + b" Tj ET\n"
        sources[content_id] = stream(commands)
        sources[page_id] = (
            f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {page_w} {page_h}] "
            f"/Resources << /XObject << /Scan {image_id} 0 R >> /Font << /F1 3 0 R >> >> "
            f"/Contents {content_id} 0 R >>"
        ).encode("ascii")
    sources[2] = (
        f"<< /Type /Pages /Count {len(pages)} /Kids [{' '.join(page_refs)}] >>"
    ).encode("ascii")
    result = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for id_, source in sorted(sources.items()):
        offsets.append(len(result))
        result.extend(f"{id_} 0 obj\n".encode("ascii") + source + b"\nendobj\n")
    xref = len(result)
    table = "".join(f"{offset:010d} 00000 n \n" for offset in offsets)
    result.extend((
        f"xref\n0 {len(sources) + 1}\n0000000000 65535 f \n{table}"
        f"trailer\n<< /Size {len(sources) + 1} /Root 1 0 R /Info 4 0 R >>\n"
        f"startxref\n{xref}\n%%EOF\n"
    ).encode("ascii"))
    return bytes(result)


def build(directory: Path) -> None:
    corpus = {
        "printed": (Page(PRINTED),),
        "signed": (Page(PRINTED + ("Note et signature :",), signed=True),),
        "multipage": (
            Page(("DOSSIER FICTIF", "Volet : Alpha", "Référence : FIC-0101")),
            Page(("SUITE DU DOSSIER", "Volet : Bêta", "Référence : FIC-0202")),
            Page(("FIN DU DOSSIER", "Volet : Gamma", "Référence : FIC-0303")),
        ),
        "mixed": (
            Page(
                ("Document numérisé", "Nom : Lila Verne", "Référence : FIC-0427"),
                native=("EN-TÊTE NATIF", "Service de démonstration"),
            ),
        ),
        "degraded": (Page(PRINTED, degraded=True),),
        "rotated": (Page(PRINTED, rotation=90),),
    }
    manifest = {"schema": 1, "source_metadata_marker": METADATA, "files": []}
    directory.mkdir(parents=True, exist_ok=True)
    for key, pages in corpus.items():
        name = f"{key}.pdf"
        data = write_pdf(pages)
        (directory / name).write_bytes(data)
        manifest["files"].append({
            "name": name,
            "sha256": hashlib.sha256(data).hexdigest(),
            "pages": [{
                "printed_reference": list(page.printed),
                "native_reference": list(page.native),
                "requires_manual_transcription_or_omission_review": page.signed or page.degraded,
                "handwriting_zones_top_left_normalized": (
                    [[0.08, 0.54, 0.31, 0.61], [0.13, 0.60, 0.42, 0.71]] if page.signed else []
                ),
                "clockwise_raster_rotation_degrees": page.rotation,
            } for page in pages],
        })
    (directory / "manifest.json").write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n"
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare regenerated fixture bytes")
    args = parser.parse_args()
    if not args.check:
        build(HERE)
        return
    with tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp)
        build(directory)
        for file in sorted(directory.iterdir()):
            if file.read_bytes() != (HERE / file.name).read_bytes():
                raise SystemExit(f"fixture mismatch: {file.name}")
        print("Synthetic OCR fixture bytes match the checked-in corpus.")


if __name__ == "__main__":
    main()
