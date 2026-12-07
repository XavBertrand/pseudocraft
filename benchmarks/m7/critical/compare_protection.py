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


def measures(rows, official_critical):
    statuses = Counter(r["status"] for r in rows)
    exports = [r for r in rows if r["status"] == "exported"]
    counts = Counter()
    clean = 0
    for row in exports:
        residuals = 0
        for category, data in row["by_category"].items():
            # Span coverage and literal residual detection are complementary.
            # The maximum avoids double counting when the two modes overlap.
            count = max(data["residual"], sum(data.get("residual_causes", {}).values()))
            counts[category] += count
            residuals += count
        clean += residuals == 0
    return {
        "attempts": len(rows),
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
    if indexes[0].keys() != indexes[1].keys():
        raise ValueError(f"{name}: mismatched documents")
    cohorts = {r["corpus"] for r in a["rows"]}
    assert all(r["corpus"] == indexes[1][r["id"]]["corpus"] for r in a["rows"])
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
        lines.extend(["", "Régressions techniques ou métier : " +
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
