"""Fail closed on observable M7 privacy regressions in matched qualification reports."""

import argparse
from collections import Counter, defaultdict
from hashlib import sha256
import json
from pathlib import Path
import re
import sys


STATUSES = ("exported", "review_required", "guard_blocked", "error")
DIRECT_CRITICAL = frozenset({
    "bank_account", "credit_card", "driving_licence", "employee_id", "iban",
    "identity_card", "nir", "passport", "student_id",
})
CONTACT = {"address", "email", "license_plate", "phone_number"}
CATEGORIES = DIRECT_CRITICAL | CONTACT | {
    "case_id", "date", "location", "organization", "person", "siren", "siret",
    "url", "username",
}
CAUSES = {"ignored", "partial_mask", "detected_not_replaced", "replacement_retains_surface"}
RULES = {
    "critical_new_export": "Fuite critique dans un document nouvellement exportable",
    "critical_regression": "Nouvelle fuite critique ou aggravation dans un export commun",
    "restoration_failure": "Restauration exacte en échec",
    "dictionary_integrity_failure": "Intégrité du dictionnaire en échec",
    "review_bypassed": "Export d’un cas conçu pour exiger une revue",
    "technical_regression": "Nouvelle erreur technique",
    "export_coverage_loss": "Document auparavant exportable désormais bloqué",
    "protected_text_regression": "Perte d’informations métier supplémentaires",
    "identity_merge_regression": "Fusion d’identités supplémentaires",
}
TOKEN = re.compile(r"[A-Za-z0-9_-]{1,120}\Z")
SHA256 = re.compile(r"[a-f0-9]{64}\Z")
REVISION = re.compile(r"[a-f0-9]{40,64}\Z")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def integer(value):
    return type(value) is int and value >= 0


def valid_string(value, pattern):
    return isinstance(value, str) and pattern.fullmatch(value) is not None


def load_report(path):
    def no_duplicate_keys(pairs):
        result = dict(pairs)
        require(len(result) == len(pairs), "Clés JSON dupliquées.")
        return result

    obj = json.loads(path.read_text(encoding="utf-8-sig"), object_pairs_hook=no_duplicate_keys)
    require(isinstance(obj, dict), "Rapport JSON invalide.")
    return obj.get("report", obj)


def occurrence_witness(row, name, key, required):
    """Validate the span-level witness independently of the aggregate verdict."""
    if "gold_occurrences" not in row:
        require(not required, f"Preuve par occurrence absente ({name}/{key}).")
        return None
    data = row["gold_occurrences"]
    require(isinstance(data, list), f"Preuve par occurrence invalide ({name}/{key}).")
    exported = row["status"] == "exported"
    indexed = {}
    seen = Counter()
    residual = Counter()
    visible = Counter()
    for hit in data:
        require(isinstance(hit, dict) and isinstance(hit.get("category"), str)
                and hit["category"] in CATEGORIES
                and integer(hit.get("start")) and integer(hit.get("end")) and hit["start"] < hit["end"]
                and {"residual", "literal_visible"} <= hit.keys(),
                f"Occurrence annotée invalide ({name}/{key}).")
        category = hit["category"]
        identifier = (category, hit["start"], hit["end"])
        require(identifier not in indexed, f"Occurrence annotée dupliquée ({name}/{key}).")
        states = (hit["residual"], hit["literal_visible"])
        require(all(type(v) is bool if exported else v is None for v in states),
                f"Témoins de fuite incohérents ({name}/{key}).")
        indexed[identifier] = states
        seen[category] += 1
        residual[category] += int(any(states))
        visible[category] += int(states[1] is True)
    # Detection may fail before populating report counters; gold witnesses
    # are still present and will be paired with the other revision below.
    if row["status"] != "error" or row["by_category"]:
        counters = row["by_category"]
        require(seen == Counter({label: item["gold"] for label, item in counters.items()
                                 if item["gold"]}),
                f"Le nombre de témoins ne correspond pas aux annotations ({name}/{key}).")
        for label, item in counters.items():
            n_causes = sum(item["residual_causes"].values())
            n_visible = item["literal_visible"]
            n_uncovered = item["residual"]
            require(visible[label] == n_visible
                    and max(n_uncovered, n_causes, n_visible) <= residual[label]
                    <= min(item["exported_gold"], n_uncovered + n_causes + n_visible),
                    f"Preuve par occurrence incompatible avec les résidus ({name}/{key}).")
    return indexed


def rows(report, name, require_occurrences=False):
    require(isinstance(report, dict) and type(report.get("version")) is int
            and report["version"] == 1, f"Version du rapport incompatible ({name}).")
    require(valid_string(report.get("revision"), REVISION), f"Révision Git non vérifiée ({name}).")
    require(valid_string(report.get("corpus_sha256"), SHA256), f"Corpus non épinglé ({name}).")
    require(report.get("profile") in ("smoke", "regression", "full")
            and valid_string(report.get("os"), TOKEN) and valid_string(report.get("arch"), TOKEN)
            and type(report.get("optimized")) is bool,
            f"Paramètres de qualification incomplets ({name}).")
    model = report.get("model_identity")
    required_pins = {"model_manifest_sha256", "ort_sha256"}
    require(isinstance(model, dict) and required_pins <= model.keys()
            and all(valid_string(k, TOKEN) and valid_string(v, SHA256) for k, v in model.items()),
            f"Empreintes des modèles ou du runtime manquantes ({name}).")
    data = report.get("rows")
    require(isinstance(data, list) and bool(data), f"Rapport vide ou manquant ({name}).")
    indexed = {}
    witnesses = {}
    for row in data:
        require(isinstance(row, dict) and valid_string(row.get("id"), TOKEN)
                and valid_string(row.get("corpus"), TOKEN), f"Identifiant de document invalide ({name}).")
        key = row["id"]
        require(key not in indexed, f"Identifiant de document dupliqué ({name}).")
        require(row.get("status") in STATUSES
                and all(type(row.get(field)) is bool for field in ("critical", "expected_review"))
                and all(field in row for field in ("exact_restore", "dictionary_integrity")),
                f"Statut ou garanties non renseignés ({name}/{key}).")
        for field in ("exact_restore", "dictionary_integrity"):
            value = row[field]
            require(type(value) is bool if row["status"] == "exported" else value is None,
                    f"Preuve de restauration ou d’intégrité incohérente ({name}/{key}).")
        for field in ("retained_checks", "retention_errors", "identity_pairs", "identity_merges"):
            require(integer(row.get(field)), f"Compteurs métier non renseignés ({name}/{key}).")
        require(row["retention_errors"] <= row["retained_checks"]
                and row["identity_merges"] <= row["identity_pairs"],
                f"Compteurs métier incohérents ({name}/{key}).")
        categories = row.get("by_category")
        require(isinstance(categories, dict), f"Catégories manquantes ({name}/{key}).")
        exported = row["status"] == "exported"
        for label, item in categories.items():
            require(label in CATEGORIES and isinstance(item, dict),
                    f"Catégorie non prise en charge ({name}/{key}).")
            require(all(integer(item.get(field))
                        for field in ("gold", "exported_gold", "residual", "literal_visible")),
                    f"Compteurs de confidentialité incomplets ({name}/{key}).")
            causes = item.get("residual_causes")
            require(isinstance(causes, dict) and causes.keys() == CAUSES
                    and all(integer(n) for n in causes.values()),
                    f"Causes de fuite invalides ({name}/{key}).")
            require(max(item["residual"], item["literal_visible"], sum(causes.values()))
                    <= item["exported_gold"]
                    and item["exported_gold"] == (item["gold"] if exported else 0),
                    f"Le dénominateur de protection est incohérent ({name}/{key}).")
        indexed[key] = row
        witnesses[key] = occurrence_witness(row, name, key, require_occurrences)
    return indexed, witnesses


def critical_vector(row, witness=None):
    """Residual count and full surfaces still visible, including risky combinations."""
    if row["status"] != "exported":
        return {}
    exposed = {}
    if witness is None:
        for label, item in row["by_category"].items():
            visible = item["literal_visible"]
            residual = max(item["residual"], visible, sum(item["residual_causes"].values()))
            if residual:
                exposed[label] = (residual, visible)
    else:
        for (label, _, _), (residual, visible) in witness.items():
            if residual or visible:
                a, b = exposed.get(label, (0, 0))
                exposed[label] = (a + 1, b + int(visible))
    # The first synthetic M7.1 corpus projected a known CNI under case_id
    # because the reference's enum lacked identity_card.
    direct = set(DIRECT_CRITICAL)
    if row["corpus"] in {"m71-identity-card", "m71-combined"}:
        direct.add("case_id")
    sensitive = set(exposed) if row["critical"] else exposed.keys() & direct
    contact = exposed.keys() & CONTACT
    if "person" in exposed and contact:
        sensitive.update(contact | {"person"})
    if row["corpus"] == "fr-pii-bench" and "date" in exposed:
        # FR-PII-Bench's projected date is specifically date of birth.
        paired = exposed.keys() & {"person", "address"}
        if paired:
            sensitive.update(paired | {"date"})
    return {category: exposed[category] for category in sensitive}


def protection_counts(data, witnesses):
    counts = dict.fromkeys(STATUSES, 0)
    counts.update(Counter(row["status"] for row in data.values()))
    counts["attempted"] = len(data)
    counts["protected_text_checks"] = sum(row["retained_checks"] for row in data.values()
                                          if row["status"] == "exported")
    counts["protected_text_losses"] = sum(row["retention_errors"] for row in data.values()
                                          if row["status"] == "exported")
    counts["critical_exports"] = sum(bool(critical_vector(row, witnesses[key]))
                                     for key, row in data.items())
    counts["clean_exports"] = sum(
        row["status"] == "exported" and not (
            any(any(hit) for hit in witnesses[key].values()) if witnesses[key] is not None else
            any(max(c["residual"], c["literal_visible"], sum(c["residual_causes"].values()))
                for c in row["by_category"].values()))
        for key, row in data.items())
    return counts


def evaluate(baseline, candidate, expected_sha=None, require_occurrences=False, expected_documents_sha=None):
    old_rows, old_witnesses = rows(baseline, "référence", require_occurrences)
    new_rows, new_witnesses = rows(candidate, "candidat", require_occurrences)
    for field in ("profile", "corpus_sha256", "model_identity", "optimized", "os", "arch"):
        require(baseline[field] == candidate[field], f"Rapports incomparables : {field}.")
    require(expected_sha is None or baseline["corpus_sha256"] == expected_sha,
            "L’empreinte de corpus ne correspond pas à la référence attendue.")
    require(old_rows.keys() == new_rows.keys(), "Identifiants de documents différents.")
    documents_sha = sha256(("\n".join(sorted(old_rows)) + "\n").encode("ascii")).hexdigest()
    require(expected_documents_sha is None or documents_sha == expected_documents_sha,
            "Ensemble des documents incomplet ou inattendu.")
    occurrence_modes = {w is not None for w in (*old_witnesses.values(), *new_witnesses.values())}
    require(len(occurrence_modes) == 1, "Preuves par occurrence partielles ou incompatibles.")
    occurrence_mode = True in occurrence_modes
    by_kind = []
    historical = Counter()
    cohorts = defaultdict(lambda: {"baseline": {}, "candidate": {}})
    for key, old in sorted(old_rows.items()):
        new = new_rows[key]
        for field in ("corpus", "critical", "expected_review", "retained_checks", "identity_pairs"):
            require(old[field] == new[field], f"Annotations incompatibles ({field}/{key}).")
        # A detect failure before any predictions has no per-category counts.
        # Its status always remains visible and a new error still fails below.
        if not any(r["status"] == "error" and not r["by_category"] for r in (old, new)):
            gold = [{k: c["gold"] for k, c in r["by_category"].items() if c["gold"] > 0}
                    for r in (old, new)]
            require(gold[0] == gold[1], f"Catégories annotées différentes ({key}).")

        old_export, new_export = (r["status"] == "exported" for r in (old, new))
        old_witness, new_witness = old_witnesses[key], new_witnesses[key]
        old_critical = critical_vector(old, old_witness)
        new_critical = critical_vector(new, new_witness)
        if occurrence_mode:
            require(old_witness.keys() == new_witness.keys(),
                    f"Identifiants des occurrences annotées différents ({key}).")
            increases = sorted({identifier[0] for identifier, now in new_witness.items()
                                if identifier[0] in new_critical and any(now)
                                and (not any(old_witness[identifier])
                                     or (now[1] and not old_witness[identifier][1]))})
        else:
            increases = sorted(label for label, counts in new_critical.items()
                               if any(after > before for before, after in
                                      zip(old_critical.get(label, (0, 0)), counts)))
        if old_critical:
            historical["critical_baseline"] += 1
            if new_export and new_critical and not increases:
                historical["critical_unworsened_exports"] += 1
            if new_export and not new_critical:
                historical["critical_resolved"] += 1
        if new["status"] == old["status"] == "error":
            historical["unchanged_technical_errors"] += 1
        if new["status"] == old["status"] == "guard_blocked":
            historical["unchanged_guard_blocks"] += 1

        flags = {}
        if new_critical and not old_export:
            flags["critical_new_export"] = sorted(new_critical)
        if old_export and new_export and increases:
            flags["critical_regression"] = increases
        if new_export:
            if not new["exact_restore"]:
                flags["restoration_failure"] = []
            if not new["dictionary_integrity"]:
                flags["dictionary_integrity_failure"] = []
            if new["expected_review"]:
                flags["review_bypassed"] = []
            if new["retention_errors"] > old["retention_errors"]:
                flags["protected_text_regression"] = []
            if new["identity_merges"] > old["identity_merges"]:
                flags["identity_merge_regression"] = []
        if old_export and not new_export:
            flags["export_coverage_loss"] = []
        if new["status"] == "error" and old["status"] != "error":
            flags["technical_regression"] = []
        if flags:
            by_kind.append({"id": key, "corpus": new["corpus"], "rules": flags})
        cohorts[new["corpus"]]["baseline"][key] = old
        cohorts[new["corpus"]]["candidate"][key] = new
    return {
        "schema_version": 1,
        "passed": not by_kind,
        "evidence_level": "occurrence" if occurrence_mode else "legacy_category_counts",
        "reference": baseline["revision"],
        "candidate": candidate["revision"],
        "corpus_sha256": baseline["corpus_sha256"],
        "document_set_sha256": documents_sha,
        "model_identity": baseline["model_identity"],
        "coverage": {"baseline": protection_counts(old_rows, old_witnesses),
                     "candidate": protection_counts(new_rows, new_witnesses)},
        "by_corpus": {
            corpus: {"baseline": protection_counts(cohort["baseline"], old_witnesses),
                     "candidate": protection_counts(cohort["candidate"], new_witnesses)}
            for corpus, cohort in sorted(cohorts.items())},
        "historical": dict(historical),
        "blocking_counts": dict(sorted(Counter(rule for case in by_kind for rule in case["rules"]).items())),
        "blocking_documents": by_kind,
    }


def markdown(result):
    verdict = "PASS" if result["passed"] else "FAIL"
    lines = ["# Non-régression de confidentialité M7", "", f"**{verdict}**", ""]
    if "invalid_evidence" in result:
        return "\n".join(lines + [result["invalid_evidence"], ""])
    if result["evidence_level"] != "occurrence":
        lines += ["Comparaison historique par compteurs uniquement. Un échange de fuites "
                  "au sein d’une même catégorie ne peut pas être détecté.", ""]
    lines += [
        f"Référence : `{result['reference']}`. Candidat : `{result['candidate']}`.", "",
        "| Corpus | Tentés | Exportés | Sans résidu annoté | Revues | Gardes | Erreurs | Fuites critiques observées | Pertes métier / contrôles |",
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|",
    ]
    for group, coverage in {"Ensemble": result["coverage"], **result["by_corpus"]}.items():
        a, b = coverage["baseline"], coverage["candidate"]
        fields = ["attempted", "exported", "clean_exports", "review_required",
                  "guard_blocked", "error", "critical_exports"]
        values = [f"{a[k]} → {b[k]}" for k in fields]
        values.append(f"{a['protected_text_losses']}/{a['protected_text_checks']} → "
                      f"{b['protected_text_losses']}/{b['protected_text_checks']}")
        lines.append("| " + " | ".join([group, *values]) + " |")
    lines += ["", "Insuffisances historiques et écarts bloquants sont comptés séparément. "
              "Une revue ou une garde n’est pas assimilée à un export protégé.", ""]
    for code, count in result["blocking_counts"].items():
        lines.append(f"- **{RULES[code]}** : {count} document(s).")
    if result["blocking_documents"]:
        lines += ["", "Les identifiants techniques et les catégories sont dans le rapport JSON."]
    lines += ["", f"Fuites critiques déjà présentes en référence : "
              f"{result['historical'].get('critical_baseline', 0)} document(s).", ""]
    return "\n".join(lines)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--json", type=Path, required=True)
    parser.add_argument("--markdown", type=Path, required=True)
    parser.add_argument("--expect-corpus-sha256")
    parser.add_argument("--expect-document-set-sha256",
                        help="SHA-256 of sorted ASCII IDs separated and terminated by LF")
    parser.add_argument("--require-occurrences", action="store_true",
                        help="fail if exact per-annotation evidence is missing (required in CI)")
    args = parser.parse_args(argv)
    try:
        require(args.expect_corpus_sha256 is None or valid_string(args.expect_corpus_sha256, SHA256),
                "Empreinte de corpus attendue invalide.")
        require(args.expect_document_set_sha256 is None or valid_string(args.expect_document_set_sha256, SHA256),
                "Empreinte de l’ensemble de documents attendue invalide.")
        result = evaluate(load_report(args.baseline), load_report(args.candidate),
                          args.expect_corpus_sha256, args.require_occurrences, args.expect_document_set_sha256)
        status = 0 if result["passed"] else 1
    except (OSError, UnicodeError, json.JSONDecodeError):
        result = {"schema_version": 1, "passed": False, "invalid_evidence": "Rapport absent ou illisible."}
        status = 2
    except ValueError as exc:
        result = {"schema_version": 1, "passed": False, "invalid_evidence": str(exc)}
        status = 2
    try:
        outputs = (args.json.resolve(), args.markdown.resolve())
        require(len(set(outputs)) == len(outputs)
                and set(outputs).isdisjoint({args.baseline.resolve(), args.candidate.resolve()}),
                "Les rapports doivent être écrits dans des fichiers distincts des entrées.")
        args.json.write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        args.markdown.write_text(markdown(result), encoding="utf-8")
    except (OSError, ValueError):
        print("M7 confidentialité : impossible d’écrire le verdict.", file=sys.stderr)
        return 2
    print(markdown(result), end="")
    return status


if __name__ == "__main__":
    sys.exit(main())
