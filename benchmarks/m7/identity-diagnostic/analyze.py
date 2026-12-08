#!/usr/bin/env python3
"""Offline reader for M7.3 private trace v1. Python standard library only."""
import argparse
from bisect import bisect_right
from collections import Counter, defaultdict
import csv
from getpass import GetPassWarning, getpass
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import stat
import sys
import unicodedata
import warnings

MAX_REPORT = 128 * 1024 * 1024
MAX_ANNOTATIONS = 4096
FOCUS_SIZE = 128
TABLE_HEADER = ("Repère", "Ligne", "Occurrence", "Contexte", "Identité")
TABLE_LIMIT = 4 * 1024 * 1024
CATEGORIES = frozenset("""
person organization location address email phone_number date iban nir siren siret username
case_id credit_card bank_account license_plate passport url employee_id student_id
driving_licence identity_card
""".split())
IDENTITY = {"person", "organization", "location"}
ORACLE = {"person", "organization"}
REVIEW = {"identifier", "ambiguous_identity", "identity_conflict"}
STAGES = frozenset("""
chunk model_window model_score model_admission rules rule_filtering identifier_review
seed_input seed_resolve seed_containment seed_output identity_claim propagation consolidation
recovery final_entity final_review
""".split())
REASONS = frozenset("""
proposed accepted review_required refined duplicate_window window_opened window_scored
window_split_for_token_budget window_failed above_threshold below_or_equal_threshold
invalid_byte_span invalid_model_label protected_range reserved_range pending_review_overlap
separate_phone_field not_alphanumeric coordinated_names not_a_name model_validation_reject
boundary missing_corroboration crossing_span overlapping_winner no_single_contained_model_fragment
replaced_contained_model_fragment scoped_given_name historical_conflict owner_linked standalone
alias_boundary overlapping_seed shared_given_name unqualified_reviewed_alias repeat_context
no_compatible_evidence repeated_exact repeated_uncertain no_strong_owner multiple_owners
contradictory_person_title conflicting_category incomplete_legal_form exact_duplicate_of_seed
covered_model_fragment covered_review recovery_formatting recovery_window_too_large
recovery_model_unavailable recovery_model_confirmed recovery_model_unconfirmed
""".split())
STATS = ("observed", "retained", "dropped", "outside_focus")
# Signals observed at the exact same span. A signal is not an exclusive cause.
REVIEW_SIGNALS = {
    "identity_claim": {"historical_conflict", "standalone"},
    "propagation": {
        "shared_given_name", "unqualified_reviewed_alias", "repeated_uncertain",
        "multiple_owners", "contradictory_person_title", "conflicting_category",
        "no_strong_owner", "no_compatible_evidence",
    },
    "recovery": {
        "recovery_formatting", "recovery_window_too_large", "recovery_model_unavailable",
        "recovery_model_confirmed", "recovery_model_unconfirmed",
    },
}
ANALYZED = (
    "seed_input", "seed_resolve", "seed_containment", "seed_output", "consolidation",
    "identifier_review", "identity_claim", "propagation", "recovery",
)
SOURCES = {"rule", "model", "manual", "propagation"}


class Invalid(Exception):
    """Only raise errors with fixed, non-private text."""


def code(value, allowed):
    return value if isinstance(value, str) and value in allowed else "unrecognized"


def counter_value(value):
    if type(value) is not int or value < 0:
        raise Invalid("Compteur absent ou invalide.")
    return value


def local_path(path):
    path = Path(path)
    if os.name != "nt":
        return path.resolve(strict=True)
    from ctypes import windll

    def check_drive(p):
        if not re.fullmatch(r"[a-zA-Z]:", p.drive) or (
            windll.kernel32.GetDriveTypeW(str(p.anchor)) not in (2, 3, 6)
        ):
            raise Invalid("Un volume Windows local est requis.")

    absolute = path.absolute()
    check_drive(absolute)
    resolved = absolute.resolve(strict=True)
    check_drive(resolved)
    return resolved


def private_dir(path):
    p = local_path(path)
    if not p.is_dir() or any(
        (parent / ".git").is_file() or (parent / ".git" / "HEAD").is_file()
        or ((parent / "HEAD").is_file() and (parent / "objects").is_dir())
        for parent in (p, *p.parents)
    ):
        raise Invalid("Utiliser un dossier privé existant hors de tout dépôt Git.")
    if os.name == "posix" and p.stat().st_mode & 0o077:
        raise Invalid("Le dossier de sortie doit être privé (chmod 700).")
    return p


def small_read(path, limit):
    p = local_path(path)
    if not stat.S_ISREG(p.stat().st_mode):
        raise Invalid("Un fichier régulier est requis.")
    with p.open("rb") as f:
        data = f.read(limit + 1)
    if len(data) > limit:
        raise Invalid("Le fichier dépasse la limite de lecture.")
    return data


def read_json(path, limit):
    def unique(pairs):
        record = dict(pairs)
        if len(record) != len(pairs):
            raise Invalid("Clés JSON dupliquées.")
        return record

    def invalid_number(_):
        raise Invalid("Nombre JSON non standard.")

    return json.loads(small_read(path, limit).decode("utf-8-sig"),
                      object_pairs_hook=unique, parse_constant=invalid_number)


def write_report(folder, filename, data):
    # Exclusive creation prevents overwriting or following an existing symlink.
    with os.fdopen(os.open(folder / filename, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600),
                   "w", encoding="utf-8", newline="\n") as f:
        if filename.endswith(".md"):
            f.write(data)
        else:
            json.dump(data, f, ensure_ascii=False, indent=2, allow_nan=False)
            f.write("\n")


def span(value):
    return (counter_value(value["start"]), counter_value(value["end"]))


def valid_span(value, body):
    start, end = span(value)
    if not (0 <= start < end <= len(body)):
        raise Invalid("Intervalle hors du texte source.")
    if any(n < len(body) and body[n] & 0xC0 == 0x80 for n in (start, end)):
        raise Invalid("Intervalle coupant un caractère UTF-8.")
    return start, end


def as_span(pair):
    return dict(zip(("start", "end"), pair))


def shape(report):
    if type(report["schema_version"]) is not int or report["schema_version"] != 1:
        raise Invalid("Version inconnue du rapport détaillé.")
    source = report["source"]
    if not isinstance(source, str):
        raise Invalid("Le rapport détaillé doit contenir le texte source.")
    body = source.encode("utf-8")
    if len(body) > 8 * 1024 * 1024:
        raise Invalid("Texte source trop volumineux.")
    trace = report["trace"]
    events = trace["events"]
    pending = report["pending"]
    retained = report["retained"]
    if not all(isinstance(part, list) for part in (events, pending, retained)):
        raise Invalid("Rapport détaillé incomplet.")
    actual = Counter(code(e.get("stage"), STAGES) for e in events)
    coverage = {}
    for stage, counts in trace["counts"].items():
        if stage not in STAGES or not isinstance(counts, dict):
            raise Invalid("Étape inconnue dans le rapport v1.")
        row = {k: counter_value(counts[k]) for k in STATS}
        if (row["retained"] != actual[stage] or
                row["observed"] != row["retained"] + row["outside_focus"] + row["dropped"]):
            raise Invalid("Compteurs de traces incohérents.")
        coverage[stage] = row
    if set(actual) - set(coverage):
        raise Invalid("Compteurs de traces incomplets.")
    counts = report["summary"]["counts"]
    if (counter_value(counts["mandatory_decisions_all_categories"]) != len(pending) or
            counter_value(counts["automatic_substitutions_all_categories"]) != len(retained)):
        raise Invalid("Compte de décisions ou de substitutions incohérent.")
    for item in pending + retained:
        valid_span(item["detection"], body)
    return source, body, events, pending, retained, coverage


def duplicate_hypotheses(body, retained):
    by_form = defaultdict(list)
    for item in retained:
        d = item["detection"]
        kind, group = code(d.get("label"), ORACLE), item.get("identity_group")
        if kind == "unrecognized" or type(group) is not int or group < 0:
            continue
        a, b = span(d)
        raw = body[a:b].decode("utf-8")
        folded = unicodedata.normalize("NFC", raw).casefold()
        tokens = re.findall(r"[^\W_]+", folded)
        if kind == "person" and tokens[:1] and tokens[0] in {"m", "mme", "monsieur", "madame", "mlle", "me"}:
            tokens = tokens[1:]
        if not tokens:
            continue
        # Identical spelling after lightweight normalization, not fuzzy proof.
        by_form[kind, tuple(tokens)].append({
            "span": as_span((a, b)), "proposal_group": group,
        })
    return [
        {"category": kind, "occurrences": members}
        for (kind, _), members in by_form.items()
        if len({m["proposal_group"] for m in members}) > 1
    ]


def analyze(parts):
    _, body, events, pending, retained, coverage = parts
    buckets = defaultdict(Counter)
    accepted = defaultdict(set)
    arbitrations = Counter()
    causes_by_span = defaultdict(list)
    for e in events:
        if e["stage"] in {"seed_resolve", "consolidation"} and e["reason"] == "accepted":
            accepted[e["stage"], span(e["span"])].add(code(e.get("source"), SOURCES))
    for e in events:
        stage = e["stage"]
        reason = code(e.get("reason"), REASONS)
        if stage in ANALYZED:
            buckets[stage][reason] += 1
        if reason == "overlapping_winner" and stage in {"seed_resolve", "consolidation"}:
            winners = (accepted.get((stage, span(e["related_span"])), set())
                       if e.get("related_span") is not None else set())
            winner = next(iter(winners)) if len(winners) == 1 else "not_observed"
            arbitrations[stage, code(e.get("source"), SOURCES), winner] += 1
        if reason in REVIEW_SIGNALS.get(stage, ()):
            causes_by_span[span(e["span"])].append((
                stage, reason, code(e.get("category"), CATEGORIES),
                e.get("category") is None,
            ))
    classifications = defaultdict(Counter)
    signal_counts = defaultdict(Counter)
    owner_options = Counter()
    no_exact_signal = 0
    private_decisions = []
    for item in pending:
        d, decision = item["detection"], item["decision"]
        category = code(d.get("label"), CATEGORIES)
        review = code(decision.get("reason"), REVIEW)
        candidates = decision["candidates"]
        if not isinstance(candidates, list):
            raise Invalid("Liste de candidats de décision invalide.")
        compatible = sum(c.get("compatible") is True for c in candidates)
        classifications[review][category] += 1
        owner_options["zero" if not compatible else "one" if compatible == 1 else "multiple"] += 1
        signals = sorted({(s, r, "untyped" if untyped else "same_category")
                          for s, r, cat, untyped in causes_by_span[span(d)]
                          if cat == category or untyped})
        for stage, reason, matching in signals:
            signal_counts[stage][reason + "." + matching] += 1
        no_exact_signal += not signals
        private_decisions.append({
            "span": as_span(span(d)), "category": category, "review_reason": review,
            "compatible_candidates": compatible, "trace_signals": signals,
        })
    duplicates = duplicate_hypotheses(body, retained)
    stages = {}
    for stage in ANALYZED:
        stages[stage] = {
            "retained_events_by_reason": buckets[stage],
            "coverage": coverage.get(stage),
        }
    aggregate = {
        "schema_version": 1,
        "decisions": {
            "total": len(pending),
            "by_official_reason_and_category": classifications,
            "by_number_of_compatible_candidates": owner_options,
            "with_no_matching_trace_signal": no_exact_signal,
        },
        "observed_traces": {"coverage_by_stage": coverage, "stages": stages},
        "overlap_arbitration_by_source": [
            {"stage": s, "rejected_source": r, "winner_source": w, "events": n}
            for (s, r, w), n in sorted(arbitrations.items())
        ],
        "correlated_signals_not_exclusive_causes": signal_counts,
        "hypotheses_not_errors": {
            "normalized_forms_in_several_proposed_groups": len(duplicates),
            "affected_occurrences": sum(len(x["occurrences"]) for x in duplicates),
        },
    }
    return aggregate, private_decisions, duplicates



def markdown(agg):
    d = agg["decisions"]
    rows = [
        "# M7.3 · Analyse locale agrégée", "",
        f"**{d['total']} décisions obligatoires.** Les motifs officiels ci-dessous sont "
        "exclusifs ; les indices de trace et événements ne le sont pas.", "",
        "| Motif officiel | Catégorie | Décisions |", "| --- | --- | ---: |",
    ]
    for reason, categories in sorted(d["by_official_reason_and_category"].items()):
        for category, count in sorted(categories.items()):
            rows.append(f"| `{reason}` | `{category}` | {count} |")
    if not d["total"]:
        rows.append("| Aucune décision | | 0 |")
    options = d["by_number_of_compatible_candidates"]
    rows += [
        "", "Candidats compatibles dans le plan : "
        f"aucun {options.get('zero', 0)}, un {options.get('one', 0)}, "
        f"plusieurs {options.get('multiple', 0)}.",
        f"Décisions sans indice spécifique de trace au même intervalle : **{d['with_no_matching_trace_signal']}**.",
        "", "## Arbitrage et consolidation", "",
    ]
    for stage, record in agg["observed_traces"]["stages"].items():
        if record["coverage"] is not None:
            rows.append(f"- `{stage}` : " + ", ".join(
                f"`{code}` {number}" for code, number in
                sorted(record["retained_events_by_reason"].items())))
    rows += ["", "## Indices corrélés à une décision, non exclusifs", ""]
    signals = agg["correlated_signals_not_exclusive_causes"]
    if not signals:
        rows.append("Aucun indice spécifique apparié.")
    for stage, reasons in sorted(signals.items()):
        for reason, count in sorted(reasons.items()):
            rows.append(f"- `{stage}.{reason}` : {count} décision(s).")
    candidates = agg["hypotheses_not_errors"]
    rows += ["", "## Hypothèses à examiner, pas des erreurs avérées", "",
             f"{candidates['normalized_forms_in_several_proposed_groups']} forme(s) normalisée(s) "
             "présente(s) dans plusieurs groupes proposés. Des homonymes peuvent expliquer ce résultat.",
             "", "## Couverture des traces", "",
             "| Étape | Observés | Retenus | Plafond | Hors focus |", "| --- | ---: | ---: | ---: | ---: |"]
    for stage, counts in sorted(agg["observed_traces"]["coverage_by_stage"].items()):
        rows.append(f"| `{stage}` | {counts['observed']} | {counts['retained']} | "
                    f"{counts['dropped']} | {counts['outside_focus']} |")
    rows += ["", "Une trace absente ne prouve ni un score faible ni une non-détection. "
             "Les chiffres décrivent le diagnostic, pas un export réellement validé.", ""]
    return "\n".join(rows)

def find_ranges(source, query):
    tokens = query.split()
    if not tokens or len(query) > 512 or not any(c.isalnum() for c in query):
        raise Invalid("Saisir un nom ou une expression de 1 à 512 caractères.")
    pattern = r"(?<!\w)" + r"\s+".join(map(re.escape, tokens)) + r"(?!\w)"
    result, previous, offset = [], 0, 0
    for hit in re.finditer(pattern, source, re.IGNORECASE):
        a, b = hit.span()
        start = offset + len(source[previous:a].encode("utf-8"))
        offset = start + len(source[a:b].encode("utf-8"))
        previous = b
        result.append((start, offset))
        if len(result) > MAX_ANNOTATIONS:
            raise Invalid("Trop d’occurrences ; préciser la recherche.")
    return result


def trail(parts, targets, decisions):
    _, body, events, _, retained, _ = parts
    ends = [pair[1] for pair in targets]
    matches = [[] for _ in targets]
    model = [defaultdict(lambda: {"retained": 0, "max_score": None}) for _ in targets]

    def matching(pair):
        for i in range(bisect_right(ends, pair[0]), len(targets)):
            if targets[i][0] >= pair[1]:
                break
            yield i

    partial = [Counter() for _ in targets]
    for event in events:
        stage = event["stage"]
        if stage in ("chunk", "model_window"):
            continue
        pair = span(event["span"])
        possible = {i: ("exact" if pair == targets[i] else "overlap") for i in matching(pair)}
        if stage == "model_score":
            # Summarize exact raw predictions independently from overlaps, never
            # treat a raw model window as a second mention.
            for i in possible:
                if pair != targets[i]:
                    partial[i]["reread" if event.get("reread") is True else "main"] += 1
                else:
                    cat = code(event.get("category"), CATEGORIES)
                    stats = model[i][("reread" if event.get("reread") is True else "main") + "." + cat]
                    stats["retained"] += 1
                    score = event.get("confidence")
                    if type(score) in (float, int) and 0 <= score <= 1:
                        stats["max_score"] = max(score, stats["max_score"] or 0)
            continue
        related = event.get("related_span")
        if related is not None and stage in ANALYZED:
            for i in matching(span(related)):
                possible.setdefault(i, "related")
        for i, match in possible.items():
            matches[i].append({"match": match, **event})
    for item in decisions:
        pair = span(item["span"])
        for i in matching(pair):
            matches[i].append({"entry": "pending_plan", **item})
    for item in retained:
        pair = span(item["detection"])
        for i in matching(pair):
            matches[i].append({"entry": "proposed_plan", **item})
    line, previous_start = 1, 0
    for i, (start, end) in enumerate(targets):
        line += body.count(b"\n", previous_start, start)
        previous_start = start
        yield {
            "occurrence": i + 1, "span": as_span((start, end)),
            "line": line,
            "surface": body[start:end].decode("utf-8"),
            "context": body[max(0, start - 100):min(len(body), end + 100)].decode(
                "utf-8", errors="ignore"),
            "model_exact_retained_only": model[i],
            "model_partial_overlap_retained_events": partial[i],
            "trace": matches[i],
        }


def annotations(body, doc, *, allow_unknown=False):
    refs, negatives = doc.get("mentions", []), doc.get("legal_negative", [])
    if not isinstance(refs, list) or not isinstance(negatives, list):
        raise Invalid("Les mentions et contre-exemples doivent être des listes.")
    if not refs or len(refs) + len(negatives) > MAX_ANNOTATIONS:
        raise Invalid("Fournir au moins une mention et au plus 4 096 annotations.")
    gold, oracle, ranges, legal_negative = [], [], [], []
    for entry in refs:
        pair = valid_span(entry, body)
        cat = code(entry.get("category"), ORACLE)
        owner = entry.get("owner")
        surface = body[pair[0]:pair[1]].decode()
        valid_owner = (type(owner) is int and 1 <= owner <= 0xFFFFFFFF
                       or allow_unknown and owner is None)
        if (cat == "unrecognized" or not valid_owner
                or surface != surface.strip() or not any(c.isalnum() for c in surface)):
            raise Invalid("Confirmer une catégorie person/organization, un groupe positif et un texte exact.")
        ranges.append(pair)
        gold.append({**as_span(pair), "category": cat,
                     **({"owner": owner} if owner is not None else {})})
        oracle.append({"span": as_span(pair), "category": cat})
    for entry in negatives:
        pair = valid_span(entry, body)
        ranges.append(pair)
        legal_negative.append(as_span(pair))
    ranges.sort()
    if any(left[1] > right[0] for left, right in zip(ranges, ranges[1:])):
        raise Invalid("Les annotations se chevauchent ou sont dupliquées.")
    return {"mentions": gold, "legal_negative": legal_negative}, oracle


def table_rows(original, graphies):
    """Exact source ranges, built independently of model output."""
    body = original.removeprefix(b"\xef\xbb\xbf")
    source = body.decode("utf-8")
    if "\x00" in source:
        raise Invalid("Le TXT contient un caractère interdit.")
    variants = list(dict.fromkeys(x.strip() for x in graphies.splitlines() if x.strip()))
    if not 1 <= len(variants) <= 64:
        raise Invalid("Fournir entre 1 et 64 graphies, une par ligne.")
    targets = set()
    for variant in variants:
        targets.update(find_ranges(source, variant))
        if len(targets) > MAX_ANNOTATIONS:
            raise Invalid("Trop d’occurrences ; préciser les graphies.")
    if not targets:
        raise Invalid("Aucune des graphies n’a été retrouvée dans le TXT.")

    def clean(raw):
        return " ".join(raw.decode("utf-8", errors="ignore").split())

    exact_digest = sha256(original).hexdigest()
    rows, previous, line, covered_end = {}, 0, 1, 0
    for start, end in sorted(targets, key=lambda pair: (pair[0], -pair[1])):
        # An exact full name takes precedence over a contained shorter query.
        if end <= covered_end:
            continue
        covered_end = end
        line += body.count(b"\n", previous, start)
        previous = start
        marker = sha256(f"{exact_digest}:{start}:{end}".encode("ascii")).hexdigest()[:16]
        id_ = f"O{len(rows) + 1:04}-{marker}"
        surface = clean(body[start:end])
        before = clean(body[max(0, start - 112):start])
        after = clean(body[end:end + 112])
        # Static prefixes make every source-derived cell text, not a formula.
        row = (id_, str(line), f"« {surface} »", f"… {before} ⟦{surface}⟧ {after} …")
        rows[id_] = (row, (start, end))
    return body, rows


def write_table(folder, rows):
    with os.fdopen(os.open(folder / "ANNOTATIONS.csv",
                           os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600),
                   "w", encoding="utf-8-sig", newline="") as f:
        writer = csv.writer(f, delimiter=";")
        writer.writerow(TABLE_HEADER)
        writer.writerows((*row, "") for row, _ in rows.values())


def import_table(path, body, rows):
    text = small_read(path, TABLE_LIMIT).decode("utf-8-sig")
    reader = csv.reader(text.splitlines(), delimiter=";", strict=True)
    if next(reader, None) != list(TABLE_HEADER):
        # Excel's UTF-8 CSV delimiter can depend on the machine locale.
        reader = csv.reader(text.splitlines(), delimiter=",", strict=True)
        if next(reader, None) != list(TABLE_HEADER):
            raise Invalid("Colonnes inattendues ; conserver le tableau au format CSV UTF-8.")
    refs, seen = [], set()
    for values in reader:
        if len(values) != len(TABLE_HEADER):
            raise Invalid("Ligne CSV incomplète ; modifier seulement la colonne Identité.")
        id_ = values[0]
        if id_ in seen or id_ not in rows or tuple(values[:-1]) != rows[id_][0]:
            raise Invalid("Ligne modifiée ou dupliquée, TXT ou graphies incompatibles.")
        seen.add(id_)
        label = values[-1].strip()
        if not label:
            continue
        if label == "?":
            owner = None
        elif re.fullmatch(r"[1-9][0-9]{0,9}", label):
            owner = int(label)
        else:
            raise Invalid("Identité : utiliser un entier positif, ? ou laisser vide.")
        refs.append({**as_span(rows[id_][1]), "category": "person", "owner": owner})
    if seen != rows.keys():
        raise Invalid("Des lignes manquent ; les laisser en place avec une identité vide.")
    refs.sort(key=span)
    return annotations(body, {"mentions": refs}, allow_unknown=True)[0]


class Parser(argparse.ArgumentParser):
    def error(self, _):
        raise Invalid("Arguments invalides ; utiliser --help.")


def run():
    p = Parser(description=__doc__)
    p.add_argument("--report", help="identity-private.json, uniquement en local")
    p.add_argument("--out", required=True, help="dossier privé existant, hors Git")
    action = p.add_mutually_exclusive_group()
    action.add_argument("--find", action="store_true", help="saisir le nom sans écho")
    action.add_argument("--query-file", help="lire l’expression dans un fichier UTF-8 privé")
    action.add_argument("--annotations", help="convertir des annotations relues en GOLD et ORACLE")
    action.add_argument("--make-table", action="store_true", help="préparer le CSV local à annoter")
    action.add_argument("--table-import", help="lire le CSV annoté et produire GOLD.json")
    p.add_argument("--queries", help="fichier UTF-8 : une graphie de personne par ligne pour le CSV")
    p.add_argument("--txt", help="TXT d’origine requis pour l’annotation")
    p.add_argument("--private-details", action="store_true", help="écrire aussi anomalies-locales.json")
    args = p.parse_args()
    folder = private_dir(args.out)
    if args.make_table or args.table_import:
        if not args.txt or not args.queries or args.report or args.private_details:
            raise Invalid("Pour le CSV, fournir --txt, --queries et --out, sans --report.")
        original = small_read(args.txt, 1024 * 1024)
        graphies = small_read(args.queries, 16 * 1024).decode("utf-8-sig")
        body, rows = table_rows(original, graphies)
        if args.make_table:
            write_table(folder, rows)
            print("ANNOTATIONS.csv créé en local. Remplir uniquement la colonne Identité.")
        else:
            gold = import_table(args.table_import, body, rows)
            write_report(folder, "GOLD.json", gold)
            print("GOLD.json créé en local. Aucun modèle n’a été chargé.")
        return
    if not args.report or args.queries:
        raise Invalid("Fournir --report pour analyser le diagnostic, ou choisir le mode CSV.")
    parts = shape(read_json(args.report, MAX_REPORT))
    source, body, _, _, _, coverage = parts
    outputs = {}
    if bool(args.annotations) != bool(args.txt):
        raise Invalid("Pour convertir les annotations, fournir ensemble --annotations et --txt.")
    if args.annotations:
        original = small_read(args.txt, 1024 * 1024)
        if original.removeprefix(b"\xef\xbb\xbf") != body:
            raise Invalid("Le TXT original ne correspond pas au texte du diagnostic.")
        gold, oracle = annotations(body, read_json(args.annotations, 8 * 1024 * 1024))
        outputs.update({"GOLD.json": gold, "ORACLE.json": oracle})
    else:
        agg, decisions, duplicates = analyze(parts)
        outputs["analyse-aggregate.json"] = agg
        outputs["analyse-aggregate.md"] = markdown(agg)
        if args.private_details:
            outputs["anomalies-locales.json"] = {
                "pending": decisions, "suspected_duplicate_groups": duplicates,
            }
        if args.find or args.query_file:
            if args.find and not sys.stdin.isatty():
                raise Invalid("La saisie masquée exige un terminal ; sinon utiliser --query-file.")
            if args.find:
                with warnings.catch_warnings():
                    warnings.simplefilter("error", GetPassWarning)
                    try:
                        query = getpass("Nom ou expression (non affiché) : ")
                    except GetPassWarning:
                        raise Invalid("Saisie masquée indisponible ; utiliser --query-file.") from None
            else:
                query = small_read(args.query_file, 4096).decode("utf-8-sig")
            targets = find_ranges(source, query)
            results = list(trail(parts, targets, decisions))
            outputs["occurrences-locales.json"] = {
                "model_score_coverage": coverage.get("model_score"),
                "occurrences": results,
            }
            if targets:
                for start in range(0, len(targets), FOCUS_SIZE):
                    filename = "FOCUS.json" if start == 0 else f"FOCUS-{1 + start // FOCUS_SIZE:02}.json"
                    outputs[filename] = [as_span(pair) for pair in targets[start:start + FOCUS_SIZE]]
                outputs["ANNOTATIONS-a-relire.json"] = {
                    "mentions": [{**e["span"], "category": None, "owner": None}
                                 for e in results], "legal_negative": [],
                }
    if any(os.path.lexists(folder / filename) for filename in outputs):
        raise Invalid("Un résultat existe déjà ; choisir un nouveau dossier.")
    for filename, data in outputs.items():
        write_report(folder, filename, data)
    print("Analyse locale terminée. Aucun modèle n’a été chargé.")


if __name__ == "__main__":
    try:
        run()
    except Invalid as error:
        sys.exit(f"Analyse arrêtée : {error}")
    except (OSError, ValueError, TypeError, KeyError, AttributeError, OverflowError, RecursionError, EOFError, csv.Error):
        sys.exit("Analyse arrêtée : fichier inaccessible, invalide ou incompatible.")
