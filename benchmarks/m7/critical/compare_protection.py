"""Consolidate matched M7 reports without importing documents or predictions."""
import argparse
from collections import Counter
import json
from pathlib import Path


def load(path):
    data = json.loads(Path(path).read_text(encoding="utf-8"))
    report = data["report"]
    report["risk_summary"] = {
        group: count["risk_v1"]["critical_residual_exports"]
        for group, count in {"Ensemble": data["summary"]["overall"],
                             **data["summary"]["by_corpus"]}.items()
    }
    return report


CRITICAL = frozenset({
    "bank_account", "credit_card", "driving_licence", "iban", "identity_card",
    "nir", "passport",
})
STATUSES = ("exported", "review_required", "guard_blocked", "error")
TRANSITIONS = ("amélioré", "stable", "dégradé", "nouvellement exportable", "nouvellement bloqué")


def leaks(data):
    # Span coverage and literal residual detection are complementary. Avoid
    # counting the same mention twice when the two modes overlap.
    return max(data.get("residual", 0), sum(data.get("residual_causes", {}).values()))


def loss_vector(row):
    counts = {category: leaks(data) for category, data in row["by_category"].items()}
    counts["@métier"] = row["retention_errors"]
    counts["@restauration"] = int(row["exact_restore"] is not True)
    counts["@dictionnaire"] = int(row["dictionary_integrity"] is not True)
    return counts


def classify(before, after):
    previous, current = before["status"], after["status"]
    if current == "exported" and previous != "exported":
        return "nouvellement exportable"
    if previous == "exported" and current != "exported":
        return "nouvellement bloqué"
    if previous != "exported":
        if current == previous:
            return "stable"
        # This is a technical change, not a document protected by export.
        return "amélioré" if previous == "error" else "dégradé"
    a, b = loss_vector(before), loss_vector(after)
    deltas = [b.get(key, 0) - a.get(key, 0) for key in a.keys() | b.keys()]
    if any(n > 0 for n in deltas):
        return "dégradé"  # New losses are never offset against gains.
    return "amélioré" if any(n < 0 for n in deltas) else "stable"


def tracked_cohort(pairs, category, field):
    """Bound rediscovered old leaks if more than one mention shares a row."""
    cohort = Counter()
    for before, after in pairs:
        old = before["by_category"].get(category, {})
        n = old.get("literal_visible", 0) if field == "visible" else leaks(old)
        if before["status"] != "exported" or not n:
            continue
        cohort["before"] += n
        if after["status"] != "exported":
            cohort[after["status"]] += n
            continue
        new = after["by_category"].get(category, {})
        gold = old["gold"]
        now = leaks(new)
        if not (n <= gold and now <= gold and gold == new.get("gold")):
            raise ValueError(f"Unmatched {category} annotation in cohort")
        remains_min = max(0, n + now - gold)
        remains_max = min(n, now)
        visible = new["literal_visible"]
        cohort["visible_min"] += max(0, n + visible - gold)
        cohort["visible_max"] += min(n, visible)
        cohort["still_leaks_min"] += remains_min
        cohort["still_leaks_max"] += remains_max
        cohort["protected_min"] += n - remains_max
        cohort["protected_max"] += n - remains_min
    keys = ("before", "still_leaks_min", "still_leaks_max", "visible_min", "visible_max",
            "protected_min", "protected_max", "review_required", "guard_blocked", "error")
    return {key: cohort[key] for key in keys}


def performance(report):
    ticks, rate = report.get("cpu_user_system_ticks"), report.get("cpu_ticks_per_second")
    values = sorted(r["detection_ms"] + r["rewrite_ms"] for r in report["rows"])
    # A sharded report intentionally leaves process totals unavailable.
    return {
        "cpu_seconds": ticks / rate if ticks is not None and rate else None,
        "peak_rss_bytes": report.get("peak_rss_bytes"),
        "wall_ms": report.get("process_ms"),
        "model_load_ms": report.get("model_load_ms"),
        "median_engine_ms": (values[(len(values) - 1) // 2] + values[len(values) // 2]) / 2 if values else None,
        "p95_engine_ms": values[(95 * len(values) + 99) // 100 - 1] if values else None,
        "host": report.get("host"),
        "available_cpus": report.get("available_cpus"),
    }

def measures(rows, official_critical):
    statuses = Counter(r["status"] for r in rows)
    exports = [r for r in rows if r["status"] == "exported"]
    counts = Counter()
    clean = 0
    for row in exports:
        residuals = 0
        for category, data in row["by_category"].items():
            count = leaks(data)
            counts[category] += count
            residuals += count
        clean += residuals == 0
    categories = {}
    nonoverlapping = predicted = 0
    for row in rows:
        for category, data in row["by_category"].items():
            stats = categories.setdefault(category, Counter())
            for key, value in data.items():
                if key == "residual_causes":
                    stats.update(value)
                else:
                    stats[key] += value
            stats["insufficient"] += leaks(data)
            # M7.0 could only represent independent CNI gold as case_id.
            # Do not charge the unmatched typed CNI as a false prediction.
            projected = row["corpus"].startswith("m71-") and (
                category == "identity_card" or (category == "case_id" and data["gold"] > 0)
            )
            if not projected:
                predicted += data["predicted"]
                nonoverlapping += data["predicted"] - data["overlap"]
    for stats in categories.values():
        stats["unmatched_predictions"] = stats["predicted"] - stats["exact"]
        stats["nonoverlapping_predictions"] = stats["predicted"] - stats["overlap"]
    return {
        "attempts": len(rows),
        "categories": {k: dict(v) for k, v in sorted(categories.items())},
        "nonoverlapping_predictions": nonoverlapping,
        "predicted_mentions": predicted,
        "exported": len(exports),
        "clean": clean,
        "critical_exports": (len(exports) - clean if rows and
                             all(r["corpus"].startswith("m71-") for r in rows) else official_critical),
        "review": statuses["review_required"],
        "guard": statuses["guard_blocked"],
        "errors": statuses["error"],
        "restored_exact": sum(r["exact_restore"] is True for r in exports),
        "dictionary_valid": sum(r["dictionary_integrity"] is True for r in exports),
        "protected_checks": sum(r["retained_checks"] for r in exports),
        "retention_losses": sum(r["retention_errors"] for r in exports),
        "residuals": sum(counts.values()),
        "residuals_by_category": dict(sorted((k, v) for k, v in counts.items() if v)),
    }


def compare(name, a, b):
    for field in ("version", "profile", "corpus_sha256", "os", "arch", "model_identity", "optimized"):
        if a[field] != b[field]:
            raise ValueError(f"{name}: mismatched {field}")
    if not a["corpus_sha256"]:
        raise ValueError("This report accepts only versioned public or synthetic corpora")
    indexes = [{r["id"]: r for r in data["rows"]} for data in (a, b)]
    if any(len(index) != len(report["rows"]) for index, report in zip(indexes, (a, b))):
        raise ValueError(f"{name}: duplicate document IDs")
    if indexes[0].keys() != indexes[1].keys():
        raise ValueError(f"{name}: mismatched documents")
    cohorts = {r["corpus"] for r in a["rows"]}
    if any(r["corpus"] != indexes[1][r["id"]]["corpus"] for r in a["rows"]):
        raise ValueError(f"{name}: mismatched cohort")
    if any(r["status"] not in STATUSES for index in indexes for r in index.values()):
        raise ValueError(f"{name}: unknown document outcome")
    matrix, movements, rows, tracked = {}, {}, [], {}
    for group in ["Ensemble", *sorted(cohorts)]:
        matrix[group] = {key: 0 for key in TRANSITIONS}
        movements[group] = {key: dict.fromkeys(STATUSES, 0) for key in STATUSES}
    for key, before in indexes[0].items():
        after = indexes[1][key]
        label = classify(before, after)
        group = before["corpus"]
        for cohort in {group, "Ensemble"}:
            matrix[cohort][label] += 1
            movements[cohort][before["status"]][after["status"]] += 1
        rows.append({"id": key, "corpus": group, "avant": before["status"],
                     "après": after["status"], "transition": label})
    for group, category, field in (("fr-pii-bench", "nir", "visible"),
                                   ("openpii-fr", "driving_licence", "insufficient")):
        if group in cohorts:
            pairs = [(r, indexes[1][key]) for key, r in indexes[0].items() if r["corpus"] == group]
            tracked[group] = tracked_cohort(pairs, category, field)
    regressions = Counter()
    for key, before in indexes[0].items():
        after = indexes[1][key]
        if before["status"] != "error" and after["status"] == "error":
            regressions["new_errors"] += 1
        if before["status"] == "exported" and after["status"] in {"review_required", "guard_blocked"}:
            regressions["new_blocks"] += 1
        if after["status"] == "exported":
            if not after["exact_restore"] or not after["dictionary_integrity"]:
                regressions["integrity"] += 1
            if after["retention_errors"] > before["retention_errors"]:
                regressions["new_retention_losses"] += 1
    return {
        "corpus_sha256": a["corpus_sha256"],
        "reference": a["revision"],
        "candidate": b["revision"],
        "model": a["model_identity"],
        "os": a["os"],
        "arch": a["arch"],
        "regressions": dict(regressions),
        "transition_matrix": matrix,
        "status_matrix": movements,
        "document_transitions": rows,
        "historical_cohorts": tracked,
        "performance": {"avant": performance(a), "après": performance(b)},
        "cohorts": {
            group: {
                stage: measures(
                    [r for r in data["rows"] if group == "Ensemble" or r["corpus"] == group],
                    data["risk_summary"][group],
                )
                for stage, data in (("avant", a), ("après", b))
            }
            for group in ["Ensemble", *sorted(cohorts)]
        },
    }


def markdown(results):
    lines = ["# M7.1 — Protection des exports", "",
             "Sans résidu = sans résidu **annoté** ; les blocages ne comptent pas comme des protections.",
             "CNI : les annotations utilisent la catégorie technique `case_id` dans le banc indépendant.",
             "Critiques : tous les résidus annotés du corpus indépendant, grille de risque M7.0 inchangée ailleurs.",
             "Un document exporté est dégradé dès qu’il présente une perte supplémentaire dans une catégorie, même si d’autres catégories s’améliorent.",
             ""]
    for name, result in results.items():
        lines += [f"## {name}", "", f"Corpus SHA-256 : `{result['corpus_sha256']}`.", "",
                  "| Corpus | Tentés | Exportés | Sans résidu | Résidus | Exports avec fuite critique | Revues | Gardes | Erreurs | Restaurations exactes | Pertes métier |",
                  "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"]
        for cohort, data in result["cohorts"].items():
            a, b = data["avant"], data["après"]
            columns = ["exported", "clean", "residuals", "critical_exports", "review", "guard", "errors",
                       "restored_exact", "retention_losses"]
            metrics = [f"{a[k]} → {b[k]}" for k in columns]
            lines.append("| " + " | ".join([cohort, str(a["attempts"]), *metrics]) + " |")
        def ratio(n, d):
            return f"{100 * n / d:.2f} %" if d else "n/a"

        def pair(a, b, field, denom):
            return " → ".join(ratio(x[field], x[denom]) for x in (a, b))

        lines.extend(["", "| Corpus | Propres / exports | Propres / tentatives | Revue / tentatives | Erreur / tentatives | Prédictions sans recouvrement / prédictions |",
                      "|---|---:|---:|---:|---:|---:|"])
        for cohort, data in result["cohorts"].items():
            a, b = data["avant"], data["après"]
            rates = [pair(a, b, k, d) for k, d in (("clean", "exported"), ("clean", "attempts"),
                     ("review", "attempts"), ("errors", "attempts"),
                     ("nonoverlapping_predictions", "predicted_mentions"))]
            lines.append("| " + " | ".join([cohort, *rates]) + " |")
        lines.extend(["", "Les prédictions sans recouvrement sont un indicateur NER, pas un taux de sur-masquage avéré sur un corpus incomplètement annoté. Les CNI du lot indépendant ne sont pas incluses dans cet indicateur typé. Le nombre de contrôles métier figure dans le JSON.", "",
                      "| Corpus | " + " | ".join(TRANSITIONS) + " |",
                      "|---|---:|---:|---:|---:|---:|"])
        for cohort, matrix in result["transition_matrix"].items():
            lines.append("| " + " | ".join([cohort, *(str(matrix[m]) for m in TRANSITIONS)]) + " |")
        if result["historical_cohorts"]:
            lines.extend(["", "| Cohorte de référence | Résidus initiaux | Encore insuffisants à l’export | Dont entièrement visibles | Désormais protégés | Revue / garde / erreur |",
                          "|---|---:|---:|---:|---:|---:|"])
            for cohort, counts in result["historical_cohorts"].items():
                def bound(field):
                    a, b = counts[field + "_min"], counts[field + "_max"]
                    return str(a) if a == b else f"{a}–{b}"

                lines.append(f"| {cohort} | {counts['before']} | {bound('still_leaks')} | "
                             f"{bound('visible')} | {bound('protected')} | {counts['review_required']} / "
                             f"{counts['guard_blocked']} / {counts['error']} |")
        lines.extend(["", "| Corpus et catégorie | Annotés | Exact avant → après | Résidus / ment. exportées avant → après | Visibles avant → après |",
                      "|---|---:|---:|---:|---:|"])
        for cohort, data in result["cohorts"].items():
            if cohort == "Ensemble" and len(result["cohorts"]) > 2:
                continue
            left, right = (data[key]["categories"] for key in ("avant", "après"))
            watched = CRITICAL | ({"case_id"} if cohort.startswith("m71-identity") else set())
            for category in sorted(watched & (left.keys() | right.keys())):
                a, b = left.get(category, {}), right.get(category, {})
                if not a.get("gold", 0) and not b.get("gold", 0):
                    continue
                projected = category == "case_id" and cohort.startswith("m71-identity")
                exact = "n/a (projection CNI)" if projected else f"{a.get('exact', 0)} → {b.get('exact', 0)}"
                lines.append(f"| {cohort} · {category} | {a.get('gold', 0)} | {exact} | "
                             f"{a.get('insufficient', 0)}/{a.get('exported_gold', 0)} → "
                             f"{b.get('insufficient', 0)}/{b.get('exported_gold', 0)} | "
                             f"{a.get('literal_visible', 0)} → {b.get('literal_visible', 0)} |")
        def timing(key, scale=1):
            values = [result["performance"][side][key] for side in ("avant", "après")]
            return " → ".join(f"{n / scale:.2f}" if n is not None else "n/a" for n in values)
        host_a, host_b = (result["performance"][side]["host"] for side in ("avant", "après"))
        host_note = (" Matériel différent : aucun delta de performance attribuable au moteur."
                     if host_a != host_b else "")
        lines.extend(["", f"CPU processus (s) : {timing('cpu_seconds')} ; pic RSS (Mio) : "
                      f"{timing('peak_rss_bytes', 2**20)} ; médiane/p95 moteur (ms) : "
                      f"{timing('median_engine_ms')} / {timing('p95_engine_ms')}. "
                      "Mesures descriptives, pas un seuil de performance. "
                      "Pas de comparaison de processus complet s’il y a découpage." + host_note,
                      "", "Régressions techniques ou métier : " +
                      (json.dumps(result["regressions"], ensure_ascii=False) if result["regressions"] else "aucune mesurée."), ""])
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pair", nargs=3, action="append", required=True,
                        metavar=("NOM", "AVANT.json", "APRES.json"))
    parser.add_argument("--json", type=Path, required=True)
    parser.add_argument("--markdown", type=Path, required=True)
    options = parser.parse_args()
    results = {name: compare(name, load(a), load(b)) for name, a, b in options.pair}
    with options.json.open("x", encoding="utf-8") as out:
        json.dump(results, out, ensure_ascii=False, indent=2)
        out.write("\n")
    with options.markdown.open("x", encoding="utf-8") as out:
        out.write(markdown(results))


if __name__ == "__main__":
    main()
