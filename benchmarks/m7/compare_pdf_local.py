"""Private, aggregate comparison of the two frozen M7.2/M7.2.1 Windows runs."""
import argparse
import collections
from hashlib import sha256
import json
from pathlib import Path
import re


BASELINE = (
    "28e0d09f5611104b5783a67bf12701eefac2dcb9",
    "20c118d82437e6dc94d560d91396b5f1fc74c12c",
)
CANDIDATE = (
    "0cab16cfbcd3b96280a62de74658efaf439ac521",
    "13d94f0aa43df4106bdf959cd71c21662c8540da",
)
COMMON_SHA256 = (
    "manifest_sha256",
    "harness_source_sha256",
    "ort_sha256",
    "model_assets_sha256",
    "pdfium_dll_sha256",
    "run_environment_sha256",
)
INDIVIDUAL_SHA256 = ("worker_exe_sha256", "probe_exe_sha256")
CASES = {
    "intake_refused", "render_refused", "ocr_review_blocked", "review", "guard",
    "no_substitutions", "error", "exported",
}
PAGE_STATES = {"generated", "strict_native", "review_blocked", "preview_refused", "not_observed"}
RESTORE_CHECKS = (
    "artifact_matches_preview",
    "restores_exact_projection",
    "artifact_verified_after_reopen",
    "restores_after_reopen",
)
RESIDUE_FIELDS = (
    "original_mentions_visible_after_export",
    "extracted_mentions_visible_after_export",
)
DECIMAL_REFERENCE = ("reference_decimals", "extracted_decimals_matching", "extracted_decimals_extra")
DECIMAL_EXPORT = ("exported_decimals_matching", "exported_decimals_extra")


def _require(condition, label):
    if not condition:
        raise ValueError(f"Comparaison refusée : {label}.")


def _number(value):
    return type(value) is int and value >= 0


def _hex(value, length=64):
    return isinstance(value, str) and re.fullmatch(rf"[0-9a-f]{{{length}}}", value) is not None


def _fields(row, names, predicate):
    return all(key in row and predicate(row[key]) for key in names)


def _json_object(pairs):
    result = dict(pairs)
    _require(len(pairs) == len(result), "clés JSON dupliquées")
    return result


def load(path):
    # No partial/truncated fallback, no document bytes consumed from reports.
    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=_json_object)


def _validate_page(page, index, row):
    _require(isinstance(page, dict), "ligne de page invalide")
    _require(_number(page.get("page_index")) and page["page_index"] == index, "numérotation des pages")
    state = page.get("status")
    _require(isinstance(state, str) and state in PAGE_STATES and type(page.get("covered")) is bool,
             "état de page inconnu")
    _require("scope_sha256" in page and "projection_sha256" in page, "preuve de page absente")
    scope = page["scope_sha256"]
    projection = page["projection_sha256"]
    if page["covered"]:
        _require(state in {"generated", "strict_native"}, "couverture contradictoire")
        expected_scope = sha256(
            f'm7-pdf-page-v2\0{row["source_sha256"]}\0{row["annotation_sha256"]}\0{index}'.encode("ascii")
        ).hexdigest()
        _require(scope == expected_scope and _hex(projection), "empreinte de page hors de la portée déclarée")
    else:
        _require(scope is None and (projection is None or _hex(projection)), "portée de page non couverte")
    for field in ("recognized_lines", "recognized_chars"):
        _require(field in page and (page[field] is None or _number(page[field])), "mesure de page invalide")
    for field in ("reading_notices", "structure_notices"):
        notices = page.get(field)
        _require(isinstance(notices, list) and all(isinstance(item, str) for item in notices),
                 "avis de page non structuré")


def _validate_evidence(row):
    evidence = row.get("extraction")
    exported = row["status"] == "exported"
    if evidence is None and not exported:
        return
    _require(isinstance(evidence, dict), "mesures d’extraction absentes")
    _require(_fields(evidence, ("reference_chars", "reference_words", "pii_mentions",
                                 "extraction_missing") + DECIMAL_REFERENCE, _number), "métriques d’extraction invalides")
    mentions = row["source_mentions"]
    missing = evidence["extraction_missing"]
    _require(evidence["pii_mentions"] == mentions and missing <= mentions, "dénominateur annoté incohérent")
    _require(_fields(evidence, ("character_edits", "word_edits"), lambda n: n is None or _number(n)),
             "métriques CER/WER invalides")
    _require(evidence["extracted_decimals_matching"] <= evidence["reference_decimals"],
             "dénominateur des décimaux extraits incohérent")
    export_fields = RESIDUE_FIELDS + DECIMAL_EXPORT
    if exported:
        if (row["artifact_matches_preview"] is False
                and row["artifact_verified_after_reopen"] is False
                and all(key in evidence and evidence[key] is None for key in export_fields)):
            # An artifact was published, but could not be read: count the
            # explicit failure, never treat an unknown residue count as zero.
            return
        _require(_fields(evidence, export_fields, _number), "mesures d’export absentes")
        _require(evidence["exported_decimals_matching"] <= evidence["reference_decimals"],
                 "dénominateur des décimaux exportés incohérent")
        original, extracted = (evidence[key] for key in RESIDUE_FIELDS)
        _require(extracted <= min(original, mentions - missing) and original <= mentions,
                 "dénominateur des résidus incohérent")
    else:
        _require(all(key in evidence and evidence[key] is None for key in export_fields),
                 "métriques de sortie déclarées sans export")


def _validate(report, revision):
    _require(isinstance(report, dict), "objet rapport attendu")
    _require(
        type(report.get("schema")) is int and report["schema"] == 2
        and report.get("synthetic_only") is False
        and report.get("worker_pinned") is True
        and report.get("exact_surface_case_sensitive") is True
        and report.get("observable") == "durable_txt_export_native_dpapi"
        and report.get("review_mode") == "automatic_no_decisions",
        "schéma/protocole local incompatible ou ancien",
    )
    _require((report.get("source_commit"), report.get("source_tree")) == revision,
             "commit et arbre source ne correspondent pas à la paire figée")
    _require(_hex(report.get("harness_commit"), 40), "commit du banc de test invalide")
    _require(_fields(report, COMMON_SHA256 + INDIVIDUAL_SHA256, _hex), "provenance incomplète")
    profile = report.get("run_profile")
    _require(isinstance(profile, str) and re.fullmatch(r"[A-Za-z0-9._-]{1,48}", profile), "profil invalide")
    rows = report.get("cases")
    _require(isinstance(rows, list) and 0 < len(rows) <= 128 and
             _number(report.get("documents")) and report["documents"] == len(rows), "nombre de cas invalide")
    for index, row in enumerate(rows):
        _require(isinstance(row, dict) and _number(row.get("case_index")) and row["case_index"] == index,
                 "ordonnancement des cas invalide")
        status = row.get("status")
        _require(isinstance(status, str) and status in CASES, "état du document inconnu")
        _require(type(row.get("unexpected_artifact")) is bool and
                 not (status == "exported" and row["unexpected_artifact"]), "état de publication incohérent")
        _require(_fields(row, ("source_sha256", "annotation_sha256"), _hex), "provenance d’un cas invalide")
        _require(_number(row.get("source_mentions")), "nombre de mentions non annoté")
        _require("expected_pages" in row and isinstance(row.get("pages"), list), "décompte des pages absent")
        count = row["expected_pages"]
        if count is None:
            _require(not row["pages"], "pages revendiquées sans dénominateur")
        else:
            _require(_number(count) and count > 0 and len(row["pages"]) == count, "rapport de pages tronqué")
        for page_index, page in enumerate(row["pages"]):
            _validate_page(page, page_index, row)
        projection = row.get("projection_sha256")
        _require(projection is None or _hex(projection), "empreinte de projection invalide")
        if row["status"] == "exported":
            _require(_hex(projection), "export sans empreinte de projection")
            _require(_fields(row, RESTORE_CHECKS, lambda mark: type(mark) is bool),
                     "preuves d’intégrité/restauration absentes")
        _validate_evidence(row)
    exports = sum(row["status"] == "exported" for row in rows)
    # A recorded nonzero run may still contain useful aggregate evidence, but
    # never silently upgrades to a fully qualified campaign.
    _require(_number(report.get("exported")) and report["exported"] == exports, "total d’exports incohérent")
    failures = report.get("failures")
    _require(_number(failures) and failures <= len(rows), "total d’échecs incohérent")
    end = report.get("process_exit_code")
    _require(_number(end) and (end == 0) == (failures == 0 and exports > 0), "statut d’exécution incohérent")
    expected_failures = sum(
        row["status"] == "error" or row["unexpected_artifact"] or (
            row["status"] == "exported" and not all(row[key] for key in RESTORE_CHECKS)
        ) for row in rows
    )
    _require(failures == expected_failures, "échecs déclarés différents des preuves par cas")
    return rows


def _scope(row):
    if row["expected_pages"] is None or not all(page["covered"] for page in row["pages"]):
        return None
    return tuple((page["scope_sha256"], page["projection_sha256"]) for page in row["pages"])


def _reason(a, b):
    if not all(row[key] for row in (a, b) for key in RESTORE_CHECKS):
        return "preuve_integrite_ou_restauration_echouee"
    sa, sb = _scope(a), _scope(b)
    if sa is None or sb is None:
        return "couverture_incomplete_ou_indemontrable"
    if len(sa) != len(sb) or any(x[0] != y[0] for x, y in zip(sa, sb)):
        return "portee_de_pages_differente"
    if a["projection_sha256"] != b["projection_sha256"] or any(x[1] != y[1] for x, y in zip(sa, sb)):
        # Equal totals on a changed transcript cannot prove that the *same*
        # annotated mentions survived recognition. Do not attribute this
        # candidate's observed residues to the pseudonymization changes.
        return "projection_reconnue_differente"
    ae, be = a["extraction"], b["extraction"]
    if any(ae[k] is None or be[k] is None for k in ("character_edits", "word_edits")):
        return "mesures_non_eligibles"
    for field in ("reference_chars", "reference_words", "pii_mentions", "extraction_missing",
                  "character_edits", "word_edits") + DECIMAL_REFERENCE:
        _require(ae[field] == be[field], "mesures incompatibles sur une projection identique")
    return None


def _describe(row):
    evidence = row.get("extraction")
    return {
        "statut": row["status"],
        "pages_attendues": row["expected_pages"],
        "pages_couvertes": sum(page["covered"] for page in row["pages"]),
        "mentions_annotees": row["source_mentions"],
        "mentions_absentes_de_la_projection": None if evidence is None else evidence["extraction_missing"],
        "residus_exacts": None if evidence is None else evidence[RESIDUE_FIELDS[0]],
        "residus_exacts_parmi_mentions_reconnues": None if evidence is None else evidence[RESIDUE_FIELDS[1]],
        "restaure_apres_reouverture": row.get("restores_after_reopen") if row["status"] == "exported" else None,
        "artefact_inattendu": row["unexpected_artifact"],
        # These token counts cannot demonstrate preservation of table
        # positions, signs contextualized by labels, or correct association.
        "decimaux_presence_exacte_sans_association": None if evidence is None else {
            "reference": evidence["reference_decimals"],
            "extraits_correspondants": evidence["extracted_decimals_matching"],
            "extraits_supplementaires": evidence["extracted_decimals_extra"],
            "exportes_correspondants": evidence["exported_decimals_matching"],
            "exportes_supplementaires": evidence["exported_decimals_extra"],
        },
    }


def _campaign(report, rows):
    exports = [row for row in rows if row["status"] == "exported"]
    return {
        "documents": len(rows),
        "exported": len(exports),
        "failures": report["failures"],
        "process_exit_code": report["process_exit_code"],
        "artefacts_inattendus": sum(row["unexpected_artifact"] for row in rows),
        "pages_totales_connues": sum(row["expected_pages"] or 0 for row in rows),
        "documents_nombre_pages_inconnu": sum(row["expected_pages"] is None for row in rows),
        "pages_couvertes": sum(page["covered"] for row in rows for page in row["pages"]),
        "exports_avec_couverture_complete": sum(_scope(row) is not None for row in exports),
        "restauration": {
            "exports": len(exports),
            "exacte_avant_reouverture": sum(row["restores_exact_projection"] for row in exports),
            "exacte_apres_reouverture": sum(row["restores_after_reopen"] for row in exports),
            "artefact_verifie_apres_reouverture": sum(row["artifact_verified_after_reopen"] for row in exports),
        },
    }


def compare(before, after):
    left = _validate(before, BASELINE)
    right = _validate(after, CANDIDATE)
    for key in COMMON_SHA256 + ("harness_commit", "run_profile"):
        _require(before[key] == after[key], f"{key} diffère entre les deux runs")
    _require(len(left) == len(right), "cas présents différents")
    transitions = collections.Counter()
    comparable, noncomparable, candidate_only, baseline_only, neither = [], [], [], [], []
    for a, b in zip(left, right):
        _require(all(a[key] == b[key] for key in ("source_sha256", "annotation_sha256", "source_mentions")),
                 "source ou annotations d’un cas différentes")
        transitions[f'{a["status"]} -> {b["status"]}'] += 1
        detail = {"case_index": a["case_index"], "avant": _describe(a), "apres": _describe(b)}
        if a["status"] == b["status"] == "exported":
            reason = _reason(a, b)
            if reason:
                noncomparable.append({**detail, "raison": reason})
            else:
                comparable.append(detail)
        elif b["status"] == "exported":
            candidate_only.append(detail)
        elif a["status"] == "exported":
            baseline_only.append(detail)
        else:
            neither.append(detail)

    def totals(rows):
        return {
            "mentions_annotees": sum(row["avant"]["mentions_annotees"] for row in rows),
            "mentions_reconnues": sum(row["avant"]["mentions_annotees"] -
                                      row["avant"]["mentions_absentes_de_la_projection"] for row in rows),
            "avant": sum(row["avant"]["residus_exacts"] for row in rows),
            "apres": sum(row["apres"]["residus_exacts"] for row in rows),
            "avant_parmi_mentions_reconnues": sum(row["avant"]["residus_exacts_parmi_mentions_reconnues"] for row in rows),
            "apres_parmi_mentions_reconnues": sum(row["apres"]["residus_exacts_parmi_mentions_reconnues"] for row in rows),
        }
    valid = totals(comparable) if comparable else None
    return {
        "schema": 2,
        "documents": len(left),
        "transitions": dict(sorted(transitions.items())),
        "avant": _campaign(before, left),
        "apres": _campaign(after, right),
        "exports_communs": len(comparable) + len(noncomparable),
        "exports_communs_comparables": len(comparable),
        "exports_communs_non_comparables": noncomparable,
        "exports_candidat_uniquement": candidate_only,
        "exports_reference_uniquement": baseline_only,
        "cas_non_exportes": neither,
        "cas_comparables": comparable,
        "residus_exacts_couverture_equivalente": valid,
        "delta_residus_exacts_exports_communs": None if valid is None else valid["apres"] - valid["avant"],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    if any(p.resolve().is_relative_to(root) for p in (args.baseline, args.candidate, args.output)):
        parser.error("Conservez les rapports privés hors du dépôt.")
    try:
        result = compare(load(args.baseline), load(args.candidate))
        with args.output.open("x", encoding="utf-8") as output:
            json.dump(result, output, ensure_ascii=False, indent=2)
            output.write("\n")
    except (OSError, ValueError, KeyError, TypeError) as err:
        # OSError messages can include private document/report paths.
        parser.error("Lecture/écriture des rapports impossible." if isinstance(err, OSError) else str(err))


if __name__ == "__main__":
    main()
