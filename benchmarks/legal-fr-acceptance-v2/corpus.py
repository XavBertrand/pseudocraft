#!/usr/bin/env python3
"""Generate and validate the dense, fully fictional French legal acceptance corpus."""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import importlib.util
import json
from pathlib import Path
import re
import sys

from dense_dossiers import EXPERT, EXTRAS, FAMILY, LABOR, NOTES, ORGS, PEOPLE

ROOT = Path(__file__).resolve().parent
V1 = ROOT.parent / "legal-fr-acceptance"
VERSION = 2


def load_v1():
    spec = importlib.util.spec_from_file_location("legal_acceptance_v1", V1 / "corpus.py")
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    sys.path.insert(0, str(V1))
    try:
        spec.loader.exec_module(module)
    finally:
        sys.path.remove(str(V1))
    return module


base = load_v1()
canon_pages = base.source_pages
must = base.must
digest = base.digest

MONTH = ("février", "mars", "avril")


def numeric_context(style: int, index: int, piece: str) -> str:
    amount = f"{(index + 2) * (31 + style * 7)},00 €"
    code = ("82", "31", "09")[index % 3]
    if style == 0:
        return f"Le poste est isolé à [[B|{amount}]] dans le relevé de paie. Le numéro [[B|{code}]] est imprimé dans la colonne du département."
    if style == 1:
        return (
            f"Le folio {index+1:02d} et la rubrique [[B|{index+3:02d}]] mentionnent le département [[B|{code}]]. "
            f"Le montant de [[B|{amount}]] demeure hors du dispositif."
        )
    return f"Le poste de [[B|{amount}]] figure sous le lot [[B|{code}]], non sous le nom du prestataire. La cote technique reste distincte du coût déclaré pour cette pièce."


def dense_pages(title: str, raw: str, style: int | None) -> list[str]:
    if style is None:
        return canon_pages(title, raw, None)
    pages = []
    rare = ({"huissiere", "inspectrice"}, {"pedagogue", "accueil", "travail"}, {"laborantin", "garant"})[style]
    seen_rare = set()
    for index, page in enumerate(canon_pages(title, raw, None)):
        people = PEOPLE[style]
        orgs = ORGS[style]
        note = NOTES[style][index]

        def mark(kind, directory, entry_number, exact=False):
            owner, preferred, *variants = directory[entry_number]
            choices = (preferred,) * 2 + tuple(variants)
            variant = preferred if exact else choices[(index * 5 + entry_number) % len(choices)]
            roles = {
                "adjoint": " (adjoint au quai)", "prevention": " (chargée de prévention)",
                "temoin-a": " (régisseur)", "temoin-b": " (témoin des remises)",
                "registre-a": " (gardien des scellés)", "registre-b": " (technicienne du contrôle)",
            }
            return f"[[{kind}:{owner}|{variant}]]" + (roles.get(owner, "") if kind == "P" else "")

        def p(n):
            key = people[n][0]
            if key in seen_rare:
                # After the rare witness's single appearance, recur to a
                # regular participant, rather than uniform roster cycling.
                frequent = [k for k in range(2, len(people)) if people[k][0] not in rare]
                n = frequent[(index * 2 + n) % len(frequent)]
            elif key in rare:
                seen_rare.add(key)
            return mark("P", people, n, exact=(n == 0 and index % 4 == 0))
        o = lambda n: mark("O", orgs, n, exact=(index % 4 == 0))
        # Named authors/recipients differ from page to page. Exceptions encode
        # exact homonyms with known roles (and a genuinely ambiguous signature).
        if style == 0:
            secondary = 1 + index % (len(people) - 1)
            tertiary = 1 + (index + 4) % (len(people) - 1)
            quaternary = 1 + (index + 8) % (len(people) - 1)
            args = dict(a=p(0), b=p(secondary), c=p(tertiary) if index % 3 == 2 else "le service",
                        d=p(quaternary), e="la personne qui a reçu la copie",
                        x=o(index % len(orgs)), y=o((index + 3) % len(orgs)))
            chosen = LABOR[:4] if index % 2 == 0 else LABOR[4:]
        elif style == 1:
            actor = lambda n: p(2 + (index + n) % (len(people) - 2))
            args = dict(a=p(0), b=p(1), c=actor(0), d=actor(4), e=actor(7), f=actor(10), g=actor(14),
                        x=o(index % len(orgs)), y=o((index + 3) % len(orgs)))
            chosen = FAMILY[:5] if index % 2 == 0 else FAMILY[5:]
        else:
            args = dict(a=p(0 if index % 2 == 0 else 1), b=p(2 + index % (len(people) - 2)),
                        c=p(2 + (index + 5) % (len(people) - 2)),
                        x=o(index % len(orgs)), y=o((index + 5) % len(orgs)))
            chosen = EXPERT[:3] if index % 2 == 0 else EXPERT[3:]
        args.update(piece=note[0], fact=note[1], record=f"repère [[B|{'TFC'[style]}-{index+1:02d}]]",
                    date=f"[[B|{index+2} {MONTH[style]} 2025]]",
                    later=f"[[B|{index+3} {MONTH[style]} 2025]]")
        paragraphs = []
        for j, fmt in enumerate(chosen):
            local_args = dict(args)
            if style == 0 and index % 2 and j == len(chosen)-1:
                local_args["a"] = "la salariée"
            if style == 1 and index % 2 == 0 and j == len(chosen)-1:
                local_args["c"] = "le secrétariat"
            paragraphs.append(fmt.format_map(local_args))
        index_ref = f"Pièce [[B|{'TFC'[style]}-{index+1:02d}]]"
        supplementation = [index_ref, *paragraphs]
        if style != 0 or index % 2 == 0:
            supplementation.append(numeric_context(style, index, note[0]))
        if (style, index) in EXTRAS:
            supplementation.append(EXTRAS[style, index])
        pages.append(page + "\n" + base.annotate_prose("\n\n".join(supplementation) + "\n"))
    return pages


def form_for(variant: str, official: str, category: str) -> str:
    if official.casefold() == variant.casefold():
        return "full"
    if category == "organization":
        return "variant"
    if variant in official.split()[:1]:
        return "given"
    if variant.casefold() == official.partition(" ")[2].casefold():
        return "surname"
    if re.match(r"^(?:[^\W\d_]\.-?)+\s", variant):
        return "initials"
    if official.partition(" ")[2].casefold() + " " + official.split()[0].casefold() == variant.casefold():
        return "reversed"
    return "variant"


LIMITS = ((5000, 6000, 180, 230, 12, 18, 5, 10),
          (6500, 7500, 280, 350, 15, 25, 5, 10),
          (4500, 5500, 120, 180, 10, 15, 10, 15))


def artifacts() -> dict[str, bytes]:
    v1_files = base.artifacts()
    v1_manifest = json.loads(v1_files["manifest.json"])
    must(v1_files["manifest.json"] == (V1 / "manifest.json").read_bytes(),
         "The pinned v1 corpus is not the committed original")
    base.source_pages = dense_pages
    result = {}
    manifest_rows = []
    try:
        for index, case in enumerate(base.CASES):
            doc, title, family, source, style = case
            txt_name, gold_name, pdf_name = f"{doc}.txt", f"{doc}.json", f"{doc}.pdf"
            if style is None:
                for name in (txt_name, gold_name, pdf_name):
                    result[name] = v1_files[name]
                manifest_rows.append({**v1_manifest["documents"][index], "reused_from": "v1"})
                continue
            txt, gold, pdf = base.parse_case(doc, title, family, source, style)
            gold["version"] = VERSION
            people, orgs = {}, {}
            counts = Counter(m["identity"] for m in gold["spans"] if "identity" in m)
            principal = PEOPLE[style][0][0]
            secondary = PEOPLE[style][1][0]
            roster = {x[0]: x[1] for x in PEOPLE[style] + ORGS[style]}
            for owner, info in gold["identities"].items():
                (people if info["category"] == "person" else orgs)[owner] = counts[owner]
            for span in gold["spans"]:
                owner = span.get("identity")
                if owner in roster:
                    span["form"] = form_for(span["surface"], roster[owner], span["category"])
            spans = Counter(m["status"] for m in gold["spans"])
            pages = gold["pages"]
            words = sum(p["words"] for p in pages)
            w0, w1, s0, s1, p0, p1, o0, o1 = LIMITS[style]
            sizes = dict(words=words, sensitive=spans["sensitive"], people=len(people), orgs=len(orgs),
                         principal=people[principal], secondary=people[secondary], preserve=spans["preserve"])
            must(w0 <= words <= w1 and s0 <= spans["sensitive"] <= s1 and
                 p0 <= len(people) <= p1 and o0 <= len(orgs) <= o1,
                 f"{doc}: density envelope not met ({sizes})")
            if style == 0:
                must(50 <= people[principal] <= 70, f"{doc}: principal concentration {sizes}")
            if style == 1:
                must(80 <= people[principal] <= 120 and 50 <= people[secondary] <= 80 and
                     210 <= spans["preserve"] <= 290, f"{doc}: family concentration {sizes}")
            gaps = defaultdict(list)
            for span in gold["spans"]:
                if "identity" in span:
                    gaps[span["identity"]].append(span["start"])
            longest = max(g[-1]-g[0] for g in gaps.values())
            must(longest >= 20_000, f"{doc}: no long-distance witness")
            result.update({txt_name: txt, gold_name: base.encode(gold), pdf_name: pdf})
            manifest_rows.append(dict(
                id=doc, txt=txt_name, annotation=gold_name, pdf=pdf_name, pages=len(pages), words=words,
                family=family, sha256=digest(txt), ground_truth_sha256=digest(result[gold_name]),
                pdf_sha256=digest(pdf), counts=dict(spans), critical=sum(m["critical"] for m in gold["spans"]),
                principal=people[principal], secondary=people[secondary],
                people=len(people), organizations=len(orgs),
                identity_ambiguous=sum("possible_identities" in m for m in gold["spans"]),
                max_same_identity_distance_bytes=longest,
            ))
    finally:
        base.source_pages = canon_pages
    result["manifest.json"] = base.encode(dict(
        version=VERSION, complete_sensitivity=True, documents=manifest_rows,
        sources={path.name: digest(path.read_bytes()) for path in (ROOT/"corpus.py", ROOT/"dense_dossiers.py")},
        v1_manifest_sha256=digest(v1_files["manifest.json"]),
    ))
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("build", "check", "seal"))
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    generated = artifacts()
    if args.action == "seal":
        must(args.out is None, "--out is not allowed for seal")
        (ROOT / "manifest.json").write_bytes(generated["manifest.json"])
        return
    must(args.out is not None, "--out required")
    root = args.out.resolve()
    must(not root.is_relative_to(ROOT) and not root.is_relative_to(V1), "output must be outside source corpus")
    must((ROOT / "manifest.json").read_bytes() == generated["manifest.json"], "Published manifest differs")
    if args.action == "build":
        root.mkdir(parents=True, exist_ok=False)
        for name, value in generated.items():
            (root/name).write_bytes(value)
    must({p.name for p in root.iterdir()} == set(generated), "Unexpected/missing generated artifacts")
    for name, value in generated.items():
        must((root/name).read_bytes() == value, f"Artifact changed: {name}")
    print("OK: dense fictional legal acceptance corpus; six TXT/JSON/PDF triplets verified")


if __name__ == "__main__":
    main()
