# Arbitrages pour intégrer PDFium, PR #18

## Confinement Windows

1. Le [premier essai Windows](https://github.com/XavBertrand/pseudocraft/actions/runs/47298054818) a compilé et rendu la fixture publique, mais `CreateProcessW` a retourné 203 avant le démarrage du worker isolé. Le lanceur fournit désormais seulement `SystemRoot` et les chemins vérifiés du profil AppContainer éphémère, sans hériter de l'environnement du courtier.
2. Le [deuxième essai](https://github.com/XavBertrand/pseudocraft/actions/runs/47300270353) a créé le processus suspendu ; la vérification du jeton a bloqué sur la classe Win32 46 (erreur 87), avant l'envoi d'un document. Le code ne traite pas cette erreur comme un succès.
3. Le [troisième essai](https://github.com/XavBertrand/pseudocraft/actions/runs/47300795885) passe la vérification du SID, des capacités et des ACL témoins avant la reprise ; le processus isolé échoue ensuite avec [`STATUS_DLL_INIT_FAILED` (0xC0000142)](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-erref/596a1078-e883-4972-9bbc-49e60bebca55). Cela ne désigne pas le module en cause. Le workflow sépare désormais démarrage du processus LPAC, vérification des restrictions et rendu PDFium. Aucune ACL globale, capacité réseau ou exemption n'est modifiée.

Les kits ne traitent que les fixtures épinglées. Si le test de rendu et de refus de documents hors corpus passe, mais pas le confinement, seul un kit **NOT-QUALIFIED** est publié, avec son verdict explicite. Lancer `Verifier-PDFium.cmd` après extraction sur Windows 11 standard ; pas d'installation Python ni de configuration PDFium, pas de PDF à fournir. Un succès sur le runner Windows Server ne constitue ni une recette Win11 8 Go, ni une activation de PDFium pour les fichiers privés. Le ZIP et le Setup de l'application ne contiennent pas le worker à ce stade. L'export Markdown reste désactivé.

## Inventaire PDFium et OCR

Le worker Linux retourne les candidats natifs et les boîtes normalisées dans la page affichée. La géométrie est transformée dans le repère de lecture sans changer la provenance affichée. Les modes de peinture invisibles, alpha nul et cas de géométrie, de marques, d'occlusion ou de rognage non résolus sont exclus de la projection native. Les formes non parcourues sont signalées ; une liste d'images vide ne permet pas de désactiver l'OCR. Le flux est borné et transporté par pipe ; aucun texte extrait n'entre dans les rapports ou la CI.

La fusion expérimentale est comparée à **la même** exécution OCRS/PP-OCRv5, au même DPI et avec la même correction LCNet. Un texte peint avec de l'encre dans sa boîte peut entrer comme hypothèse native, pas comme couverture vérifiée. Le texte exact ne disparaît que lorsque sa boîte chevauche fortement la même occurrence. Un conflit laisse les deux hypothèses visibles et signalées ; on n'en déduit pas de texte canonique. Pour l'instant l'OCR pleine page est conservé sur toutes les pages : l'inventaire des objets n'est pas une preuve de couverture.

Une région OCR vide n'est écartée que si tous ses pixels rendus sont exactement blancs. Aucun graphique, manuscrit, texte pâle ou dégradé n'est retiré automatiquement par cette règle. L'ordre, les groupes et les cellules restent des hypothèses ; l'export lira plus tard des groupes structurels explicites et non une concaténation de ces hypothèses. Le balisage manuel du manuscrit est inchangé.

## Comparaison appariée sur le corpus privé

Première fusion de revue : 10/10 documents et 35/35 pages analysées, dont **13 pages avec des candidats natifs peints**. Comparer les lignes de la projection de revue, pas une transcription finale. Les repères MuPDF restent un proxy indépendant (pas une vérité terrain) ; ceux de Tesseract sur les 22 autres pages sont inchangés. Temps enfants à 200 ppp, inventaire et OCR à froid inclus : p50 2,95 s, p95 4,74 s, sous Linux. Pic enfants échantillonné : 245,6 Mio, hors processus de référence et parent.

| Repères MuPDF à leur position | OCR pleine page | Avec hypothèses natives | Nombre d'ancres |
|---|---:|---:|---:|
| Montants | 18 | 34 | 35 |
| Dates | 90 | 92 | 129 |
| Références | 3 | 9 | 13 |
| Mots accentués | 280 | 323 | 381 |
| Autres mots retenus | 1 342 | 1 642 | 1 736 |

Ce gain indique que des valeurs existent dans une des hypothèses à l'endroit attendu. Il **ne** valide pas leur sélection automatique ni leur association à la bonne cellule. Au départ, 60 rapprochements exacts coexistent avec 1 450 conflits de candidats : la différence de segmentation entre objets PDF et lignes OCR en est une cause possible, pas 1 450 erreurs OCR prouvées. Le banc isole aussi les variations de séparateurs numériques et les segments adjacents sur une même ligne, sans corriger les transcriptions. Sur les montants/dates/références du proxy, les écarts initiaux restants ont bien une boîte d'OCR à proximité ; aucun n'a été expliqué par ces deux règles précises. Reconnaissance, normalisation plus complexe, géométrie et segmentation doivent encore être distinguées par revue ciblée.

La règle de suppression des boîtes vides prouvées blanches retire 5 détections sur D09 : le nombre de pages avec une zone illisible signalée passe de 28 à 26, et les ambiguïtés d'ordre augmentent de 31 à 33 dans la projection initiale avec les deux hypothèses. Aucune réduction d'avertissement n'est déclarée sur les zones sombres, graphiques ou manuscrites. Sur les 12 fixtures indépendantes, 73/80 champs avant et après. Ne pas introduire PP-OCRv6 en plus sur chaque page : le gain de corroboration native est concentré sur les pages qui en disposent ; les autres restent sur la voie OCR existante.

**Rejeu ciblé des 13 pages natives :** une occurrence native déjà présente exactement une fois dans une boîte OCR qui la couvre, sur la même ligne, n'est plus dupliquée même si la boîte OCR englobe davantage de texte. **306** détections de conflit sur **1 450** sont reclassées en accord de segmentation (1 144 conflits candidats restants, −21 %), sans perdre de correspondance dans les cinq catégories du tableau. Les fautes ou divergences ambiguës ne sont pas supprimées. Les 290 caractères natifs incertains relevés sur D06 et D09 restent exclus, avec avertissement. L'ordre de lecture ne s'améliore pas avec cette seule règle.

**Décision de livraison :** ne pas activer ce rendu de revue pour des fichiers privés sous Windows à ce stade. Il faut d'abord une exécution isolée réussie sur la cible Windows 11 standard et valider les zones restantes du pipeline, notamment rapprochement des lignes, formes non énumérées et ordre des tableaux. Aucun rendu n'entre dans l'export Markdown.

Reproduire le passage apparié avec `qualify.py --hybrid --mupdf-packages … --tessdata …` et les mêmes modèles que [QUALIFICATION.md](QUALIFICATION.md). La référence et les candidats sont montés par descripteurs anonymes distincts. Seuls des résultats agrégés sont renvoyés par le pont Rust à la fin de chaque page.
