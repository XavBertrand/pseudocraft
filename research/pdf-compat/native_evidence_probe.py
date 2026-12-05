"""Private, isolated MuPDF probe. Its stdout must stay local and ephemeral.

Visible native spans are *partial proxy evidence*, not a page transcript.
Text rendering mode 3, zero opacity and invalid geometry are not references.
"""
import json
import re
import sys
import unicodedata

from isolation import seccomp
sys.path.insert(0, "/packages")
import fitz

DAY = r"(?:[0-3]?\d[./-][01]?\d[./-](?:\d{2}|\d{4}))"
AMOUNT = r"(?:\d+(?:[ \u00a0]\d{3})*[,.]\d{2}\s*(?:€|EUR|USD|\$)|(?:€|EUR|USD|\$)\s*\d+(?:[ ,. ]\d+)*)"
REF = r"(?:\b[A-Z]{2,}[ -]?\d[0-9A-Z-]{2,}\b)"
WORDS = re.compile(r"[^\W\d_]+(?:[-'][^\W\d_]+)*", re.UNICODE)


def text_category(value):
    if re.fullmatch(DAY, value):
        return "date"
    if re.fullmatch(AMOUNT, value, re.I):
        return "amount"
    if re.fullmatch(REF, value):
        return "reference"
    if len(value) >= 3 and any(unicodedata.combining(ch) for ch in unicodedata.normalize("NFD", value)):
        return "accents"
    return "text"


def anchors_for_page(page):
    chosen = []
    hidden = 0
    rot = page.rotation_matrix
    rect = page.rect
    for span in page.get_texttrace():
        if span["type"] not in (0, 1) or span.get("opacity", 0) <= 0.1:
            hidden += 1
            continue
        chars = span["chars"]
        if not chars or len(chars) > 4000:
            continue
        s = "".join(chr(c[0]) for c in chars)
        chars_seen = set()
        all_hits = list(re.finditer(f"{DAY}|{AMOUNT}|{REF}", s)) + list(WORDS.finditer(s))
        for hit in all_hits:
            if len(chosen) >= 256:
                break
            value = unicodedata.normalize("NFC", hit.group())
            if not 3 <= len(value) <= 96 or any(i in chars_seen for i in range(*hit.span())):
                continue
            box = fitz.Rect(chars[hit.start()][3])
            for i in range(hit.start() + 1, hit.end()):
                box |= fitz.Rect(chars[i][3])
            box = box * rot & rect
            if box.is_empty or rect.width <= 0 or rect.height <= 0:
                continue
            bounds = [(box.x0-rect.x0)/rect.width, (box.y0-rect.y0)/rect.height,
                      (box.x1-rect.x0)/rect.width, (box.y1-rect.y0)/rect.height]
            if not 0 <= bounds[0] < bounds[2] <= 1 or not 0 <= bounds[1] < bounds[3] <= 1:
                continue
            chosen.append({"text": value, "category": text_category(value), "bounds": bounds})
            chars_seen.update(range(*hit.span()))
    images = len(page.get_image_info())
    return {"reference": {"provenance": "native_visible_proxy", "anchors": chosen,
                          "order": [], "invisible_spans": hidden}, "image_instances": images}


def main():
    seccomp(seal=True)
    data = sys.stdin.buffer.read(16 * 1024**2 + 1)
    if not 0 < len(data) <= 16 * 1024**2:
        return 2
    try:
        page_index = int(sys.argv[1])
        with fitz.open(stream=data, filetype="pdf") as doc:
            if doc.needs_pass or not 0 <= page_index < len(doc) <= 32:
                return 2
            result = anchors_for_page(doc[page_index])
    except Exception:
        return 2
    print(json.dumps(result, ensure_ascii=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
