# M7.2.1 : protocole de clôture indépendant sous Windows

**Verdict indépendant conservé : INCONCLUSIF.** Pas de nouvelle régression critique
établie par l'audit, mais plusieurs contrôles essentiels n'ont pas été exécutés.
Ce protocole n'est pas un nouveau résultat et ne permet pas de décider un merge.

## Référence, candidat et résultats déjà acquis

| Code de production exact | Révision |
| --- | --- |
| M7.2 (référence) | `28e0d09f5611104b5783a67bf12701eefac2dcb9` |
| M7.2.1 (candidat) | `0cab16cfbcd3b96280a62de74658efaf439ac521` |

L'audit Windows inventoriait **24 PDF, 151 pages**. Les deux révisions admettaient
22 PDF et refusaient les mêmes 2 PDF (42 pages), soit **109 pages observées**
par révision. La référence reconnaissait 107 pages, le candidat 109. R10 passe
de 0 à 195 lignes non vides et R19 de 0 à 190, avec correction d'orientation
de 90° pour R19. Les compteurs de
reconnaissance des 107 autres pages sont identiques, ce qui ne suffit pas à
prouver l'identité du texte, des cellules ou des substitutions. Les résultats
de reconnaissance des deux bulletins ont été reproduits avec et sans charge CPU
injectée. Le candidat restaure exactement 4/4 PDF **synthétiques** au sens de la
projection textuelle testée, pas de reconstitution des octets PDF.

Ce sont des preuves de robustesse OCR, pas des preuves d'export réel, de masquage
du NIR, de fidélité tabulaire ou de restauration après redémarrage sur le corpus
privé. L'échec `E0599` du banc mixait un appel candidat et une API absente de
M7.2 : c'est un défaut d'outillage, pas un échec produit de la référence.

## 1. Corpus local, nouveau gel indépendant

Utiliser un dossier **hors dépôt, hors synchronisation, hors CI**, sur un volume
Windows local réservé aux auditeurs autorisés. Restreindre les droits Windows au
compte de qualification, protéger le volume et conserver une sauvegarde chiffrée
dans le même périmètre. L'application conserve ses propres données dans son
stockage sécurisé ; la vérité terrain et les rapports textuels du banc ne sont pas
chiffrés par cette application et doivent être protégés séparément.

Organisation conseillée, avec identifiants opaques stables :

```text
RealDoc-FR-audit/
  source/                         # PDF originaux immuables
  freezes/
    <id-du-nouveau-gel>/
      inventory.csv               # ID opaque, octets/pages, SHA-256 des originaux
      ground_truth.json           # lecture et annotations indépendantes, privées
      freeze-notes.md             # date, auteur, périmètre, incertitudes, provenance
      frozen.sha256               # scelle inventaire, annotations, notes et protocole
      transport/                  # manifeste du banc et copies PDF octet pour octet
  qualifications/
    <id-du-rejeu>/
      toolchain.json              # deux SHA, SHA du banc, actifs/runtimes, Windows
      review/                     # décisions signées/datées ; distinguer constat et choix
      measures/                   # diagnostics page par page, comparaisons locales
      exports/                    # sorties réellement écrites, chemins neufs séparés
      final-verdict.md            # agrégats, écarts, contrôles non réalisés
  tools/<revision-du-banc>/        # seulement l'outillage et son empreinte
```

Ne pas rechercher des auteurs/participants dans les rapports publics. Le fichier
historique `ground_truth.json` n'a pas été retrouvé : tant qu'une copie n'est pas
authentifiée par son empreinte historique, il ne peut être considéré comme
récupéré. Nommer tout nouvel étalon « nouvelle référence indépendante », sans
recopier ou deviner les annotations manquantes.

1. Relever les empreintes des originaux et leurs pages sans corriger ni convertir
   les PDF ; affecter les identifiants R10/R19 de l'audit à la même pièce seulement
   si l'équivalence est établie localement. Noter toute pièce absente ou
   non identifiée comme non testée.
2. À partir du **rendu des originaux**, sans consulter les exports des révisions,
   relever transcription, mentions sensibles (dont occurrences et contexte),
   valeurs métier attendues, montants adjacents et associations des cellules
   (page, ligne, colonne, libellé et valeur). Coder « illisible » ou « incertain »
   séparément ; ne pas inventer de lecture. Prévoir une seconde lecture pour les
   annotations critiques contestées.
3. Sceller la vérité terrain, l'inventaire et le protocole avant le rejeu.
   Séparer toute annotation corrigée ultérieurement dans un nouveau gel daté,
   accompagné du motif, sans écraser l'ancien. Préparer un manifeste de
   transport selon [le protocole du banc](WINDOWS-REALDOC.md) ; des copies
   renommées sont permises uniquement si les octets et empreintes concordent.
   Vérifier la concordance des occurrences et dénominateurs après conversion.
   Par exemple, depuis le nouveau dossier de gel, avec des noms PDF opaques
   dans `transport/` et les annotations terminées :

   ```bash
   (set -o noclobber; sha256sum -- inventory.csv ground_truth.json freeze-notes.md \
     transport/manifest.json transport/*.pdf > frozen.sha256)
   sha256sum --check --strict --quiet frozen.sha256
   ```

   Conserver ce fichier dans le dossier privé. Refaire le contrôle avant chaque
   rejeu, à partir de ce même dossier. Ce scellé détecte un changement d'octets,
   il ne remplace ni la relecture indépendante, ni la sauvegarde protégée.
4. Consigner séparément les décisions réellement appliquées en revue, avec
   l'identifiant opaque, la page, le motif et la révision. On n'édite pas les
   vérités terrain après lecture des sorties. Ne publier ni sources,
   transcriptions, valeurs, dictionnaires, captures privées, journaux nominatifs,
   chemins locaux ni empreintes du corpus privé ; seuls les agrégats autorisés
   sont partageables.

## 2. Diagnostic exhaustif et export automatique, deux preuves distinctes

Utiliser un checkout propre de l'outillage commun suivant
[WINDOWS-REALDOC.md](WINDOWS-REALDOC.md), sur Windows x64, WSL servant seulement
d'amorce si nécessaire. Construire depuis les **deux SHA complets ci-dessus**
et consigner l'identité et l'empreinte du banc choisi. Vérifier l'identité
exacte des sources et les empreintes du worker, de PDFium, de GLiNER et de ses
métadonnées, des modèles OCR/orientation et d'ORT de chaque exécution. Même
poste, mêmes actifs et même gel, ordre et conditions de charge renseignés ;
toute impossibilité doit être visible au lieu de changer de référence. Aucun
repli hors confinement et aucun téléchargement de document privé.

- **Diagnostic page par page :** inventorier toutes les pages et tracer mode
  de lecture, rotation, compteurs, état et **toutes** les notices. Examiner
  les pages suivantes même si une page précédente nécessite une correction,
  uniquement dans le diagnostic et sans traiter son résultat comme un export.
  Distinguer refus d'admission, absence de texte, résultats partiels, besoins
  de revue et erreurs techniques. Une notice de manque ne doit jamais être
  écrasée par une notice ultérieure.
- **Production automatique :** respecter le blocage de revue et d'intégrité.
  Interdiction de substituer une chaîne vide, d'injecter une transcription ou
  de forcer une approbation pour obtenir un export. Rapporter séparément les
  blocages et les erreurs, et la restauration uniquement lorsqu'un export
  effectif existe. Un rapport partiel, une projection de diagnostic et un
  export écrit puis réouvert ne sont pas des preuves interchangeables.
- **Comparaison :** publier la couverture par révision et l'intersection
  effectivement comparable. Figer les règles de comparabilité avant d'observer
  les scores : même inventaire et gel ; même périmètre lu et exploitable, aucune
  lacune non équivalente, même périmètre annoté et deux exports effectifs pour
  comparer leurs résidus. Corréler les compteurs avec les couvertures réelles
  des plages utiles ; **un même nombre de lignes ne garantit pas les mêmes
  contenus**. Hors de l'intersection, mesurer les transitions (nouvellement
  reconnu/exporté, non comparable, refus historique, etc.) sans delta de fuite
  deux-à-deux. Ventiler les résultats automatisés et les cas traités en revue.
  Des mesures non exécutées restent « non mesuré », jamais zéro.

## 3. Qualification utilisateur ciblée dans l'application Windows réelle

Utiliser les exécutables de production des deux SHA, compilés avec MSVC/les
actifs vérifiés. Ne pas utiliser un navigateur de simulation. Créer un dossier
d'essai dédié et distinct par révision dans l'application ; conserver le même
compte Windows pendant toute la preuve de réouverture. Créer des destinations
d'export neuves hors dépôt. Relever le diagnostic automatique **avant** de
corriger quoi que ce soit. R10 et R19 n'ont pas de texte exploitable côté M7.2
dans l'audit : vérifier le candidat contre les originaux, ne pas fabriquer
une comparaison entre deux exports.

Pour **R10 et R19 séparément** :

| Contrôle | Preuve locale à noter |
| --- | --- |
| Reconnaissance et lacunes | Relever pages et notices ; comparer visuellement les blocs à l'original. Distinguer contenu absent, illisible à l'original, mal reconnu et corrigé. Si la revue impose une transcription, enregistrer cette décision avant l'export ; ne pas la comptabiliser comme réussite OCR automatique. |
| Orientation | Vérifier le sens de lecture et les positions dans le document rendu et la projection ; relever la correction de 90° sur R19. |
| NIR et voisinage | Dans la projection brute, puis acceptée et dans l'export écrit, pointer chaque occurrence annotée ; vérifier détection, signalement et masquage. Contrôler le résidu intégral par provenance et littéralement après normalisation prudente, et les éléments partiels par comparaison des passages correspondants. Écarter les coïncidences légitimes avec une valeur voisine ; vérifier que ce voisinage reste intact et n'est pas absorbé par le masque. |
| Fidélité numérique | Pour chaque valeur majeure annotée, relever signe, décimales, devise et libellé, puis vérifier sa ligne et sa colonne, pas seulement la présence de la chaîne. Ventiler affectation juste, erronée, ambiguë signalée et valeur omise. Aucun rattachement silencieux à la mauvaise cellule n'est acceptable. |
| Publication réelle | Utiliser l'export offert par la version testée depuis l'application, enregistrer sous un nouveau nom, ouvrir **le fichier réellement écrit** depuis son chemin et vérifier qu'il correspond à la révision et à l'aperçu si consulté. Consigner format, existence, taille et empreinte uniquement dans le dossier privé. Un export bloqué reste bloqué. |
| Réouverture et restauration | Sauvegarder localement la projection source **acceptée** et son empreinte ; fermer complètement le processus application puis relancer sous le même compte. Rouvrir le dossier, choisir le document et sa révision exportée dans le parcours de restauration ; restaurer les octets textuels du fichier effectivement écrit et comparer à la projection acceptée selon le contrat d'export (documenter BOM et fins de ligne, pas de normalisation a posteriori pour obtenir un PASS). Vérifier que le dictionnaire restaurateur est celui de la révision, pas un dictionnaire toujours présent en mémoire. Ne pas prendre la comparaison de la projection restaurée comme une preuve de l'exactitude de l'OCR vis-à-vis du PDF original. |

Si une fonctionnalité n'existe pas dans l'interface d'une révision (projection
exportée dans un autre format, gestion historique spécifique), documenter le
parcours réellement disponible et le contrôle impossible ; aucune fonctionnalité
de la PR #33 ne doit être présumée présente dans #32. Aucune intervention sur
les règles ou l'OCR pour faire réussir ce protocole.

## 4. Verdict de clôture indépendant

Codex peut reprendre avec l'identité précise des deux builds, le rapport de
provenance des actifs, le nouveau gel, les décisions effectivement prises et
les tableaux de contrôles remplis. Séparer explicitement :

- **Démontré** : correction testée contre la référence ou contre l'original
  lorsque la référence n'offre aucun texte exploitable.
- **Défaut historique** : le même défaut est observé dans les deux versions
  dans des conditions équivalentes ; ne pas le déduire d'un test manquant.
- **Nouvelle régression** : dégradation prouvée du candidat, dont fuite critique,
  mauvaise affectation silencieuse, nouvelle perte métier ou restauration inexacte.
- **Défaut de l'outillage** : échec du dispositif de comparaison/mesure, non
  imputé au produit sans preuve.
- **Non mesuré / non comparable** : contrôle sans preuve (original manquant,
  couverture différente, graphe d'annotations perdu, export bloqué, redémarrage
  non exécuté, etc.).

Un verdict favorable exige la preuve des contrôles ciblés et une comparaison
sur le périmètre commun effectivement couvert, sans nouvelle régression
critique, perte métier silencieuse ni échec d'intégrité/restauration. Un
export qui laisse une portion du NIR visée en clair ou affecte silencieusement
un montant à une mauvaise cellule est bloquant. Une lacune signalée n'est
acceptable qu'en restant visible et traitée par le chemin normal de revue ;
elle n'est pas un succès de lecture. Si une preuve essentielle manque, le
verdict reste **INCONCLUSIF** et la PR #32 reste en brouillon. Une validation de
protocole, des tests synthétiques verts ou un verdict d'audit favorable ne valent
pas autorisation de merge ; le projet ne publie rien dans ce chantier.
