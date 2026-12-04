"""Render and OCR every private corpus page; persist aggregate metrics only."""
import argparse
import json
import math
from pathlib import Path
import statistics
import time

from evidence import native_evidence, tesseract_evidence
from isolation import run
from worker_check import frame_valid

MAX_DOCUMENT_BYTES = 16 * 1024**2
MEASUREMENTS = {"orientation", "layout", "coverage", "notices", "lineCount",
                "nonemptyLines", "modelInitMs", "recognitionMs", "fieldsExact",
                "fieldsTotal", "referenceMetrics", "hybridMetrics"}
RENDER_FAILURES = {"usage", "unsupported_platform", "library_pin", "library_load",
                   "exec_seal_failed", "input_limit", "parse_refused", "protected_pdf",
                   "page_count_limit", "page_load", "page_geometry_limit",
                   "render_failed", "io_failed"}


def p95(values):
    return sorted(values)[math.ceil(len(values) * .95) - 1] if values else None


def get_object(data):
    try:
        value = json.loads(data)
    except (ValueError, UnicodeError):
        return {}
    return value if isinstance(value, dict) else {}


def run_corpus(args):
    input_dir = args.input.resolve(strict=True)
    evidence = args.evidence.resolve() if args.evidence else None
    if args.output.resolve().is_relative_to(input_dir):
        raise SystemExit("output must be outside the private corpus directory")
    assets = [(args.worker, "/pdfium-worker"), (args.library, "/pdfium/libpdfium.so")]
    ocr_assets = [(args.bridge, "/bridge"), (args.ort, "/ort/lib.so"), (args.models, "/models")]
    base = ["/pdfium-worker", "--library", "/pdfium/libpdfium.so"]
    all_pages = []
    docs = {}
    for number in range(1, args.documents + 1):
        key = f"D{number:02}"
        if args.select and number not in args.select:
            continue
        directory = input_dir / key
        contents = [f for f in directory.iterdir() if f.is_file() and not f.is_symlink()] if directory.is_dir() else []
        if len(contents) != 1 or not 0 < contents[0].stat().st_size <= MAX_DOCUMENT_BYTES:
            docs[key] = {"opened": False, "issue": "source_unavailable_or_outside_budget"}
            continue
        blob = contents[0].read_bytes()
        started = time.monotonic()
        rc, inspect, errors, inspect_ms, inspect_rss = run(base + ["inspect"], assets, blob, timeout=20)
        doc = get_object(inspect) if rc == 0 else {}
        count = doc.get("page_count", 0)
        if type(count) is not int or not 1 <= count <= 32 or doc.get("status") != "opened":
            reason = get_object(errors).get("status")
            docs[key] = {"opened": False, "issue": reason if reason in RENDER_FAILURES else "inspection_failed"}
            continue
        pages = []
        for n in range(1, count + 1):
            t0 = time.monotonic()
            rc, frame, errors, render_ms, render_rss = run(
                base + ["render", str(n - 1), str(args.dpi)], assets, blob,
                timeout=20, output=8*1024**2)
            result = {"page": n, "rendered": False, "analyzed": False, "render_ms": render_ms,
                      "ocr_ms": None, "sampled_tree_peak_mib": render_rss}
            if rc == 0 and frame_valid(frame):
                result["rendered"] = True
                # Evidence is optional, stays read-only and local, and produces
                # numerical scores only. Never infer reference from OCR output.
                refs, extra, scratch = [], [], []
                if evidence is not None:
                    truth = evidence / key / f"p{n}.json"
                    if truth.is_file() and not truth.is_symlink():
                        refs = [(truth, "/evidence.json")]
                        extra = ["--comparison-reference", "/evidence.json"]
                if args.mupdf_packages is not None or args.tessdata is not None:
                    native, images = native_evidence(blob, n-1, args.mupdf_packages)
                    result["page_indications"] = {
                        "image_instances": images,
                        "visible_native_anchors": len(native["anchors"]) if native is not None else None,
                        "invisible_native_spans": native["invisible_spans"] if native is not None else None,
                    }
                    if not refs:
                        reference = native if native is not None and native["anchors"] else tesseract_evidence(frame, args.tessdata)
                        if reference is not None:
                            scratch = [(json.dumps(reference, ensure_ascii=True).encode(), "/evidence.json")]
                            extra = ["--comparison-reference", "/evidence.json"]
                native_ms = 0
                native_rss = 0
                if args.hybrid:
                    ret, native_json, _, native_ms, native_rss = run(
                        base + ["native", str(n - 1)], assets, blob, timeout=20, output=512*1024, stdout_pipe=True)
                    inventory = get_object(native_json) if ret == 0 else {}
                    if (inventory.get("index"), inventory.get("status"), inventory.get("coverage")) == (n-1, "native_unverified", "unverified"):
                        scratch.append((native_json, "/native.json"))
                        extra += ["--native-inventory", "/native.json"]
                    else:
                        result["native_issue"] = "native_unavailable"
                    result["native_ms"] = native_ms
                rc, out, _, ocr_ms, ocr_rss = run(
                    ["/bridge", *extra, "/models", "/ort/lib.so"], ocr_assets + refs, frame,
                    timeout=65, output=65536, data_mounts=scratch)
                obj = get_object(out)
                result["ocr_ms"] = ocr_ms
                result["sampled_tree_peak_mib"] = max(render_rss, ocr_rss, native_rss)
                if rc == 0 and obj.get("status") == "needsReview":
                    result["analyzed"] = True
                    result["metrics"] = {k: v for k, v in obj.items() if k in MEASUREMENTS}
                else:
                    code = obj.get("code")
                    result["issue"] = code if code in {"frame", "models", "recognition", "reference", "native_inventory"} else (
                        "ocr_timeout" if rc == 124 else "ocr_failed")
            else:
                reason = get_object(errors).get("status")
                result["issue"] = reason if reason in RENDER_FAILURES else (
                    "render_timeout" if rc == 124 else "render_failed")
            result["wall_ms"] = round((time.monotonic() - t0) * 1000, 1)
            result["pipeline_children_ms"] = round(render_ms + (result["ocr_ms"] or 0) + result.get("native_ms", 0), 1)
            pages.append(result)
            all_pages.append(result)
        docs[key] = {"opened": True, "page_count": count, "pages": pages,
                     "rendered": sum(p["rendered"] for p in pages),
                     "analyzed": sum(p["analyzed"] for p in pages),
                     "cold_document_wall_ms": round((time.monotonic() - started) * 1000, 1),
                     "inspect_ms": inspect_ms,
                     "sampled_child_tree_peak_mib": max([inspect_rss] + [p["sampled_tree_peak_mib"] for p in pages])}
    durations = [p["pipeline_children_ms"] for p in all_pages if p["analyzed"]]
    return {"schema": 1, "mode": "paired_full_page_vs_hybrid" if args.hybrid else "full_page_ocr_with_per_page_cold_model_load", "dpi": args.dpi,
            "opened": sum(d["opened"] for d in docs.values()),
            "pages_identified": len(all_pages), "rendered": sum(p["rendered"] for p in all_pages),
            "analyzed": len(durations), "pipeline_children_p50_ms": statistics.median(durations) if durations else None,
            "pipeline_children_p95_ms": p95(durations), "docs": docs}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("input", "output", "worker", "library", "bridge", "ort", "models"):
        parser.add_argument("--"+name, type=Path, required=True)
    parser.add_argument("--evidence", type=Path)
    parser.add_argument("--hybrid", action="store_true")
    parser.add_argument("--select", nargs="+", type=int, choices=range(1,21), metavar="N")
    parser.add_argument("--mupdf-packages", type=Path)
    parser.add_argument("--tessdata", type=Path)
    parser.add_argument("--dpi", type=int, choices=range(72, 201), default=200, metavar="72..200")
    parser.add_argument("--documents", type=int, choices=range(1, 21), default=10, metavar="1..20")
    args = parser.parse_args()
    args.output.write_text(json.dumps(run_corpus(args), ensure_ascii=True, indent=2) + "\n")


if __name__ == "__main__":
    main()
