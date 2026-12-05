# Compatibilité PDF : preuve de faisabilité isolée

## Décision proposée

**Retenir PDFium comme candidat pour la lecture et le rendu généralistes, dans un worker séparé. Ne pas ajouter QPDF au produit.** Préserver pour l'instant le chemin PDFCraft de l'application et ses contrôles d'extraction vérifiée. Le worker PDFium et son raccord OCR sont des exécutables de recherche, sans appel Tauri, pas un fallback activé dans le portable Windows. Exposer des pages à l'utilisateur professionnel sous Windows nécessite la qualification réelle du [lanceur AppContainer](WINDOWS-ISOLATION.md). L'export OCR reste interdit et aucun export Markdown n'est ajouté.

Trois niveaux indépendants sont vérifiés dans ce dossier :

- Banc comparatif : PDFCraft tel qu'il est utilisé en aperçu, PDFium seul, normalisation QPDF puis chacun des deux moteurs. PDFium et QPDF sont appelés dans des processus cloisonnés, jamais dans l'interface.
- [Worker Rust](pdfium-worker/README.md) : même binaire PDFium épinglé, PDF fourni sur stdin, diagnostic borné ou un raster P5 complet sur stdout. Aucun JavaScript, environnement de formulaire, ouverture d'URL, lancement d'application, pièce jointe ni extraction interactive. Le pilote Linux est expérimental.
- Pont natif, sous la fonctionnalité Cargo opt-in **pdf-compat-research** : valide taille, format et longueur du P5, appelle LCNet et le Reader OCR existant en Rust, restitue des **compteurs**. Pas de service réseau, pas de Python pour le worker ou ce pont, pas de nouveau chemin pour exporter, modifier un dossier ou appeler DPAPI.

## Banc et provenance

Les entrées privées sont les mêmes dix pièces et 35 pages que la PR #17. Les scripts ne publient que des comptes et des mesures. Les comparaisons d'égalité se font en mémoire ; ni les empreintes des pages privées ni leurs textes ou pixels ne sont conservés dans le rapport. Les flux de données anonymes ont un compteur de liens vérifié à zéro et les copies QPDF passent par mémoire/FD, sans réécriture de l'original.

Le candidat PDFium est **159.0.8149.0**, build source toolchained livré avec **pypdfium2 5.15.2** manylinux x86-64. SHA-256 du wheel : **dc31aea5b0fb9fefc9b537a65f4113980b2c40798445736a7e6565bc85161e37** ; SHA-256 de la bibliothèque réellement chargée : **c76dc0f7839644bfa7c3e3107a6068df714e339c861bb7d4519907b821d427f9**. Le second moteur de normalisation est **libqpdf 12.4.2**, exporté par **pikepdf 10.18.3** pour CPython 3.12 Linux x86-64, wheel SHA-256 **0ef30739c76ab41811dd2037e74766d440d4ae3de55416a540a2f8b9eaef8c22**. C'est l'API du moteur QPDF, pas une deuxième commande qpdf préinstallée. PDFCraft/ORT : versions inchangées de la PR #18, figées par Cargo.lock et le manifeste de l'ORT.

[API PDFium amont](https://pdfium.googlesource.com/pdfium/+/main/public/fpdfview.h) ; [pdfium-render](https://github.com/ajrcarey/pdfium-render) ; [moteur QPDF et licences](https://github.com/qpdf/qpdf) ; [guide QPDF](https://qpdf.readthedocs.io/en/stable/cli.html). PDFium est publié sous licence BSD 3 clauses avec licences propres à ses composants ; pypdfium2 annonce BSD-3-Clause et Apache-2.0 avec notices tierces. QPDF est en Apache-2.0 ; le wrapper pikepdf en MPL-2.0. Ces wrappers Python sont **réservés aux scripts de banc**, pas des dépendances utilisateur. Avant distribution Windows : choix du fournisseur du DLL ou build reproducible, revue des licences transitives/avis, fournisseur et version enregistrés, attestations de construction et mises à jour de sécurité, SHA-256 contrôlé par le lanceur. La roue Linux testée ne valide pas un DLL Windows. Aucun binaire n'est versionné ici.

Le wrapper [pdfium-render](https://github.com/ajrcarey/pdfium-render) offre une API typée et de nombreux bindings (y compris les formulaires). Ce prototype utilise plutôt une surface C minimale liée depuis Rust, pour expliciter les opérations permises et lier l'empreinte de la bibliothèque, sans ajouter les APIs de formulaires ou de liens. C'est un compromis à réévaluer si la surface autorisée grandit. Bannir les appels actifs vaut quel que soit le choix du wrapper.

## Méthode et limites des comparaisons

- **A** : exécutable release de l'aperçu PseudoCraft c842c38. L'ouverture est celle de son admission de sécurité ; les compteurs d'image et de texte viennent du type de page et des lignes natives vérifiées de l'aperçu, pas d'une extraction générique en dehors de ce chemin. Son temps inclut la reconnaissance OCR.
- **B** : PDFium direct. Chaque page est chargée puis rasterisée à jusqu'à 144 ppp dans un budget de 4 Mpx ; texte natif non blanc et images accessibles au niveau objet jusqu'à profondeur 3 sont dénombrés indépendamment. Valeur “texte présent” n'implique pas que ce texte soit visible, exhaustif ou bien ordonné. Les formulaires dynamiques ne sont pas initialisés et les annotations actives ne sont pas dessinées.
- **C** : normalisation structurale QPDF, sans normaliser les instructions de contenu, puis le même binaire PDFCraft que A, sous les mêmes contrôles. Les avertissements QPDF ne sont pas supprimés, mais seulement mis en catégories non confidentielles.
- **D** : même normalisation, puis exactement le même PDFium et les mêmes options que B. Comparer les compteurs, le nombre de pages, le rendu et le texte de B et D avant d'inférer un bénéfice de QPDF.
- Vérification visuelle calculée : luminosité moyenne absolue entre des vignettes PDFium et **MuPDF** indépendantes, 160×160, sans annotations ; le moteur de référence sert de contrôle, pas de vérité humaine. Les bitmaps de B et D sont comparés exactement en mémoire. Un faible écart moyen ne prouve ni la bonne perception d'un petit texte, ni la fidélité des formulaires. Pas d'audit visuel humain exhaustif du corpus privé. Les lecteurs Chrome/Edge/Acrobat eux-mêmes n'ont pas été lancés sur ces pièces ; PDFium et MuPDF ont réellement été exécutés.
- Worker natif : une page par appel à 200 ppp, vérification de complétude du P5 et des bornes, puis libération de l'image. Le coût inclut démarrage, vérification du binaire et ouverture du document. Protocole distinct de B (qui rend un document par processus). Avec une session séquentielle persistante mais limitée, le coût d'ouverture pourrait être amorti.
- La comparaison ne valide pas l'ordre de lecture, ni la complétude native/OCR page par page. Les 35 rendus ne signifient pas 35 pages dont le contenu a été extrait : le chaînage OCR a été qualifié sur une vérité terrain **synthétique**, pas validé globalement sur ce corpus privé.

## Isolation Linux mesurée, Windows non qualifié

Le superviseur Linux vérifie un espace de montage bwrap séparé et en lecture seule, sans /home et sans les dossiers de travail ou données de l'application. Entrées explicitement fournies au worker, aucun environnement utilisateur hérité. Espaces utilisateur, PID, IPC et UTS séparés et pas de création de nouveaux espaces par le worker. Le namespace réseau dédié ne démarre pas dans cet environnement (restriction Netlink) : le réseau est **bloqué par filtre seccomp**, avant exec, testé pour IPv4, IPv6 et Unix. Le filtre interdit notamment les sockets, io_uring et l'accès interprocessus intrusif. Le processus Rust verrouille aussi execve et execveat avant de lire l'entrée ; l'auto-test sous bwrap a observé EPERM sur les deux. Les programmes Python du banc appliquent un second filtre bloquant exec avant lecture du PDF. Aucun binaire de navigateur n'est utilisé pour lire une pièce côté réseau.

Les tests ont observé : fichier sentinelle créé côté hôte invisible, répertoire personnel invisible, refus d'écriture dans la racine isolée, exec et sockets refusés, PID séparé, plafond mémoire (mmap de 1 Gio refusé), délai dépassé suivi de nettoyage, sortie plafonnée, crash d'un worker suivi de la poursuite du banc, descripteurs de transit sans nom (nlink 0). Les échecs sont traités comme échecs, pas comme une page réussie. La lecture n'a aucun accès aux bases ou clés PseudoCraft ; les deux implémentations ne partagent pas le processus Tauri. Ce confinement de laboratoire n'est pas une analyse de sécurité exhaustive et ne vaut **aucune** qualification Windows.

La limite du démonstrateur Rust est 16 Mio d'entrée, 32 pages par document et 6 Mpx/3 000 px par rendu ; le banc Python utilise des limites également bornées (32 Mio, 256 pages, 4 Mpx). Ce ne sont pas les objectifs de distribution. Pour les gros documents, la voie cible doit lire un handle en lecture seule avec accès aléatoire borné plutôt que copier tout le fichier, traiter séquentiellement, notifier les pages ignorées et l'annulation, limiter mémoire/temps/sorties hors du parseur. Le worker persistant, les tuiles et la lecture progressive ne sont pas implémentés ici. La protection par mot de passe est détectée dans le banc ; aucune saisie de mot de passe utilisateur n'a été ajoutée.

### Gates Windows avant tout branchement

1. Implémenter et vérifier AppContainer/LPAC sans capacité réseau et lancement dans Job Object avant code utilisateur. Accorder seulement des handles du document et des réponses, avec quotas ; pas de dossier utilisateur, de base DPAPI ou de dictionnaire. Tester négativement chaque accès et les attaques de chemin/DLL avec sentinelles bénignes.
2. Exiger une bibliothèque distribuable avec provenance Windows et binaire final signé/vérifiable avant le chargement. Vérifier la sortie du worker, le crash, l'annulation, l'absence de fichiers résiduels et des temps/mémoire sous Windows 11 standard non admin avec 8 Go. Job Object seul insuffisant.
3. Seulement après cette preuve, relier le moteur à la nouvelle interface de revue et à la projection géométrique : texte natif **vérifié** quand disponible, raster/OCR sur les régions requises, pas de fusion silencieuse avec une couche OCR cachée. Les rapports “xref invalide”, formulaire, image manquante ou sortie tronquée doivent atteindre l'utilisateur. Aucune activation d'export via ce changement.

## Rejouer

Linux x64 avec bwrap et libseccomp. Installer les wheels exacts ci-dessus préalablement dans un répertoire séparé, ainsi que Pillow, PyMuPDF et psutil de l'environnement de benchmark. Construire le binaire OCR stock et la [preuve Rust PDFium](pdfium-worker/README.md). Toutes les options de chemin prennent des chemins locaux. Les PDF privés sont rangés sous dossiers D01 à D10 contenant chacun une pièce ; ne pas ajouter les fichiers ni la normalisation à Git.

```bash
PYTHONDONTWRITEBYTECODE=1 python matrix.py --packages /chemin/pylibs --output preuve.json --proof-only
PYTHONDONTWRITEBYTECODE=1 taskset -c 1 python matrix.py --packages /chemin/pylibs \
  --input /chemin/corpus --output mesures.json --pdfcraft /chemin/ocr_preview \
  --ocr-models /chemin/modeles --ort /chemin/libonnxruntime.so.1.24.3
PYTHONDONTWRITEBYTECODE=1 python worker_check.py --bin /chemin/pseudocraft-pdfium-worker \
  --library /chemin/libpdfium.so --input /chemin/corpus --output rust.json
```

Le [générateur synthétique](fixtures/README.md) permet de qualifier les codecs, les tables xref, les mises à jour incrémentales, les formulaires statiques, l'exigence de mot de passe, les actions inertes, budgets et échecs. Le pont OCR compile avec Cargo sous la fonctionnalité **pdf-compat-research** ; [bridge_check.py](bridge_check.py) rejoue les trois rotations PR #17 sans afficher d'image ni de résultat OCR brut. Les fichiers d'entrée de cette commande doivent venir du générateur public.
