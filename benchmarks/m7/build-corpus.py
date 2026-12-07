"""Build the frozen M7 regression corpus from synthetic, reviewed source material."""
import hashlib
import json
from pathlib import Path

root = Path(__file__).resolve().parents[2]
bench = root / "benchmarks/m7"
old = json.loads((root / "tests/fixtures/gliner/m2b/holdout.json").read_text(encoding="utf-8"))
cases = [
    dict(id="m2b-" + case["id"], corpus="m2b-historical", split="regression", text=case["text"],
         entities=[dict(start=a["start"], end=a["end"], category=a["label"])
                   for a in case["annotations"]], critical=False)
    for case in old
]

def add(case_id, corpus, text, fields=(), *, critical=False, protected=(), identity=(), block=False):
    def locate(needle):
        if text.count(needle) != 1:
            raise ValueError(f"{case_id}: non-unique gold anchor")
        i = text.index(needle)
        return dict(start=len(text[:i].encode()), end=len(text[:i + len(needle)].encode()))
    entities = [dict(locate(anchor), category=category) for anchor, category in fields]
    cases.append(dict(id=case_id, corpus=corpus, split="regression", text=text, entities=entities,
                      critical=critical, protected=[locate(anchor) for anchor in protected],
                      identity=[dict(locate(anchor), group=group, token=token)
                                for anchor, group, token in identity], expect_review=block))

add("fr-001", "pseudocraft-fr",
    "Contact : atelier@exemple.invalid\nTéléphone : 01 00 00 00 08\nMontant : 405,72 €\n",
    [("atelier@exemple.invalid", "email"), ("01 00 00 00 08", "phone_number")],
    critical=True, protected=["405,72 €"])
add("fr-002", "pseudocraft-fr", "Identifiant RH : EMP-00418\nImmatriculation : ZZ-219-ZZ\n",
    [("EMP-00418", "employee_id"), ("ZZ-219-ZZ", "license_plate")])
add("legal-001", "pseudocraft-legal",
    "Salariée : Éva Rivebrume\nLe préavis demeure fixé à 3 mois.\nSalaire brut mensuel : 2 418,40 €\nRéf. dossier : 24/00735\n",
    [("Éva Rivebrume", "person"), ("24/00735", "case_id")], protected=["3 mois", "2 418,40 €"])
add("identity-001", "pseudocraft-identity",
    "Élève : Maëlle Valdombre\nDate de naissance : 2014-09-10\nÉlève : Maëlle\n",
    [("Maëlle Valdombre", "person"), ("2014-09-10", "date"),
     ("Maëlle\n", "person")], identity=[("Maëlle Valdombre", 1, 0), ("Maëlle\n", 1, 0)])
# The anchor distinguishes the first-name-only mention, but the annotation excludes its line ending.
cases[-1]["entities"][-1]["end"] -= 1
cases[-1]["identity"][-1]["end"] -= 1

add("identity-002", "pseudocraft-identity",
    "Élève : Maëlle Valdombre\nÉlève : Maëlle Bordefleur\nÉlève : Maëlle\n",
    [("Maëlle Valdombre", "person"), ("Maëlle Bordefleur", "person")], critical=True, block=True)
add("ocr-text-001", "pseudocraft-ocr-text",
    "Bulletin scolaire\nÉlève : Sélène Rocheciel\nDate de naissance : 2014-09-10\n"
    "Contact : service@exemple.invalid\n[PASSAGE ILLISIBLE NON TRANSCRIT]\n",
    [("Sélène Rocheciel", "person"), ("2014-09-10", "date"), ("service@exemple.invalid", "email")],
    protected=["[PASSAGE ILLISIBLE NON TRANSCRIT]"])
add("tables-text-001", "pseudocraft-tables-text",
    "Article\tQuantité\nClasseur bleu\t23\nFeutre gris\t47\nContact : caisse@exemple.invalid\n",
    [("caisse@exemple.invalid", "email")], critical=True,
    protected=["Classeur bleu\t23", "Feutre gris\t47"])
data = (json.dumps({"version": 1, "cases": cases}, indent=2, ensure_ascii=False) + "\n").encode()
(bench / "corpus.json").write_bytes(data)
(bench / "corpus.sha256").write_text(hashlib.sha256(data).hexdigest() + "  corpus.json\n", encoding="ascii")
