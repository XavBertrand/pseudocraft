"""Paired OCR resolution test, on the immutable synthetic truth from PR #17."""
import argparse
import json
from pathlib import Path

from isolation import run
from qualify import get_object
from worker_check import frame_valid

FIXTURES = ("clean", "columns", "degraded", "en-columns", "left270", "merged",
            "mixed", "right90", "ruled", "skew4", "unruled", "upside180")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("synthetic", "output", "worker", "library", "bridge", "ort", "models"):
        parser.add_argument("--"+name, type=Path, required=True)
    parser.add_argument("--hybrid", action="store_true")
    args = parser.parse_args()
    render_mounts = [(args.worker, "/pdfium-worker"), (args.library, "/pdfium/libpdfium.so")]
    ocr_mounts = [(args.bridge, "/bridge"), (args.ort, "/ort/lib.so"), (args.models, "/models")]
    rows = []
    for case in FIXTURES:
        fixture = args.synthetic / (case + ".pdf")
        truth = args.synthetic / (case + ".json")
        payload = fixture.read_bytes()
        for dpi in (150, 200):
            rc, frame, _, render_ms, render_rss = run(
                ["/pdfium-worker", "--library", "/pdfium/libpdfium.so", "render", "0", str(dpi)],
                render_mounts, payload, timeout=20, output=8*1024**2)
            if rc != 0 or not frame_valid(frame):
                raise SystemExit("Synthetic render failed: "+case)
            extra, scratch = [], []
            if args.hybrid:
                status, inventory, _, _, _ = run(
                    ["/pdfium-worker", "--library", "/pdfium/libpdfium.so", "native", "0"],
                    render_mounts, payload, timeout=20, output=512*1024, stdout_pipe=True)
                if status:
                    raise SystemExit("Synthetic native extraction failed: " + case)
                extra = ["--native-inventory", "/native.json"]
                scratch = [(inventory, "/native.json")]
            rc, response, _, ocr_ms, ocr_rss = run(
                ["/bridge", "--synthetic-fields", "/truth.json", *extra, "/models", "/ort/lib.so"],
                ocr_mounts + [(truth, "/truth.json")], frame, timeout=40, output=65536, data_mounts=scratch)
            stats = get_object(response)
            if rc != 0 or "syntheticMetrics" not in stats:
                raise SystemExit("Synthetic OCR failed: "+case)
            rows.append({"synthetic_id": case, "dpi": dpi, "render_ms": render_ms,
                         "ocr_ms": ocr_ms, "peak_sampled_mib": max(render_rss, ocr_rss),
                         "fields_exact": stats["fieldsExact"], "fields_total": stats["fieldsTotal"],
                         "orientation": stats["orientation"]["applied"], "layout": stats["layout"],
                         "metrics": stats["syntheticMetrics"],
                         **({"hybrid": stats["hybridMetrics"]} if args.hybrid else {})})
    args.output.write_text(json.dumps(rows, indent=2, ensure_ascii=True) + "\n")


if __name__ == "__main__":
    main()
