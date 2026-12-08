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
