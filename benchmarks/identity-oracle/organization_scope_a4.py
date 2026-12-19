#!/usr/bin/env python3
"""Public ACC V2 organization geometry/legal marker audit, no model."""
import argparse
from collections import Counter, defaultdict
import gzip
import hashlib
import json
from pathlib import Path
import re

CAPTURE = "ac12d86e88c09a85245721f52731699e209a8e62f9ccfadf94ec86e1ffa5a6c9"
FORM = re.compile(r"(?<!\w)(?:SASU|SARL|SAS|EURL|SA|SCI|SELARL|SELAS|SCOP|SNC|SIREN|SIRET|RCS|société (?:anonyme|par actions simplifiée|à responsabilité limitée|civile immobilière|en nom collectif)|entreprise unipersonnelle à responsabilité limitée|association (?:loi de 1901|déclarée))(?!\w)")
CID_TEXT = re.compile(r"(?<!\w)(?:siren|siret|registre du commerce|numéro [dD][’']immatriculation)(?!\w)", re.I)


def sha(b):
    return hashlib.sha256(b).hexdigest()


def inspect(raw, refs, native):
    org = [r for r in refs if r["category"] == "organization" and r.get("identity")
           and not r.get("possible_identities")]
    cid = [r for r in refs if r["category"] in {"siren", "siret", "company_registration_number", "tax_id"}]
    positions = {(r["start"], r["end"]) for r in native if r["label"] in {"organization_name", "company_name"}}
    exact = [r for r in org if (r["start"], r["end"]) in positions]
    counts = Counter((r["identity"], r["surface"], r.get("form", "unspecified")) for r in exact)
    owners_by_surface = defaultdict(set)
    for r in org:
        owners_by_surface[r["surface"]].add(r["identity"])
    text = raw.decode("utf-8")
    return {
        "exact": len(exact),
        "owners": len({r["identity"] for r in exact}),
        "complete_forms_gold": sum(r.get("form") == "full" for r in exact),
        "complete_forms_in_repeated_strings": sum(v for (_, _, form), v in counts.items() if form == "full" and v > 1),
        "repeated_complete_excess": sum(v - 1 for (_, _, form), v in counts.items() if form == "full"),
        "repeated_other_excess": sum(v - 1 for (_, _, form), v in counts.items() if form != "full"),
        "distinct_graphies_beyond_owner": len(counts)-len({o for o, _, _ in counts}),
        "shared_spelling_different_owners": sum(len(ids) > 1 for ids in owners_by_surface.values()),
        "formal_legal_marker_inventory": len(FORM.findall(text)),
        "registration_marker_inventory": len(CID_TEXT.findall(text)),
        "annotated_cid_rows": len(cid),
        "native_cid_label_rows": sum(any(q in r["label"] for q in (
            "siren", "siret", "tax", "registration", "business_id", "legal_entity_id", "company_id"
        )) for r in native),
        "annotated_cid_overlap": sum(any(x["start"] < r["end"] and r["start"] < x["end"] for x in cid) for r in exact),
        "annotated_cid_adjacency_40_bytes": sum(any(
            0 <= x["start"] - r["end"] <= 40 or 0 <= r["start"] - x["end"] <= 40 for x in cid
        ) for r in exact),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--capture", type=Path, required=True)
    parser.add_argument("--corpus", type=Path, required=True)
    args = parser.parse_args()
    raw_capture = args.capture.read_bytes()
    if args.capture.suffix == ".gz":
        raw_capture = gzip.decompress(raw_capture)
    if sha(raw_capture) != CAPTURE:
        raise ValueError("fixed public ACC capture only")
    capture = json.loads(raw_capture)
    manifest = (args.corpus / "manifest.json").read_bytes()
    if sha(manifest) != capture["corpus_manifest_sha256"]:
        raise ValueError("unbound corpus")
    out = {}
    totals = Counter()
    for i, (doc, row) in enumerate(zip(capture["documents"], json.loads(manifest)["documents"], strict=True), 1):
        key = f"ACC-{i:02}"
        txt = (args.corpus / (key + ".txt")).read_bytes()
        annotation = (args.corpus / (key + ".json")).read_bytes()
        if doc["id"] != key or row["id"] != key or sha(txt) != doc["source_sha256"] or sha(annotation) != row["ground_truth_sha256"]:
            raise ValueError("source/reference identity differs")
        result = inspect(txt, json.loads(annotation)["spans"], doc["entities"])
        out[key] = result
        totals.update(result)
    if len(out) != 6:
        raise ValueError("required six public documents")
    print(json.dumps({"scope": "public_ACC_V2", "documents": out, "totals": totals}, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
