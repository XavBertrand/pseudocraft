#!/usr/bin/env python3
"""Measure fixture OCR review without logging page text or invoking a detector."""
import argparse
from collections import Counter
import json
from pathlib import Path
import subprocess
from time import perf_counter
from tempfile import TemporaryDirectory
import sys

sys.dont_write_bytecode = True
from generate import build  # noqa: E402

HERE = Path(__file__).resolve().parent


def capture(exe, models, runtime, directory, name):
    start = perf_counter()
    result = subprocess.run(
        [exe, models, runtime, str(directory / name)], capture_output=True, check=True, text=True,
        encoding="utf-8",
    )
    pages = [json.loads(line) for line in result.stdout.splitlines()]
    return pages, round((perf_counter() - start) * 1000, 1)


def safe_metrics(pages):
    return [
        {
            "page": page["page"],
            "kind": page["kind"],
            "native_lines": page["nativeLines"],
            "total_lines": page["lineCount"],
            "recognition_ms": round(page["ms"], 1),
            "coverage": page["coverage"],
        }
        for page in pages
    ]


def cell_accuracy(page, header, rows):
    candidate = page.get("tableCandidate") or {}
    candidates = {}
    for cell in candidate.get("cells", []):
        candidates[(cell["row"], cell["column"])] = page["lines"][cell["line"]]
    return sum(candidates.get((r, c)) == value
               for r, row in enumerate((header, *rows)) for c, value in enumerate(row))


def multiset(lines):
    return Counter(" ".join(line.split()) for line in lines if line.strip())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("models", type=Path)
    parser.add_argument("runtime", type=Path)
    args = parser.parse_args()
    assets = [str(path.resolve(strict=True)) for path in (args.executable, args.models, args.runtime)]
    with TemporaryDirectory() as tmp:
        directory = Path(tmp)
        build(directory)
        if (directory / "manifest.json").read_bytes() != (HERE / "manifest.json").read_bytes():
            raise SystemExit("fixture hashes differ from the committed synthetic manifest")
        evaluate(assets, directory)


def evaluate(assets, directory):
    manifest = json.loads((HERE / "manifest.json").read_text(encoding="utf-8"))
    control, decorated = manifest["expected_native_equivalence"]
    mixed = "mixed-annex.pdf"
    snapshots = {}
    results = {}
    for name in (control, decorated, mixed):
        pages, elapsed_ms = capture(*assets, directory, name)
        expected = manifest["files"][name]["pages"]
        if len(pages) != expected:
            raise SystemExit(f"{name}: expected {expected} pages, got {len(pages)}.")
        snapshots[name] = pages
        results[name] = {"process_ms": elapsed_ms, "pages": safe_metrics(pages)}
        if name != mixed:
            with_candidate = [
                (page, rows)
                for page, rows in zip(pages, manifest["table_rows_by_page"], strict=True)
                if page.get("tableCandidate") is not None
            ]
            results[name]["pages_with_ocr_review_table_candidate"] = len(with_candidate)
            results[name]["ocr_review_candidate_cells_exact"] = (
                sum(cell_accuracy(page, manifest["table_header"], rows)
                    for page, rows in with_candidate) if with_candidate else None
            )
            results[name]["ocr_review_candidate_cells_possible"] = sum(
                (len(rows) + 1) * len(manifest["table_header"])
                for rows in manifest["table_rows_by_page"]
            )
    extras = omissions = 0
    for original, with_logo in zip(snapshots[control], snapshots[decorated], strict=True):
        want = multiset(original["lines"])
        got = multiset(with_logo["lines"])
        extras += sum((got - want).values())
        omissions += sum((want - got).values())
    results[decorated].update(extra_lines_vs_control=extras, missing_lines_vs_control=omissions)
    lines = multiset(snapshots[mixed][0]["lines"])
    for kind in ("native", "raster"):
        expected = manifest[f"mixed_{kind}_anchors"]
        results[mixed][f"{kind}_anchors_exact_once"] = sum(lines[anchor] == 1 for anchor in expected)
        results[mixed][f"{kind}_anchors_possible"] = len(expected)
    print(json.dumps(results, indent=2))


if __name__ == "__main__":
    main()
