# M6B : mesure microbenchmark projection / sidecar

Comparer la base et la version structurée **dans un même exécutable Rust release** compilé avec le lockfile, sur les mêmes données synthétiques en mémoire et avec les mêmes builds. La base doit recalculer la projection historique à chaque répétition ; la variante ajoute le sidecar réellement conservé. Ne rien comparer à une chaîne précalculée ni chronométrer une mise en veille. Rejouer au moins une fois à blanc dans chaque processus, puis chronométrer chaque document avec une horloge monotone. Consommer le résultat avec `black_box`. Le calcul SHA‑256 est identique dans les deux modes (inclus) ; le candidat calcule en plus l’empreinte du contrat de production. Inclure au moins la géométrie native et une variante à géométrie indisponible si le banc le permet ; ne pas présenter une boîte de ligne OCR comme une boîte de chaque mot.

```bash
cargo build --locked --release -p anonym-service --example document_geometry_cost
python research/layout-md/geometry-cost/measure.py --pages 1 10 35 100 --iterations 128 --trials 9 -- target/release/examples/document_geometry_cost > costs-linux.json
```

Sous Windows, même commande avec le chemin `target/release/examples/document_geometry_cost.exe`. Exécuter séquentiellement, sans charges en concurrence, sur secteur, préciser le modèle CPU, l'OS, la RAM et les limites de conteneur le cas échéant. N'enregistrer que des fixtures créées pour le test et les mesures agrégées. Documenter indépendamment les versions pinées de Rust, le SHA de la base et la densité de spans par page ; un nombre de pages sans ces éléments décrit mal la charge.

- `warm_ns_per_document` : p50/p95 du délai mesuré par le runner après un tour de chauffe. Comparer les mêmes volumes ; publier les deltas absolus et relatifs.
- `cpu_ns` : temps CPU utilisateur + noyau du processus entier, démarrage inclus. Ne pas l'appeler coût CPU par page à moins de le normaliser, et préciser le périmètre si normalisé.
- `peak_resident_bytes` : pic RSS par processus (`VmHWM` lu par le runner sous Linux ; `wait4` en repli) ou pic Working Set (Windows). Le repli Linux peut hériter d’un plancher RSS du lanceur Python : dans ce cas, un pic identique ne démontre pas un coût mémoire nul. Non comparable tel quel entre OS ; peut rester plat à cause du grain du système d'exploitation et manquer une variation des allocations. Rapporter séparément les octets conservés par le sidecar si l'exemple les indique, sans les confondre avec la RAM réellement mesurée. Si Windows ne fournit pas le pic sur cet hôte, indiquer l'absence de mesure, avec l'erreur système enregistrée.
- `wall_ns_start_to_observed_exit` : création du processus, préparation et toutes les itérations, pas délai de traitement d'un document en application. La résolution d'observation Linux est d'environ 1 ms.
- Les répétitions internes ne remplacent pas des processus indépendants. Les modes sont intercalés entre essais pour limiter le biais d'ordre ; le p95 par processus sur 9 essais reste descriptif.
- Les SHA‑256 identiques par volume sont un garde minimal du benchmark, pas un substitut à des tests Rust qui comparent les octets, projections éditées, pseudonymisations, vérification des résidus et restauration exactes. Un banc sans PDFium/LPAC, vrais modèles, UI ni DPAPI ne qualifie ni la sécurité ni la RAM applicative complète sur Windows 8 Gio.

## Mesure M6B sous Linux

Rust MSRV du projet 1.95.0 en release, AMD EPYC 9V74, 9 CPU logiques visibles, environ 9,7 Gio de RAM visibles, Linux x86_64 6.18.64. Base M6A intégrée : `ed1b234`. Chaque page contient 12 répétitions d’une courte ligne fictive Unicode et leurs quadrilatères, même densité dans les deux modes. Neuf processus indépendants par mode, 128 itérations chronométrées par processus. Les quatre empreintes des projections concordent entre modes. L’exemple isole le coût de l’index natif ; il ne rend pas les PDF, ne lance ni OCR ni pseudonymisation et n’inclut pas le coût de la trace des remplacements. Le coût total du desktop/Windows n’est pas mesuré ici.

| Pages | p50 avant → après (ms/doc.) | p95 avant → après (ms/doc.) | CPU p50 avant → après (ms/processus) | Pic RSS p50 avant → après (Mio) |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 0.003 → 0.006 | 0.004 → 0.007 | 1.359 → 1.779 | 1.258 → 1.281 |
| 10 | 0.025 → 0.055 | 0.040 → 0.143 | 4.536 → 10.189 | 1.520 → 1.715 |
| 35 | 0.099 → 0.590 | 0.206 → 1.092 | 14.839 → 79.827 | 2.652 → 3.527 |
| 100 | 0.253 → 1.827 | 0.297 → 2.306 | 36.485 → 249.855 | 4.707 → 9.621 |

Voir [mesures agrégées](linux.summary.json). Les écarts RAM à petite taille sont du même ordre que le grain/bruit de la mesure. Aucun PDF ni contenu privé utilisé.
