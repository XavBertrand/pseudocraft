"""Generate one wholly synthetic raster and independently known cell borders."""
import argparse
import json
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    args.directory.mkdir(parents=True, exist_ok=True)
    im = Image.new("RGB", (1480, 1300), "white")
    d = ImageDraw.Draw(im)
    try:
        font = ImageFont.truetype("DejaVuSans.ttf", 24)
    except OSError:
        font = ImageFont.load_default(size=24)
    d.text((70, 50), "Contrôle synthétique. Trois tableaux indépendants.", fill="black", font=font)
    outlines = []
    layouts = [
        (72, 196, [165, 105, 117], [66, 75, 55, 75]),
        (833, 203, [164, 111, 150], [56, 68, 61, 70]),
        (280, 804, [188, 135, 114, 132], [57, 78, 70, 68]),
    ]
    for table, (left, top, widths, heights) in enumerate(layouts):
        for row, h in enumerate(heights):
            x = left
            for col, w in enumerate(widths):
                box = [x, top, x+w, top+h]
                outlines.append(box)
                d.rectangle(box, fill="#e1edf6" if row == 0 else "#f9fafb", outline="#323948", width=2)
                if not (table == 1 and row == 2):  # genuinely empty row
                    labels = ("Libellé", "Qté", "Montant", "Solde")
                    value = labels[col] if row == 0 else (f"Lot {row}" if col == 0 else f"{row*col+table},70")
                    d.text((x+10, top+15), value, fill="#202020", font=font)
                x += w
            top += h
    im.save(args.directory / "three-tables.png")
    (args.directory / "rectangles.json").write_text(json.dumps(outlines))


if __name__ == "__main__":
    main()
