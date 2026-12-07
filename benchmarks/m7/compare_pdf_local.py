"""Private, aggregate comparison of the Windows M7 reports."""
import argparse
import collections
import json
from pathlib import Path


def load(path):
    report = json.loads(path.read_text(encoding="utf-8"))
    rows = report["cases"]
    if (
        report.get("schema") != 1
        or report.get("synthetic_only") is not False
        or report.get("observable") != "durable_txt_export_native_dpapi"
        or report.get("review_mode") != "automatic_no_decisions"
        or not rows
        or report.get("documents") != len(rows)
        or [row["case_index"] for row in rows] != list(range(len(rows)))
    ):
        raise ValueError("Rapport incomplet, différent ou non privé.")
    return report


def compare(before, after):
    for key in ("manifest_sha256", "harness_commit", "ort_sha256", "model_assets_sha256"):
        x = before.get(key)
        if not isinstance(x, str) or not x or x != after.get(key):
            raise ValueError(f"Comparaison refusée : {key} diffère ou manque.")
    left, right = before["cases"], after["cases"]
    if len(left) != len(right) or any(
        a["source_mentions"] != b["source_mentions"] for a, b in zip(left, right)
    ):
        raise ValueError("Comparaison refusée : cas ou annotations différents.")
    transitions = collections.Counter()
    for a, b in zip(left, right):
        transitions[f'{a["status"]} -> {b["status"]}'] += 1
    # Residue totals have varying export denominators. Display both counts and
    # denominators, and compute a comparable delta only on common exports.
    common = [(a, b) for a, b in zip(left, right) if a["status"] == b["status"] == "exported"]
    counter = "original_mentions_visible_after_export"
    measures = {
        label: {k: report.get(k) for k in ("exported", "failures", "process_exit_code", "totals")}
        for label, report in (("avant", before), ("apres", after))
    }
    return {
        "documents": len(left),
        "transitions": dict(sorted(transitions.items())),
        **measures,
        "exports_communs": len(common),
        "delta_residus_exacts_exports_communs": sum(
            b["extraction"][counter] - a["extraction"][counter] for a, b in common
        ),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    if any(p.resolve().is_relative_to(root) for p in (args.baseline, args.candidate, args.output)):
        parser.error("Conservez les rapports privés hors du dépôt.")
    try:
        result = compare(load(args.baseline), load(args.candidate))
        with args.output.open("x", encoding="utf-8") as output:
            json.dump(result, output, ensure_ascii=False, indent=2)
            output.write("\n")
    except (OSError, ValueError, KeyError, TypeError) as err:
        parser.error(str(err))


if __name__ == "__main__":
    main()
