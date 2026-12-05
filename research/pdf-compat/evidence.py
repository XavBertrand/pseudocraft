"""Marshals proxy evidence within the local Linux qualification harness only."""
import csv
import io
import json
from pathlib import Path
import re

import unicodedata

from isolation import run

HERE = Path(__file__).resolve().parent
NUM = r"[0-9]"
AMOUNT = re.compile(r"(?:[€$]\s*\d+[.,]\d{2}|\d+[.,]\d{2}\s*(?:€|\$|EUR|USD))", re.I)
DATE = re.compile(rf"{NUM}{{1,2}}[./-]{NUM}{{1,2}}[./-](?:{NUM}{{2}}|{NUM}{{4}})")
REF = re.compile(r"[A-Z]{2,}[ -]?\d[0-9A-Z-]{2,}")
WORD = re.compile(r"[^\W\d_]+(?:[-'][^\W\d_]+)*", re.UNICODE)


def native_evidence(pdf, index, packages):
    if packages is None:
        return None, None
    assets = [("/usr/bin/python3", "/usr/bin/python3"), (packages, "/packages"), (HERE / "native_evidence_probe.py", "/runner/probe.py"),
              (HERE / "isolation.py", "/runner/isolation.py")]
    code, msg, _, _, _ = run(
        ["/usr/bin/python3", "/runner/probe.py", str(index)], assets, pdf, timeout=24, output=131072)
    if code != 0:
        return None, None
    try:
        result = json.loads(msg)
        evidence = result["reference"]
        images = result["image_instances"]
        if not isinstance(images, int) or images < 0:
            return None, None
        return evidence, images
    except (ValueError, KeyError, TypeError):
        return None, None


def tesseract_evidence(frame, tessdata):
    if tessdata is None:
        return None
    command = ["/usr/bin/tesseract", "stdin", "stdout", "--tessdata-dir", "/tessdata",
               "-l", "fra+eng", "--psm", "11", "-c", "tessedit_create_tsv=1"]
    code, msg, _, _, _ = run(
        command, [("/usr/bin/tesseract", "/usr/bin/tesseract"), (tessdata, "/tessdata")],
        frame, timeout=30, output=512*1024)
    if code != 0:
        return None

    match = re.match(rb"P5\n(\d{1,4}) (\d{1,4})\n255\n", frame)
    width, height = map(int, match.groups())
    words = []
    try:
        for record in csv.DictReader(io.StringIO(msg.decode("utf-8")), delimiter="\t"):
            if record["level"] != "5":
                continue
            word = unicodedata.normalize("NFC", record["text"].strip())
            if not (3 <= len(word) <= 96 and float(record["conf"]) >= 80.0
                    and (WORD.fullmatch(word) or any(r.fullmatch(word) for r in (DATE, AMOUNT, REF)))):
                continue
            x, y, w, h = (int(record[k]) for k in ("left", "top", "width", "height"))
            if not 0 <= x < x + w <= width or not 0 <= y < y + h <= height:
                continue
            category = next((name for r, name in ((DATE, "date"), (AMOUNT, "amount"), (REF, "reference"))
                            if r.fullmatch(word)),
                           "accents" if any(unicodedata.combining(ch) for ch in unicodedata.normalize("NFD", word))
                           else "text")
            words.append({"text": word, "category": category,
                          "bounds": [x/width, y/height, (x+w)/width, (y+h)/height]})
            if len(words) >= 256:
                break
    except (UnicodeError, ValueError, TypeError, AttributeError, KeyError):
        return None

    return {"provenance": "independent_ocr_proxy", "anchors": words, "order": []}
