"""Run the offline audit against the committed synthetic corpus, not client PDFs."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
BASELINE = ROOT / "tools/m5b-native-pdf/fixtures"
SERVICE = ROOT / "crates/anonym-service/tests/fixtures"
CASES = (
    ("native-columns", BASELINE / "native.pdf", None),
    ("text-and-image", BASELINE / "mixed.pdf", "Légende native"),
    ("rotation-and-crop", BASELINE / "rotated-crop.pdf", None),
    ("legal-two-pages", SERVICE / "legal.pdf", None),
    ("invisible-text", SERVICE / "hidden.pdf", "Visible"),
    ("incorrect-unicode-map", SERVICE / "incorrect.pdf", "Élodie"),
    ("missing-unicode-map", SERVICE / "missing.pdf", "Élodie"),
    ("edge-tagged", SERVICE / "producers/edge.pdf", None),
    ("edge-untagged", SERVICE / "producers/edge-untagged.pdf", None),
    ("writer", SERVICE / "producers/writer.pdf", None),
    ("writer-docx-roundtrip", SERVICE / "producers/writer-docx.pdf", None),
    ("compressed-object-streams", SERVICE / "producers/objects.pdf", None),
    ("embedded-subset", SERVICE / "producers/subset.pdf", None),
)


def run(audit, pdftotext):
    results = {}
    with tempfile.TemporaryDirectory() as work:
        reference = Path(work) / "reference.txt"
        for label, fixture, gold in CASES:
            if gold is None:
                subprocess.run(
                    [pdftotext, "-layout", "-enc", "UTF-8", str(fixture), str(reference)],
                    check=True, capture_output=True, timeout=30,
                )
            else:
                reference.write_text(gold, encoding="utf-8")
            report = subprocess.run(
                [str(audit), str(fixture), "--reference", str(reference)],
                check=True, capture_output=True, text=True, encoding="utf-8", timeout=30,
            )
            results[label] = {
                "reference_kind": "authored" if gold is not None else "poppler_layout",
                **json.loads(report.stdout),
            }
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--audit", type=Path, required=True, help="path to the compiled m5b-audit")
    parser.add_argument("--pdftotext", default="pdftotext")
    args = parser.parse_args()
    print(json.dumps(run(args.audit.resolve(), args.pdftotext), indent=2))
