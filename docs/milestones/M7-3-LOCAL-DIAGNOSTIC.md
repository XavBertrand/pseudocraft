# M7.3 · Rejouer le diagnostic TXT, hors ligne

Cet outil de développement analyse **la projection texte**. Il ne lit aucun
PDF, ne relance pas l’OCR, ne communique pas avec l’application et ne crée
aucun dossier, export ou dictionnaire de production. Il utilise un nouveau
dossier logique en mémoire, sans historique. On ne peut donc pas lui attribuer
les erreurs survenues avant la projection texte, ni extrapoler à la résolution
entre plusieurs documents d’un dossier.

## Préparer la machine et le dossier

Depuis la branche `investigation/m7-3-identity-recognition`, effectuer la
compilation initiale avec Rust 1.95 :

```sh
cargo build --locked --release -p gliner-bench --features identity-diagnostics --bin m73-identity-diagnostic
```

La compilation initiale peut requérir le réseau pour les dépendances Rust, sans
utiliser le moindre document. Préparer séparément l’actif GLiNER officiel
vérifié, désarchivé, et le fichier de runtime ONNX Runtime 1.24.3 adapté au
système. Utiliser les actifs épinglés dans
[`tools/m3b/model-release.json`](../../tools/m3b/model-release.json) et le
[protocole M7](../../benchmarks/m7/README.md). Le mode automatique réutilise le
chargeur de production, et le lanceur utilise Cargo en mode hors ligne. Le mode
oracle ne charge aucun modèle. Aucun actif ne dépend des documents fournis.

**Ne placez aucun document ni rapport dans le dépôt, un espace synchronisé,
un partage ou un répertoire temporaire commun.** Le rapport détaillé est
confidentiel et **en clair** ; il contient le texte accepté et des associations.
Sous Windows, le répertoire doit hériter des droits de votre seul compte (par
exemple sous `LOCALAPPDATA`, hors dossiers synchronisés). L’outil ne change
pas les ACL et ne remplace ni DPAPI ni la persistance de l’application. Sous
Linux/WSL, préférez le système de fichiers Linux et les droits `0700` pour le
dossier ; les rapports y sont créés en `0600`. L’outil refuse d’écraser un
rapport et refuse d’écrire dans un worktree Git.

## WSL

Depuis le dépôt (renseigner les chemins locaux) :

```bash
OUT="$(mktemp -d "$HOME/pc-identites.XXXXXXXX")"
./scripts/run-m73-identity-diagnostic.sh \
  --txt "$TXT" --models "$MODELS" --ort "$ORT" \
  --out "$OUT" --private-report
```

Utiliser le modèle désarchivé et le fichier `libonnxruntime.so.1.24.3`
de Linux, **pas** la DLL MSVC. L’actif Linux épinglé est le fichier
`onnxruntime/capi/libonnxruntime.so.1.24.3` de la roue officielle PyPI
CPython 3.11 manylinux x86-64, et non le fichier homonyme de l’archive
GitHub. Vérifier son SHA-256 dans `tools/m2/runtime-assets.json` ;
aucune installation Python n’est nécessaire pour exécuter l’outil. L’entrée doit être UTF-8 (+ BOM optionnel),
sans réparation ni conversion implicite. Ne pas utiliser un export
pseudonymisé comme texte source.

## Windows natif

Exécuter le binaire déjà compilé depuis PowerShell :

```powershell
$Out = Join-Path $env:LOCALAPPDATA ("PC-Identites-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $Out | Out-Null
& .\target\release\m73-identity-diagnostic.exe --txt $Txt --models $Models --ort $Ort --out $Out --private-report
```

`$Ort` désigne la DLL Windows vérifiée (`onnxruntime.dll`), et `$Models`
le répertoire de modèle désarchivé.

## Mesurer séparément la résolution

L’oracle contient uniquement des intervalles et catégories, sans identité de
référence. L’option `--gold` reçoit le fichier indépendant utilisé pour le
score : celui-ci ne sert pas au moteur. Les intervalles sont **des octets
UTF-8 demi-ouverts dans le corps après un éventuel BOM**, pas des caractères,
ni des positions OCR. Les références sont non chevauchantes.

```json
[{"span":{"start":0,"end":10},"category":"person"}]
```

Pour les scores, la référence est un objet `mentions` (chaque objet
`{start, end, category, owner?}`) et `legal_negative` (intervalles étiquetés
à préserver). `owner` est un numéro de vérité terrain, facultatif, qui n’est
jamais envoyé au résolveur. Pour lancer la comparaison, réutiliser la commande
de sa plateforme avec `--oracle "$ORACLE" --gold "$GOLD"` à la place de
`--models ... --ort ...`, et un autre dossier de sortie. L’essai automatique
peut aussi prendre `--gold`. Sans référence, pas de précision/rappel ni de
scores de fusion/fracture.

Pour un texte long, `--focus FOCUS.json` retient les scores bruts
recouvrant les octets ciblés (tableau d’au plus 128 objets
`{"start": ..., "end": ...}`). Le filtre ne change ni l’inférence, ni les
candidats retenus par le moteur. Sans filtre, les détails sont plafonnés
par étape ; le rapport indique les événements omis pour chaque étape.
L’absence d’un événement dans un rapport tronqué n’est pas une preuve de
non-détection.

## Quoi lire, quoi partager

- `identity-private.json` : seulement avec `--private-report`. Source,
  étapes disponibles, offsets, groupes, propositions, décisions et valeurs
  **effectivement émises** par la vérification stricte en mémoire. Reste sur
  le poste. Si la revue est obligatoire, aucun remplacement final n’est
  simulé : les propositions ne sont pas un export.
- `identity-aggregate.json` : exclusivement des comptes, ratios, codes
  fixes et mesures CPU/mémoire. Ni extrait, ni dict., nom, identifiant
  de groupe, empreinte ou chemin. Vérifier tout de même les règles de
  partage de votre dossier avant d’envoyer des statistiques d’un petit lot.
- Les masques neutres ne valent pas une attribution. Ce diagnostic ne prend
  aucune décision à la place de l’utilisateur : zéro masque appliqué
  n’est pas une estimation du nombre de masques nécessaires.
- Les scores d’identité ne prennent en compte que les paires de même
  catégorie et comparables (bon intervalle typé, groupe attribué, propriétaire
  annoté). Les abstentions et mauvais intervalles restent visibles dans les
  dénominateurs. Fragmentation = plusieurs prédictions partielles de la
  catégorie attendue, sans frontière exacte ; une seule prédiction tronquée
  est un défaut de frontière mais pas un dédoublement.
- Temps CPU cumulé du processus (tous threads) et pic RAM du processus ;
  ne pas assimiler ces chiffres à ceux de l’application ni comparer entre
  machines. La mesure inclut l’instrumentation. Une série de référence doit
  isoler l’effet du traçage, avec modèles et fichier identiques.

## Exploiter un rapport déjà produit, sans refaire l’inférence

Depuis le dépôt, avec **Python 3.11** (bibliothèque standard, aucun `pip`) :

```bash
ANALYSE="benchmarks/m7/identity-diagnostic/analyze.py"
REPORT="/chemin/prive/identity-private.json"
SORTIE="$(mktemp -d "$HOME/pc-analyse.XXXXXXXX")"
python3 "$ANALYSE" --report "$REPORT" --out "$SORTIE" --find --private-details
```

Sous Windows natif :

```powershell
$Analyse = ".\benchmarks\m7\identity-diagnostic\analyze.py"
$Report = "C:\chemin\prive\identity-private.json"
$Sortie = Join-Path $env:LOCALAPPDATA ("PC-Analyse-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $Sortie | Out-Null
py -3.11 $Analyse --report $Report --out $Sortie --find --private-details
```

Omettre `--find` pour la seule ventilation du document, et `--private-details`
pour ne produire que les agrégats. Avec `--find`, taper le nom dans la saisie
masquée, pas dans la ligne de commande. Pour automatiser, remplacer cette
option par `--query-file` avec un fichier UTF-8 privé. La recherche est
littérale sur des mots entiers, ignore la casse, accepte les différences
d’espacement (y compris les retours à la ligne), mais pas les accents ou
graphies différents. Relancer **l’analyse du rapport**, pas le moteur, pour
chaque variante. Elle donne tous les intervalles en octets, sans normaliser
le texte source.

- **`analyse-aggregate.md` et `analyse-aggregate.json`** : seuls fichiers
  conçus pour être partagés, sous réserve des règles du dossier. Les motifs
  officiels (`identifier`, `ambiguous_identity`, `identity_conflict`) sont
  comptés une fois par décision, avec sa catégorie. Zéro candidat compatible
  signifie zéro dans le plan de revue, pas une preuve d’absence d’identité.
- **`occurrences-locales.json`** : contexte, emplacement, étapes et valeurs
  proposées ; `exact`, `overlap` et `related` distinguent l’intervalle exact,
  un chevauchement et une relation explicitement tracée (par exemple le
  gagnant d’un arbitrage). Les groupes de la trace et les groupes proposés
  par le plan ont des numérotations différentes.
- **`anomalies-locales.json`** (optionnel) : décisions et indices au même
  intervalle ; formes identiques après casse, ponctuation et civilité simple
  réparties entre groupes proposés. Ce dernier signal peut aussi indiquer un
  homonyme. Il ne couvre ni toutes les graphies ni les rapprochements flous.
- **`FOCUS.json`** : premiers 128 intervalles ciblés ; au-delà, les suivants
  sont écrits dans `FOCUS-02.json`, etc. Utiliser un fichier par rejeu avec
  l’option existante `--focus`. Pas de fichier si aucun résultat et aucun
  rejeu automatique. **Ne partager ni ces fichiers ni les autres sorties
  locales.**

**Interprétation.** Dans `seed_resolve`, `overlapping_winner` prouve
qu’un autre intervalle a gagné à cette étape, pas lequel des critères
(priorité de source, confiance, longueur ou départage) a décidé à lui
seul. La matrice indique les sources lorsque le gagnant est retrouvable.
`seed_containment.no_single_contained_model_fragment` regroupe plusieurs
conditions : aucun recouvrement, plusieurs recouvrements ou fragment
incompatible (source, catégorie, limites, etc.). Ce code ne prouve pas une
fragmentation à lui seul. Dans `consolidation`,
`covered_model_fragment`, `covered_review` et `exact_duplicate_of_seed`
sont des suppressions documentées, pas nécessairement des échecs. Pour le
rattachement, lire les signaux `identity_claim`, `propagation` et
`recovery`. Un signal apparié par intervalle et catégorie est un indice,
pas la cause unique de la décision ; les signaux sans catégorie sont
décomptés séparément. Une absence de signal reste non expliquée.
Les événements peuvent se répéter pour une même mention. Ne pas soustraire
`seed_output` de `seed_input` pour compter des erreurs.

**Scores bruts plafonnés.** Les statistiques donnent séparément les
événements conservés, perdus par plafond et exclus par focus. Si des
scores sont absents, le rapport existant ne permet pas de les récupérer.
Relancer avec `--focus` seulement si ces scores sont nécessaires pour
trancher entre détection et arbitrage. Même alors, contrôler le compteur
`dropped` et tenir compte du découpage/tokenisation des fenêtres.
Un score brut n’est pas à lui seul une décision du moteur.

### Préparer une petite expérience oracle locale

1. Choisir quelques identités (inclure un homonyme ou une variante difficile).
   Faire la recherche pour chaque graphie et ouvrir
   `ANNOTATIONS-a-relire.json` dans le dossier privé. Si possible, annoter
   en relisant **le texte original**, avant de regarder le parcours prédit.
   Combiner les intervalles des différents brouillons dans un fichier de
   travail privé. Ajouter les variantes manquantes si nécessaire, sans
   prendre les sorties du moteur pour référence.
2. Relire le contexte de chaque occurrence. Garder uniquement les
   occurrences annotées, remplir `category` (`person` ou `organization`)
   et `owner` (entier positif arbitraire, commun aux variantes d’une même
   personne ou organisation, différent pour les homonymes). Ne pas deviner
   si l’identité est indéterminable. Ajouter éventuellement dans
   `legal_negative` des intervalles `{start, end}` à préserver.
3. Dans un **autre** dossier privé vide, générer les entrées :

   ```bash
   REF="$(mktemp -d "$HOME/pc-oracle.XXXXXXXX")"
   python3 "$ANALYSE" --report "$REPORT" --txt "$TXT" \
     --annotations "$ANNOTATIONS" --out "$REF"
   ESSAI="$(mktemp -d "$HOME/pc-oracle-run.XXXXXXXX")"
   ./scripts/run-m73-identity-diagnostic.sh --txt "$TXT" \
     --oracle "$REF/ORACLE.json" --gold "$REF/GOLD.json" --out "$ESSAI"
   ```

   Sous PowerShell : `py -3.11 $Analyse --report $Report --txt $Txt
   --annotations $Annotations --out $Ref`, puis
   `& .\target\release\m73-identity-diagnostic.exe --txt $Txt
   --oracle "$Ref\ORACLE.json" --gold "$Ref\GOLD.json" --out $Essai`.
   Créer les dossiers privés `$Ref` et `$Essai` au préalable.

La conversion vérifie que le TXT correspond octet pour octet au corps du
diagnostic après son éventuel BOM et rejette les intervalles hors limites,
les chevauchements et les annotations non confirmées. Utiliser ensuite ce
même TXT pour rejouer. Limite oracle existante : 1 Mio de TXT et 4 096
annotations. Le résolveur ne reçoit que les intervalles et catégories ;
les groupes de référence restent dans `GOLD.json`. Un petit lot ciblé
sert à juger la cohérence des mentions annotées, **pas** à mesurer un
rappel global ni à qualifier la confidentialité d’un document complet.

Pour comparer les deux rapports privés et isoler les conflits qui
persistent avec des mentions exactes, voir
[l’expérience appariée du résolveur](M7-3-IDENTITY-ORACLE.md).

Pour interpréter les preuves observées jusqu’au plan de revue et les
candidats écartés puis reproposés, voir
[M7.3.1 · Observer les preuves](M7-3-1-IDENTITY-EVIDENCE.md).
