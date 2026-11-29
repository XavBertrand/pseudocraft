"""Score the synthetic Rust M3A run with the frozen M2B metrics."""

import argparse
from hashlib import sha256
import json
from math import ceil
from pathlib import Path
from statistics import median
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/m2b"))
from metrics import Evaluation


def read(path):
    return json.loads(path.read_bytes())


def fingerprint(path):
    data = path.read_bytes()
    return {"bytes": len(data), "sha256": sha256(data).hexdigest()}


def timing(samples):
    sorted_samples = sorted(samples)
    return {
        "samples": len(samples),
        "min": sorted_samples[0],
        "median": median(samples),
        "p95": sorted_samples[ceil(len(samples) * 0.95) - 1],
        "max": sorted_samples[-1],
    }


def score(split, raw):
    corpus = ROOT / f"tests/fixtures/gliner/m2b/{split}.json"
    cases = read(corpus)
    records = read(raw)
    by_id = {case["id"]: case for case in cases}
    predictions = {}
    for case in records["cases"]:
        case_id = case["id"]
        if (case_id in predictions
                or case["input_bytes"] != len(by_id[case_id]["text"].encode())
                or case["substitution_count"] != len(case["entities"])
                or not case["verified_document_round_trip"]
                or case["verified_response_round_trips"] != len(case["restoration_ms"])):
            raise ValueError(f"inconsistent synthetic record for {case_id}")
        predictions[case_id] = case["entities"]
    if predictions.keys() != by_id.keys():
        raise ValueError("capture must cover the exact frozen split")
    metrics = Evaluation(cases).score(predictions, errors=True)
    rows = records["cases"]
    return {
        "dataset": fingerprint(corpus),
        "metrics": metrics,
        "timing": {
            "load_with_asset_hashes_ms": records["load_ms"],
            "first_document_ms": rows[0]["processing_ms"],
            "end_to_end_ms": timing([case["processing_ms"] for case in rows]),
            "response_restoration_ms": timing([
                ms for case in rows for ms in case["restoration_ms"]
            ]),
            "largest_input_bytes": max(case["input_bytes"] for case in rows),
            "largest_response_bytes": max(case["restoration_input_bytes"] for case in rows),
        },
        "verified_document_round_trips": len(rows),
        "verified_response_round_trips": sum(case["verified_response_round_trips"] for case in rows),
        "cases": rows,
    }


def summary(metrics):
    return {key: metrics[key] for key in (
        "documents", "support", "tp", "fp", "fn", "precision", "recall", "f1",
        "sensitive_characters", "covered_characters", "coverage", "complete_misses",
        "partial_misses", "no_overlap_false_positives", "strict_fp_per_document",
        "non_sensitive_substituted_characters",
    )}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("development_capture", type=Path)
    parser.add_argument("holdout_capture", type=Path)
    parser.add_argument("--environment", required=True)
    parser.add_argument("--holdout-peak-rss-kib", type=int)
    parser.add_argument("--holdout-sockets-blocked", action="store_true")
    args = parser.parse_args()
    development = score("dev", args.development_capture)
    holdout = score("holdout", args.holdout_capture)
    m2b_path = ROOT / "docs/benchmarks/m2b/holdout.json"
    m2b = read(m2b_path)
    if m2b["dataset"] != holdout["dataset"]:
        raise ValueError("M2B comparison must use the identical frozen holdout")
    m2_protocol = read(ROOT / "tools/m2/protocol.json")
    report = {
        "schema_version": 1,
        "scope": "all_sensitive",
        "configuration": {
            "labels": m2_protocol["labels"],
            "threshold_strictly_above": m2_protocol["threshold"],
            "cpu_threads": 4,
            "soft_chunk_code_points": m2_protocol["chunk_characters"],
            "max_words": m2_protocol["max_words"],
            "max_span_width": m2_protocol["max_span_width"],
            "max_prompted_subtokens": 512,
            "assets": m2b["assets"],
        },
        "environment": args.environment,
        "holdout_peak_rss_kib": args.holdout_peak_rss_kib,
        "holdout_sockets_blocked": args.holdout_sockets_blocked,
        "development": development,
        "holdout": holdout,
        "comparison": {
            "m2b_report": fingerprint(m2b_path),
            "m2b_model_reference": summary(m2b["baseline"]["all_sensitive"]),
            "m2b_model_selected": summary(m2b["selected"]["all_sensitive"]),
            "m2b_rules": summary(m2b["hybrid_probes"]["rules"]),
            "m2b_combined": summary(m2b["hybrid_probes"]["combined"]),
            "m3a_production": summary(holdout["metrics"]),
        },
    }
    print(json.dumps(report, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
