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
        sample = next(d for d in generate(root) if d["id"] == "native_salary_borderless")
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
