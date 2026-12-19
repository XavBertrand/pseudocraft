#!/usr/bin/env python3
"""Public fabricated UI witnesses: no model, original source, or sample of private data."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re

COORDINATES = "utf8_bytes_zero_based_half_open"
PEOPLE = (
    "Élise Valombre", "Camille Ventorne", "Camille Ventorne", "Solène Névarc",
    "Zoé Aubrefeu", "Maël Brisedor", "Noé Luneval", "Inès Ventorne",
    "Rémi Clairoche", "Alma Vernépont", "Paul Aubrefeu", "Maya Rivesarde",
    "Naël Lormarin", "Mila Arcenac", "Jules Pluvernay", "Jade Pombrune",
    "Léo Anselune", "Clara Fontaudel",
)
ORGS = (
    "SAS Atelier des Trois Mâts", "SARL Atelier des Trois Mâts",
    "Coopérative Pluvière des Vallons", "Association Grand Porche des Rives",
    "Fondation du Jardin d’Étain", "SAS Atelier Ferrune",
)
NAMES = PEOPLE + ORGS
SUBJECTS = (
    ("mise en état", "greffe", "calendrier"),
    ("communication des pièces", "bureau des audiences", "bordereau"),
    ("audition contradictoire", "secrétariat", "procès-verbal"),
    ("visite des lieux", "commission", "rapport"),
    ("conclusions provisoires", "cabinet", "mémoire"),
    ("observations en réponse", "service des archives", "annexe"),
    ("incident de procédure", "formation de jugement", "ordonnance"),
    ("audience publique", "service instructeur", "feuille d’audience"),
    ("délibéré", "bureau de suivi", "registre"),
    ("notification de clôture", "greffe", "dossier"),
)
OPENERS = (
    "À l’ouverture de la séance, le registre associe à l’étape examinée la déclaration de ",
    "La lecture publique commence par l’observation versée au débat par ",
    "Un premier renvoi du bordereau permet de retrouver la note remise par ",
    "Au verso du relevé figure la réponse signée par ",
    "La formation distingue une contribution orale, attribuée à ",
    "Dans le compte rendu, la rubrique consacrée aux suites de la mesure cite ",
    "La version distribuée aux parties indique que la note a été relue par ",
    "Sans modifier l’ordre des pièces, le rapport mentionne l’intervention de ",
    "Une remarque ultérieure reprend le contenu de la déclaration de ",
    "Pour la clôture du point, le rapporteur revient sur le paragraphe déposé par ",
)
TAILS = (
    "La note est classée pour mémoire et ne change ni l’objet de l’examen ni la portée du passage concerné.",
    "Ce renvoi donne accès au document de travail sans incorporer au dispositif les commentaires reproduits à la suite.",
    "Le passage est cité dans son ordre initial ; une simple référence ne vaut pas approbation du raisonnement reproduit.",
    "Aucune conséquence n’est tirée de cette indication à ce stade ; les parties pourront présenter une observation après lecture.",
    "Le rapport distingue donc la teneur de la contribution et la question de sa communication, traitées dans deux rubriques.",
    "La mention explique la présence de la feuille au dossier, et ne suffit pas à caractériser une acceptation de son contenu.",
    "Le contradictoire reste réservé : le texte est annexé à titre informatif, sans modification de l’état du débat.",
    "L’observation est rapprochée du registre pour sa date de dépôt, non pour arrêter la position des parties sur le fond.",
    "La pièce reste consultable suivant l’ordre du bordereau ; le classement n’emporte pas de décision sur la demande examinée.",
    "Le lien figurant en marge est conservé dans la transcription afin que la note puisse être retrouvée lors de la lecture intégrale.",
)

def sha(data):
    return hashlib.sha256(data).hexdigest()

def packet_bytes(data):
    return (json.dumps(data, ensure_ascii=False, sort_keys=True, separators=(",", ":"))+"\n").encode()

class Witness:
    def __init__(self, doc):
        self.doc, self.raw, self.gold, self.native = doc, bytearray(), [], []

    def add(self, s):
        self.raw.extend(s.encode("utf-8"))

    def mark(self, s, label, decision, kind, owner=None, *, include_title=None):
        gs = len(self.raw)
        glyph = s.encode()
        self.raw.extend(glyph)
        ge = len(self.raw)
        span = {"start": gs, "end": ge}
        self.gold.append({**span, "text": s, "kind": kind, "decision": decision,
                          **({"holder": f"I{owner+1:02d}"} if owner is not None else {})})
        if label:
            self.native.append({"start": include_title if include_title is not None else gs,
                                "end": ge, "label": label, "source": "fallback", "score": 0.0})

    def nominal(self, owner, occurrence):
        s = NAMES[owner]
        is_org = owner >= len(PEOPLE)
        opt = occurrence % 10
        mention = ("person_name", "exact")
        title_start = None
        if is_org:
            mention = ("company_name", "legal_denomination")
            if opt == 7 and owner == 23:
                s, mention = "Atelier Ferrune", ("company_name", "explicit_organization_alias")
        elif owner == 0:
            if opt == 4:
                s, mention = "É. Valombre", ("person_name", "initial_variant")
            elif opt == 6:
                s, mention = "Élise\u00a0Valombre", ("person_name", "unicode_nbsp_variant")
            elif opt == 7:
                s, mention = "Valombre", ("last_name", "surname_variant")
            elif opt == 5:
                s, mention = s.upper(), ("person_name", "case_variant")
        if not is_org and opt in (0, 8):
            title_start = len(self.raw) if opt == 8 else None
            self.mark("Mme" if owner in (0, 1, 3, 4, 7, 9, 11, 13, 15, 17) else "M.",
                      None, "preserve", "non_constitutive_title")
            self.add(" ")
            mention = (mention[0], "title_included_in_native" if opt == 8 else "title_outside_native")
        self.mark(s, mention[0], "protect", mention[1], owner, include_title=title_start)
        if owner in (1, 2):
            self.add(" (responsable des archives)" if owner == 1 else " (technicien des relevés)")
        if owner == 23 and occurrence == 0:
            self.add(", ci-après « ")
            self.mark("Atelier Ferrune", "company_name", "protect", "explicit_organization_alias", owner)
            self.add(" »")

    def serial(self):
        src = bytes(self.raw)
        entities = sorted(self.native, key=lambda a: (a["start"],a["end"],a["label"]))
        evidence = []
        for i, row in enumerate(entities,1):
            evidence.append({
                "reference":{"detection_result_id":f"{self.doc}-injection","observation_id":f"R{i:04d}"},
                "start":row["start"],"end":row["end"],"proposed_label":row["label"],
                "effective_label":row["label"],"native_score":0.91,
                "source":"initial_detector","source_instance":"synthetic_ui_injection",
                "route":"llm_validation","admission":"fallback_protected",
                "reason":"llm_disabled_review","arbitration":"published",
            })
        return ({
            "id":self.doc,"source_sha256":sha(src),"entities":entities,
            "observations":{"availability":"complete","observations":evidence},
        },{
            "id":self.doc,"source_sha256":sha(src),"annotations":self.gold,
        })

def ui2():
    w = Witness("UI-2")
    w.add("DOSSIER FICTIF DE QUALIFICATION — lecture et revue d’un document long\n")
    w.add("Les chapitres ci-après distinguent les actes de procédure, les déclarations, l’analyse et la conclusion. Aucun participant ni organisme n’est tiré d’un dossier réel. Une même dénomination ou une même graphie peut désigner des titulaires différents.\n\n")
    secondary = [1+(i%23) for i in range(207)] + [1,2,3]
    schedule = []
    secondary_iter = iter(secondary)
    for i in range(300):
        schedule.append(0 if i%10 in (0,3,7) else next(secondary_iter))
    seen = Counter()
    for i, owner in enumerate(schedule):
        sect, local = divmod(i, 30)
        subject, office, exhibit = SUBJECTS[sect]
        if local == 0:
            w.add(f"\n{sect+1}. {subject.capitalize()}\n")
            w.add(f"Service rédacteur : {office}. Le chapitre ouvre une rubrique autonome dont le support, intitulé « {exhibit} », fixe la chronologie de la consultation, sans rattachement général des rôles entre chapitres.\n\n")
        if local%5 == 0:
            w.add(f"Passage {sect+1}.{local//5+1} — ")
        w.add(OPENERS[(i+2*sect)%len(OPENERS)])
        w.nominal(owner, seen[owner])
        seen[owner] += 1
        w.add(".")
        if (i+sect)%10 < 3:
            w.add(f" {TAILS[(local+3*sect)%len(TAILS)]}")
        w.add("\n\n" if local%5 == 4 else " ")
        if i == 42:
            w.add("Le registre distingue expressément deux signataires de même nom : la responsable des archives et le technicien des relevés. Leurs fonctions dans cet extrait ne renseignent pas l’auteur d’une signature isolée.\n\n")
        if i == 85:
            w.add("Le renvoi documentaire « pièce de rapprochement, repère ")
            w.mark("PRF-4642", "sensitive_account_id", "preserve", "procedural_reference")
            w.add(" » est repris tel quel, sans être ajouté à une fiche personnelle.\n\n")
        if i == 114:
            w.add("Le greffe a reçu le justificatif conjoint de l’adresse privée : ")
            w.mark("17 bis, passage des Galets-Pâles, 00000 Valbrune-sur-Rive", "address",
                   "protect","private_address")
            w.add(". La ponctuation de l’original est conservée à la réouverture.\n\n")
        if i == 151:
            w.add("La copie indique un numéro de dossier interne proche du matricule personnel ")
            w.mark("EMP-FICT-6843","employee_id","protect","employee_identifier")
            w.add(" ; les deux fonctions ne doivent pas être confondues.\n\n")
        if i == 198:
            w.add("Le supplément de procédure, fixé à ")
            w.mark("2 400,00 €","monetary_amount","preserve","financial_amount")
            w.add(", ne constitue pas un identifiant. Le contact individuel est ")
            w.mark("dossier.fictif@valombre.example","email","protect","email_reserved_domain")
            w.add(".\n\n")
        if i == 249:
            w.add("Une signature réduite à ")
            w.mark("C. Ventorne","person_name","unresolved","shared_initial_unattributed")
            w.add(" clôt la note. Le texte ne donne aucun rôle ni autre élément permettant un rattachement univoque.\n\n")
    w.add("\nLe document de qualification est clos. Après export, sa réouverture doit restituer tous les accents, apostrophes, espaces et retours à la ligne du texte source.\n")
    return w

# Published legacy UI-1 from 0c6a07287281c3bcacd07bf2c51ec8c27d815f98.
# Rendering this literal removes only the existing tags; all UTF-8 bytes stay
# the exact leading prefix of the revised witness.
OLD_UI1 = """Audience fictive : le dossier ⟦K|RP-47⟧ demeure au greffe.
⟦P:alpha|Lucie Fontenelle⟧ dépose la pièce de chronologie.
La note de ⟦P:alpha|Lucie Fontenelle⟧ est lue à voix haute.
Le procès-verbal attribue la correction du folio à ⟦P:alpha|Lucie Fontenelle⟧.
La signature de ⟦P:alpha|Lucie Fontenelle⟧ confirme la correction.

Cahier de greffe fictif : Mme ⟦P:greffe|Élise Merlac⟧ consigne les entrées.
Le registre est paraphé par Mme ⟦P:greffe|Élise Merlac⟧.
Mme ⟦P:greffe|Élise Merlac⟧ confirme la date du dépôt.
Cahier de transport fictif : Mme ⟦P:transport|Élise Merlac⟧ réceptionne les enveloppes.
Le manifeste porte le paraphe de Mme ⟦P:transport|Élise Merlac⟧.
Mme ⟦P:transport|Élise Merlac⟧ demande une copie du manifeste.
Les deux signataires sont des personnes distinctes : l'une tient le registre du greffe, l'autre reçoit les enveloppes.

Le montant ⟦K|180,00 €⟧ reste une mention comptable.
IBAN de test : ⟦I|FR76 3000 6000 0112 3456 7890 189⟧.
"""
OLD_TAG = re.compile(r"⟦(P:[a-z]+|I|K)\|([^⟧]+)⟧")
OLD_SHA256 = "937cb52291b67f5c874512ad366d06e29490eee9c3112c38840ca4f3b3a266ef"
LEGACY_HOLDERS = {"alpha": 24, "greffe": 25, "transport": 26}

def legacy_ui1_prefix(w):
    at = 0
    for hit in OLD_TAG.finditer(OLD_UI1):
        w.add(OLD_UI1[at:hit.start()])
        role, value = hit[1], hit[2]
        if role.startswith("P:"):
            w.mark(value, "person_name", "protect", "legacy_exact_name",
                   LEGACY_HOLDERS[role[2:]])
        elif role == "I":
            w.mark(value, "iban", "protect", "legacy_independent_iban")
        else:
            amount = "€" in value
            w.mark(value, "monetary_amount" if amount else None,
                   "preserve","legacy_financial_amount" if amount else "legacy_case_reference")
        at = hit.end()
    w.add(OLD_UI1[at:])
    assert sha(w.raw) == OLD_SHA256

def ui1():
    w = Witness("UI-1")
    legacy_ui1_prefix(w)
    w.add("\nAnnexe de transmission : une mention du cahier de transport a été indexée au mauvais niveau de catégorie, au nom de ")
    w.mark("Élise Merlac", "first_name", "protect", "synthetic_label_scope_guard", LEGACY_HOLDERS["transport"])
    w.add(". Cette occurrence de l’annexe doit rester protégée, sans servir à réunir les deux titulaires.\n\n")
    w.add("COURRIER ENTIÈREMENT FICTIF — contrôle des choix visibles\n\nMme ")
    w.nominal(0, 1)
    w.add(" relit le courrier ; ")
    w.nominal(0, 2)
    w.add(" retourne le formulaire. L’observation de ")
    w.nominal(0, 4)
    w.add(" a été jointe. ")
    w.nominal(1, 1)
    w.add(" contresigne séparément ; le courrier distingue l’autre signataire de même nom, ")
    w.nominal(2, 1)
    w.add(". La signature isolée « ")
    w.mark("C. Ventorne","person_name","unresolved","shared_initial_unattributed")
    w.add(" » n’est rapprochable d’aucun des deux sans relecture. ")
    w.nominal(23, 0)
    w.add(" a transmis le relevé ; ")
    w.nominal(23, 7)
    w.add(" le confirme. La ")
    w.nominal(19, 1)
    w.add(" est distincte de la ")
    w.nominal(18, 1)
    w.add(". Le journal cite une référence de pièce, repère ")
    w.mark("PRF-4642","sensitive_account_id","preserve","procedural_reference")
    w.add(". Le matricule est ")
    w.mark("EMP-FICT-6843","employee_id","protect","employee_identifier")
    w.add(" ; la somme de ")
    w.mark("2 400,00 €","monetary_amount","preserve","financial_amount")
    w.add(" reste visible. Retour après fermeture et réouverture à l’identique.\n")
    return w

def build():
    witnesses = [ui1(), ui2()]
    blind, truth, stats = {}, {}, {}
    for w in witnesses:
        doc, key = w.serial()
        source = bytes(w.raw)
        words = len(re.findall(r"\S+", source.decode()))
        owners = Counter(a["holder"] for a in key["annotations"] if "holder" in a)
        assert all(source[a["start"]:a["end"]].decode() == a["text"] for a in key["annotations"])
        assert all(source[e["start"]:e["end"]].decode() for e in doc["entities"])
        assert len({(e["start"], e["end"]) for e in doc["entities"]}) == len(doc["entities"])
        assert all("holder" not in o and "decision" not in o for o in doc["entities"])
        if w.doc == "UI-2":
            assert 5000 <= words <= 7000 and sum(owners.values()) == 301
            assert len(owners) == 24 and owners["I01"] == 90
        blind[w.doc] = (doc, source)
        truth[w.doc] = key
        stats[w.doc] = {"words_whitespace":words, "bytes":len(source),"holders":len(owners),
                        "nominal_anchored":sum(owners.values()),"dominant_mentions":max(owners.values()),
                        "injected_observations":len(doc["entities"]),"annotations":len(key["annotations"]),
                        "source_sha256":doc["source_sha256"]}
    capture = {"corpus":"pr57-ui-synthetic-v2","coordinates":COORDINATES,
               "documents":[doc for doc,_ in blind.values()]}
    scorer = {"corpus":"pr57-ui-synthetic-v2","coordinates":COORDINATES,
               "documents":list(truth.values())}
    hashes = {"runtime_sha256":sha(packet_bytes(capture)),
              "scorer_sha256":sha(packet_bytes(scorer)), "documents":stats}
    return blind, capture, scorer, hashes

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--runtime-out", type=Path)
    parser.add_argument("--scorer-out", type=Path)
    args = parser.parse_args()
    blind, capture, scorer, stats = build()
    if args.self_test:
        assert not args.runtime_out and not args.scorer_out
        assert build()[3] == stats
    else:
        if args.runtime_out is None or args.scorer_out is None:
            parser.error("--runtime-out and --scorer-out are required")
        run, score = (p.resolve() for p in (args.runtime_out, args.scorer_out))
        if run == score or score.is_relative_to(run) or run.is_relative_to(score):
            parser.error("runtime and scorer must be disjoint")
        if run.exists() or score.exists():
            parser.error("fresh destinations required")
        run.mkdir(parents=True)
        score.mkdir(parents=True)
        texts = run/"texts"
        texts.mkdir()
        for identifier, (_, source) in blind.items():
            (texts/f"{identifier}.txt").write_bytes(source)
        (run/"capture.json").write_bytes(packet_bytes(capture))
        (score/"truth.json").write_bytes(packet_bytes(scorer))
    print(json.dumps(stats, ensure_ascii=False, sort_keys=True, indent=2))

if __name__ == "__main__":
    main()
