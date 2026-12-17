#!/usr/bin/env python3
"""Deterministically materialize a frozen, independently authored synthetic qualification set."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re

HERE = Path(__file__).resolve().parent
TAGS = re.compile(r"\{\{([a-z_]+)\|([^{}]+)\}\}")
CATEGORIES = frozenset({"nir", "driving_licence", "identity_card", "passport", "credit_card"})
CASES = []


def nir(number, sep="", *, bad_key=False, short=False):
    """Use invalid order 000, so a correct check digit does not designate a real person."""
    assert len(number) == 10 and number[5:7] != "00"
    parts = (number[:1], number[1:3], number[3:5], number[5:7], number[7:10], "000")
    stem = "".join(parts).replace("2A", "19").replace("2B", "18")
    checksum = 97 - int(stem) % 97
    key = 0 if bad_key else checksum
    return sep.join(parts if short else (*parts, f"{key:02d}"))


def mark(category, value):
    return "{{" + category + "|" + value + "}}"


def add(group, template):
    text = ""
    cursor = 0
    entities, protected = [], []
    for tag in TAGS.finditer(template):
        text += template[cursor : tag.start()]
        start = len(text.encode("utf-8"))
        kind, value = tag.groups()
        text += value
        span = {"start": start, "end": len(text.encode("utf-8"))}
        if kind == "keep":
            protected.append(span)
        elif kind in CATEGORIES:
            entities.append(dict(span, category=kind))
        else:
            raise ValueError(f"Unknown annotation category: {kind}")
        cursor = tag.end()
    text += template[cursor:]
    if "{{" in text or "}}" in text or not protected:
        raise ValueError("Malformed annotation or missing business control")
    CASES.append({
        "id": f"m712-{len(CASES) + 1:03d}",
        "corpus": "m71-blind-v2-" + group,
        "split": "full",
        "text": text + "\n",
        "entities": entities,
        "protected": protected,
    })


def form(group, label, value, tail):
    add(group, label + mark(group, value) + tail)


form("nir", "Dossier d’affiliation — N° d’assuré : ", nir("1971135246"),
     " ; prise d’effet : {{keep|1ᵉʳ avril 2025}}.")
form("nir", "N° national d’assurance maladie\t", nir("299032A087", "\u202f"),
     "\tQuotité retenue : {{keep|75 %}}")
form("nir", "Sécu sociale, numéro déclaré = ", nir("185092B172", "\u00a0"),
     "\nMontant forfaitaire {{keep|62,85 €}}.")
form("nir", "Pièce de paie\nN.I.R. :\n", nir("2810544781", " "),
     "\nConvention de référence : {{keep|IDCC 1516}}.")
form("nir", "Numéro d’affiliation à la sécurité sociale « ", nir("2000499128"),
     " » ; le versement est fractionné en {{keep|trois mensualités}}.")
form("nir", "Répertoire national, n° d’inscription : ", nir("1771261279", "-"),
     ". Annexe applicable : {{keep|A-9 §§ 2 à 4}}.")
form("nir", "Le numéro de sécurité sociale saisi sur la fiche est ", nir("2760269914", " ", bad_key=True),
     " ; seul le mois {{keep|février}} est à contrôler.")
form("nir", "Assurance maladie • identifiant d’assuré (sans clé) : ",
     nir("1860832217", " ", short=True), ". Quote-part {{keep|420,03 €}}.")
form("nir", "Les droits sous le n° de S.S. ", nir("1690388361"),
     " sont examinés pour la période {{keep|du 2 au 9 juin}}.")
form("nir", "RÉGIME GÉNÉRAL\nNuméro du bénéficiaire :\n", nir("2951127128", " "),
     "\nNombre d’actes : {{keep|14}}.")
form("nir", "Dans le champ « numéro de sécurité sociale » figure ", nir("1890144738", "\u202f"),
     " – la rectification n’affecte pas le {{keep|net imposable}}.")

for label, value, tail in [
    ("Inscription à l’épreuve • identifiant NEPH : ", "000012340079", ". Centre désigné : {{keep|site B}}."),
    ("Nº de titre (permis de conduire)\n", "000078910028", "\nCatégorie acquise : {{keep|B1}}."),
    ("Permis auto (identifiant du conducteur) : ", "ZZTEST0129", ". Indice de sinistralité {{keep|0,63}}."),
    ("Relevé de conduite\nNEPH\t", "000 025 630 114", "\tDates {{keep|03/07/2026–04/07/2026}}"),
    ("Driver’s licence no. ", "TST-007-00-AB", "; authorised class {{keep|C1}}."),
    ("Référence préfectorale du permis : ", "000016281175", " (mandat n° {{keep|M-2025/241}})."),
    ("Attestation d’inscription — NEPH attribué « ", "000031791904", " » valable pour le {{keep|centre technique n° 8}}."),
    ("Permis de conduire — numéro de la pièce : ", "Z-TEST-14583", "\nBarème {{keep|2025-B/18}}."),
    ("Le numéro du titre de conduite était référencé sous ", "000001727547", ", décision prise {{keep|à l’unanimité}}."),
    ("Licence de conduite / titulaire :\nNuméro : ", "TST0047ZA", "; échéance : {{keep|12 mars 2030}}."),
]:
    form("driving_licence", label, value, tail)

for label, value, tail in [
    ("Justificatif = carte nationale d’identité ; identification : ", "ZZ000T001", ". Paraphe au {{keep|paragraphe 8a}}."),
    ("Pièce produite : C.N.I. n° ", "TT00ZZ041", " ; contrôle par {{keep|double signature}}."),
    ("Identifiant du titre (CNI) :\t", "T0ZZT0601", "\nDossier métier : {{keep|VISA-SUP/48}}."),
    ("Carte nationale d’identité / numéro à contrôler « ", "ZZ00TT046", " » ; annexe {{keep|hors périmètre}}."),
    ("L’agent note une carte d’identité portant la référence ", "ZZZT00842", " ; délai : {{keep|18 mois}}."),
    ("ID card\t", "ZZ163TEST", "\tfee code {{keep|ID-FEE-04}}"),
    ("Document d’identité — type CNI\nN° de la pièce : ", "ZZT0Z0417", "\nIndex de la procédure : {{keep|2.4.7}}."),
    ("Copie de la carte nationale d’identité (ancien titre) : ", "000000572024", ". Réf. du bordereau {{keep|52/C}}."),
]:
    form("identity_card", label, value, tail)

for label, value, tail in [
    ("Bordereau de départ — passeport du voyageur (n° de pièce) : ", "00ZZ00358", ". Équipage {{keep|Groupe 6}}."),
    ("Pour le passeport, l’identifiant saisi est « ", "00ZZ00682", " ». Code du circuit : {{keep|VOY-L46}}."),
    ("Passeport biométrique\nN°\t", "00ZZ00751", "\tZone {{keep|terminal 2D}}"),
    ("Travel document — passport no. ", "ZTEST0872", "; handling fee {{keep|EUR 42.07}}."),
    ("Référence de passeport indiquée : ", "00 ZZ 00715", ". Autre référence : {{keep|ACE-01/5}}."),
    ("Pièce consulaire : numéro de passeport\r\n", "00ZZ00042", "\r\nÉvaluation prévue le {{keep|6 juin 2030}}."),
    ("Pièce remise au contrôle\nNuméro de passeport [", "00ZZ00511", "] — devis {{keep|DEV-22-00087}}."),
    ("Dans l’encadré « passeport » apparaît « ", "00ZZ00982", " », sans effet sur la {{keep|classe économique}}."),
]:
    form("passport", label, value, tail)

# Only public sandbox PANs (Stripe docs, testing numbers), resegmented for fixtures.
for label, value, tail in [
    ("Formulaire d’acompte — titulaire / carte de débit n° ", "4000056655665556", " ; échéancier {{keep|J+30}}."),
    ("Coordonnées de paiement\nPAN déclaré :\t", "4000 0025 0000 3155", "\nMontant TTC {{keep|153,00 €}}."),
    ("Carte de crédit du payeur = ", "3714 496353 98431", ". Facture {{keep|FA-A25-01878}}."),
    ("Télécollecte fictive — carte de paiement n° « ", "6205\u202f5000\u202f0000\u202f0000\u202f004", " » ; débit {{keep|1,34 €}}."),
    ("Chiffres de la carte bancaire consignés : ", "2223-0031-2200-3222", ". Opération {{keep|23/ET/6}}."),
    ("Payment card number\r\n", "36227206271667", "\r\nOrder number {{keep|14-01-A}}."),
    ("N° renseigné au champ carte bancaire (paiement) : ", "3566\u00a00020\u00a02036\u00a00505", " ; menu {{keep|passeport santé}}."),
    ("Carte de paiement\t", "4000 0000 0000 0077", "\tCommande {{keep|2025-0000-03877}}"),
    ("Carte bancaire non validée (chiffres recopiés) : ", "5200 8282 8282 8211", " ; motif {{keep|jeton invalide}}."),
    ("Le numéro transmis pour régler par carte est « ", "4000002760003184", " ». Envoi le {{keep|19/10/2028}}."),
]:
    form("credit_card", label, value, tail)

for template in [
    "Permis d’aménager n° {{keep|PA 004 621 25 X0002}} délivré par délibération {{keep|2025-89}}.",
    "Mise à jour des références : carte de paiement non présentée ; acompte prévu {{keep|315,92 €}}.",
    "Référence de machine : {{keep|NIR-CP-0007}}. Numéro de série : {{keep|6100 0000 1000 2234}}.",
    "Le passeport de maintenance associe {{keep|A3-ZZ-21487}} à la pompe de secours.",
    "Les places sont comptées jusqu’au n° {{keep|000012620004}} ; total {{keep|18 places}}.",
    "Acheminement contre bon interne {{keep|00ZZ00008}} — l’équipe vérifiera les passeports à l’arrivée.",
    "Permis de conduire : aucun numéro à saisir. Référence pièce de rechange : {{keep|TEST-40205}}.",
    "Rapprocher le bordereau {{keep|2027 0909 2011 1000}} de la pièce jointe « paiement par carte ».",
    "Carte d’identité d’entreprise : {{keep|SOCIETE-B-NEE}}. Nombre d’établissements : {{keep|trois}}.",
    "Liste administrative des cartes : {{keep|36}} à commander, au plus tard le {{keep|30 avril 2029}}.",
    "Titre de conduite invalide ; le délai réclamé est {{keep|17 mois}} et la référence métier {{keep|DOSS-4668}}.",
    "Pour une absence d’affiliation, recopier seulement le programme : {{keep|SERVICE-RU-09462}}.",
    "Extrait TVA : 1 ligne · référence {{keep|131235553300030}} · taux {{keep|5,5 %}}.",
    "Pointage des plis : lire « ticket » {{keep|000675840112}} ou « lot » {{keep|T113/9}} sans pièce jointe.",
    "Le code permis du poste industriel est {{keep|IND-711360883510}}, pas un identifiant conducteur.",
]:
    add("business", template)

for template in [
    "Attestation • N° d’assuré : " + mark("nir", nir("2740876803", "\u00a0")) +
    "; carte nationale d’identité n° {{identity_card|ZZ00TT027}}. Base : {{keep|+12,1 %}}.",
    "Permis de conduire (NEPH) : {{driving_licence|000046038951}}\n"
    "Carte de paiement du dossier : {{credit_card|6555900000604105}}\nPoste {{keep|dépenses non récurrentes}}.",
    "C.N.I. : {{identity_card|TTZZ00285}} ; passeport (n°) : {{passport|00ZZ00307}} ; "
    "référence magasin : {{keep|00ZZ00630}}, bon {{keep|CA-173}}.",
    "Attestation de conduite : {{driving_licence|TST-ROOT-0009}}\n"
    "N° de sécurité sociale : " + mark("nir", nir("1800399284", " ")) +
    "\nNuméro d’article : {{keep|4518 1789 0042 8860}}.",
    "Pour les frais réclamés de {{keep|67,83 €}}, carte de crédit "
    "{{credit_card|6011 0009 9013 9424}} et porteur muni du passeport {{passport|00ZZ00178}}.",
    "Le permis de conduire n° {{driving_licence|000060193524}} est repris en annexe. "
    "Rappel du permis de conduire : {{driving_licence|000060193524}}. Forfait {{keep|41,89 €}}.",
]:
    add("combined", template)


def validate(cases):
    ids = {c["id"] for c in cases}
    if len(ids) != len(cases):
        raise ValueError("Duplicate case identifier")
    for case in cases:
        raw = case["text"].encode("utf-8")
        spans = sorted((s["start"], s["end"]) for s in case["entities"] + case["protected"])
        previous_end = 0
        for start, end in spans:
            if not previous_end <= start < end <= len(raw):
                raise ValueError(f"Invalid or overlapping offsets in {case['id']}")
            raw[:start].decode("utf-8")
            raw[start:end].decode("utf-8")
            previous_end = end


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="verify frozen bytes without writing")
    args = parser.parse_args()
    validate(CASES)
    data = (json.dumps({"version": 1, "cases": CASES}, ensure_ascii=False, indent=2) + "\n").encode()
    digest = hashlib.sha256(data).hexdigest()
    outputs = {"holdout.json": data, "holdout.sha256": f"{digest}  holdout.json\n".encode("ascii")}
    for name, blob in outputs.items():
        path = HERE / name
        if args.check or path.exists():
            if not path.exists() or path.read_bytes() != blob:
                raise SystemExit(f"Frozen file differs: {name}")
        else:
            path.write_bytes(blob)
    counts = Counter(s["category"] for c in CASES for s in c["entities"])
    print(f"{len(CASES)} cases, {sum(counts.values())} sensitive spans, "
          f"{sum(len(c['protected']) for c in CASES)} preserved business spans")
    print(", ".join(f"{k}={v}" for k, v in sorted(counts.items())))
    print(f"SHA256 {digest}")


if __name__ == "__main__":
    main()
