"""Generate disposable synthetic assets for the full-frame SLANet+ smoke test.

The raster is the complete page. The OCR inputs in the Rust test are
deliberately merged rows made from known text, not ONNX OCR output.
No labels or page boxes are passed to the model.
"""
import argparse
import json
from pathlib import Path
import tempfile

import pypdfium2

from corpus import generate


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        corpus = generate(root)
        # Separate model contract checks, with known table crops. These do
        # not measure automatic layout location or text assignment.
        margins = {"native_salary_borderless": 12,
                   "native_bank_multipage": 12, "native_merged_multiline": 24}
        for doc in corpus:
            if doc["id"] not in margins:
                continue
            with pypdfium2.PdfDocument(root / doc["file"]) as pdf:
                page = pdf[0]
                bitmap = page.render(scale=2)
                gray = bitmap.to_pil().convert("L")
                l, t, r, b = [round(v * 2) for v in doc["pages"][0]["tables"][0]["bbox"]]
                m = margins[doc["id"]]
                gray.crop((max(0, l-m), max(0, t-m), min(gray.width, r+m),
                           min(gray.height, b+m))).save(args.out / (doc["id"] + ".png"))
                bitmap.close()
        sample = next(d for d in corpus if d["id"] == "native_salary_borderless")
        with pypdfium2.PdfDocument(root / sample["file"]) as pdf:
            page = pdf[0]
            text = page.get_textpage()
            w, h = page.get_size()
            bitmap = page.render(scale=2)
            bitmap.to_pil().convert("L").save(args.out / "full.png")
            bitmap.close()
            lines = []
            for cell in sample["pages"][0]["tables"][0]["cells"]:
                value = cell["text"]
                if not value:
                    continue
                start, count = text.search(value).get_next()
                x0, y0, x1, y1 = zip(*(text.get_charbox(i) for i in range(start, start + count)))
                lines.append({
                    "text": value, "row": cell["row"], "col": cell["col"],
                    "bounds": [min(x0)/w, 1-max(y1)/h, max(x1)/w, 1-min(y0)/h],
                })
            (args.out / "full.json").write_text(json.dumps(lines), encoding="utf-8")


if __name__ == "__main__":
    main()
