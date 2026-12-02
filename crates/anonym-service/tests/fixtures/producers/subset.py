"""Generate a synthetic Identity-H fixture with a CIDToGIDMap and decomposed fi.
Run with FontTools and DejaVu Sans 2.37, using the TTF path as the first argument.
"""
import io
import sys
import zlib
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont


def stream(data, entries=b""):
    encoded = zlib.compress(data, 9)
    return b"<< /Length %d /Filter /FlateDecode " % len(encoded) + entries + b" >>\nstream\n" + encoded + b"\nendstream"


def make():
    lines = ["Cabinet — Contrat signé", "Élodie d’Arc-Lévy vériﬁe l’accord."]
    text = "".join(lines)
    options = subset.Options()
    options.recalc_timestamp = False
    options.name_IDs = [0, 1, 2, 4, 6, 13, 14]
    font = TTFont(sys.argv[1], recalcTimestamp=False)
    subsetter = subset.Subsetter(options=options)
    subsetter.populate(text=text)
    subsetter.subset(font)
    targets = sorted(set(text))
    codes = {char: index for index, char in enumerate(targets, 1)}
    cmap = font.getBestCmap()
    gids = [0] + [font.getGlyphID(cmap[ord(char)]) for char in targets]
    font_bytes = io.BytesIO()
    font.save(font_bytes)
    cmap_data = (
        b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n"
        b"/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n"
        b"/CMapName /Synthetic def\n/CMapType 2 def\n"
        b"1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n"
        + b"%d beginbfchar\n" % len(targets)
        + b"".join(
            b"<%04X> <%s>\n" % (codes[char], ("fi" if char == "ﬁ" else char).encode("utf-16-be").hex().encode())
            for char in targets
        )
        + b"endbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n"
    )
    contents = b"".join(
        b"BT /F1 14 Tf 1 0 0 1 48 %d Tm <%s> Tj ET\n" % (
            720 - 32 * index, "".join(f"{codes[char]:04X}" for char in line).encode()
        )
        for index, line in enumerate(lines)
    )
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << /Font << /F1 4 0 R >> >> /Contents 9 0 R >>",
        b"<< /Type /Font /Subtype /Type0 /BaseFont /ABCDEF+DejaVuSans /Encoding /Identity-H /DescendantFonts [5 0 R] /ToUnicode 8 0 R >>",
        b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /ABCDEF+DejaVuSans /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor 6 0 R /DW 600 /CIDToGIDMap 10 0 R >>",
        b"<< /Type /FontDescriptor /FontName /ABCDEF+DejaVuSans /Flags 4 /FontBBox [-1021 -463 1794 1233] /ItalicAngle 0 /Ascent 928 /Descent -236 /CapHeight 750 /StemV 80 /FontFile2 7 0 R >>",
        stream(font_bytes.getvalue(), b"/Length1 %d" % len(font_bytes.getvalue())),
        stream(cmap_data),
        stream(contents),
        stream(b"".join(gid.to_bytes(2, "big") for gid in gids)),
    ]
    pdf = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for index, obj in enumerate(objects, 1):
        offsets.append(len(pdf))
        pdf += b"%d 0 obj\n" % index + obj + b"\nendobj\n"
    xref = len(pdf)
    pdf += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    pdf += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    pdf += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, xref)
    Path(__file__).with_name("subset.pdf").write_bytes(pdf)


if __name__ == "__main__":
    make()
