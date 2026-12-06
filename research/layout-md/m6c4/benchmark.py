#!/usr/bin/env python3
"""Score only locally generated public fixtures through the Windows diagnostic."""
import argparse
from collections import Counter
import html
import hashlib
import itertools
import json
import math
import os
from pathlib import Path
import re
import subprocess
import statistics
from tempfile import TemporaryDirectory
import unicodedata

from fixtures import generate


PAGE = re.compile(r"^## Page (\d+)(?:\s*[:—-].*)?$")
TABLE = re.compile(r"^### Tableau \d+ \((\d+) [×x] (\d+)\)$")
CONTROL = re.compile(r"⟦U\+([0-9A-Fa-f]{4,6})⟧")
NUMBER = re.compile(r"(?<![\w/])[-−+]?(?:[0-9]{1,3}(?:[\u00a0\u202f ][0-9]{3})+|[0-9]+)(?:[,.][0-9]+)?(?![\w/])")
MAX_OUTPUT = 2 * 1024 * 1024
KINDS = {"native", "scanned", "mixed", "unknown", "indeterminate", "raster", "page_unknown", "verified_native", "ocr", "raster_only", "hybrid"}
STATUSES = {
    "ok", "unsupported", "safe_fallback", "literal_fallback", "fallback", "literal", "no_grid",
    "low_confidence", "not_ruled", "not_candidate", "structured", "reconstructed",
    "unverified", "verified", "not_processed", "ready", "admitted", "refused",
    "error", "failed", "timeout", "budget", "no_text", "partial", "none",
    "not_available", "unavailable", "unknown", "windows_required", "worker_unavailable",
    "source", "response", "text_budget", "report_schema_mismatch",
}
DIAGNOSTIC_ERRORS = {
    "internal_failure", "windows_ocr_preview_required", "invalid_path", "invalid_arguments",
    "new_markdown_path_required", "non_local_output", "output_in_git_tree", "output_exists",
    "output_incomplete", "markdown_disabled_in_ci", "non_local_input", "non_local_assets",
    "diagnostic_unavailable", "invalid_projection", "output_too_large",
}
REFUSALS = {
    "input_too_large", "too_many_pages", "structure_limit", "decoded_resource_limit",
    "work_limit", "text_limit", "unreliable_mapping", "invalid_pdf", "encrypted",
    "image_content", "unsupported_profile", "no_native_text", "incomplete_extraction",
}
COUNT_FIELDS = (
    "skipped_fragments", "fragments", "tables", "literal_fragments", "cells", "unknown_cells",
)


def norm(text):
    return " ".join(unicodedata.normalize("NFC", text).split())


def numbers(text):
    return Counter("".join(m[0].split()).replace("−", "-") for m in NUMBER.finditer(text))


def toks(text):
    return Counter(norm(text).split())


def markdown_body(rest):
    return html.unescape(CONTROL.sub(lambda m: chr(int(m[1], 16)), rest))


def parse_markdown(text):
    pages, active, grid = {}, None, None
    for line in text.splitlines():
        p = PAGE.fullmatch(line)
        if p:
            ix = int(p[1])-1
            if ix < 0 or ix in pages:
                raise ValueError("invalid or duplicate page heading")
            active = pages[ix] = dict(tables=[], literal=[])
            grid = None
            continue
        if active is None:
            continue
        t = TABLE.fullmatch(line)
        if t:
            grid = dict(rows=int(t[1]), columns=int(t[2]), cells={})
            active["tables"].append(grid)
            continue
        if line.startswith("### "):
            grid = None
            continue
        if grid is not None and line.startswith("| ") and line.endswith(" |"):
            fields = line[2:-2].split(" | ")
            if len(fields) != 6 or not all(v.isdecimal() for v in fields[:4]):
                continue
            r,c,rs,cs = map(int, fields[:4])
            anchor = (r-1,c-1,rs,cs)
            if min(r,c,rs,cs) < 1 or anchor in grid["cells"]:
                raise ValueError("invalid or duplicate cell")
            grid["cells"][anchor] = (fields[4].lower(), tuple(markdown_body(s) for s in fields[5].split(" · ") if s))
        elif grid is None and line.startswith("- "):
            active["literal"].append(markdown_body(line[2:]))
    return pages


def exact_score_page(truth, predicted):
    expected = []
    for t in truth["tables"]:
        expected.append(dict(rows=max(c["row"]+c["rowspan"] for c in t["cells"]),
                             columns=max(c["col"]+c["colspan"] for c in t["cells"]),
                             cells={(c["row"],c["col"],c["rowspan"],c["colspan"]): c["text"] for c in t["cells"]}))
    actual = predicted["tables"]

    def content_signature(t, is_truth):
        sequence = (s for s in t["cells"].values()) if is_truth else (
            " ".join(s[1]) for s in t["cells"].values())
        return sum((toks(s) for s in sequence), Counter())

    def pair_score(a, b):
        return sum((content_signature(a, True) & content_signature(b, False)).values())

    # Up to two expected tables in these fixtures. Use at most a quadratic
    # search in candidate count and one-to-one assignment by text overlap.
    scores = [[pair_score(w,p) for p in actual] for w in expected]
    choices = [[None]+[j for j,s in enumerate(row) if s] for row in scores]
    permutations = [pair for pair in itertools.product(*choices)
                    if len({j for j in pair if j is not None}) == sum(j is not None for j in pair)]
    matched = max(permutations,key=lambda pair:sum(scores[i][j] for i,j in enumerate(pair) if j is not None))
    actual_to_expected = {j:i for i,j in enumerate(matched) if j is not None}
    grid_exact = cells_exact = values_exact = values_bad = words_in_cells = 0
    fragments_target = fragments_retained = fragments_in_cells = 0
    value_target = word_target = 0
    all_expected_words, all_observed_words = Counter(), Counter()
    all_fragments = Counter(norm(line) for line in predicted["literal"] if norm(line))
    all_truth_fragments = Counter()
    empty_labels = {"vide", "empty", "vide confirmé"}
    for i, t in enumerate(expected):
        for text in t["cells"].values():
            all_expected_words.update(toks(text))
            all_truth_fragments.update(norm(line) for line in text.splitlines() if norm(line))
            value_target += sum(numbers(text).values())
        j = matched[i]
        if j is None:
            continue
        p = actual[j]
        grid_exact += int(p["rows"]==t["rows"] and p["columns"]==t["columns"]
                          and p["cells"].keys()==t["cells"].keys())
        for anchor, text in t["cells"].items():
            if anchor not in p["cells"]:
                continue
            state, pieces = p["cells"][anchor]
            got = " ".join(pieces)
            expected_state = state == "texte" if text else state in empty_labels
            cells_exact += int(norm(text)==norm(got) and expected_state)
            words_in_cells += sum((toks(text) & toks(got)).values())
            target_pieces = Counter(norm(line) for line in text.splitlines() if norm(line))
            observed_pieces = Counter(norm(line) for line in pieces if norm(line))
            fragments_in_cells += sum((target_pieces & observed_pieces).values())
    for j,p in enumerate(actual):
        i = actual_to_expected.get(j)
        for anchor, (_, pieces) in p["cells"].items():
            got = " ".join(pieces)
            all_observed_words.update(toks(got))
            all_fragments.update(norm(p) for p in pieces if norm(p))
            target = expected[i]["cells"].get(anchor,"") if i is not None else ""
            observed_numbers = numbers(got)
            values_exact += sum((observed_numbers & numbers(target)).values())
            # Unverified sources and genuine OCR errors must not be interpreted
            # as known misplacement. This is every wrong/additional numeric
            # token *printed in a structured cell*, whether transcription or
            # placement was wrong.
            values_bad += sum((observed_numbers - numbers(target)).values())
    for line in predicted["literal"]:
        all_observed_words.update(toks(line))
    fragments_retained = sum((all_truth_fragments & all_fragments).values())
    fragments_target = sum(all_truth_fragments.values())
    word_target = sum(all_expected_words.values())
    # Check known raster-only anchors without forcing equality in OCR punctuation.
    target_anchors = [norm(s) for s in truth.get("literal_anchors", [])]
    literal_text = norm(" ".join(predicted["literal"]))
    return dict(
        expected_tables=len(expected), predicted_tables=len(actual), grids_exact=grid_exact,
        false_tables=len(actual)-len(actual_to_expected),
        expected_cells=sum(len(t["cells"]) for t in expected), cells_text_exact=cells_exact,
        expected_numeric_tokens=value_target, numeric_tokens_in_right_cell=values_exact,
        wrong_or_extra_numeric_tokens_in_cells=values_bad,
        expected_table_words=word_target, table_words_retained=sum((all_expected_words & all_observed_words).values()),
        table_words_in_right_cell=words_in_cells, expected_fragments=fragments_target,
        exact_fragments_retained=fragments_retained, exact_fragments_in_right_cell=fragments_in_cells,
        expected_literal_anchors=len(target_anchors),
        literal_anchors_retained=sum(a in literal_text for a in target_anchors),
    )


def sanitized_report(raw, expected_indices):
    def label(value, allowed):
        return value if isinstance(value,str) and value in allowed else "other"
    report = {"status": label(raw.get("status"),STATUSES), "pages": {}}
    if raw.get("version")!=1:
        return {"status":"report_schema_mismatch", "pages":{}}
    if report["status"]!="ok":
        report["reason"] = label(raw.get("reason"), DIAGNOSTIC_ERRORS)
        return report
    for field in ("elapsed_us", "peak_working_set_bytes", "cpu_user_us", "cpu_kernel_us"):
        value = raw.get(field)
        if type(value) is int and 0 <= value <= (1 << 64) - 1:
            report[field] = value
    for row in raw.get("pages", []):
        i = row.get("index")
        if type(i) is not int or i not in expected_indices or i in report["pages"]:
            raise ValueError("invalid page index in aggregate report")
        output = {"kind":label(row.get("kind"),KINDS), "status":label(row.get("status"),STATUSES)}
        if type(row.get("text_unverified")) is bool:
            output["text_unverified"] = row["text_unverified"]
        for field in COUNT_FIELDS:
            n = row.get(field)
            if type(n) is int and 0<=n<=MAX_OUTPUT:
                output[field] = n
        report["pages"][i] = output
    return report


def verified_path(work, doc):
    path = (work / doc["file"]).resolve(strict=True)
    if not path.is_relative_to(work.resolve()) or hashlib.sha256(path.read_bytes()).hexdigest() != doc["sha256"]:
        raise ValueError("the generated fixture failed the integrity check")
    return path


def diagnose(cli, assets, work, doc, timeout, aggregates_only):
    aggregate_out = work / "aggregate.json"
    md = work / "synthetic-only.md"
    md.unlink(missing_ok=True)
    file = verified_path(work, doc)
    command = [str(cli), "--pdf", str(file), "--assets", str(assets)]
    if not aggregates_only:
        command += ["--markdown",str(md)]
    with aggregate_out.open("wb") as out:
        try:
            proc = subprocess.run(command,stdout=out,stderr=subprocess.DEVNULL,
                                  timeout=timeout,check=False)
        except subprocess.TimeoutExpired:
            return dict(status="timeout", pages={}), {}
    try:
        if aggregate_out.stat().st_size>MAX_OUTPUT:
            raise ValueError("oversized aggregate")
        report = sanitized_report(json.loads(aggregate_out.read_text(encoding="utf-8")),
                                  {p["page"] for p in doc["pages"]})
    except (ValueError,TypeError,AttributeError,OSError):
        return dict(status="invalid_aggregate", pages={}), {}
    if proc.returncode!=0 and report["status"]=="ok":
        return dict(status="nonzero_exit", pages={}), {}
    if aggregates_only or report["status"]!="ok" or not md.is_file() or md.stat().st_size>MAX_OUTPUT:
        return report, {}
    try:
        return report, parse_markdown(md.read_text(encoding="utf-8"))
    except (ValueError,OSError):
        return {**report,"markdown_status":"invalid"}, {}


SCORE_FIELDS = (
    "expected_tables", "emitted_tables", "matched_tables", "exact_grids", "missing_tables",
    "unmatched_emitted_tables", "expected_fragments", "preserved_exact_fragments",
    "expected_cells", "exact_cells", "expected_numeric_tokens",
    "correctly_associated_numeric_tokens", "incorrect_or_extra_numeric_tokens_in_cells",
)


def score_confined(cli, assets, work, doc, timeout):
    # The original rotated fixture carries both frames; keep the PDF and
    # annotations fixed, and compare the logical prototype to authored axes.
    pages = [{**p, "tables": p.get("upright_tables", p["tables"])} for p in doc["pages"]]
    truth = {"sha256": doc["sha256"], "pages": pages}
    command = [str(cli), str(verified_path(work, doc)), str(assets)]
    try:
        tool = subprocess.run(command, input=json.dumps(truth).encode("utf-8"),
                              stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, check=False,
                              timeout=timeout)
        if tool.returncode != 0 or len(tool.stdout) > MAX_OUTPUT:
            return {}
        response = json.loads(tool.stdout)
        rows = response.get("pages", [])
        if response.get("status") != "ok" or len(rows) != len(doc["pages"]):
            raise ValueError("invalid score response")
        results = {}
        for page, row in zip(doc["pages"], rows):
            if (set(row) != set(SCORE_FIELDS)
                or any(type(v) is not int or not 0 <= v <= MAX_OUTPUT for v in row.values())
                or row["expected_tables"] != len(page["tables"])
                or row["expected_tables"] != row["matched_tables"] + row["missing_tables"]
                or row["emitted_tables"] != row["matched_tables"] + row["unmatched_emitted_tables"]
                or row["exact_grids"] > row["matched_tables"]
                or row["preserved_exact_fragments"] > row["expected_fragments"]
                or row["exact_cells"] > row["expected_cells"]
                or row["correctly_associated_numeric_tokens"] > row["expected_numeric_tokens"]):
                raise ValueError("invalid score counts")
            results[page["page"]] = row
        return results
    except (ValueError, TypeError, AttributeError, OSError, subprocess.TimeoutExpired):
        return {}


def run(cli, assets, timeout, aggregates_only, score_cli=None):
    results = []
    with TemporaryDirectory(prefix="pseudocraft-m6c4-synthetic-") as directory:
        work = Path(directory)
        for doc in generate(work):
            report, predicted = diagnose(cli, assets, work, doc, timeout, aggregates_only)
            scores = score_confined(score_cli, assets, work, doc, timeout) if score_cli and report["status"]=="ok" else {}
            details = []
            for truth in doc["pages"]:
                index = truth["page"]
                details.append(dict(index=index, expected_kind=truth["kind"], observed=report["pages"].get(index),
                                    expected_tables=len(truth["tables"]),
                                    geometry_expected=truth.get("geometry_expected"),
                                    evaluated=scores.get(index) if score_cli else (
                                        exact_score_page(truth,predicted[index]) if index in predicted else None)))
            results.append(dict(id=doc["id"],cohort=doc["cohort"],pages=details,
                                **{k:v for k,v in report.items() if k!="pages"}))
    return results


def summarize(results):
    cohorts = {}
    for cohort in sorted({doc["cohort"] for doc in results}):
        docs = [doc for doc in results if doc["cohort"]==cohort]
        summary = {"documents":len(docs), "successful_diagnostic_documents":sum(d["status"]=="ok" for d in docs),
                   "pages":{}, "exact_by_kind":{}}
        elapsed = sorted(d["elapsed_us"] for d in docs if "elapsed_us" in d)
        if elapsed:
            summary["diagnostic_document_elapsed_us"] = {
                "n":len(elapsed),"p50":statistics.median(elapsed),
                "p95_nearest_rank":elapsed[math.ceil(0.95 * len(elapsed))-1],
            }
        for field in ("peak_working_set_bytes", "cpu_user_us", "cpu_kernel_us"):
            values = [d[field] for d in docs if field in d]
            if values:
                summary["cli_host_" + field] = {
                    "n": len(values), "p50": statistics.median(values), "max": max(values),
                }
        for kind in sorted({page["expected_kind"] for d in docs for page in d["pages"]}):
            pages = [page for d in docs for page in d["pages"] if page["expected_kind"]==kind]
            summary["pages"][kind] = dict(
                target=len(pages), diagnostics=sum(p["observed"] is not None for p in pages),
                scored_pages=sum(p["evaluated"] is not None for p in pages),
                expected_tables=sum(p["expected_tables"] for p in pages),
                expected_tables_not_scored=sum(p["expected_tables"] for p in pages if p["evaluated"] is None),
                observed_kind=dict(Counter(p["observed"]["kind"] if p["observed"] else "not_reported" for p in pages)),
                observed_status=dict(Counter(p["observed"]["status"] if p["observed"] else "not_reported" for p in pages)),
                reported_counts={
                    field:sum(p["observed"][field] for p in pages if p["observed"] and field in p["observed"])
                    for field in COUNT_FIELDS if any(p["observed"] and field in p["observed"] for p in pages)
                },
            )
            m = Counter()
            for page in pages:
                if page["evaluated"] is not None:
                    m.update(page["evaluated"])
            # No value is inferred for pages inaccessible to Markdown; keep
            # evaluated denominators visibly separate from cohort size.
            summary["exact_by_kind"][kind]=dict(m) if m else None
        cohorts[cohort]=summary
    return cohorts


def baseline(cli, timeout):
    results = []
    with TemporaryDirectory(prefix="pseudocraft-m6c4-synthetic-") as directory:
        work = Path(directory)
        fixtures = generate(work)
        for doc in fixtures:
            entry = dict(id=doc["id"],cohort=doc["cohort"],expected_pages=len(doc["pages"]),
                         expected_page_kinds=dict(Counter(p["kind"] for p in doc["pages"])))
            results.append(entry)
            try:
                tool = subprocess.run(
                    [str(cli), "--native", str(verified_path(work, doc))],
                    stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, check=False, timeout=timeout,
                )
                if tool.returncode!=0 or len(tool.stdout)>MAX_OUTPUT:
                    raise ValueError("invalid native qualification result")
                row = json.loads(tool.stdout)
                if type(row.get("admitted")) is not bool:
                    raise ValueError("invalid native admission field")
                entry["admitted"] = row["admitted"]
                if row["admitted"]:
                    for field in ("pages","tables","native_extraction_us","geometry_and_grid_us"):
                        n = row.get(field)
                        if type(n) is int and n>=0:
                            entry[field] = n
                    if type(row.get("projection_matches")) is bool:
                        entry["projection_matches"] = row["projection_matches"]
                else:
                    reason = row.get("refusal")
                    if isinstance(reason,dict):
                        reason = reason.get("reason")
                    entry["refusal"] = reason if isinstance(reason,str) and reason in REFUSALS else "other"
            except (ValueError,TypeError,AttributeError,OSError,subprocess.TimeoutExpired):
                entry["status"] = "measurement_failed"
    grouped = {}
    for cohort in sorted({doc["cohort"] for doc in results}):
        rows = [d for d in results if d["cohort"]==cohort]
        kinds = Counter()
        for row in rows:
            kinds.update(row["expected_page_kinds"])
        grouped[cohort] = dict(documents=len(rows), expected_page_kinds=kinds,
                               admitted_documents=sum(r.get("admitted") is True for r in rows),
                               native_pages_admitted=sum(r.get("pages",0) for r in rows if r.get("admitted") is True),
                               refusals=Counter(r["refusal"] for r in rows if "refusal" in r),
                               measurement_failures=sum("status" in r for r in rows))
    return dict(schema=1, mode="strict_pdfcraft_baseline", cohorts=grouped, documents=results)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--cli",type=Path)
    mode.add_argument("--baseline-cli",type=Path)
    parser.add_argument("--assets",type=Path)
    parser.add_argument("--score-cli",type=Path,help="score synthetic truth inside Rust and emit counts only")
    parser.add_argument("--aggregates-only",action="store_true",help="omit Markdown entirely, required in CI")
    parser.add_argument("--timeout",type=float,default=90)
    args = parser.parse_args()
    if args.timeout<=0:
        parser.error("Provide a positive timeout.")
    if not args.aggregates_only and args.cli is not None and "CI" in os.environ:
        parser.error("In CI, pass --aggregates-only (Markdown must not be generated).")
    if args.score_cli is not None and (not args.score_cli.is_file() or args.cli is None or not args.aggregates_only):
        parser.error("--score-cli requires a score binary, --cli and --aggregates-only.")
    if args.baseline_cli is not None:
        if not args.baseline_cli.is_file():
            parser.error("Provide the native_table_qualification binary.")
        summary = baseline(args.baseline_cli.resolve(),args.timeout)
    else:
        if not args.cli.is_file() or args.assets is None or not args.assets.is_dir():
            parser.error("Provide a diagnostic CLI and an assets directory.")
        results = run(args.cli.resolve(),args.assets.resolve(),args.timeout,args.aggregates_only,
                      args.score_cli.resolve() if args.score_cli else None)
        summary = {"schema":1,"mode":"confined_windows_diagnostic","aggregates_only":args.aggregates_only, "in_memory_score":args.score_cli is not None,
                   "cohorts":summarize(results),"documents":results}
    print(json.dumps(summary,ensure_ascii=False,indent=2))
    if args.score_cli:
        all_pages = [page for doc in results for page in doc["pages"]]
        if not all_pages or any(p["evaluated"] is None for p in all_pages):
            parser.exit(1, "Some synthetic pages were not scored.\n")
        if any(p["evaluated"]["incorrect_or_extra_numeric_tokens_in_cells"] for p in all_pages):
            parser.exit(1, "At least one emitted cell has an incorrect numeric value.\n")
        if any(p["evaluated"]["unmatched_emitted_tables"] for p in all_pages):
            parser.exit(1, "At least one emitted table has no matching reference.\n")
        for p in all_pages:
            given = p["evaluated"]
            expected = p["geometry_expected"]
            if ((expected == "exact" and (
                    given["exact_grids"] != p["expected_tables"]
                    or given["preserved_exact_fragments"] != given["expected_fragments"]
                    or given["correctly_associated_numeric_tokens"] != given["expected_numeric_tokens"]
                )) or (expected == "abstain" and given["emitted_tables"] != 0)):
                parser.exit(1, "Independent geometry qualification failed.\n")


if __name__=="__main__":
    main()
