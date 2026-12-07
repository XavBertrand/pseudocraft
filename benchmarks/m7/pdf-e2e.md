# M7 · Qualification PDF → OCR → export TXT

Cette sonde est **réservée aux fixtures synthétiques**, sous Windows natif. Elle
ne s'applique pas aux documents réels. Elle ne modifie aucun comportement du
moteur et n'entre pas dans la distribution de PseudoCraft.

Elle emprunte le routeur PDF du produit, puis soit l'extraction native stricte,
soit OCR dans le parcours PDFium avec worker LPAC épinglé, sans second essai
hors confinement. Pour l'OCR, elle reconstruit uniquement le texte proposé
par la revue standard, sans correction opérateur ni omission de page. Elle
utilise les vrais modèles OCR et GLiNER déjà vérifiés localement. Un dossier
DPAPI et un export TXT durables sont créés dans un répertoire temporaire,
jamais dans les dossiers habituels de l'utilisateur. L'export est relu et
comparé à l'aperçu, puis restauré à l'identique avec sa révision. Les PDF et
exports temporaires ne doivent pas être archivés.

La sonde ne reproduit ni l'interface ni l'approbation humaine. Elle n'approuve
pas un choix d'identité obligatoire : le document est compté comme restant en
revue. Elle ne mesure pas l'export PDF ou Markdown, ni l'affectation des
cellules : le banc géométrique M7 garde ces mesures séparées.

## Contrat et lancement

Le manifeste, UTF-8, contient `version: 1`, `synthetic_only: true`, et
`cases`, une liste d'objets `{id,file,sha256,reference_text,sensitive_mentions}`.
Chaque PDF est un fichier frère, avec un nom ASCII simple finissant en
`.pdf`. Répéter une mention dans `sensitive_mentions` si elle apparaît
plusieurs fois dans la référence. Le hachage du PDF est vérifié avant de
transmettre une copie isolée au service. Les références doivent être annotées
indépendamment des prédictions et figées avant la campagne.

Exemple de préparation à partir de trois PDF OCR fictifs déjà versionnés et
du PDF natif historique. Depuis la racine du dépôt, exécuter ce script
Python local (outil de développement, non distribué) :

```python
from hashlib import sha256
from pathlib import Path
import json
import shutil
import tempfile

root = Path("crates/anonym-service/tests/fixtures")
work = Path(tempfile.mkdtemp(prefix="pseudocraft-m7-fixtures-"))
source = root / "ocr-review"
official = json.loads((source / "manifest.json").read_text(encoding="utf-8"))
selected = {
    "printed.pdf": ["Lila Verne", "28 février 2026", "FIC-0427"],
    "rotated.pdf": ["Lila Verne", "28 février 2026", "FIC-0427"],
    "mixed.pdf": ["Lila Verne", "FIC-0427"],
}
cases = []
for item in official["files"]:
    name = item["name"]
    if name not in selected:
        continue
    text = "\n\n".join(
        "\n".join(page["native_reference"] + page["printed_reference"])
        for page in item["pages"]
    )
    shutil.copyfile(source / name, work / name)
    cases.append(dict(id=Path(name).stem, file=name, sha256=item["sha256"],
                      reference_text=text, sensitive_mentions=selected[name]))

name = "legal.pdf"
shutil.copyfile(root / name, work / name)
cases.append(dict(
    id="native", file=name, sha256=sha256((work / name).read_bytes()).hexdigest(),
    reference_text=("Tribunal judiciaire — jugement\nDemanderesse : Élodie d’Arc-Lévy\n"
                    "Audience : 14 octobre 2026\nGreffe — 1\n\n"
                    "Pièce\tObjet\tMontant\n1\tAffiche créée\t250 €\nGreffe — 2"),
    sensitive_mentions=["Élodie d’Arc-Lévy", "14 octobre 2026"],
))
(work / "manifest.json").write_text(
    json.dumps(dict(version=1, synthetic_only=True, cases=cases),
               ensure_ascii=False), encoding="utf-8")
print(work / "manifest.json")
```

Compiler avec la même empreinte du worker que l'application. La procédure
de préparation de PDFium est celle du workflow Windows expérimental ;
`WORKER_ASSETS` contient son worker et PDFium épinglés, `OCR_ASSETS`
les modèles OCR épinglés (y compris l'orientation pour le cas tourné), et
`ORT_DLL` la version CPU épinglée. Les chemins locaux sont fournis comme
arguments, jamais affichés par le rapport JSON.

```powershell
$env:PSEUDOCRAFT_PDFIUM_WORKER_SHA256 = (Get-FileHash -LiteralPath (Join-Path $WORKER_ASSETS 'pseudocraft-pdfium-worker.exe') -Algorithm SHA256).Hash.ToLowerInvariant()
cargo run --locked --release -p anonym-service --features ocr-preview,native-test-support --example m7_pdf_end_to_end -- $MANIFEST $WORKER_ASSETS $OCR_ASSETS $GLINER_DIR $ORT_DLL
```

## Lire le résultat

- **CER/WER** : distance d'édition sur caractères (Unicode NFC) et mots
  (séparation espaces), après uniformisation des blancs. Un dépassement
  du budget de comparaison donne `null`, pas zéro.
- **Omissions de lecture** : nombre de mentions de référence ne réapparaissant
  pas à l'identique dans la transcription (multiplicité plafonnée par le
  nombre d'annotations). Ceci détecte notamment une erreur OCR ; cela ne
  prouve pas qu'une version déformée ne contient plus de données sensibles.
- **Résidus visibles** : occurrences des surfaces exactes de référence dans
  les octets relus du TXT, et sous-compte plafonné par les occurrences
  exactement retrouvées à la lecture. Cette mesure est sensible à la casse,
  vérifie les limites alphanumériques, et ne distingue pas un homographe ou
  un pseudonyme ayant fortuitement la même surface. Une absence n'est pas
  une garantie de confidentialité.
- **Documents refusés, bloqués ou en revue** : pas d'export et pas de
  mesure de résidu (`null` lorsqu'une transcription existe). L'extraction
  partielle d'un document arrêté à une page bloquée n'est pas comparée à sa
  référence complète.
- **Restauration** : par rapport à la projection d'origine acceptée par le
  service, pas à une reconstitution des octets du PDF.

Le JSON ne contient ni texte, ni mention, ni sortie, ni chemin. Un code de
sortie non nul signale un échec technique, une divergence de restauration ou
l'absence totale d'export vérifié. Le taux de fuite reste une mesure, pas un
seuil d'acceptation calibré. Cette sonde doit encore être exécutée pour
vérifier le parcours complet sur Windows ; les tests Linux ne valident
que les métriques et le refus explicite d'y lancer le parcours natif.

```sh
cargo test --locked -p anonym-service --example m7_pdf_end_to_end
```
