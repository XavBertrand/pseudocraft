"""Generate byte-stable, synthetic PDFs. Requires only the Python standard library."""
from pathlib import Path
from zlib import compress


def stream(data, entries=b""):
    return b"<< /Length %d " % len(data) + entries + b" >>\nstream\n" + data + b"\nendstream"


def run(x, y, *parts, rotated=False):
    matrix = b"0 1 -1 0" if rotated else b"1 0 0 1"
    encoded = b" ".join(b"<" + part.encode("cp1252").hex().encode() + b"> Tj" for part in parts)
    return b"BT /F1 14 Tf " + matrix + b" %d %d Tm " % (x, y) + encoded + b" ET\n"


def make_pdf(name, pages, image=None, *, output=None, flate=False, bad_mapping=None):
    mappings = []
    for value in range(32, 256):
        try:
            text = bytes([value]).decode("cp1252") if value != 0x8E else "fi"
        except UnicodeDecodeError:
            continue
        if bad_mapping and value == 0xC9:
            if bad_mapping == "missing":
                continue
            text = "E"
        mappings.append(b"<%02X> <%s>" % (value, text.encode("utf-16-be").hex().upper().encode()))
    cmap = b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n"
    cmap += b"/CMapName /Synthetic def\n/CMapType 2 def\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n"
    for start in range(0, len(mappings), 100):
        batch = mappings[start:start + 100]
        cmap += b"%d beginbfchar\n" % len(batch) + b"\n".join(batch) + b"\nendbfchar\n"
    cmap += b"endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n"

    kids = b" ".join(b"%d 0 R" % (5 + 2 * index) for index in range(len(pages)))
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Count %d /Kids [" % len(pages) + kids + b"] >>",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica "
        b"/Encoding << /BaseEncoding /WinAnsiEncoding /Differences [142 /fi] >> /ToUnicode 4 0 R >>",
        stream(cmap),
    ]
    image_id = 5 + 2 * len(pages)
    for index, (geometry, contents) in enumerate(pages):
        resources = b"/Font << /F1 3 0 R >>"
        if image is not None:
            resources += b" /XObject << /Scan %d 0 R >>" % image_id
        objects.append(
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] "
            + geometry + b" /Resources << " + resources + b" >> /Contents %d 0 R >>" % (6 + 2 * index)
        )
        objects.append(stream(compress(contents), b"/Filter /FlateDecode") if flate else stream(contents))
    if image is not None:
        objects.append(image)

    pdf = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for index, obj in enumerate(objects, 1):
        offsets.append(len(pdf))
        pdf += b"%d 0 obj\n" % index + obj + b"\nendobj\n"
    xref = len(pdf)
    pdf += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    pdf += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    pdf += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, xref)
    ((output or Path(__file__).parent) / name).write_bytes(pdf)


def raster_scan():
    # 5x7 pixel lettering for the invented scan marker SCAN.
    letters = [
        ["01111", "10000", "10000", "01110", "00001", "00001", "11110"],
        ["01111", "10000", "10000", "10000", "10000", "10000", "01111"],
        ["01110", "10001", "10001", "11111", "10001", "10001", "10001"],
        ["10001", "11001", "11001", "10101", "10011", "10011", "10001"],
    ]
    rows = ["0" + "0".join(letter[row] for letter in letters) + "0" for row in range(7)]
    pixels = bytes(0 if pixel == "1" else 255 for row in rows for pixel in row)
    return stream(pixels, b"/Type /XObject /Subtype /Image /Width 25 /Height 7 /ColorSpace /DeviceGray /BitsPerComponent 8")


def main():
    native = (
        run(48, 720, "Élo", "die d’Arc", "-Lé", "vy")
        + run(325, 720, "L’accord")
        + run(48, 694, "Montant") + run(104, 694, "1 234,56 €")
        + run(325, 694, "Af", "Ž", "che créée")
    )
    make_pdf("native.pdf", [(b"", native), (b"", run(48, 720, "Deuxième page"))])
    rotated = run(80, 120, "À côté d’", "Évry", rotated=True) + run(100, 8, "HORS CADRE", rotated=True)
    make_pdf("rotated-crop.pdf", [(b"/CropBox [40 60 510 700] /Rotate 90", rotated)])
    mixed = run(48, 720, "Légende native") + b"q 125 0 0 35 48 610 cm /Scan Do Q\n"
    make_pdf("mixed.pdf", [(b"", mixed)], raster_scan())


if __name__ == "__main__":
    main()
