"""Generate only invented PDF pages and a text/field oracle (Pillow required)."""
import argparse
import hashlib
import io
import json
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter, ImageFont

SIZE = (1056, 1494)
PAGE = (595, 842)
CAPTION = "ANNEXE SYNTHETIQUE"
TEXT = [
    "Dossier fictif de remboursement",
    "Bénéficiaire : Éloïse Aubréciel",
    "IBAN : FR00 9999 9999 0000 0000 0000 000",
    "NIR : 1 00 01 00 000 000 00",
    "Courriel : essai.ocr@example.invalid",
    "Montant : 1 249,90 €",
]
FIELDS = {
    "name": "Éloïse Aubréciel",
    "iban": "FR00 9999 9999 0000 0000 0000 000",
    "nir": "1 00 01 00 000 000 00",
    "email": "essai.ocr@example.invalid",
}

ALT_FIELDS = {
    "name": "Anaïs Prévalune",
    "iban": "FR00 8888 8888 0202 0030 0O08 000",
    "nir": "2 00 07 00 001 020 00",
    "email": "anais.test@example.invalid",
}
ALT_TEXT = [
    "Pièce fictive de suivi comptable",
    "Bénéficiaire : " + ALT_FIELDS["name"],
    "IBAN : " + ALT_FIELDS["iban"],
    "NIR : " + ALT_FIELDS["nir"],
    "Courriel : " + ALT_FIELDS["email"],
    "Montant : 2 052,08 €",
]

def raster(font, profile, text=TEXT, size=SIZE):
    image = Image.new("L", size, 255)
    draw = ImageDraw.Draw(image)
    text_font = ImageFont.truetype(str(font), 32)
    for i, line in enumerate(text):
        draw.text((64, 56 + i * 57), line, font=text_font, fill=18)
    if profile == "degraded":
        image = image.resize((616, 871), Image.Resampling.BICUBIC)
        image = image.filter(ImageFilter.GaussianBlur(0.65))
        image = image.rotate(2.4, resample=Image.Resampling.BICUBIC, fillcolor=250)
    if profile == "sideways":
        image = image.transpose(Image.Transpose.ROTATE_90)
    encoded = io.BytesIO()
    image.save(encoded, format="JPEG", quality=48 if profile == "degraded" else 92)
    return image.size, encoded.getvalue()

def stream(data, attrs=b""):
    return b"<< /Length %d " % len(data) + attrs + b" >>\nstream\n" + data + b"\nendstream"

def pdf(pages, preview_profile=False):
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>", b"",
        (b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica"
         + (b" /Encoding /WinAnsiEncoding" if preview_profile else b"") + b" >>"),
    ]
    kids = []
    for image, use_caption in pages:
        content = b""
        resources = b"/Font << /F1 3 0 R >>"
        if image is not None:
            (width, height), jpg = image
            image_id = len(objects) + 1
            objects.append(stream(jpg, b"/Type /XObject /Subtype /Image /ColorSpace /DeviceGray /BitsPerComponent 8 "
                                  b"/Width %d /Height %d /Filter /DCTDecode" % (width, height)))
            resources += b" /XObject << /Scan %d 0 R >>" % image_id
            # Keep aspect ratio and a clean upper band for the actual native caption.
            scale = min(PAGE[0] / width, (PAGE[1] - (100 if use_caption else 0)) / height)
            dw, dh = width * scale, height * scale
            content += b"q %.4f 0 0 %.4f %.4f %.4f cm /Scan Do Q\n" % (dw, dh, (PAGE[0] - dw)/2, 0)
        if use_caption:
            content += b"BT /F1 18 Tf 42 790 Td (" + CAPTION.encode("ascii") + b") Tj ET\n"
        page_id = len(objects) + 1
        kids.append(page_id)
        objects += [
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 %d %d] /Resources << " % PAGE
            + resources + b" >> /Contents %d 0 R >>" % (page_id + 1),
            stream(content),
        ]
    objects[1] = b"<< /Type /Pages /Count %d /Kids [" % len(kids) + b" ".join(b"%d 0 R" % n for n in kids) + b"] >>"
    out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for n, obj in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n" % n + obj + b"\nendobj\n"
    start = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    out += b"".join(b"%010d 00000 n \n" % n for n in offsets)
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, start)
    return bytes(out)

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--font", type=Path, required=True, help="Local DejaVuSans.ttf")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--preview-profile", action="store_true", help="Declare the native text encoding for the desktop preview profile")
    opts = parser.parse_args()
    opts.out.mkdir(parents=True, exist_ok=True)
    clean = raster(opts.font, "clean")
    specs = [
        ("scan-clean", [(clean, False, "scan", TEXT, FIELDS)]),
        ("scan-degraded", [(raster(opts.font, "degraded", ALT_TEXT), False, "scan", ALT_TEXT, ALT_FIELDS)]),
        ("scan-sideways", [(raster(opts.font, "sideways"), False, "scan", TEXT, FIELDS)]),
        ("page-mixed", [(raster(opts.font, "clean", ALT_TEXT, (1056, 1000)), True, "mixed", ALT_TEXT, ALT_FIELDS)]),
        ("document-mixed", [(None, True, "native", [], {}), (clean, False, "scan", TEXT, FIELDS)]),
    ]
    fixtures = []
    for name, items in specs:
        data = pdf([(image, caption) for image, caption, _, _, _ in items], opts.preview_profile)
        (opts.out / f"{name}.pdf").write_bytes(data)
        fixtures.append({
            "name": name,
            "sha256": hashlib.sha256(data).hexdigest(),
            "pages": [{
                "kind": kind,
                "reference": "\n".join(([CAPTION] if caption else []) + text),
                "fields": fields,
            } for _, caption, kind, text, fields in items],
        })
    (opts.out / "manifest.json").write_text(json.dumps(fixtures, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

if __name__ == "__main__":
    main()
