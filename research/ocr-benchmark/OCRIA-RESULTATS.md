# OCRia-nano-1 et Indra OCR : comparaison locale

**Résultat.** Sur 12 pages de synthèse FR/EN, Indra extrait **76/80 valeurs fictives exactes**, OCRia **69/80**. Ce sont deux pipelines PDF → texte, pas seulement deux reconnaisseurs appliqués aux mêmes découpes. Ils lisent les scans simples, les rotations de 90°/270° et le cas mixte; ils entrelacent encore des colonnes indépendantes. Les erreurs se concentrent sur les références ambiguës dans les tableaux. Aucun des deux ne justifie le passage à l'export automatique: un bon CER général ne suffit pas à empêcher une omission ou une substitution.

## Rejouer

Le code produit seulement des compteurs sur les PDF **synthétiques** produits par [generate.py](generate.py). Fournir des dossiers différents pour ce corpus, pour les exécutables, pour les poids et pour les sorties. Aucun PDF ni texte privé dans cette annexe.

- **OCRia** : [LiteParse natif 2.22.0](https://github.com/run-llama/liteparse/releases/tag/crates-v2.22.0), release Rust/Linux x64, bundle [OCRia-nano-1 v1.0.1](https://huggingface.co/llamaindex/OCRia-nano-1/tree/fcc83535ef41d3d67684cec5878c29a3d880e976) et ORT CPU 1.31.1. Le [code de l'installateur](https://github.com/run-llama/liteparse/blob/crates-v2.22.0/crates/liteparse/src/models.rs) vérifie les empreintes des modèles et du runtime. Le SHA-256 de l'archive CLI Linux a été consigné dans [ocria_models.json](ocria_models.json).
- **Indra** : [indra-ocr 1.2.0](https://pypi.org/project/indra-ocr/1.2.0/), [bundle v1.2.0, commit a04fa10](https://huggingface.co/datalab-to/indra-ocr/tree/a04fa100e778192aa54d040a983983c6d3ee4ce5), ORT CPU 1.32.0, OpenCV Headless 5.1.0.95, PDFium via pypdfium2 5.13.0, Python 3.12. Cette comparaison **sans mathématiques** porte sur le pipeline détection, orientation, reconnaissance, ordre, structure, avec tous ses modèles non mathématiques requis ou optionnels. Les empreintes des fichiers utilisés sont dans le manifeste.
- **Commun** : rendu PDF 200 dpi, moteur explicitement sélectionné (pas de bascule implicite vers Tesseract), conservation des en-têtes et pieds quand l'option existe. Le runner interdit la création de sockets réseau et io_uring_setup au niveau Linux, même si les applications changent leur comportement. LiteParse utilise un socketpair Unix interne pour démarrer Tokio; autoriser cette paire ne lui permet pas d'ouvrir une connexion externe. Pas de service d'OCR distant. Phase de provisionnement de poids publics séparée, sans corpus.

Après lecture des licences citées plus bas, sur une configuration Linux comparable :

```bash
# Exécuter depuis research/ocr-benchmark. La base Python inclut les dépendances
# communes de bench.py / generate.py : Pillow, PyMuPDF et psutil.
python generate.py "$SYNTH"

# Télécharger et extraire l'archive Linux x64 officielle dans $LIT_DIR au préalable.
HOME="$LIT_HOME" "$LIT_DIR/lit" models pull ocria-nano@1.0.1
python ocria_bench.py ocria "$SYNTH" ocria_liteparse_metrics.json \
  --bin "$LIT_DIR/lit" --lit-home "$LIT_HOME"
python ocria_liteparse_batch.py "$LIT_DIR/lit" "$LIT_HOME" "$SYNTH" ocria_liteparse_hot.json
# Pour plafonner effectivement la bibliothèque ORT de LiteParse à un CPU logique,
# ajouter taskset -c N aux deux dernières commandes (N doit être autorisé).
# Le paramètre --num-workers limite les pages concurrentes, pas les threads ORT.

python -m venv --system-site-packages "$INDRA_VENV"
"$INDRA_VENV/bin/pip" install 'indra-ocr==1.2.0' 'onnxruntime==1.32.0' \
   'opencv-python-headless==5.1.0.95' 'pypdfium2==5.13.0'
python ocria_fetch_indra.py "$INDRA_MODEL_DIR"  # nécessite curl, ne lit aucun PDF
python ocria_bench.py indra "$SYNTH" ocria_indra_metrics.json \
  --bin "$INDRA_VENV/bin/indra-ocr" --indra-model "$INDRA_MODEL_DIR"
"$INDRA_VENV/bin/python" ocria_indra_warm.py "$INDRA_MODEL_DIR" "$SYNTH" ocria_indra_hot.json
```

Le téléchargement officiel Indra a échoué initialement sur le proxy SOCKS de la VM (dépendance socksio absente), **pas** en inférence. L'installation reproductible utilise HTTPS au commit exact et vérifie taille / SHA-256, puis réutilise les seuls fichiers locaux; aucune modification de produit. Ne pas confondre ce problème de provisionnement avec la qualité d'OCR.

## Mesures

La référence est la concaténation des lignes dans l'ordre attendu, avec normalisation NFC des caractères Unicode et des espaces. CER/WER **avec** ordre (donc une permutation de lignes pénalise les deux). Exhaustivité : recouvrement multiensemble des mots, insensible à la casse. Champs : occurrences exactes bornées par caractères non alphanumériques, dans le texte de la page synthétique à une seule page; diagnostic additionnel sensible à la casse. Les scores des tables utilisent la sortie structurée Markdown/HTML: ligne complète, chaque valeur dans sa colonne, pas seulement les trois chaînes présentes quelque part. Les spans complexes et la géométrie des cellules demandent un protocole distinct; le script ne les appelle pas validés. Les champs rows_colocated des JSON ne sont qu'un proxy du texte brut et ne doivent pas être comparés au score HTML.

| Score (micro, cumul) | OCRia/LiteParse | Indra sans math |
|---|---:|---:|
| CER | 279/3 952 = 7,06 % | 276/3 952 = 6,98 % |
| WER | 55/585 = 9,40 % | 49/585 = 8,38 % |
| Mots retrouvés | 574/585 | 581/585 |
| Mots accentués retrouvés | 150/150 | 150/150 |
| Noms exacts | 23/23 | 23/23 |
| Adresses exactes | 23/23 | 23/23 |
| Dates exactes | 11/11 | 11/11 |
| Références exactes | 12/23 | 19/23 |
| Champs exacts, même sensibles à la casse | **69/80** | **76/80** |
| Adjacences dans l'ordre attendu | 46/48 | 46/48 |
| Lignes de tableau exactes, valeurs dans leur colonne | 4/12 | 8/12 |
| Faux tableaux sur pages à deux colonnes | 2/2 | 2/2 |

| Cas (une page) | Champs exacts OCRia / Indra | CER OCRia / Indra | WER OCRia / Indra | Lignes structurées fiables OCRia / Indra |
|---|---:|---:|---:|---:|
| clean | 3/4 · 4/4 | 0.3% · 0.0% | 1.8% · 0.0% | s/o |
| columns | 8/8 · 8/8 | 58.1% · 59.8% | 63.2% · 65.8% | s/o |
| degraded | 4/4 · 4/4 | 0.0% · 0.0% | 0.0% · 0.0% | s/o |
| en-columns | 8/8 · 8/8 | 59.3% · 59.3% | 60.6% · 60.6% | s/o |
| left270 | 4/4 · 4/4 | 0.0% · 0.0% | 0.0% · 0.0% | s/o |
| merged | 9/12 · 11/12 | 1.1% · 0.4% | 7.3% · 2.4% | 1/4 · 3/4 |
| mixed | 4/4 · 4/4 | 0.0% · 0.0% | 0.0% · 0.0% | s/o |
| right90 | 4/4 · 4/4 | 0.0% · 0.0% | 0.0% · 0.0% | s/o |
| ruled | 9/12 · 11/12 | 1.3% · 0.4% | 8.3% · 2.8% | 1/4 · 3/4 |
| skew4 | 3/4 · 4/4 | 0.3% · 0.0% | 1.8% · 0.0% | s/o |
| unruled | 10/12 · 10/12 | 0.8% · 0.8% | 5.6% · 5.6% | 2/4 · 2/4 |
| upside180 | 3/4 · 4/4 | 0.3% · 0.0% | 1.8% · 0.0% | s/o |

**Latence CPU, mémoire.** VM Linux x64, AMD EPYC 9V74, 9 CPU logiques disponibles, ~9,7 Gio de RAM visible, tâches concurrentes possibles; pas de GPU ni GLiNER. Chaque PDF synthétique contient une page, donc temps document = temps page dans cette série uniquement.

| Mesure | OCRia/LiteParse | Indra 1.2.0 |
|---|---:|---:|
| CLI froid complet (médiane des 12 médianes de 3 lancements, inclut PDF/rendu/prétraitement/sortie, poids sur disque) | 1,38 s | 2,39 s |
| Pic RSS échantillonné max sur les CLI, 15 ms | 323 Mio | 482 Mio |
| Chaud, sessions réutilisées, médiane | 728 ms/doc (9 CPU disponibles), 957 ms/doc (affinité 1 CPU) | 327 ms/doc (un thread ORT demandé) |
| Initialisation | Première conversion batch ≈ 1,84 s à 9 CPU (initialisation ORT différée + conversion + écriture), pas d'isolation native du chargement seul | Import 85 ms; sessions 1,61 s dans le runner Python; première conversion 866 ms |
| Pic RSS chaud | 315 Mio batch 9 CPU ; 314 Mio affinité 1 CPU | 508 Mio process réutilisé |

OCRia démarre une seule tâche OCR concurrente, mais ses sessions ORT prennent l'affinité CPU visible par défaut; le test affinité 1 CPU plafonne les threads effectifs. Sur un passage CLI froid par page à 1 CPU, médiane 1,64 s, pic 322 Mio, qualité identique sur les champs et le CER. Indra utilise un thread ORT demandé par le CLI/API, sans affinité de processus. Les latences à chaud sont **de bout en bout** côté batch CLI OCRia (écriture JSON incluse), et côté API Python Indra (sans sérialisation disque); ne pas en déduire un ratio d'inférence isolée ni des performances Windows. Indra expose toutefois, dans ses mesures JSON à chaque page, rendu/prétraitement, orientation, détection et reconnaissance séparés.

Indra rapporte l'application effective des rotations de correction 270°/180°/90° et un deskew de −4°. Pour OCRia, la présence des champs dans le texte témoigne d'une lecture correcte sur les deux quarts de tour; le JSON testé n'expose pas l'angle de correction, et sur l'inversion/inclinaison une référence reste fausse. OCRia représente la cellule d'en-tête fusionnée avec un colspan 3 (vérification visuelle de ce cas, pas de généralisation).

### Exemples entièrement fictifs

- Page *clean*: OCRia écrit **TEST-Q0051** à la place de **TEST-Q005I** dans une ligne autrement exacte, alors qu'Indra garde le **I**. Un CER d'un caractère ne décrit pas le coût pour la pseudonymisation : la référence est différente.
- Tableau *ruled*: Indra restitue correctement les trois colonnes en HTML; pour une ligne, **TEST-0O51I** devient **TEST-0051I**. Cette erreur est locale au texte de cellule; ce n'est pas une erreur de liaison à la ligne.
- Deux colonnes FR/EN: les deux moteurs émettent un faux tableau (HTML chez Indra, Markdown chez LiteParse), avec deux identités par ligne; le contenu des champs est présent, mais la lecture attendue va du début à la fin de la colonne gauche avant la droite. La différence ne sera pas corrigée en augmentant simplement la taille du reconnaisseur.
- Mixte: le titre natif et la couche image sont lisibles sur ce cas; cela ne couvre pas les PDF où une couche OCR invisible, incorrecte et partiellement recouvrante doit être écartée. Pas de généralisation à tous les PDFs mixtes.

## Contraintes d'intégration et licence

- **OCRia / LiteParse** : binaire Rust et [API OCR d'image RGB publique](https://github.com/run-llama/liteparse/blob/crates-v2.22.0/crates/liteparse/src/ocr/ocria/mod.rs); une adaptation **image** découple l'OCR de PDFium, mais il resterait à intégrer layout, ordre et tables sans dupliquer PDFCraft, et à vérifier la cohabitation des versions ORT avec GLiNER. Le CLI complet utilise PDFium. Le package natif Windows x64 est proposé par la release; il n'a pas été exécuté ici. Bundle testé : **31 472 242 octets** de modèles/configurations, **60 836 074 octets** cache complet avec ORT et licence. Le [modèle a sa propre licence](https://huggingface.co/llamaindex/OCRia-nano-1/blob/fcc83535ef41d3d67684cec5878c29a3d880e976/LICENSE) : benchmark expressément permis, limites de 2 M USD (revenus et financement) hors exceptions; service concurrent interdit sauf recherche. La licence du code LiteParse ne rend pas les poids librement redistribuables pour tous les usages.
- **Indra** : Python expérimental ici, poids ONNX et compatible CPU; **ce n'est pas** un port Rust du pipeline 1.2.0. OAR-OCR possède une implémentation Indra native, mais ne pas lui attribuer les résultats 1.2.0 sans vérification de parité versions. Portage OCR seul distinct du portage des tables, orientation, modèles de langue et ordre. Windows 11 / 8 Go / GLiNER simultané non mesurés. Bundle profil sans math : **89 059 535 octets** de poids/configurations, hors ORT et licence. [Licence des poids](https://huggingface.co/datalab-to/indra-ocr/blob/a04fa100e778192aa54d040a983983c6d3ee4ce5/LICENSE) distincte d'Apache-2.0 pour le code : limites de 5 M USD revenus et financement hors exceptions, restriction de concurrence. Pas de téléchargement par défaut dans un produit open-source à vocation générale au seul motif que la plateforme est publique.

**Choix :** conserver ces deux moteurs comme témoins de recherche. Indra donne une cible qualité sur les trois rotations et le mélange natif/scan; OCRia démontre l'intérêt d'un local natif sans Python. Aucun ne devrait être le moteur distribué par défaut avant clarification de licence. Transposer l'architecture gagnante par étapes avec des composants permissifs : redressement séparé, géométrie et ordre explicites, reconnaissance et vérification des champs par zone, puis revue humaine des lignes et zones non couvertes.
