#!/usr/bin/env python3
"""Aggregate existing public OCR and confined geometry evidence without mixing the protocols."""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import sys

OCR_KEYS = (
    "characterEdits", "referenceCharacters", "wordEdits", "referenceWords",
    "tableCellsExact", "tableCellsExpected",
)
GEO_KEYS = (
    "expected_tables", "emitted_tables", "matched_tables", "exact_grids", "missing_tables",
    "unmatched_emitted_tables", "expected_fragments", "preserved_exact_fragments",
    "expected_cells", "exact_cells", "expected_numeric_tokens",
    "correctly_associated_numeric_tokens", "incorrect_or_extra_numeric_tokens_in_cells",
)
COHORTS = {"M6A", "M6A-stress", "M6C.4", "M6C.4-orientation", "M6C.4-filled-rectangles"}
KINDS = {"native", "scanned", "mixed"}


def counts(value, keys):
    out = {}
    for key in keys:
        v = value.get(key)
        if type(v) is not int or v < 0:
            raise ValueError(f"missing or invalid count: {key}")
        out[key] = v
    return out


def ocr(data):
    totals = defaultdict(Counter)
    if not data:
        raise ValueError("empty OCR evidence")
    seen = set()
    for doc in data:
        dpi = doc["dpi"]
        pair = (dpi, doc["synthetic_id"])
        if type(dpi) is not int or dpi not in {150, 200} or pair in seen:
            raise ValueError("duplicate document or unsupported OCR variant")
        seen.add(pair)
        totals[dpi].update(counts(doc["metrics"], OCR_KEYS))
        totals[dpi]["documents"] += 1
    return {str(dpi): dict(c) for dpi, c in sorted(totals.items())}


def geometry(data):
    if (data.get("schema") != 1 or data.get("mode") != "confined_windows_diagnostic"
            or data.get("aggregates_only") is not True or data.get("in_memory_score") is not True
            or not data.get("documents")):
        raise ValueError("expected public aggregate confined Windows score")
    totals = Counter()
    cohorts = defaultdict(Counter)
    kinds = defaultdict(Counter)
    seen = set()
    for doc in data["documents"]:
        cohort = doc["cohort"]
        if cohort not in COHORTS or doc["id"] in seen:
            raise ValueError("unsupported cohort or duplicate document")
        seen.add(doc["id"])
        totals["documents"] += 1
        cohorts[cohort]["documents"] += 1
        if not doc["pages"]:
            totals["documents_without_page_results"] += 1
            cohorts[cohort]["documents_without_page_results"] += 1
        for page in doc["pages"]:
            kind = page["expected_kind"]
            if kind not in KINDS:
                raise ValueError("unexpected page type")
            expected = page["expected_tables"]
            if type(expected) is not int or expected < 0:
                raise ValueError("invalid expected grid count")
            score = page["evaluated"]
            row = Counter(pages=1)
            if score is None:
                row["unscored_pages"] += 1
                row["unscored_pages_with_tables"] += int(expected > 0)
            else:
                g = counts(score, GEO_KEYS)
                if expected != g["expected_tables"]:
                    raise ValueError("inconsistent table denominators")
                row.update(g)
                row["scored_pages"] += 1
                row["scored_pages_with_tables"] += int(expected > 0)
                row["abstentions_on_scored_pages_with_tables"] += int(
                    expected > 0 and g["emitted_tables"] == 0
                )
            totals.update(row)
            cohorts[cohort].update(row)
            kinds[kind].update(row)
    return dict(total=dict(totals), by_cohort=cohorts, by_page_kind=kinds)


def render(result):
    lines = ["# M7 · Preuves PDF", "", "**Pas une mesure de pseudonymisation PDF de bout en bout.**", ""]
    if "historical_linux_ocr" in result:
        lines += ["## Référence historique OCR Linux, rendu raster", "",
                  "| DPI | Documents | CER (erreurs/car.) | WER (erreurs/mots) | Cellules exactes |",
                  "| --- | ---: | ---: | ---: | ---: |"]
        for dpi, r in result["historical_linux_ocr"].items():
            lines.append(f"| {dpi} | {r['documents']} | {r['characterEdits']}/{r['referenceCharacters']} "
                         f"| {r['wordEdits']}/{r['referenceWords']} | {r['tableCellsExact']}/{r['tableCellsExpected']} |")
        lines.append("")
    if "confined_windows_geometry" in result:
        g = result["confined_windows_geometry"]["total"]
        lines += ["## Diagnostic de géométrie Windows avec PDFium confiné", "",
                  f"- {g['documents']} documents, {g.get('scored_pages', 0)}/{g.get('pages', 0)} pages notées.",
                  f"- Fragments conservés exactement : {g.get('preserved_exact_fragments', 0)}/{g.get('expected_fragments', 0)}.",
                  f"- Valeurs numériques bien associées : {g.get('correctly_associated_numeric_tokens', 0)}/{g.get('expected_numeric_tokens', 0)}.",
                  f"- Valeurs numériques mal associées ou surnuméraires : {g.get('incorrect_or_extra_numeric_tokens_in_cells', 0)}.",
                  f"- Grilles émises sans correspondance : {g.get('unmatched_emitted_tables', 0)}.",
                  f"- Abstentions (aucune grille émise) sur pages notées contenant des tableaux : {g.get('abstentions_on_scored_pages_with_tables', 0)}/{g.get('scored_pages_with_tables', 0)}.",
                  "- Les pages non notées n’entrent pas au dénominateur de cette abstention."]
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--historical-ocr", type=Path)
    parser.add_argument("--confined-geometry", type=Path)
    parser.add_argument("--json", type=Path, required=True)
    parser.add_argument("--markdown", type=Path, required=True)
    args = parser.parse_args()
    result = {"version": 1}
    try:
        if args.historical_ocr:
            result["historical_linux_ocr"] = ocr(json.loads(args.historical_ocr.read_text(encoding="utf-8-sig")))
        if args.confined_geometry:
            result["confined_windows_geometry"] = geometry(json.loads(args.confined_geometry.read_text(encoding="utf-8-sig")))
        if len(result) == 1:
            raise ValueError("no measurements provided")
        with args.json.open("x", encoding="utf-8") as out:
            json.dump(result, out, indent=2)
        with args.markdown.open("x", encoding="utf-8") as out:
            out.write(render(result))
    except (ValueError, KeyError, TypeError, OSError):
        # Never echo source files, document identifiers, or paths on error.
        print("M7 PDF: invalid evidence or unavailable output path", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
