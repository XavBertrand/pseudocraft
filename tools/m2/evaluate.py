"""Score model spans against independent annotations and compare the same spans to Python."""
import argparse
from collections import Counter
import json
from math import ceil
from pathlib import Path
from statistics import median, mean

DATASET = Path(__file__).resolve().parents[2] / "tests/fixtures/gliner/fr-synthetic.json"


def quality(expected, predicted):
    true_positive = sum((expected & predicted).values())
    false_positive = sum((predicted - expected).values())
    false_negative = sum((expected - predicted).values())
    return dict(tp=true_positive, fp=false_positive, fn=false_negative,
                precision=true_positive / max(1, true_positive + false_positive),
                recall=true_positive / max(1, true_positive + false_negative),
                f1=2 * true_positive / max(1, 2 * true_positive + false_positive + false_negative))


def describe(key, texts):
    case, start, end, label = key
    return dict(case=case, start=start, end=end, label=label, text=surface(texts, key))


def surface(texts, key):
    case, start, end, _ = key
    source = texts[case]
    if not 0 <= start < end <= len(source):
        raise ValueError(f"Invalid span in {case}")
    return source[start:end].decode("utf-8")


def agreement(reference, candidate, texts):
    keys = reference.keys() & candidate.keys()
    offsets = lambda spans: Counter(key[:3] for key in spans)
    surfaces = lambda spans: Counter((key[0], surface(texts, key)) for key in spans)
    texts_categories = lambda spans: Counter((key[0], surface(texts, key), key[3]) for key in spans)
    deltas = [abs(reference[key] - candidate[key]) for key in keys]
    return dict(reference_spans=len(reference), candidate_spans=len(candidate),
                exact_offset_and_label=len(keys),
                exact_offsets=sum((offsets(reference) & offsets(candidate)).values()),
                exact_entity_text=sum((surfaces(reference) & surfaces(candidate)).values()),
                exact_entity_text_and_label=sum((texts_categories(reference) & texts_categories(candidate)).values()),
                mean_abs_score_delta=mean(deltas) if deltas else None,
                max_abs_score_delta=max(deltas, default=None),
                reference_only=[describe(k, texts) for k in sorted(reference.keys() - candidate.keys())],
                candidate_only=[describe(k, texts) for k in sorted(candidate.keys() - reference.keys())])


def timings(records):
    samples = sorted(sample for record in records for sample in record["samples_ms"])
    milliseconds = sum(samples)
    return dict(samples=len(samples), median_ms=median(samples), p95_ms=samples[ceil(0.95 * len(samples)) - 1],
                documents_per_second=len(samples) * 1000 / milliseconds,
                bytes_per_second=sum(r["bytes"] * len(r["samples_ms"]) for r in records) * 1000 / milliseconds)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reports", nargs="+", type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    cases = json.loads(DATASET.read_text(encoding="utf-8"))
    texts = {case["id"]: case["text"].encode() for case in cases}
    expected = Counter()
    excluded = Counter()
    tracks = Counter()
    for case in cases:
        for a in case["annotations"]:
            key = case["id"], a["start"], a["end"], a["label"]
            assert surface(texts, key) == a["text"]
            tracks[a["track"]] += 1
            (expected if a["track"] in {"model", "both"} else excluded)[key] += 1
    reports = {}
    all_spans = {}
    for path in args.reports:
        report = json.loads(path.read_text())
        spans = {}
        for record in report["cases"]:
            for span in record["spans"]:
                key = record["id"], span["start"], span["end"], span["label"]
                surface(texts, key)
                assert key not in spans and 0 <= span["score"] <= 1
                spans[key] = span["score"]
        all_spans[report["engine"]] = spans
        predicted = Counter(spans.keys()) - excluded
        per_label = {}
        for label in sorted({k[3] for k in expected.keys() | predicted.keys()}):
            per_label[label] = quality(Counter(k for k in expected if k[3] == label),
                                       Counter(k for k in predicted if k[3] == label))
        report["model_quality"] = quality(expected, predicted)
        report["by_label"] = per_label
        report["false_positives"] = [describe(k, texts) for k in sorted(predicted - expected)]
        report["false_negatives"] = [describe(k, texts) for k in sorted(expected - predicted)]
        report["timings"] = {"all": timings(report["cases"])}
        for name, minimum, maximum in (("short", 0, 120), ("medium", 121, 900), ("long", 901, float("inf"))):
            subset = [r for r in report["cases"] if minimum <= r["bytes"] <= maximum]
            if subset:
                report["timings"][name] = timings(subset)
        reports[report["engine"]] = report
    pairs = [(name, target) for name in ("python-torch", "python-onnx") for target in all_spans
             if name in all_spans and name != target and target != "python-torch"]
    output = dict(dataset_cases=len(cases), annotation_tracks=dict(tracks), reports=reports,
                  agreement={f"{a}_vs_{b}": agreement(all_spans[a], all_spans[b], texts) for a, b in pairs})
    args.output.write_text(json.dumps(output, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
