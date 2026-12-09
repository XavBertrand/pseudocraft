#!/usr/bin/env python3
"""Compare automatic vs exact-span oracle, using a local independent reference."""
from collections import Counter
from itertools import combinations
from pathlib import Path
import re
import subprocess
import sys

from analyze import (
    CATEGORIES, MAX_ANNOTATIONS, MAX_REPORT, ORACLE, REVIEW,
    Invalid, Parser, as_span, code, local_path, private_dir, read_json,
    shape, span, valid_span, write_report,
)

FIXTURES = Path(__file__).with_name("oracle_cases.json")


def reference(gold, body):
    rows = gold["mentions"]
    if not isinstance(rows, list) or not (1 <= len(rows) <= MAX_ANNOTATIONS):
        raise Invalid("Référence vide ou trop volumineuse.")
    result = []
    for r in rows:
        a, b = valid_span(r, body)
        cat, owner = r["category"], r.get("owner")
        if cat not in ORACLE or (owner is not None and (type(owner) is not int or not 1 <= owner <= 0xFFFFFFFF)):
            raise Invalid("Catégorie ou groupe de référence invalide.")
        result.append(((a, b, cat), owner))
    result.sort()
    if any(a[0][1] > b[0][0] for a, b in zip(result, result[1:])):
        raise Invalid("Intervalles de référence chevauchants.")
    # Cap quadratic pair work so a pathological local input is bounded.
    if len(result) > 1024:
        raise Invalid("Limiter l’expérience appariée à 1 024 mentions.")
    return result


def view(report, rows):
    retained, pending = {}, {}
    for item in report["retained"] + report["pending"]:
        d = item["detection"]
        key = (*span(d), code(d.get("label"), CATEGORIES))
        if "decision" in item:
            if key in pending:
                raise Invalid("Décision dupliquée dans un rapport.")
            pending[key] = code(item["decision"]["reason"], REVIEW)
        else:
            group = item["identity_group"]
            if key in retained or type(group) is not int or group < 0:
                raise Invalid("Groupe de diagnostic invalide.")
            retained[key] = group
    if retained.keys() & pending.keys():
        raise Invalid("Un intervalle ne peut être retenu et en revue simultanément.")
    bounds = retained.keys() | pending.keys()
    mentions = {}
    for key, _ in rows:
        start, end, cat = key
        if key in retained:
            mentions[key] = "automatic_group"
        elif key in pending:
            mentions[key] = pending[key]
        elif any(a == start and b == end and c != cat for a, b, c in bounds):
            mentions[key] = "wrong_category"
        elif any(c == cat and a < end and start < b for a, b, c in bounds):
            mentions[key] = "wrong_boundary"
        else:
            mentions[key] = "missing"
    return mentions, retained


def relation(l, r, retained):
    if l not in retained or r not in retained:
        return "not_comparable"
    return "same" if retained[l] == retained[r] else "different"


def compare(automatic, oracle, gold, *, private_details=None):
    auto_body, body = shape(automatic)[1], shape(oracle)[1]
    if auto_body != body:
        raise Invalid("Les deux rapports ne portent pas sur le même texte.")
    if [r["summary"]["mode"] for r in (automatic, oracle)] != ["automatic", "oracle"]:
        raise Invalid("Un rapport automatique puis un rapport oracle sont requis.")
    rows = reference(gold, body)
    def typed_intervals(report, stage, reason):
        return {
            (*span(e["span"]), e.get("category"))
            for e in report["trace"]["events"]
            if e["stage"] == stage and e["reason"] == reason
        }

    seeds = typed_intervals(oracle, "seed_input", "proposed")
    auto_before = typed_intervals(automatic, "seed_input", "proposed")
    auto_after = typed_intervals(automatic, "seed_output", "accepted")
    seen = {
        "seed_input": sum(key in auto_before for key, _ in rows),
        "seed_output": sum(key in auto_after for key, _ in rows),
    }
    complete = {
        stage: not any(automatic["trace"]["counts"].get(stage, {}).get(k, 0)
                       for k in ("dropped", "outside_focus"))
        for stage in seen
    }
    oracle_seed_coverage = oracle["trace"]["counts"].get("seed_input", {})
    if any(oracle_seed_coverage.get(key, 0) for key in ("dropped", "outside_focus")):
        raise Invalid("Les traces des injections oracle sont incomplètes.")
    if not {key for key, _ in rows}.issubset(seeds):
        raise Invalid("Les mentions de référence ne sont pas toutes injectées dans l’oracle.")
    auto, ga = view(automatic, rows)
    ora, go = view(oracle, rows)
    transitions = Counter(f"{auto[key]}->{ora[key]}" for key, _ in rows)
    known = [(key, owner) for key, owner in rows if owner is not None]
    pair_results = {"same_owner": Counter(), "different_owners": Counter()}
    for (left, owner1), (right, owner2) in combinations(known, 2):
        if left[2] == right[2]:
            group = "same_owner" if owner1 == owner2 else "different_owners"
            pair_results[group][f"{relation(left, right, ga)}->{relation(left, right, go)}"] += 1
    unknown = [key for key, owner in rows if owner is None]
    if private_details is not None:
        private_details.extend({
            "span": as_span(key[:2]), "category": key[2], "reference_owner": owner,
            "automatic_status": auto[key], "automatic_group": ga.get(key),
            "exact_automatic_seed_input_observed": key in auto_before,
            "exact_automatic_seed_output_observed": key in auto_after,
            "oracle_status": ora[key], "oracle_group": go.get(key),
        } for key, owner in rows)
    return {
        "reference_mentions": len(rows),
        "unknown_reference_owners": len(unknown),
        "oracle_seed_mentions": len(seeds),
        "reference_exact_automatic_seeds_observed": seen,
        "automatic_seed_trace_complete": complete,
        "automatic_status": dict(Counter(auto.values())),
        "oracle_status": dict(Counter(ora.values())),
        "mention_transitions": dict(transitions),
        "pair_transitions": {k: dict(v) for k, v in pair_results.items()},
        "unknown_owner_automatically_grouped": {
            "automatic": sum(x in ga for x in unknown),
            "oracle": sum(x in go for x in unknown),
        },
        "all_document_mandatory_decisions": {
            "automatic": len(automatic["pending"]), "oracle": len(oracle["pending"]),
        },
    }


def materialize(marked):
    out = bytearray()
    last, refs = 0, []
    for m in re.finditer(r"\{([1-9][0-9]*|\?):([^{}]+)\}", marked):
        out.extend(marked[last:m.start()].encode())
        a = len(out)
        out.extend(m[2].encode())
        mention = {"start": a, "end": len(out), "category": "person"}
        if m[1] != "?":
            mention["owner"] = int(m[1])
        refs.append(mention)
        last = m.end()
    out.extend(marked[last:].encode())
    gold = {"mentions": refs}
    if b"{" in out or b"}" in out:
        raise Invalid("Marqueur invalide du corpus synthétique.")
    rows = reference(gold, out)
    oracle = [{"span": as_span(key[:2]), "category": key[2]} for key, _ in rows]
    return out, gold, oracle


def call_binary(args):
    p = subprocess.run(args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                       timeout=180, check=False)
    if p.returncode:
        raise Invalid("Le diagnostic a échoué ; vérifier le binaire et les actifs épinglés.")


def replay_case(binary, models, ort, work, marked):
    work.mkdir(mode=0o700)
    auto, ora = work / "automatic", work / "oracle"
    auto.mkdir(mode=0o700)
    ora.mkdir(mode=0o700)
    body, gold, exact = materialize(marked)
    source = work / "source.txt"
    source.write_bytes(body)
    write_report(work, "gold.json", gold)
    write_report(work, "oracle-input.json", exact)
    command = [str(binary), "--txt", str(source), "--private-report",
               "--gold", str(work / "gold.json")]
    call_binary(command + ["--out", str(auto), "--models", str(models), "--ort", str(ort)])
    call_binary(command + ["--out", str(ora), "--oracle", str(work / "oracle-input.json")])
    return read_json(auto / "identity-private.json", MAX_REPORT), read_json(
        ora / "identity-private.json", MAX_REPORT), gold


def run_corpus(args, out):
    fixtures = read_json(FIXTURES, 64 * 1024)
    binary, models, ort = map(local_path, (args.binary, args.models, args.ort))
    cases = {}
    for name, marked in fixtures.items():
        if not re.fullmatch(r"[a-z0-9-]+", name):
            raise Invalid("Identifiant invalide dans le corpus synthétique.")
        cases[name] = compare(*replay_case(binary, models, ort, out / name, marked))
    groups = {"same_owner": Counter(), "different_owners": Counter()}
    mentions = Counter()
    for case in cases.values():
        mentions.update(case["mention_transitions"])
        for name in groups:
            groups[name].update(case["pair_transitions"][name])
    return {"schema_version": 1, "synthetic_cases": cases, "mention_transitions_total": mentions,
            "pair_transitions_total": groups}


def main():
    parser = Parser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True, parser_class=Parser)
    local = sub.add_parser("compare")
    for flag in ("automatic", "oracle", "gold", "out"):
        local.add_argument("--" + flag, required=True)
    local.add_argument("--private-details", action="store_true",
                       help="also save local offsets, reference owners and group ordinals")
    corpus = sub.add_parser("synthetic")
    for flag in ("binary", "models", "ort", "out"):
        corpus.add_argument("--" + flag, required=True)
    args = parser.parse_args()
    out = private_dir(args.out)
    if any(out.iterdir()):
        raise Invalid("Utiliser un dossier de sortie vide.")
    details = None
    if args.action == "compare":
        details = [] if args.private_details else None
        result = {"schema_version": 1, "local_comparison": compare(
            read_json(args.automatic, MAX_REPORT), read_json(args.oracle, MAX_REPORT),
            read_json(args.gold, 8 * 1024 * 1024), private_details=details)}
    else:
        result = run_corpus(args, out)
    write_report(out, "oracle-comparison-aggregate.json", result)
    if details is not None:
        write_report(out, "oracle-comparison-private.json", details)
    print("Comparaison terminée. Seul l’agrégat est destiné au partage.")


if __name__ == "__main__":
    try:
        main()
    except Invalid as error:
        sys.exit(f"Comparaison arrêtée : {error}")
    except (OSError, ValueError, TypeError, KeyError, AttributeError, RecursionError, subprocess.SubprocessError):
        sys.exit("Comparaison arrêtée : fichier, données ou exécution indisponibles.")
