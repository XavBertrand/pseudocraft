#!/usr/bin/env python3
"""Aggregate observed projected residuals; simulate corrections without changing the engine."""
import argparse
from collections import Counter, defaultdict
from itertools import combinations
import json
from pathlib import Path
import re
import sys

AXES = ("nir", "birth_date", "siren", "address", "person")
LABELS = set("person organization location address email phone_number date iban nir siren siret username case_id credit_card bank_account license_plate passport url employee_id student_id driving_licence identity_card".split())
CRITICAL = {"nir", "iban", "bank_account", "credit_card", "passport", "driving_licence", "employee_id", "student_id"}
CONTACT = {"address", "email", "phone_number", "license_plate"}
DOB_CORPORA = {"fr-pii-bench"}
SAFE = re.compile(r"[A-Za-z0-9_-]{1,120}\Z")


def checked(n):
    if type(n) is not int or n < 0:
        raise ValueError("invalid count")
    return n


def critical(categories, confirmed_dob):
    dob = confirmed_dob and "date" in categories
    return bool(categories & CRITICAL
                or ("person" in categories and (categories & CONTACT or dob))
                or (dob and "address" in categories))


def rate(n, d):
    return n / d if d else None


def analyze(rows, corpus, source=None):
    if not rows or not SAFE.fullmatch(corpus):
        raise ValueError("invalid corpus group")
    outcomes = Counter()
    freq = Counter()
    observed = defaultdict(Counter)
    ids = set()
    for row in rows:
        status = row["status"]
        if status not in {"exported", "review_required", "guard_blocked", "error"}:
            raise ValueError("unknown outcome")
        key = row["id"]
        if key in ids or not SAFE.fullmatch(key):
            raise ValueError("duplicate or invalid case identifier")
        ids.add(key)
        outcomes[status] += 1
        pending = set()
        for category, count in row["by_category"].items():
            if category not in LABELS:
                raise ValueError("unexpected category")
            keys = ("gold", "exact", "overlap", "residual", "exported_gold")
            c = {k: checked(count[k]) for k in keys}
            if not (c["exact"] <= c["overlap"] <= c["gold"] and c["residual"] <= c["exported_gold"] <= c["gold"]):
                raise ValueError("inconsistent annotation counts")
            causes = count.get("residual_causes", {})
            observed[category].update(c)
            if status == "exported" and (c["residual"] or any(checked(n) for n in causes.values())):
                pending.add(category)
        if status == "exported":
            freq[frozenset(pending)] += 1
    exports = outcomes["exported"]
    confirmed = corpus in DOB_CORPORA
    labels = sorted(set.union(set(), *map(set, freq)))
    matrix = {
        left: {right: sum(n for group, n in freq.items() if {left, right} <= group)
               for right in labels}
        for left in labels
    }

    def scenario(axes):
        removed = set(axes) - {"birth_date"}
        if "birth_date" in axes and confirmed:
            removed.add("date")
        clean = sum(n for group, n in freq.items() if group <= removed)
        no_crit = sum(n for group, n in freq.items() if not critical(group - removed, confirmed))
        return dict(axes=list(axes), no_projected_residual=clean, no_observed_critical=no_crit,
                    clean_fraction_exports=rate(clean, exports), clean_fraction_attempted=rate(clean, len(rows)),
                    no_critical_fraction_exports=rate(no_crit, exports),
                    no_critical_fraction_attempted=rate(no_crit, len(rows)))

    active = tuple(axis for axis in AXES if axis != "birth_date" or confirmed)
    candidates = [scenario(c) for size in range(len(active) + 1) for c in combinations(active, size)]
    initial = candidates[0]
    for result in candidates:
        result["newly_clean_exports"] = result["no_projected_residual"] - initial["no_projected_residual"]
        result["newly_noncritical_exports"] = result["no_observed_critical"] - initial["no_observed_critical"]

    def minimal_max(column):
        maximum = max(r[column] for r in candidates)
        count = min(len(r["axes"]) for r in candidates if r[column] == maximum)
        return [r for r in candidates if r[column] == maximum and len(r["axes"]) == count]

    best = {}
    for budget in range(1, len(active) + 1):
        pool = [r for r in candidates if len(r["axes"]) <= budget]
        maximum = max(r["no_projected_residual"] for r in pool)
        size = min(len(r["axes"]) for r in pool if r["no_projected_residual"] == maximum)
        best[str(budget)] = [r for r in pool if r["no_projected_residual"] == maximum and len(r["axes"]) == size]
    by_axes = {tuple(r["axes"]): r for r in candidates}
    unmapped = None
    if source is not None:
        if checked(source["records"]) != len(rows):
            raise ValueError("metadata and report count differ")
        unmapped = {k: checked(v) for k, v in source["unprojected_annotation_counts"].items()}
    zero_detected = {k: c["gold"] for k, c in observed.items() if c["gold"] and not c["overlap"]}
    uncovered_when_exported = {k: c["exported_gold"] for k, c in observed.items()
                               if c["exported_gold"] and c["exported_gold"] == c["residual"]}
    return dict(
        attempted=len(rows), exports=exports, outcomes=dict(outcomes), dob_projection_available=confirmed,
        unprojected_source_labels=unmapped,
        projected_labels_without_overlap_detection=dict(sorted(zero_detected.items())),
        projected_labels_never_fully_masked_on_produced_exports=dict(sorted(uncovered_when_exported.items())),
        matrix=matrix, initial=initial, cumulative=[by_axes[active[:n]] for n in range(len(active) + 1)],
        best_by_budget=best, minimal_max_clean=minimal_max("no_projected_residual"),
        minimal_max_noncritical=minimal_max("no_observed_critical"),
        ranked_residual_sets=[dict(labels=sorted(k), exports=n) for k, n in sorted(freq.items(), key=lambda p: (-p[1], sorted(p[0]))) if k],
    )


def evaluate(root, metadata=None):
    report = root["report"]
    if report["version"] != 1 or not report.get("corpus_sha256"):
        raise ValueError("public M7 report with a corpus fingerprint required")
    if metadata is not None and (metadata["version"] != 1 or metadata["materialized_sha256"] != report["corpus_sha256"]):
        raise ValueError("corpus metadata doesn't match measured bytes")
    groups = defaultdict(list)
    for row in report["rows"]:
        groups[row["corpus"]].append(row)
    result = {name: analyze(rows, name, None if metadata is None else metadata["datasets"][name])
              for name, rows in sorted(groups.items())}
    return dict(version=1, revision=report["revision"], corpus_sha256=report["corpus_sha256"],
                scope="counterfactual_on_projected_gold_only", corpora=result)


def pct(n, d):
    return "non mesuré" if not d else f"{100 * n / d:.2f} %"


def render(data):
    out = ["# M7 · Impact des corrections simulées", "",
           "Simulation sur les résidus déjà observés, pas une exécution d’un moteur corrigé. "
           "Le nombre d’exports, les blocages et tous les autres masquages restent constants. "
           "La date n’est assimilée à la naissance que si le corpus l’annote ainsi.", ""]
    for name, c in data["corpora"].items():
        e, n = c["exports"], c["attempted"]
        out += [f"## {name}", "",
                f"{e}/{n} exports ({pct(e,n)}), "
                f"{c['outcomes'].get('review_required',0)+c['outcomes'].get('guard_blocked',0)} bloqués pour revue/garde, "
                f"{c['outcomes'].get('error',0)} erreurs sans export.",
                "", "| Corrections cumulées | Exports sans résidu annoté | Exports sans fuite critique observée |",
                "|---|---:|---:|"]
        for x in c["cumulative"]:
            a, b = x["no_projected_residual"], x["no_observed_critical"]
            out.append(f"| {' + '.join(x['axes']) or 'Référence'} | {a}/{e} ({pct(a,e)}) | {b}/{e} ({pct(b,e)}) |")
        out += ["", "| Budget (au plus) | Meilleure combinaison (à égalité : toutes les minimales) | Exports récupérés |",
                "|---:|---|---:|"]
        for budget, best in c["best_by_budget"].items():
            labels = " ; ".join(" + ".join(x["axes"]) or "aucune" for x in best)
            out.append(f"| {budget} | {labels} | +{best[0]['newly_clean_exports']} |")
        best = c["minimal_max_noncritical"]
        choices = " ; ".join(" + ".join(x["axes"]) or "aucune" for x in best)
        out += ["", f"Combinaison minimale pour maximiser le nombre sans fuite critique : **{choices}** "
                f"({best[0]['no_observed_critical']}/{e}).", ""]
        labels = list(c["matrix"])
        if labels:
            out += ["Cooccurrences par export (diagonale = nombre d’exports concernés) :", "",
                    "| Catégorie | " + " | ".join(labels) + " |",
                    "|---|" + "---:|" * len(labels)]
            out += ["| " + left + " | " + " | ".join(str(c["matrix"][left][right]) for right in labels) + " |" for left in labels]
        out += ["", "Hors projection, statut de protection inconnu : " +
                (", ".join(f"{key} ({val})" for key,val in sorted(c["unprojected_source_labels"].items()))
                 if c["unprojected_source_labels"] else "aucune valeur publiée dans cette source de métadonnées") + ".",
                "Annotées mais aucune détection même partielle : " +
                (", ".join(f"{key} ({val})" for key,val in c["projected_labels_without_overlap_detection"].items())
                 or "aucune classe dans ce cas") + ".", ""]
    return "\n".join(out) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("report", "json", "markdown"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    parser.add_argument("--metadata", type=Path)
    args = parser.parse_args()
    try:
        data = evaluate(json.loads(args.report.read_bytes()), json.loads(args.metadata.read_bytes()) if args.metadata else None)
        with args.json.open("x", encoding="utf-8") as file:
            json.dump(data, file, ensure_ascii=False, indent=2)
        with args.markdown.open("x", encoding="utf-8") as file:
            file.write(render(data))
    except (ValueError, KeyError, TypeError, OSError):
        print("M7 : rapport d’impact impossible (schéma, corpus ou destination incompatibles)", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
