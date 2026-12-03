"""Reproducible CPU test of bank-field localization and rereading; invented data only."""
import argparse
import csv
import hashlib
import io
import json
import os
from pathlib import Path
import random
import re
import subprocess
import time

import onnxruntime as ort
from PIL import Image, ImageDraw, ImageFilter, ImageFont

from paddle_worker import MODEL_SHA256, decode, tensor

PROFILES = ("clean", "low_resolution", "jpeg_blur", "low_contrast", "skew", "no_label")
LABELS = ("IBAN :", "Identifiant IBAN :", "IBAN du bénéficiaire :")
FAST_SHA = "ced037562e8c80c13122dece28dd477d399af80911a28791a66a63ac1e3445ca"
BEST_SHA = "907743d98915c91a3906dfbf6e48b97598346698fe53aaa797e1a064ffcac913"
FONT_SET = ("DejaVuSans.ttf", "DejaVuSerif.ttf", "DejaVuSansMono.ttf")


def digits(s):
    return "".join(str(ord(c) - 55) if "A" <= c <= "Z" else c for c in s)


def checksum_valid(s):
    return re.fullmatch(r"[A-Z]{2}[0-9]{2}[A-Z0-9]{10,30}", s) is not None and int(digits(s[4:] + s[:4])) % 97 == 1


def examples():
    # Use an invented bank code and 00 check digits. In half the cases, the
    # remainder is deliberately 1 *with* 00, so a MOD-97-only shortcut can
    # still be measured; 00 is never a valid ISO 13616 check-digit pair.
    rng = random.Random(20261203)
    for i in range(48):
        account = "".join(rng.choices("0234567891" if (i // 6) % 2 else "01OI58BS", k=11))
        body = f"99999{i:05d}{account}"
        key = next(x for x in range(100) if int(digits(body + f"{x:02d}FR00")) % 97 == 1)
        if (i // 12) % 2:
            key = (key + 1) % 100
        value = f"FR00{body}{key:02d}"
        yield i, PROFILES[i % len(PROFILES)], value


def fixture(fonts, i, profile, value):
    w, h = 1320, 340
    img = Image.new("L", (w, h), 247)
    draw = ImageDraw.Draw(img)
    font = ImageFont.truetype(str(fonts / FONT_SET[(i // 6) % 3]), 37 if i % 2 else 33)
    draw.text((40, 35), "Relevé de test • Document fictif", font=font, fill=24)
    prefix = "" if profile == "no_label" else LABELS[(i // 6) % 3] + " "
    displayed = " ".join(value[k:k + 4] for k in range(0, len(value), 4)) if (i // 6) % 3 else value
    x, y = 40, 137
    draw.text((x, y), prefix + displayed, font=font, fill=24)
    ax = x + font.getlength(prefix)
    bx = x + font.getlength(prefix + displayed)
    draw.text((40, 244), "Ce spécimen ne permet aucun paiement.", font=font, fill=24)
    if profile == "low_resolution":
        img = img.resize((w // 3, h // 3), Image.Resampling.BICUBIC).resize((w, h), Image.Resampling.BILINEAR)
    elif profile == "jpeg_blur":
        buf = io.BytesIO()
        img.filter(ImageFilter.GaussianBlur(1.7)).save(buf, format="JPEG", quality=16)
        img = Image.open(io.BytesIO(buf.getvalue())).copy()
    elif profile == "low_contrast":
        img = img.point(lambda x: round(176 + x * 0.21))
    elif profile == "skew":
        img = img.rotate(3, resample=Image.Resampling.BICUBIC, fillcolor=247)
        # Keep the known value rectangle rotated as well. This is measured
        # only by the oracle-crop experiment, not by localization.
        value_img = Image.new("L", (w, h), 247)
        ImageDraw.Draw(value_img).text((round(ax), y), displayed, font=font, fill=24)
        ref = value_img.rotate(3, resample=Image.Resampling.BICUBIC, fillcolor=247)
        bbox = ref.point(lambda x: 255 if x < 225 else 0).getbbox()
        a, b, c, d = bbox
        return img, img.crop((max(0, a-4), max(0, b-4), min(w, c+4), min(h, d+4)))
    return img, img.crop((round(ax) - 2, y + 1, min(w, round(bx) + 4), y + 52))


def tesseract(image, args, data, psm, output_format=None):
    cmd = [str(args.tesseract), "stdin", "stdout", "--tessdata-dir", str(data), "-l", "fra", "--psm", str(psm)]
    if output_format:
        cmd.extend(["-c", "tessedit_create_tsv=1"])
    buf = io.BytesIO()
    image.save(buf, format="PPM")
    return subprocess.run(cmd, input=buf.getvalue(), capture_output=True, check=True, timeout=15,
                          env={**os.environ, "OMP_THREAD_LIMIT": "1"}).stdout.decode("utf-8")


def locate(image, args):
    lines = {}
    tsv = tesseract(image, args, args.fast, 6, "tsv")
    for row in csv.DictReader(io.StringIO(tsv), delimiter="\t"):
        if row["level"] == "5" and row["text"] and row["text"].strip():
            lines.setdefault(tuple(row[k] for k in ("block_num", "par_num", "line_num")), []).append(row)
    found = []
    for line in lines.values():
        idx = next((i for i, row in enumerate(line) if row["text"].strip(":").upper() == "IBAN"), None)
        if idx is None:
            continue
        words = line[idx + 1:]
        colon = next((i for i, row in enumerate(words) if row["text"].endswith(":")), None)
        if colon is not None:
            words = words[colon + 1:]
        if not words:
            continue
        rects = [tuple(int(r[k]) for k in ("left", "top", "width", "height")) for r in words]
        margin = 4
        found.append(image.crop((max(0, min(x for x,y,w,h in rects)-margin),
                                 max(0, min(y for x,y,w,h in rects)-margin),
                                 min(image.width, max(x+w for x,y,w,h in rects)+margin),
                                 min(image.height, max(y+h for x,y,w,h in rects)+margin))))
    return found[0] if len(found) == 1 else None


def key(text):
    return "".join(text.split())


def fingerprint(path, expected):
    value = path.read_bytes()
    if hashlib.sha256(value).hexdigest() != expected:
        raise ValueError(f"Unexpected checkpoint: {path.name}")
    return value


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("model", "fonts", "fast", "best", "tesseract"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    fingerprint(args.fast / "fra.traineddata", FAST_SHA)
    fingerprint(args.best / "fra.traineddata", BEST_SHA)
    opt = ort.SessionOptions()
    opt.intra_op_num_threads = opt.inter_op_num_threads = 1
    sess = ort.InferenceSession(fingerprint(args.model, MODEL_SHA256), sess_options=opt, providers=["CPUExecutionProvider"])
    alphabet = sess.get_modelmeta().custom_metadata_map["character"].splitlines() + [" "]
    inp = sess.get_inputs()[0].name

    def read_paddle(crop):
        data = sess.run(None, {inp: tensor(crop.tobytes(), *crop.size)})[0]
        return key(decode(data[0].argmax(axis=-1), alphabet))

    rows = []
    for i, profile, value in examples():
        src, oracle_crop = fixture(args.fonts, i, profile, value)
        crop = locate(src, args)
        oracle_exact = read_paddle(oracle_crop) == value
        exact_paddle = exact_tess = wrong_agreement = False
        elapsed = None
        if crop is not None:
            start = time.perf_counter()
            p = read_paddle(crop)
            elapsed = (time.perf_counter() - start) * 1000
            t = key(tesseract(crop, args, args.best, 7))
            exact_paddle, exact_tess = p == value, t == value
            wrong_agreement = p == t != value and bool(p)
        rows.append(dict(case=i, profile=profile, alpha=any(c.isalpha() for c in value[4:]),
                         mod97_control=checksum_valid(value), located=crop is not None, paddle_exact=exact_paddle,
                         tesseract_exact=exact_tess, paddle_oracle_crop_exact=oracle_exact,
                         wrong_agreement=wrong_agreement, paddle_ms=elapsed))
    print(json.dumps(dict(ort=ort.__version__, fonts={name: hashlib.sha256((args.fonts / name).read_bytes()).hexdigest() for name in FONT_SET}, rows=rows), indent=2))


if __name__ == "__main__":
    main()
