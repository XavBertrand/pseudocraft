#!/usr/bin/env python3
"""Materialize or verify the fixed, wholly fictional product-acceptance suite."""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
from hashlib import sha256
import json
from pathlib import Path
import re
import textwrap
import unicodedata

from dossiers import CASES, CONTROLES, STYLES

ROOT = Path(__file__).resolve().parent
VERSION = 1
LABEL = re.compile(r"\[\[([A-Z]+)(?::([^|\[\]\n]+))?\|([^\[\]\n]+)\]\]")
ID = re.compile(r"[a-z][a-z0-9_-]*\Z")
CLASSES = {
    "P": "person", "A": "person", "O": "organization", "E": "email",
    "CC": "credit_card", "B": "business", "N": "common_person_role",
}
CRITICAL = {"P", "A", "E", "CC"}
SENSITIVE = CRITICAL | {"O"}
ROLE_WORDS = re.compile(
    r"\b(?:salariée?|salariés|chef|directeur|père|mère|filles?|parents?|enfants?|sœurs?|collègue|témoin|juge|agent)\b",
    re.IGNORECASE,
)
TOKEN = re.compile(r"\b\w+\b")
HONORIFIC = re.compile(r"^(?:Mme|M\.|Me|Monsieur|Madame) +")
PERSONS = (
    (("salariee", ("Ninon Vérel-Lormay", "Ninon", "Vérel-Lormay", "N. Vérel-Lormay", "VÉREL-LORMAY Ninon")),
     ("rh", ("Iris Malvoise-Renac", "I. Malvoise-Renac", "Malvoise-Renac")),
     ("chef", ("Basile Dervon-Lirac", "Dervon-Lirac")),
     ("delegue", ("Gaspard Silvane-Prélot", "G. Silvane-Prélot"))),
    (("parenta", ("Timothée Brive-Salorn", "Timothée", "T. Brive-Salorn")),
     ("parentb", ("Isaline de Solvérac", "de Solvérac", "I. de Solvérac", "Isaline")),
     ("ainee", ("Élina Brive-Salorn", "Élina")),
     ("cadette", ("Aude Brive-Salorn", "Aude"))),
    (("experte", ("Céleste Vignol-Dormes", "Vignol-Dormes", "C. Vignol-Dormes", "Céleste")),
     ("ingenieure", ("Maëlle Odran-Bernès", "M. Odran-Bernès", "Odran-Bernès")),
     ("gestionnaire", ("Alban Féron-Varne", "Féron-Varne")),
     ("gestionnaire", ("Alban Féron-Varne", "A. Féron-Varne"))),
)
EVIDENCE = (
    ("La note de suivi de {p} porte sur ce point. Le double communiqué à {q} indique la même date, mais il n'inclut pas les remarques rédigées après clôture.",
     "À l'audience, {p} confirme avoir reçu le relevé. {q} décrit une version différente de la fiche. Il faudra vérifier les numéros de révision avant de comparer ces indications.",
     "Le bordereau classe sous ce repère le courrier de {p}. Une copie a été remise à {q}, qui a demandé le maintien de la pièce initiale pour la comparaison.",
     "Le compte rendu attribue l'observation à {p} et lui annexe la réponse de {q}. Les deux indications sont maintenues au dossier sans trancher leur valeur probatoire."),
    ("Le relevé transmis par {p} est rapproché du compte rendu établi après l'entretien. La réponse de {q} confirme le créneau, mais pas les conditions de la remise.",
     "Pour ce point, le dossier distingue la demande de {p} de l'information directement reçue par {q}. Rien dans la pièce ne justifie d'étendre l'accord à une autre période.",
     "Le tableau de suivi comporte une observation de {p} ; la liste de diffusion mentionne aussi {q}. La présence sur cette liste ne signale pas une approbation du contenu.",
     "{p} a demandé une précision sur l'avis communiqué. Le registre mentionne {q} sans en rapporter les déclarations, de sorte que la seule mention de ce nom est ici probante."),
    ("La feuille d'intervention est renseignée par {p}. La copie conservée par {q} a été revêtue d'un numéro de réception qui ne modifie pas les résultats du contrôle.",
     "Lors de la reprise du dossier, {p} a identifié le plan d'exécution correspondant. Dans le message de {q}, seule la date de réception du plan est attestée.",
     "Le rapport attribue la vérification à {p}, ainsi que la photographie de la pièce démontée. {q} apparaît au registre pour l'envoi du compte rendu, non pour son approbation.",
     "Le bordereau renvoie à la note signée par {p}. Les réserves de {q} sont jointes dans un autre document, qui n'annule ni ne remplace la note en question."),
)
FINANCIAL = (
    "État communiqué : [[B|1 680,00 €]] de rappel et [[B|168,00 €]] de congés payés. L'ordre des lignes ne modifie pas le total déclaré.",
    "Frais usuels à justifier : [[B|135,00 €]] par trimestre ; frais exceptionnels estimés à [[B|420,00 €]], non inclus dans le principal.",
    "Le décompte sépare [[B|42 480,00 €]] de frais d'intervention et [[B|6 240,00 €]] de dépenses évitées, sans tirer de solde définitif.",
)



def must(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def digest(content: bytes) -> str:
    return sha256(content).hexdigest()


def encode(value: object) -> bytes:
    return (json.dumps(value, ensure_ascii=False, indent=2, sort_keys=True) + "\n").encode()


def annotate_prose(prose: str) -> str:
    # Preserve marks are diagnostic strata, not a way to define the negative
    # universe. Every unmarked byte is also non-sensitive by construction.
    parts = []
    last = 0
    for hit in LABEL.finditer(prose):
        parts.append(ROLE_WORDS.sub(r"[[N|\g<0>]]", prose[last:hit.start()]))
        parts.append(hit[0])
        last = hit.end()
    parts.append(ROLE_WORDS.sub(r"[[N|\g<0>]]", prose[last:]))
    return "".join(parts)


def source_pages(title: str, raw: str, style: int | None) -> list[str]:
    rows = [line.split("|", 2) for line in raw.strip().splitlines()]
    result = []
    for index, (axis, caption, body) in enumerate(rows):
        # The remaining unescaped separator is the editorial paragraph break.
        separator = next((p for p, ch in enumerate(body) if ch == "|" and
                          body[:p].count("[[") == body[:p].count("]]")), None)
        must(separator is not None, f"Bad page source: {caption}")
        first, second = body[:separator], body[separator + 1:]
        head = title.upper() if index == 0 else title
        folio = f"Folio {index + 1:02d}/{len(rows):02d} - {axis}"
        pieces = [head, "[[B|" + folio + "]]", caption, first, second]
        if style is not None:
            date = f"{index % 25 + 2} {('février', 'mars', 'avril')[style]} 2025"
            refs = (
                f"Pièce [[B|T-{index + 1:02d}]] : point « {caption} ». La version versée au contradictoire est datée du [[B|{date}]].",
                f"Repère [[B|F-{index + 1:02d}]] du calendrier. La situation décrite est examinée au [[B|{date}]] pour le point « {caption} ».",
                f"Le journal d'exécution rattache ce point au constat [[B|C-{index + 1:02d}]] du [[B|{date}]], distinct du rapport général.",
            )
            paragraphs = (
                STYLES[style][index % len(STYLES[style])],
                CONTROLES[(index * 5 + style) % len(CONTROLES)],
            )
            pieces.extend([refs[style], *paragraphs])
            if 1 <= index < len(rows) - 1:
                roster = PERSONS[style]
                def person(person_index, variant):
                    key, forms = roster[person_index]
                    return f"[[P:{key}|{forms[variant % len(forms)]}]]"
                p = person(0 if index % 4 < 2 else index % len(roster), index // 3)
                q = person(1 if index % 4 < 2 else (index + 1) % len(roster), index // 2)
                pieces.append(EVIDENCE[style][index % 4].format(p=p, q=q))
            if index == len(rows) - 3:
                pieces.append(FINANCIAL[style])
        result.append(annotate_prose("\n\n".join(pieces) + "\n"))
    return result


def make_pdf(pages: list[str]) -> bytes:
    """Single-font native text PDF with true, explicit A4 pages (no OCR)."""
    objects = [b"<< /Type /Catalog /Pages 2 0 R >>", b"",
               b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"]
    kids = []
    for page in pages:
        page_id = len(objects) + 1
        kids.append(f"{page_id} 0 R")
        lines = [line for p in page.split("\n") for line in
                 (textwrap.wrap(p, 87, break_long_words=False, break_on_hyphens=False) or [""])]
        must(len(lines) <= 55, "Page exceeds available PDF vertical space")
        stream_lines = [b"BT /F1 11 Tf 14 TL 54 785 Td"]
        for line in lines:
            raw = line.encode("cp1252")
            raw = raw.replace(b"\\", b"\\\\").replace(b"(", b"\\(").replace(b")", b"\\)")
            stream_lines.append(b"(" + raw + b") Tj T*")
        stream_lines.append(b"ET")
        stream = b"\n".join(stream_lines)
        objects.extend([
            f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources "
            f"<< /Font << /F1 3 0 R >> >> /Contents {page_id + 1} 0 R >>".encode(),
            b"<< /Length " + str(len(stream)).encode() + b" >>\nstream\n" + stream + b"\nendstream",
        ])
    objects[1] = f"<< /Type /Pages /Count {len(kids)} /Kids [{' '.join(kids)}] >>".encode()
    data = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for number, body in enumerate(objects, 1):
        offsets.append(len(data))
        data.extend(f"{number} 0 obj\n".encode() + body + b"\nendobj\n")
    xref = len(data)
    data.extend(f"xref\n0 {len(objects) + 1}\n0000000000 65535 f \n".encode())
    data.extend(b"".join(f"{n:010d} 00000 n \n".encode() for n in offsets))
    data.extend(f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode())
    return bytes(data)


def parse_case(doc: str, title: str, family: str, raw: str, style: int | None):
    data = bytearray()
    pages = []
    pdf_text = []
    spans = []
    identities = {}
    alternatives = []

    for index, page in enumerate(source_pages(title, raw, style), 1):
        start = len(data)
        cursor = 0
        must(unicodedata.is_normalized("NFC", page), f"{doc}: not NFC")
        for hit in LABEL.finditer(page):
            literal = page[cursor:hit.start()]
            must("[[" not in literal and "]]" not in literal, f"{doc}: malformed opening annotation")
            data.extend(literal.encode())
            tag, owner, surface = hit.groups()
            must(tag in CLASSES and surface == surface.strip(), f"{doc}: malformed mark")
            if tag in {"P", "A"} and (honorific := HONORIFIC.match(surface)):
                data.extend(honorific[0].encode())
                surface = surface[honorific.end():]
            surface_pos = len(data)
            data.extend(surface.encode())
            span = dict(start=surface_pos, end=len(data), surface=surface, category=CLASSES[tag],
                        critical=tag in CRITICAL, status="sensitive" if tag in SENSITIVE else "preserve")
            if tag in {"P", "O"}:
                must(owner is not None and ID.fullmatch(owner), f"{doc}: invalid identity")
                entry = identities.setdefault(owner, {"category": CLASSES[tag], "forms": set()})
                must(entry["category"] == CLASSES[tag], f"{doc}: conflicting category")
                entry["forms"].add(surface)
                span["identity"] = owner
            elif tag == "A":
                owners = (owner or "").split(",")
                must(len(owners) >= 2 and len(set(owners)) == len(owners), f"{doc}: ambiguous owner list")
                alternatives.extend(owners)
                span["possible_identities"] = owners
            else:
                must(owner is None, f"{doc}: owner on non-identity")
                if tag == "E":
                    must(bool(re.fullmatch(r"[a-z0-9.+-]+@[a-z0-9.-]+\.example", surface)), f"{doc}: unsafe mail domain")
                if tag == "CC":
                    must(surface == "4111 1111 1111 1111", f"{doc}: not a known test payment card")
            spans.append(span)
            cursor = hit.end()
        last = page[cursor:]
        must("[[" not in last and "]]" not in last, f"{doc}: malformed closing annotation")
        data.extend(last.encode())
        end = len(data)
        plain = data[start:end].decode()
        pdf_text.append(plain)
        pages.append(dict(page=index, start=start, end=end, words=len(TOKEN.findall(plain))))
        data.extend(b"\n")

    data = bytes(data[:-1])
    must(all(owner in identities and identities[owner]["category"] == "person" for owner in alternatives),
         f"{doc}: unknown alternative owner")
    must(all(0 <= m["start"] < m["end"] <= len(data) and
             data[m["start"]:m["end"]].decode() == m["surface"] for m in spans),
         f"{doc}: offsets differ from UTF-8 bytes")
    must(all(a["end"] <= b["start"] for a, b in zip(spans, spans[1:])), f"{doc}: overlapping spans")
    must(any(m["critical"] for m in spans), f"{doc}: no protected critical identity")
    full_text = data.decode()
    for hit in re.finditer(r"[\w.+%-]+@[\w.-]+\.[\w-]+", full_text):
        pos = len(full_text[:hit.start()].encode())
        must(any(m["start"] == pos and m["surface"] == hit[0] and m["category"] == "email"
                 for m in spans), f"{doc}: unannotated email")
    if style is not None:
        must(20 <= len(pages) <= 50 and sum(p["words"] for p in pages) >= 3900,
             f"{doc}: long-document target not met")
    homonyms = defaultdict(set)
    for owner, entry in identities.items():
        entry["forms"] = sorted(entry["forms"])
        if entry["category"] == "person":
            for variant in entry["forms"]:
                homonyms[variant.casefold()].add(owner)
    homonyms = {form: sorted(v) for form, v in homonyms.items() if len(v) > 1}
    oracle = dict(version=VERSION, id=doc, family=family, kind=title, split="acceptance",
                  complete_sensitivity=True, text_sha256=digest(data), spans=spans,
                  identities=identities, homonyms=homonyms, pages=pages)
    return data, oracle, make_pdf(pdf_text)


def artifacts() -> dict[str, bytes]:
    result = {}
    rows = []
    for doc, title, family, source, style in CASES:
        content, gold, pdf = parse_case(doc, title, family, source, style)
        txt_name, gold_name, pdf_name = f"{doc}.txt", f"{doc}.json", f"{doc}.pdf"
        result.update({txt_name: content, gold_name: encode(gold), pdf_name: pdf})
        metrics = Counter(m["status"] for m in gold["spans"])
        ends = defaultdict(list)
        for mention in gold["spans"]:
            if "identity" in mention:
                ends[mention["identity"]].append(mention["start"])
        longest = max((v[-1] - v[0] for v in ends.values()), default=0)
        rows.append(dict(id=doc, txt=txt_name, annotation=gold_name, pdf=pdf_name,
                         sha256=digest(content), ground_truth_sha256=digest(result[gold_name]),
                         pdf_sha256=digest(pdf), words=sum(p["words"] for p in gold["pages"]),
                         pages=len(gold["pages"]), family=family, counts=dict(metrics),
                         critical=sum(m["critical"] for m in gold["spans"]),
                         max_same_identity_distance_bytes=longest))
    must(len(rows) == 6 and all(row["counts"].get("preserve", 0) > 0 for row in rows),
         "Corpus needs six positive/negative documents")
    must(sum(row["pages"] >= 20 for row in rows) >= 3, "At least three long documents required")
    must(all(row["max_same_identity_distance_bytes"] > 4096 for row in rows[:3]),
         "Long-distance identities were not exercised")
    result["manifest.json"] = encode(dict(version=VERSION, complete_sensitivity=True, documents=rows,
                                         sources={name: digest((ROOT/name).read_bytes())
                                                  for name in ("corpus.py", "dossiers.py")}))
    return result


def main() -> None:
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
    output = args.out.resolve()
    must(not output.is_relative_to(ROOT), "--out must be outside the benchmark source directory")
    must((ROOT / "manifest.json").read_bytes() == generated["manifest.json"], "Published manifest differs")
    if args.action == "build":
        output.mkdir(parents=True, exist_ok=False)
        for name, value in generated.items():
            (output / name).write_bytes(value)
    must({p.name for p in output.iterdir()} == set(generated), "Unexpected/missing generated artifacts")
    for name, value in generated.items():
        must((output / name).read_bytes() == value, f"Artifact changed: {name}")
    print("OK: six fictitious legal files; all TXT, oracle and PDF bytes verified")


if __name__ == "__main__":
    main()
