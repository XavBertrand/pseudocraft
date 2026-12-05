#!/usr/bin/env python3
"""Score M6C holdout predictions, never treating abstention as an exact table.

Prediction array: [{"id": "...", "tables": [...], "literal_run_indices": [...]}].
Table/cell fields match the "expected" section of holdout.json. Run indices
refer to the original input; optional "text" fields are ignored. A literal
run means exported/retained by the safe unstructured path, not dropped.
"""
import argparse
from collections import Counter
import json
from pathlib import Path
import re


NUMERIC = re.compile(r"[+−-]?[0-9]+(?:[.,][0-9]+)?\Z")


def numeric(text):
    return NUMERIC.fullmatch("".join(text.split())) is not None


def iou(box_a, box_b):
    l, t, r, b = box_a
    L, T, R, B = box_b
    share = max(0, min(r,R)-max(l,L)) * max(0,min(b,B)-max(t,T))
    total = max(0,r-l)*max(0,b-t)+max(0,R-L)*max(0,B-T)-share
    return share / total if total else 0.0


def pair_tables(truth, predicted):
    overlaps = sorted(
        ((iou(w["bbox"], p["bbox"]), i, j) for i,w in enumerate(truth) for j,p in enumerate(predicted)),
        reverse=True,
    )
    pairs = {}
    taken = set()
    for overlap, i, j in overlaps:
        if overlap >= 0.5 and i not in pairs and j not in taken:
            pairs[i] = j
            taken.add(j)
    return pairs


def assign(c):
    return [c["row"],c["col"],c["row_span"],c["col_span"]]


def score_case(fixture, actual):
    expected = fixture["expected"]
    accepted_abstention = bool(
        fixture.get("conservative_full_abstention_allowed") and not actual["tables"]
        and sorted(actual["literal_run_indices"]) == list(range(len(fixture["runs"])))
    )
    expected_tables, actual_tables = expected["tables"], actual["tables"]
    mapping = pair_tables(expected_tables, actual_tables)
    inverse = {j:i for i,j in mapping.items()}
    keys = ("bbox", "rows", "columns")
    cell_disagreements = []
    exact_grids = 0
    exact_cells = 0
    exact_runs = 0
    assigned_numbers = 0
    silent_bad_numbers = []
    bad_tables = []
    misplaced = []
    truth_assignments = {}
    pred_assignments = {}
    collisions = []
    for i, t in enumerate(expected_tables):
        for c in t["cells"]:
            for index in c["run_indices"]:
                truth_assignments[index] = (i, assign(c))
    for j,t in enumerate(actual_tables):
        i = inverse.get(j, -1)
        if i < 0:
            bad_tables.append(j)
        for c in t["cells"]:
            for index in c["run_indices"]:
                if index in pred_assignments:
                    collisions.append(index)
                pred_assignments[index] = (i,assign(c))
    for i, t in enumerate(expected_tables):
        j = mapping.get(i)
        if j is None:
            continue
        p = actual_tables[j]
        truth_cells = {tuple(assign(c)):c for c in t["cells"]}
        pred_cells = {tuple(assign(c)):c for c in p["cells"]}
        invalid_pred_cell = len(pred_cells) != len(p["cells"])
        grid_is_exact = not invalid_pred_cell and all(p[k] == t[k] for k in keys) and pred_cells.keys()==truth_cells.keys()
        if grid_is_exact:
            exact_grids += 1
        for anchor, c in truth_cells.items():
            pc = pred_cells.get(anchor)
            if pc is not None and pc["state"] == c["state"] and pc["run_indices"] == c["run_indices"]:
                exact_cells += 1
            else:
                cell_disagreements.append(dict(table=i, anchor=anchor, expected=c, found=pc))

    retained = Counter(actual["literal_run_indices"])
    for t in actual_tables:
        for c in t["cells"]:
            retained.update(c["run_indices"])
    bad_ids = sorted(i for i in retained if i not in range(len(fixture["runs"])))
    missing = [i for i in range(len(fixture["runs"])) if retained[i] < 1]
    duplicated = [i for i in range(len(fixture["runs"])) if retained[i] > 1]
    numeric_literals = 0
    for i, (_, value) in enumerate(fixture["runs"]):
        want = truth_assignments.get(i)
        got = pred_assignments.get(i)
        if got == want and (got is not None or i in actual["literal_run_indices"]):
            exact_runs += 1
        else:
            misplaced.append(i)
        if numeric(value):
            if want is not None and want == got and i not in duplicated:
                assigned_numbers += 1
            elif got is not None:
                silent_bad_numbers.append(i)
            elif i in actual["literal_run_indices"]:
                numeric_literals += 1
    matches_expected = (
        exact_grids == len(expected_tables) == len(actual_tables)
        and exact_cells == sum(len(t["cells"]) for t in expected_tables)
        and sorted(actual["literal_run_indices"]) == sorted(expected["literal_run_indices"])
    )
    critical_fail = bool(bad_ids or missing or duplicated or silent_bad_numbers or bad_tables or collisions)
    # A missing grid is a coverage failure, but a safe marked fallback is not
    # a false table. Any *published* grid must be exact, even for empty cells.
    unproved_promotion = (
        exact_grids != len(actual_tables) or bool(cell_disagreements)
        or any(truth_assignments.get(i) != owner for i, owner in pred_assignments.items())
    )
    unmarked_abstention = len(actual_tables) < len(expected_tables) and not actual.get("abstained")
    safe = not (critical_fail or unproved_promotion or unmarked_abstention)
    return dict(
        passed=(matches_expected or accepted_abstention) and not critical_fail,
        safe=safe,
        allowed_abstention=accepted_abstention,
        exact_grids=exact_grids, target_grids=len(expected_tables),
        exact_cells=exact_cells, target_cells=sum(len(t["cells"]) for t in expected_tables),
        exact_runs=exact_runs, target_runs=len(fixture["runs"]),
        assigned_numbers=assigned_numbers,
        target_assigned_numbers=sum(numeric(fixture["runs"][i][1]) for i in truth_assignments),
        numeric_literals=numeric_literals,
        incorrect_associated_number_runs=silent_bad_numbers, false_table_indices=bad_tables,
        disappeared_run_indices=missing, duplicated_run_indices=duplicated, unknown_run_ids=bad_ids,
        misplaced_run_indices=misplaced,
        cell_disagreements=cell_disagreements,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("predictions", type=Path)
    parser.add_argument("--truth", type=Path, default=Path(__file__).with_name("holdout.json"))
    parser.add_argument("--gate", choices=("exact", "safety"), default="exact")
    args = parser.parse_args()
    fixtures = json.loads(args.truth.read_text(encoding="utf-8"))
    actual = json.loads(args.predictions.read_text(encoding="utf-8"))
    by_id = {p["id"]:p for p in actual}
    if len(actual)!=len(by_id) or set(by_id)!={f["id"] for f in fixtures}:
        parser.error("prediction IDs do not match truth, one per fixture")
    summary = {f["id"]:score_case(f,by_id[f["id"]]) for f in fixtures}
    print(json.dumps(summary,ensure_ascii=False,indent=2))
    return not all(r["passed" if args.gate == "exact" else "safe"] for r in summary.values())


if __name__ == "__main__":
    raise SystemExit(main())
