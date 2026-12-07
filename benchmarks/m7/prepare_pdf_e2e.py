#!/usr/bin/env python3
"""Stage only the four repository-owned, pinned synthetic M7 PDF fixtures."""
from hashlib import sha256
from pathlib import Path
import argparse
import json

FIXTURES = Path(__file__).resolve().parents[2] / "crates/anonym-service/tests/fixtures"
# Independent of the bench outputs. Fail if the checked-in fixtures drift.
SCAN = {
    "printed.pdf": (
        "c22ae01cab3a79737a8b9c87f15d6166badb2ac2ae697dfe9dddeaaaa858df33",
        ["Lila Verne", "28 février 2026", "FIC-0427"],
    ),
    "rotated.pdf": (
        "ec9da8e25d4f1a46b87841bd757bae5f73eeccd07fe0e49241a159aa9c14e746",
        ["Lila Verne", "28 février 2026", "FIC-0427"],
    ),
    "mixed.pdf": (
        "21ccbcd7f5f6ffee5dc8febb21b1cff9ffbd76292f86b10c341188b9a8d1b4ab",
        ["Lila Verne", "FIC-0427"],
    ),
}
NATIVE = {
    "id": "native",
    "file": "legal.pdf",
    "sha256": "ed35310f9771a8c629a0dcfc0aae5f572be3293ed189d3a9f105d6ad1289b5cf",
    "reference_text": (
        "Tribunal judiciaire — jugement\nDemanderesse : Élodie d’Arc-Lévy\n"
        "Audience : 14 octobre 2026\nGreffe — 1\n\n"
        "Pièce\tObjet\tMontant\n1\tAffiche créée\t250 €\nGreffe — 2"
    ),
    "sensitive_mentions": ["Élodie d’Arc-Lévy", "14 octobre 2026"],
}


def stage(destination):
    official = json.loads((FIXTURES / "ocr-review/manifest.json").read_text(encoding="utf-8"))
    by_name = {item["name"]: item for item in official["files"]}
    cases = [NATIVE]
    for name, (digest, sensitive) in SCAN.items():
        item = by_name[name]
        if item["sha256"] != digest or any(
            page["requires_manual_transcription_or_omission_review"] for page in item["pages"]
        ):
            raise ValueError("fixture metadata changed")
        text = "\n\n".join(
            "\n".join(page["native_reference"] + page["printed_reference"])
            for page in item["pages"]
        )
        cases.append({
            "id": Path(name).stem,
            "file": name,
            "sha256": digest,
            "reference_text": text,
            "sensitive_mentions": sensitive,
        })
    payloads = []
    for case in cases:
        name = case["file"]
        root = FIXTURES / "ocr-review" if name in SCAN else FIXTURES
        raw = (root / name).read_bytes()
        if sha256(raw).hexdigest() != case["sha256"]:
            raise ValueError("fixture bytes changed")
        payloads.append((name, raw))
    destination.mkdir(parents=False, exist_ok=False)
    for name, raw in payloads:
        with (destination / name).open("xb") as target:
            target.write(raw)
    with (destination / "manifest.json").open("x", encoding="utf-8") as target:
        json.dump({"version": 1, "synthetic_only": True, "cases": cases}, target, ensure_ascii=False)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    try:
        stage(parser.parse_args().destination)
    except (OSError, KeyError, TypeError, ValueError):
        parser.exit(status=1, message="M7 PDF: synthetic fixture preparation failed\n")


if __name__ == "__main__":
    main()
