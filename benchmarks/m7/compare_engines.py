#!/usr/bin/env python3
"""Compare typed-span and effective mask coverage on one identical frozen corpus."""
import argparse
from collections import Counter, defaultdict
from hashlib import sha256
import json
from pathlib import Path
import re
import sys

KEYS = ("gold", "predicted", "exact", "overlap", "residual", "exported_gold")
SAFE = re.compile(r"[A-Za-z0-9_-]{1,120}\Z")
CAUSES = ("ignored", "partial_mask", "detected_not_replaced", "replacement_retains_surface")
HIGH_RISK = {"nir", "iban", "credit_card", "bank_account", "passport", "driving_licence", "employee_id", "student_id"}
LABELS = set("person organization location address email phone_number date iban nir siren siret username case_id credit_card bank_account license_plate passport url employee_id student_id driving_licence identity_card".split())


def fraction(numerator, denominator):
    return numerator / denominator if denominator else None


def measure(c):
    def score(tp):
        return dict(
            tp=tp, fp=c["predicted"] - tp, fn=c["gold"] - tp,
            precision=fraction(tp, c["predicted"]), recall=fraction(tp, c["gold"]),
            f1=fraction(2 * tp, c["gold"] + c["predicted"]),
        )
    return dict(counts=dict(c), exact=score(c["exact"]), partial=score(c["overlap"]),
                residual_fraction=fraction(c["residual"], c["exported_gold"]))


def overlaps(gold, prediction):
    """Maximum cardinality of same-class interval intersections."""
    matched = {}

    def add(i, visited):
        start, end = gold[i]
        for j, (left, right) in enumerate(prediction):
            if j in visited or start >= right or left >= end:
                continue
            visited.add(j)
            if j not in matched or add(matched[j], visited):
                matched[j] = i
                return True
        return False

    for i in range(len(gold)):
        add(i, set())
    return len(matched)


def covered(span, ranges):
    start, end = span
    for a, b in ranges:
        if a <= start < b:
            start = b
    return start >= end


def index(rows):
    out = {}
    for row in rows:
        key = row["id"]
        if not SAFE.fullmatch(key) or key in out:
            raise ValueError("invalid or duplicate case ID")
        out[key] = row
    if not out:
        raise ValueError("empty input partition")
    return out


def by_cat(entities, boundaries):
    labels = defaultdict(set)
    for e in entities:
        span = e["start"], e["end"]
        if e["category"] not in LABELS or not (span[0] < span[1] and set(span) <= boundaries):
            raise ValueError("invalid typed UTF-8 span")
        if span in labels[e["category"]]:
            raise ValueError("duplicate typed span")
        labels[e["category"]].add(span)
    return labels


def observe(case, prediction):
    boundaries = {0}
    p = 0
    for char in case["text"]:
        p += len(char.encode())
        boundaries.add(p)
    gold = by_cat(case["entities"], boundaries)
    spans = by_cat(prediction["entities"], boundaries)
    export = prediction.get("export")
    exported = isinstance(export, dict) and export.get("emitted") is True and isinstance(export.get("masked"), list)
    mask = sorted((m["start"], m["end"]) for m in export["masked"]) if exported else []
    if any(not (a < b and {a, b} <= boundaries) for a, b in mask):
        raise ValueError("invalid verified mask span")
    row = {}
    for category in gold.keys() | spans.keys():
        g, q = gold[category], spans[category]
        row[category] = dict(gold=len(g), predicted=len(q), exact=len(g & q),
                             overlap=overlaps(sorted(g), sorted(q)),
                             exported_gold=len(g) if exported else 0,
                             residual=sum(not covered(s, mask) for s in g) if exported else 0)
    return row, exported


def summarize(rows):
    aggregate = Counter(dict.fromkeys(KEYS, 0))
    labels = defaultdict(lambda: Counter(dict.fromkeys(KEYS, 0)))
    status = Counter()
    attribution = defaultdict(Counter)
    high_risk_docs = 0
    for categories, outcome in rows:
        status[outcome] += 1
        for category, data in categories.items():
            values = {k: data[k] for k in KEYS}
            if category not in LABELS or any(type(v) is not int or v < 0 for v in values.values()):
                raise ValueError("invalid category totals")
            if not (values["exact"] <= values["overlap"] <= min(values["gold"], values["predicted"])
                    and values["residual"] <= values["exported_gold"] <= values["gold"]):
                raise ValueError("inconsistent category totals")
            labels[category].update(values)
            causes = data.get("residual_causes", {})
            if causes:
                if set(causes) != set(CAUSES) or any(type(v) is not int or v < 0 for v in causes.values()):
                    raise ValueError("invalid residual cause counters")
                attribution[category].update(causes)
            aggregate.update(values)
        def has_residue(c):
            return c["residual"] > 0 or any(c.get("residual_causes", {}).values())
        if outcome == "exported" and not any(map(has_residue, categories.values())):
            status["exports_without_uncovered_mention"] += 1
        if outcome == "exported" and any(has_residue(c) for k, c in categories.items() if k in HIGH_RISK):
            high_risk_docs += 1
    per_label = {label: measure(c) for label, c in sorted(labels.items())}
    macro = {}
    for variant in ("exact", "partial"):
        macro[variant] = {}
        for metric in ("precision", "recall", "f1"):
            values = [x[variant][metric] for x in per_label.values() if x[variant][metric] is not None]
            macro[variant][metric] = fraction(sum(values), len(values))
    return dict(documents=len(rows), statuses=dict(status), micro=measure(aggregate),
                macro=macro, categories=per_label,
                residual_causes_by_category=dict(attribution) or None,
                exports_with_high_risk_residues=high_risk_docs,
                export_fraction=fraction(status["exported"], len(rows)),
                blocked_fraction=fraction(status["review_required"] + status["guard_blocked"], len(rows)),
                protected_among_exports=fraction(status["exports_without_uncovered_mention"], status["exported"]),
                protected_among_attempted=fraction(status["exports_without_uncovered_mention"], len(rows)))


def compare(corpus_bytes, pc, presidio):
    corpus = json.loads(corpus_bytes)
    digest = sha256(corpus_bytes).hexdigest()
    if any(d.get("version") != 1 for d in (corpus, pc, presidio)):
        raise ValueError("incompatible schema")
    if pc.get("profile") not in {"regression", "full"}:
        raise ValueError("use a complete public evaluation profile")
    if pc["corpus_sha256"] != digest or presidio["corpus_sha256"] != digest:
        raise ValueError("reports use different corpus bytes")
    documents = index([c for c in corpus["cases"] if pc["profile"] == "full" or c["split"] == "regression"])
    pc_rows, ps_rows = index(pc["rows"]), index(presidio["cases"])
    if documents.keys() != pc_rows.keys() or documents.keys() != ps_rows.keys():
        raise ValueError("reports do not share the exact same document IDs")
    a, b = defaultdict(list), defaultdict(list)
    for key, case in documents.items():
        name = case["corpus"]
        if not SAFE.fullmatch(name) or pc_rows[key]["corpus"] != name:
            raise ValueError("incompatible corpus label")
        a[name].append((pc_rows[key]["by_category"], pc_rows[key]["status"]))
        metrics, exported = observe(case, ps_rows[key])
        b[name].append((metrics, "exported" if exported else "export_unverified"))
    result = {}
    supported = set(presidio.get("configuration", {}).get("supported_m7_categories", []))
    if not supported or not supported <= LABELS:
        raise ValueError("missing or invalid supported-category declaration")
    for name in sorted(a):
        left, right = summarize(a[name]), summarize(b[name])
        for category in left["categories"].keys() | right["categories"].keys():
            l = left["categories"].get(category, {}).get("counts", {}).get("gold", 0)
            r = right["categories"].get(category, {}).get("counts", {}).get("gold", 0)
            if l != r:
                raise ValueError("different gold denominators")
        delta = {}
        for mode in ("exact", "partial"):
            f = left["micro"][mode]["f1"]
            g = right["micro"][mode]["f1"]
            delta[mode] = f - g if f is not None and g is not None else None
        common = {}
        for engine, rows in (("pseudocraft", a[name]), ("presidio", b[name])):
            filtered = [({k: v for k, v in cats.items() if k in supported}, status) for cats, status in rows]
            common[engine] = summarize(filtered)
        result[name] = dict(pseudocraft=left, presidio=right, f1_delta_pc_minus_presidio=delta,
                            common_categories=sorted(supported), supported_taxonomy=common)
    return {
        "version": 1, "corpus_sha256": digest, "corpora": result,
        "pseudocraft_revision": pc.get("revision"), "presidio_engine": presidio.get("engine"),
        "presidio_configuration": presidio.get("configuration", {}),
        "scope": "exact and one-to-one partial typed spans; source-provenance residual only",
    }


def pct(value):
    return f"{100 * value:.2f} %" if value is not None else "n/a"


def render(report):
    out = ["# M7 · Comparaison locale PseudoCraft / Presidio", "",
           "Détection et couverture mesurées sur le même corpus épinglé. Une sortie absente "
           "ou non vérifiée n’est jamais comptée comme un document sans fuite. "
           "La réversibilité et le risque de réidentification ne sont pas comparés ici.", ""]
    for name, pair in report["corpora"].items():
        out += [f"## {name}", "",
                "| Moteur | Documents | Gold | P exact | R exact | F1 exact | F1 partiel | Exports sans mention non couverte | Résidus / gold exporté |",
                "|---|---:|---:|---:|---:|---:|---:|---:|---:|"]
        for key in ("pseudocraft", "presidio"):
            s = pair[key]
            m, p, c = s["micro"]["exact"], s["micro"]["partial"], s["micro"]["counts"]
            out.append(f"| {key} | {s['documents']} | {c['gold']} | {pct(m['precision'])} | "
                       f"{pct(m['recall'])} | {pct(m['f1'])} | {pct(p['f1'])} | "
                       f"{s['statuses'].get('exports_without_uncovered_mention', 0)}/{s['statuses'].get('exported', 0)} "
                       f"| {c['residual']}/{c['exported_gold']} |")
        pc = pair["pseudocraft"]
        out += ["", f"PseudoCraft : **{pct(pc['protected_among_exports'])}** des exports sans résidu annoté, "
                f"**{pct(pc['protected_among_attempted'])}** de tous les documents tentés ; "
                f"{pct(pc['export_fraction'])} exportés, {pct(pc['blocked_fraction'])} bloqués pour revue ou garde. "
                f"{pc['exports_with_high_risk_residues']} exports avec au moins un identifiant à forte sensibilité insuffisamment couvert."]
        if pc["residual_causes_by_category"]:
            out += ["", "| Catégorie | Ignorées | Masquage partiel | Détectées non remplacées | Surface retenue dans le remplacement |",
                    "|---|---:|---:|---:|---:|"]
            for category, counts in sorted(pc["residual_causes_by_category"].items()):
                if sum(counts.values()):
                    cells = " | ".join(str(counts[k]) for k in CAUSES)
                    out.append(f"| {category} | {cells} |")
        risk = pair.get("pseudocraft_risk_v1", {})
        if risk:
            out += [f"- Sans fuite critique annotée : {risk['without_critical_residual']}/{risk['exports']} exports "
                    f"({pct(risk['without_critical_fraction_of_exports'])}).",
                    f"- NIR seul : {risk['nir_only_exports']} exports ; correction isolée théorique : "
                    f"{risk['counterfactual_protected_exports']}/{risk['exports']} sans résidu annoté, "
                    f"+{risk['counterfactual_gain_exports_percentage_points'] or 0:.2f} points."]
        common = pair["supported_taxonomy"]
        out += ["", "Taxonomie commune : " + ", ".join(pair["common_categories"]) + ".",
                f"F1 exact sur ces classes : PseudoCraft {pct(common['pseudocraft']['micro']['exact']['f1'])}, "
                f"Presidio {pct(common['presidio']['micro']['exact']['f1'])}.",
                "", "| Catégorie | Gold | TP/FP/FN exacts PseudoCraft | TP/FP/FN exacts Presidio |",
                "|---|---:|---:|---:|"]
        left, right = [pair[key]["categories"] for key in ("pseudocraft", "presidio")]
        for label in sorted(left.keys() | right.keys()):
            def trio(entry):
                if entry is None:
                    return "0/0/0"
                return "/".join(str(entry["exact"][k]) for k in ("tp", "fp", "fn"))
            out.append(f"| {label} | {(left.get(label) or right[label])['counts']['gold']} | "
                       f"{trio(left.get(label))} | {trio(right.get(label))} |")
        out.append("")
    return "\n".join(out) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("corpus", "pseudocraft", "presidio", "json", "markdown"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    arg = parser.parse_args()
    try:
        raw = json.loads(arg.pseudocraft.read_bytes())
        result = compare(arg.corpus.read_bytes(), raw["report"], json.loads(arg.presidio.read_bytes()))
        for name, pair in result["corpora"].items():
            risk = raw.get("summary", {}).get("by_corpus", {}).get(name, {}).get("risk_v1")
            if risk is not None:
                pair["pseudocraft_risk_v1"] = risk
        with arg.json.open("x", encoding="utf-8") as out:
            json.dump(result, out, ensure_ascii=False, indent=2)
        with arg.markdown.open("x", encoding="utf-8") as out:
            out.write(render(result))
    except (ValueError, KeyError, TypeError, OSError):
        print("M7: comparaison impossible (corpus, rapports ou destination incompatibles)", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
