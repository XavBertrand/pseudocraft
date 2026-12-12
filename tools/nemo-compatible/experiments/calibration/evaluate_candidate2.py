"""One fixed paired evaluation. Only aggregate counts go to disk or console."""
import argparse
from collections import Counter
import itertools
import json
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile

import report
from run_local import invoke, local


def spans(product, key):
    return [report.interval(row) for row in product[key]]


def paired(rows, targets):
    if any(row["product"]["status"] != "review_ready" for row in rows):
        result = Counter(documents=1)
        for side, row in zip(("baseline", "candidate"), rows):
            result[side + "_" + row["product"]["status"]] += 1
        return result
    a, b = [row["product"] for row in rows]
    if any(rows[0][field] != rows[1][field] for field in ("rules", "rule_trace")):
        raise ValueError("independent rules changed")
    result = Counter(documents=1, comparable_plans=1)
    automatic = [report.merge(spans(p, "automatic")) for p in (a, b)]
    review = [report.merge(spans(p, "pending")) for p in (a, b)]
    planned = [report.merge([*spans(p, "automatic"), *spans(p, "pending")]) for p in (a, b)]
    actual = [report.merge((r["source"]["start"], r["source"]["end"]) for r in p["replacements"])
              if p["rewrite"] == "completed" else None for p in (a, b)]
    result["paired_protected_outputs"] = int(all(x is not None for x in actual))
    for side, product in zip(("baseline", "candidate"), (a, b)):
        result[side + "_mandatory_review"] += len(product["pending"])
        result[side + "_ambiguous_identity_review"] += sum(
            "ambiguous" in item["reason"].lower() for item in product["pending"])
        result[side + "_rewrite_" + product["rewrite"]] += 1
        if product["inverse_exact"] is not None:
            result[side + "_inverse_failure"] += not product["inverse_exact"]
    for target in targets:
        p = target["start"], target["end"]
        if target["status"] == "preserve":
            for phase, sets in (("automatic", automatic), ("review", review), ("protected_output", actual)):
                for side, ranges in zip(("baseline", "candidate"), sets):
                    if ranges is not None:
                        result[f"{side}_{phase}_preserve_touched"] += report.coverage(ranges, p) != "absent"
            result["preserve_targets"] += 1
        if target["status"] == "sensitive":
            result["sensitive_targets"] += 1
            for side, ranges in zip(("baseline", "candidate"), actual):
                if ranges is not None:
                    state = report.coverage(ranges, p)
                    result[f"{side}_protected_output_sensitive_{state}"] += 1
                    if target.get("critical"):
                        result[f"{side}_protected_output_critical_{state}"] += 1
            for name, sets in (("automatic", automatic), ("review", review), ("plan", planned), ("protected_output", actual)):
                if None in sets:
                    continue
                x, y = [report.coverage(r, p) for r in sets]
                result[name + "_" + x + "_to_" + y] += 1
                if x == "complete" and y != "complete":
                    result[name + "_lost_complete"] += 1
                if target.get("critical"):
                    ranks = {"absent": 0, "partial": 1, "complete": 2}
                    if ranks[y] < ranks[x]:
                        result[name + "_critical_coverage_regression"] += 1
                    if x != "absent" and y == "absent":
                        result[name + "_new_critical_omission"] += 1
    identity = [t for t in targets if "identity" in t]
    for side, product in zip(("baseline", "candidate"), (a, b)):
        assignments = []
        for t in identity:
            groups = {r["group"] for r in product["automatic"]
                      if r["category"].lower() == t["category"]
                      and report.interval(r)[0] <= t["start"] and t["end"] <= report.interval(r)[1]}
            assignments.append(next(iter(groups)) if len(groups) == 1 else None)
        for (t1, g1), (t2, g2) in itertools.combinations(zip(identity, assignments), 2):
            expected = t1["identity"] == t2["identity"]
            if g1 is None or g2 is None:
                key = "abstained_same" if expected else "abstained_distinct"
            elif (g1 == g2) == expected:
                key = "correct_same" if expected else "correct_distinct"
            else:
                key = "false_split" if expected else "false_merge"
            result[side + "_identity_" + key] += 1
    return result


def real(args):
    source = local(args.txt, "file")
    with source.open("rb") as stream:
        raw = stream.read(1024 * 1024 + 1)
    refs = report.reference(raw, local(args.reference, "file"))
    rows = [invoke([args.executable, "evaluate-fixed", source, args.schemas, arm,
                    local(args.captures / (arm + ".pcncap"), "file")])[0] for arm in ("S0", "S2")]
    targets = [
        {"start": a, "end": b, "status": "sensitive" if v == "sensible" else "preserve"}
        for (a, b), v in refs.items() if v != "indecidable"
    ]
    return {"counts": paired(rows, targets),
            "replay_us": [row["replay_us"] for row in rows],
            "scope": "partial_sensitivity_only_no_criticality_or_identity_reference"}


def synthetic(args):
    root = local(args.corpus, "dir")
    manifest = json.loads((root / "manifest.json").read_text(encoding="utf-8"))
    documents = manifest["documents"]
    results = {}
    timings = {}
    with tempfile.TemporaryFile() as paths:
        paths.write("".join(json.dumps([str(root / row["txt"]), str(root / row["annotation"])], ensure_ascii=False) + "\n" for row in documents).encode("utf-8"))
        paths.seek(0)
        with subprocess.Popen([str(x) for x in (args.executable, "evaluate-corpus", args.schemas,
                                                args.model, args.ort)], stdin=paths,
                              stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as runner:
            try:
                for index, row in enumerate(documents, 1):
                    line = runner.stdout.readline(128 * 1024 * 1024)
                    records = sorted(json.loads(line), key=lambda r: r[0])
                    if [record[0] for record in records] != [0, 1]:
                        raise ValueError("unexpected comparator")
                    oracle = json.loads((root / row["annotation"]).read_text(encoding="utf-8"))
                    split = row["split"]
                    results.setdefault(split, Counter()).update(
                        paired([r[2] for r in records], oracle["spans"]))
                    elapsed = [r[1] + r[2]["replay_us"] for r in records]
                    timings.setdefault(split, []).append(elapsed)
                    if index % 10 == 0:
                        print("Documents synthétiques comparés :", index, flush=True)
                if runner.stdout.read(1) or runner.wait():
                    raise ValueError("synthetic run incomplete")
            finally:
                if runner.poll() is None:
                    runner.kill()
    return {split: {"counts": results[split],
                    "median_cpu_capture_plus_replay_ms": [round(statistics.median(items)/1000,1)
                                                          for items in zip(*timings[split])]}
            for split in results}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["real", "synthetic"])
    for field in ("executable", "schemas", "out", "txt", "captures", "reference",
                  "corpus", "model", "ort"):
        parser.add_argument("--" + field, type=Path)
    args = parser.parse_args()
    args.executable = local(args.executable, "file")
    args.schemas = local(args.schemas, "file")
    out = local(args.out, "new")
    result = real(args) if args.mode == "real" else synthetic(args)
    with out.open("x", encoding="utf-8") as file:
        json.dump({"reference": "S0 LegalFr CPU sans Qwen", "candidate": "S2 candidat 2",
                   "results": result}, file, ensure_ascii=False, indent=2)
    print("Agrégat écrit.", flush=True)


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        import traceback
        frames = traceback.extract_tb(exc.__traceback__)
        print(type(exc).__name__, [(f.name,f.lineno) for f in frames], file=sys.stderr)
        sys.exit("Comparaison locale arrêtée avant publication.")
