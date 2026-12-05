# M6C.4 : inventaire géométrique derrière le worker PDFium

Ce lot ajoute un diagnostic **local, explicite et expérimental**. Il ne rend pas les candidats PDFium éligibles à la revue ou à l’export de production. Il ne modifie ni le lecteur natif strict, ni la projection textuelle de l’application, ni les modèles ou le dictionnaire. Voir le [mode d’emploi](pdfium-geometry-diagnostic.md).

## Verbes et vérification

Le broker fournit un enum fermé, pas une commande générique. Il choisit le binaire et le DLL épinglés dans le staging local verrouillé ; le worker ne reçoit que le flux PDF sur une pipe, jamais son chemin, un dossier PseudoCraft ou une requête réseau. L’inspection et le rendu existants sont séparés des deux nouveaux verbes. Les nouveaux verbes n’ont pas d’équivalent hors du build Windows x64 confiné en production.

| Verbe | Réponse et contraintes |
| --- | --- |
| `geometry-v1 <page>` | JSON exact version 1 : page demandée, dimensions affichées en points, crop effectif en points PDF, rotation déclarée, drapeau de complétude, au plus 128 traits. Points entiers 0…100 000 dans le repère affiché (origine en haut à gauche) ; aucun segment oblique/dégénéré. Une preuve incomplète doit s’accompagner d’une liste vide. |
| `native-v1 <page>` | JSON exact schéma 1, moteur épinglé, statut et couverture toujours **non vérifiés**. Au plus 128 boîtes images, 512 fragments et 32 768 caractères de travail. Les boîtes IPC Windows sont des quadruplets d’entiers `[gauche, haut, droite, bas]` sur la même grille affichée 0…100 000 que les traits. Le prototype Linux historique `native` garde ses décimales normalisées ; le broker Windows refuse ce format. Les fragments sont des regroupements natifs documentés par le worker, pas des boîtes par mot inférées. Contrôle du statut, de la page, des dimensions, des boîtes et des caractères. Un texte positionné constitue une hypothèse distincte de la validité des traits. |

Le broker décode en types Rust fermés (`deny_unknown_fields`) et rejette schéma, index, taille, crop, incohérence avec l’inventaire d’ouverture, faux statut de couverture, limites ou texte invalide. Les versions et coordonnées sont aussi validées lorsque le candidat ne peut donner une grille. Les positions invalides ne sont pas interprétées comme un tableau vide. Le client ne réémet jamais de requête à partir de la réponse du worker.

Les réponses sont bornées dans le transport même : 16 Kio pour traits, 512 Kio pour texte ; caps séparés pour inspection/rendu, stderr, 16 Mio en entrée, au plus 32 pages par document et 8 s par requête. Le Job conserve son budget mémoire de 512 Mio et l’arrêt à fermeture. Le diagnostic limite en plus le texte candidat retenu par document à 128 Kio. Les buffers sont traités localement ; aucun cache ou rapport CI ne contient les réponses brutes.

## Frontière Windows

Le lancement conserve le chemin de production : SID de profil attendu, LPAC et preuve différentielle des ACL du jeton, zéro capacité réseau, BFE et absence d’exemption ou de règle d’autorisation explicite relevée, Job assigné et attesté avant reprise, restriction de création de processus et seulement les trois pipes héritées et vérifiées. Le worker refuse un lancement direct et vérifie son token et son Job avant de charger le DLL épinglé. Pour les deux nouveaux verbes, il exige également une sortie pipe et réatteste le comportement LPAC par un différentiel ACL en mémoire (SID exact autorisé, groupe All Application Packages seul refusé). La réponse ne contient ni commandes ni ressources externes ; aucun JavaScript, lien, action, fichier attaché ou annotation n’est invoqué. En cas d’échec de transport, confinement ou réponse, le diagnostic échoue et n’exécute aucun moteur PDF de repli.

Les tests MSVC doivent couvrir le chemin du broker avec les vrais binaires épinglés, en plus de la qualification complète LPAC Windows 2022/2025 qui vérifie notamment BFE, capacités, handles, délais, crash, taille de sortie, accès fichiers et DPAPI. Un succès CI ne remplace pas un essai Windows 11 de l’utilisateur. Le diagnostic ne distribue aucun exécutable nouveau.

## Exploitation et abstention

- Traits sombres opaques, rectilignes, sans clip ni effet opaque indéterminé : le worker transforme les coordonnées locales et vérifie leur conversion dans le crop effectif et le repère tourné. Pas de preuve si un objet, tracé, remplissage, clip ou formulaire imbriqué ne peut être interprété sans ambiguïté. Les matrices de Form héritées ne sont pas supposées identité. Les tableaux sans bordures restent non prouvés.
- Seules les pages candidates de type natif, sans fragment sauté ou chevauchement de texte notable, peuvent rejoindre M6C. Un fragment qui traverse une cellule n’est pas disséqué. La boîte d’un regroupement PDFium n’atteste pas une fusion. L’absence de fragment ne prouve pas une cellule vide : la cellule reste inconnue. Les pages scannées et mixtes ne sont pas OCRisées par ce diagnostic ; les fragments natifs effectivement observés sont préservés en repli.
- L’index documentaire et la projection **du diagnostic** reprennent les intervalles UTF‑8 existants de M6B, avec provenance PDFium candidate spécifique et avertissement de couverture. Ils ne sont jamais passés à la pseudonymisation. Les associations retenues sont provisoires, les fragments non associés restent littéraux, et le Markdown local n’est pas pseudonymisé. Il ne doit pas être partagé ou placé dans Git. On sépare ouverture, type observé, trait accepté, texte positionné et grille provisoire.
