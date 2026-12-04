# Résultats mesurés

**PDFium direct ouvre 10/10 et rend 35/35 pages. Le worker natif Rust rend également 35/35 à 200 ppp.** Sur ce corpus, QPDF n'ajoute aucune page à PDFium. Le prototype garde **12/12 champs exacts** sur les trois pages tournées synthétiques lorsqu'il relie les rasters PDFium au pont LCNet/OCR, contre 0/12 avec une rotation manuelle nulle. Ce résultat ne vaut ni validation d'exhaustivité privée ni activation dans l'application Windows.

## Quatre chaînes, dix documents

Les cellules indiquent **pages rendues / pages identifiées**. Un tiret est un document refusé avant rendu. A et C passent par l'aperçu complet PDFCraft de la version synchronisée après M6 (c842c38) ; B et D séparent rendu et décompte de texte natif.

| Pièce | A PDFCraft | B PDFium | C QPDF → PDFCraft | D QPDF → PDFium | Pages avec texte natif détecté par B | Indices image B | QPDF avertissements |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| D01 | 1/1 | 1/1 | 1/1 | 1/1 | 0 | 1 | 0 |
| D02 | — | 1/1 | — | 1/1 | 0 | 1 | 0 |
| D03 | — | 1/1 | 1/1 | 1/1 | 0 | 1 | 0 |
| D04 | — | 2/2 | — | 2/2 | 0 | 2 | 8 |
| D05 | 1/1 | 1/1 | 1/1 | 1/1 | 0 | 1 | 0 |
| D06 | — | 4/4 | — | 4/4 | 4 | 1 | 0 |
| D07 | 8/9 | 9/9 | 8/9 | 9/9 | 0 | 9 | 0 |
| D08 | 7/7 | 7/7 | 7/7 | 7/7 | 0 | 7 | 0 |
| D09 | — | 7/7 | — | 7/7 | 7 | 7 | 0 |
| D10 | — | 2/2 | — | 2/2 | 2 | 2 | 0 |
| **Total** | **17/18** | **35/35** | **18/19** | **35/35** | **13** | **32** | **8** |

A ouvre quatre pièces, dont D07 partiellement ; C en ouvre cinq, dont la même D07 partiellement ; B et D ouvrent les dix. Aucune page B n'a déclenché le seuil expérimental d'image pratiquement blanche. Les 35 sont également rendues par MuPDF ; écart de luminance de la vignette PDFium/MuPDF **0,97/255 en médiane, 1,83/255 max**, à cette résolution. Les **35 rasters et 35 extractions textuelles** B/D sont identiques paire à paire avec les paramètres du banc, après normalisation Unicode du texte et sans formes/annotations interactives. Ni le score visuel, ni le texte natif détecté, ni cette égalité ne garantissent que la couche visuelle contient tout ce qu'Adobe, Chrome/Edge avec interface et formulaires actifs, ou un humain verraient.

### Diagnostics par cas

- **D02** : le parseur strict de diagnostic lit une table classique et un JPEG, mais la prévalidation PDFCraft du parcours A refuse. La normalisation fait évoluer ce refus vers profil non pris en charge sans obtenir une admission. PDFium lit une page et MuPDF la rend aussi. Pas d'exception scanner ajoutée.
- **D03** : même type de pièce scannée, mais réécrire la structure via QPDF suffit pour faire passer l'aperçu PDFCraft (1/1). Directement, PDFium la lit sans normalisation, avec le même bitmap qu'en sortie QPDF.
- **D04** : neuf entrées de la table classique ne pointaient pas exactement sur leur en-tête d'objet dans le diagnostic précédent. PDFium indique un xref non valide et récupère deux pages ; QPDF signale huit avertissements et rend les deux mêmes pages avec PDFium. PDFCraft refuse la variante normalisée au titre de son profil. Il faut signaler la récupération dans une interface future, même avec deux rendus cohérents.
- **D06** : catalogue/ressources hors profil PDFCraft même après normalisation. PDFium trouve quatre pages de texte et un indice image sur une page ; QPDF ne change aucune des quatre sorties. Le mélange des sources reste à qualifier avant d'en faire une projection fiable.
- **D07** : la #18 sécurisée préserve la numérotation mais n'en rend que huit dans son enveloppe de travail ; C ne change pas cette situation. PDFium rend les neuf sans QPDF. Les mesures ne justifient pas de supprimer les limites d'un parseur dans le processus principal.
- **D09** : le pointeur structurel refusé par PDFCraft est accepté par PDFium, qui annonce une table utilisable et rend sept pages avec texte et image détectés. La normalisation ne suffit pas à rentrer dans le profil PDFCraft, et les rasters/textes B et D restent égaux. Le désaccord des parseurs n'est pas une preuve de perte ou de validité exhaustive.
- **D10** : mélange de ressources JPEG et CCITT, non qualifié intégralement par le profil de revue PDFCraft. PDFium rend les deux pages ; aucune amélioration par normalisation.

## Qualification isolée et performance

Linux x64, CPU AMD EPYC 9V74, affinité un CPU, VM partagée. Les démarrages, empreintes et mesures d'usage mémoire sont compris dans le worker Rust mesuré : chaque page à 200 ppp **0,068 s p50, 0,150 s p95**, maximum observé **0,200 s**, RSS arbre de processus échantillonné **59,8 Mio** au maximum des 35 rendus. Ce chiffre n'inclut ni OCR, ni Tauri, ni WebView2, ni GLiNER. Les durées de A/C incluent OCR au contraire : elles ne constituent pas une comparaison chronométrique des deux moteurs de rendu. Le fichier [RESULTATS.json](RESULTATS.json) contient durées par document, RSS, contrôles et compteurs. Les mesures Python de B et D incluent import du référent MuPDF et comparaison, pas le futur coût du produit.

**19 cas synthétiques qualifiés avec le banc PDFium/QPDF** : 17 ont rendu les pages attendues (48 pages dont la fixture de 32 pages), l'entrée chiffrée exige son mot de passe, le document irrécupérable est refusé. Mot de passe local interactif, valeurs des formulaires dynamiques, pièces jointes et provenance fine du texte ne sont pas livrés. Les xref compressées, object streams, mises à jour incrémentales et images CCITT/JPEG/JPX fonctionnent sur leurs fixtures. L'exemple d'actions actives est rendu sans activer les formulaires/actions. Les mesures thématiques ne constituent pas un audit de sécurité de PDFium.

**Gates restants** : vérification réelle du confinement et des ACL sous Windows 11 standard, borne de lecture progressive pour gros PDFs, annulation/état de progression, preuve de texte/ordre/coordonnées native avant fusion avec l'OCR, signalement UI des anomalies et fonctionnalités non prises en charge. La PR contient une voie de recherche exécutée hors ligne ; la parité 35/35 n'est **pas livrée à l'application Windows** et le portable/Setup n'embarque pas ces binaires. L'export OCR reste désactivé.

### Versions et tests reproductibles

Le périmètre service Rust, exemple et feature de recherche activés, passe Clippy strict et **88 tests** sur Linux (9 ignorés par défaut). Le worker Rust autonome passe son test unitaire, sa qualification synthétique et son autocontrôle exec sous le harnais bwrap. L'interface et le contenu du packaging ne sont pas modifiés. Le job Windows vérifie aussi la compilation et les tests du pont optionnel, sans DLL PDFium ni lancement d'un worker Windows. Temps médians par document ouvert (périmètres différents) : **A 19,49 s**, **B 0,776 s**, **C 9,34 s**, **D 0,695 s**. Les cohortes A et C ne comprennent respectivement que quatre et cinq pièces et incluent l'OCR ; l'écart B/D est mesuré sans contrôle thermique dans une VM partagée et n'est pas présenté comme un gain de QPDF.
