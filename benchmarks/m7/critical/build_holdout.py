"""Generate the frozen M7.1 qualification corpus; do not use it to tune rules."""
import hashlib
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
CASES = []


def add(group, text, secrets=(), keep=()):
    def locate(needle):
        if text.count(needle) != 1:
            raise ValueError(f"{group}: annotation anchor must occur exactly once")
        left = text.index(needle)
        return {"start": len(text[:left].encode()), "end": len(text[:left + len(needle)].encode())}

    CASES.append({
        "id": f"m71-{len(CASES) + 1:03d}", "corpus": group,
        "split": "full", "text": text,
        "entities": [dict(locate(value), category=category) for category, value in secrets],
        "protected": [locate(value) for value in keep],
    })


def nir(groups, *, wrong=False):
    """Test anatomy with impossible serial 000; no authentic identifiers."""
    number = "".join(groups)
    key = 97 - int(number.replace("2A", "19").replace("2B", "18")) % 97
    return (*groups, f"{key + 1 if wrong else key:02d}")


samples = {
    "nir": ("nir", [
        ("Droits à l’assurance maladie — n° de sécurité sociale : {}", " ".join(nir(("2", "83", "09", "69", "412", "000")))),
        ("Sur le formulaire, le numéro d’inscription au répertoire indiqué était {}.", "".join(nir(("1", "92", "08", "2A", "027", "000")))),
        ("Identifiant national d’immatriculation (assurance maladie) : {}", "\u202f".join(nir(("2", "78", "02", "2B", "046", "000")))),
        ("Champs repris sur l’attestation\nN° assuré social\n{}", "-".join(nir(("1", "76", "11", "56", "082", "000")))),
        ("NIR de la personne affiliée : {}", " ".join(nir(("2", "74", "10", "77", "081", "000"), wrong=True))),
        ("NIR communiqué (les deux derniers caractères manquent) : {}", "1 93 06 28 143 000"),
        ("Ancien N° de Sécu. : {}", "\u00a0".join(nir(("2", "84", "01", "86", "219", "000")))),
    ]),
    "driving": ("driving_licence", [
        ("Référence du titre de conduite : {}", "000000000841"),
        ("Le numéro du permis de conduire indiqué au constat est {}.", "000 000 000 763"),
        ("Assurance automobile — N° du permis : {}", "TEST-482791"),
        ("Permis conduire Nº\n{}", "000000000506"),
        ("Feuillet conducteur\nPermis de conduire\t{}", "000000000295"),
        ("Titre français, rubrique 5 — numéro du permis de conduire : {}", "000000000327"),
        ("Copie du driving licence number: {}", "TEST89231"),
    ]),
    "identity-card": ("case_id", [
        ("N° de la carte nationale d’identité : {}", "0TEST8K92"),
        ("Identité (carte)\nCarte d'identité no {}", "000000000731"),
        ("CNI – numéro du titre : {}", "0ZZZZZ997"),
        ("Pièce justificative : carte nationale d'identité\nNuméro : {}", "0FFFFF207"),
        ("Nº de CNI\n{}", "000 000 000 886"),
        ("Le formulaire indique comme numéro de carte d’identité {}.", "0QQQQQ348"),
        ("Référence carte d’identité : {}", "0TTTTT451"),
    ]),
    "passport": ("passport", [
        ("Pièce contrôlée — numéro du passeport : {}", "00ZZ00076"),
        ("Copie du passport number: {}", "TESTQ72403"),
        ("N° passeport\n{}", "00ZZ00057"),
        ("Le numéro de son passeport est {}.", "00ZZ00092"),
        ("Nom du justificatif : passeport\nN° du document : {}", "00ZZ00025"),
        ("Nº de passeport\t{}", "00ZZ00031"),
        ("Passeport - no {}", "00 ZZ 00063"),
    ]),
    "payment-card": ("credit_card", [
        ("Numéro de carte bancaire : {}", "4111\u202f1111\u202f1111\u202f1111"),
        ("N° carte de paiement\n{}", "5555-5555-5555-4444"),
        ("Pour rectifier le reçu, le porteur a indiqué le numéro de sa carte bancaire : {}.", "4000 0000 0000 0002"),
        ("Card number: {}", "3782 822463 10005"),
        ("Le terminal a imprimé la carte bancaire suivante : {}", "4242 4242 4242 4242"),
        ("Compte rendu — n° de CB : {}", "4111 1111 1111 1112"),
        ("CB (PAN complet) : {}", "4000 0000 0000 9995"),
    ]),
}

for group, (category, entries) in samples.items():
    for pattern, value in entries:
        add("m71-" + group, pattern.format(value) + "\nIndemnité allouée : 713,50 €\n",
            [(category, value)], ["713,50 €"])

controls = [
    ("Permis de construire n° PC-062-000927 ; surface 42,75 m².", ("PC-062-000927", "42,75 m²")),
    ("Carte d’identité du projet : PROJ-45791. Indice de révision : 2027-11.", ("PROJ-45791", "2027-11")),
    ("Carte de transport : lot B-31711, quantité 48.", ("B-31711", "48")),
    ("Le lot 529 et le compte 607 concernent les achats.", ("lot 529", "compte 607")),
    ("Tableau de stock\nArticle\tLot\tQuantité\nPorte-carte\t000000000024\t25", ("000000000024", "25")),
    ("Permis de conduire : non fourni. Référence produit : REF-27F18.", ("REF-27F18", "non fourni")),
    ("Passeport sanitaire du matériel : SERIE-Q-7915 ; quantité 6.", ("SERIE-Q-7915", "quantité 6")),
    ("Carte bancaire : refusée. Facture de terminal : FAC-77710240.", ("refusée", "FAC-77710240")),
    ("Épreuve : 12 points. Carte de fidélité : CLUB-007042.", ("12 points", "CLUB-007042")),
    ("Le mot passeport figure dans l’intitulé. Durée : 31 mois.", ("31 mois",)),
    ("Prévision commerciale\nEncaissement par carte bancaire : 59,12 €", ("59,12 €",)),
    ("NIR : sans objet. Lot atelier : AT-0001777, contrôle échéance 12 mois.", ("AT-0001777", "12 mois")),
]
for text, keep in controls:
    add("m71-business-controls", text + "\n", keep=keep)

add("m71-combined",
    "Valeurs consignées au constat\nN° du permis : 000000000491\nN° du passeport : 00ZZ00053\nDépôt : 370 €\n",
    [("driving_licence", "000000000491"), ("passport", "00ZZ00053")], ["370 €"])
add("m71-combined",
    "Numéro de carte d’identité : 0TTTTT417\nNuméro de carte bancaire : 6011 1111 1111 1117\nTarif : 72,40 €\n",
    [("case_id", "0TTTTT417"), ("credit_card", "6011 1111 1111 1117")], ["72,40 €"])

payload = (json.dumps({"version": 1, "cases": CASES}, ensure_ascii=False, indent=2) + "\n").encode()
(HERE / "holdout.json").write_bytes(payload)
(HERE / "holdout.sha256").write_text(hashlib.sha256(payload).hexdigest() + "  holdout.json\n", encoding="ascii")
