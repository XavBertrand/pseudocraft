# Vérification de l’interface native Windows

Ce contrôle ouvre l'exécutable Tauri Windows x64 déjà assemblé. Il exige un bureau Windows interactif et utilise le WebView2 Evergreen du poste avec Microsoft Edge WebDriver de la même version. Les deux boîtes de fichier sont reconnues par leur fenêtre Win32 et leurs contrôles natifs dans le processus PseudoCraft, pas par Chromium autonome ni par un mock. Il n'ajoute aucun port, option de débogage ni chemin d'import à PseudoCraft ; EdgeDriver sert uniquement en local pendant le test. Le lecteur PDFium reste confiné selon le réglage de production.

La fixture PDF synthétique est celle déjà versionnée dans `crates/anonym-service/tests/fixtures/ocr-review/printed.pdf`, vérifiée par SHA-256. Le test ouvre le PDF, vérifie un résultat OCR connu, puis prépare dans l'éditeur OCR deux occurrences contrôlées de « gabarit » et une mention provisoire à retirer. Il sélectionne les deux occurrences dans le texte original, associe la deuxième au même alias, retire la mention provisoire, régénère puis modifie plusieurs fois l'alias. Il vérifie l'export Markdown sur disque, ferme complètement le processus Tauri, le relance, retrouve le dossier et vérifie que la revue réouvre exactement le texte accepté et les associations. Un deuxième export distinct doit conserver le premier fichier à l'octet près ; les deux alias réellement exportés doivent se restaurer exactement. La sélection est reproductible via une vraie sélection DOM, sans déplacement physique de la souris ; son handler et les clics restent ceux de l'interface réelle. Les formes réellement émises, qui peuvent être distinctes du libellé canonique de la carte, sont vérifiées dans le Markdown et à la restauration ; le test ne qualifie ni l'écrasement de fichiers, ni l'installateur, ni Windows 11 physique.

Sur GitHub Actions, le bootstrap est réservé aux machines hébergées jetables. Il identifie le runtime WebView2, obtient EdgeDriver de Microsoft, contrôle sa signature et sa version, prépare les modèles épinglés hors ligne, puis lance le test. Le déroulé et le verdict sont indépendants des tests d’interface simulés et des tests Rust/IPC. Le Job Summary publie le résultat brut de WebView2 et l’étape finale échoue si les scénarios obligatoires échouent, sans empêcher les mesures de paquet. Aucun contenu, modèle ou exécutable n'est téléversé.

Pour rejouer dans un compte Windows de test, extraire le paquet de développement, installer les modèles locaux vérifiés comme pour l'application habituelle, préparer un dossier temporaire vide et fournir EdgeDriver officiel de version identique à WebView2 :

```powershell
py -3 scripts/windows-webview-e2e/run.py `
  --application C:/test/PseudoCraft-TXT-EXPERIMENTAL.exe `
  --driver C:/test-tools/msedgedriver.exe `
  --work C:/test-temp/webview-qualification `
  --fixture crates/anonym-service/tests/fixtures/ocr-review/printed.pdf
```

[Documentation Microsoft WebView2 / WebDriver](https://learn.microsoft.com/en-us/microsoft-edge/webview2/how-to/webdriver)

## Étude contrôlée des identités

`identity-study.json` contient 44 lignes fictives et 45 mentions annotées, dont 24 mentions homonymes. Deux personnes partagent leur prénom et leur nom, mais ont des prénoms intermédiaires et des secteurs différents. Le document couvre les mentions inversées, partielles ou OCR déformées, une ambiguïté volontaire sans vérité d'association, des organismes proches, des variantes de lieux, des fragments utiles à préserver et des ajouts manuels de référence.

Rejouer les **mêmes fichiers de qualification** sur deux exécutables (base et candidat), dans deux dossiers temporaires et deux dossiers applicatifs distincts. Ajouter `--identity-study measure` à la commande ci-dessus pour obtenir les compteurs avant correction. Ils viennent de la couche réelle WebView après l'OCR, avec le texte synthétique saisi via le véritable éditeur OCR. Ils distinguent les plages exactes et catégories correctes des plages supplémentaires. Les associations ne sont comptées que si leurs identifiants sont observables dans l'interface : zéro paire observable ne signifie pas zéro erreur.

Aucun écart non observé ne doit être imputé à l'extraction OCR de ces mentions ajoutées au texte : seule l'ancre de la fixture PDF d'origine vérifie ici le véritable OCR. Les nombres sont propres à ce fichier ; ils ne sont ni un rappel statistique, ni une assurance d'absence de fuite dans d'autres documents.

Le mode `--identity-study direct` rejoue en plus l’ajout de deux occurrences, le glisser-déposer WebDriver d’une occurrence ou d’une sélection multiple entre deux mentions originales avec contrôle de l’alias cible, de sa graphie exacte, de la séparation des clés de restauration de formes originales distinctes, de l’occurrence non déplacée et des couleurs, le clic bidirectionnel et le survol sans défilement, Ctrl+clic puis regroupement direct vers le dernier destinataire sélectionné (sans ouverture d’un sélecteur), l’annulation/rétablissement, la recherche distincte d’une autre identité et la modification directe du pseudonyme, la dissociation, le changement de catégorie, la fusion de deux fragments adjacents avec Ctrl, le masquage neutre par lot avec un marqueur individuel par occurrence admissible, puis vérifie le Markdown et la restauration exacte, avec conservation du rôle « son père ». Il compte les actions WebDriver (clics, glissements et saisies exercés, hors vérifications), distingue les gestes directs de l’ensemble du scénario (qui inclut l’annulation et les préparatifs du test), et remesure les annotations sans compter les sélections ou les clics d’infrastructure. Le test vérifie les deux points de départ/arrivée dans la fenêtre défilante avant d’envoyer les vrais événements WebDriver. Le diagnostic ne journalise que des indicateurs de réception de ces événements et l’état des garde-fous, pas les textes ni les alias. Un échec du poste hôte ou du dialogue est un résultat non qualifié, pas une dégradation fonctionnelle mesurée.

### Diagnostic ciblé de la PR #33

Le premier rejeu a confirmé la régénération et le glisser-déposer simple. Le scénario de saisie a échoué ensuite, lors de la modification manuelle : le banc vérifie maintenant la valeur saisie par WebDriver avant de soumettre, puis attend une valeur active préparée par Rust (ou un refus explicite). Il ne publie que des booléens et des catégories d’erreur prédéfinies.

Le scénario multiple utilise le bouton d’expansion permanent du groupe avant le Ctrl+clic. La révélation temporaire depuis le texte se referme à la sélection suivante et faisait échouer l’ancien scénario avant le geste. Après le dépôt réel, le banc vérifie les associations et la graphie du destinataire dans l’aperçu, le Markdown écrit et la revue rouverte dans un nouveau processus, puis exige une restauration exacte.

Sur un compte de test dédié sans dossier réel, ajouter `--local-screenshots` au mode `direct` pour enregistrer deux PNG du seul scénario synthétique (avant et après le glisser-déposer). Les PNG restent dans `--work` et le workflow ne les publie pas.

Le rejeu suivant confirme que le `clear` WebDriver historique ne vidait pas le champ, tandis que Ctrl+A puis la saisie donnent la valeur exacte préparée par Rust. Les deux gestes de dépôt ont atteint leur destinataire et conservé son pseudonyme. Le workflow demeure bloquant tant que l’export puis la réouverture ne sont pas prouvés : la boîte de sauvegarde était ouverte mais le pilote ne trouvait pas ou ne pilotait pas l’un de ses contrôles. Le pilote de test distingue ces cas et tente, pour la sauvegarde uniquement, un accès UI Automation limité au dialogue du processus attendu. Il vérifie la valeur exacte avant de confirmer ; seul le fichier réellement écrit valide l’export. Le contrôle complémentaire de l’édition distingue désormais l’alias actif, l’identité commune des deux occurrences, la dissociation, puis la recatégorisation.

Sur le rejeu de `f56f660`, l’édition de l’alias, la dissociation, la
recatégorisation et le retrait de l’occurrence synthétique ont réussi dans
WebView2. Le test suivant n’a pas pu préparer les deux fragments à
fusionner. Leur ajout est maintenant fait par la recherche de la carte,
avec une occurrence libre exacte, une substitution active et une mention
surlignée vérifiées pour chaque fragment. La sélection depuis le texte
reste testée plus haut dans les mêmes scénarios. Après Ctrl+clic, le banc
exige deux sélections, puis compare la valeur de remplacement de la
mention fusionnée, et non le seul nom de l’alias, à l’aperçu, au fichier et
à la revue rouverte après redémarrage.

Pour la boîte native de sauvegarde, le pilote attend le champ visible
et accepte le contrôle de nom uniquement s’il est identifié par le
fournisseur, son libellé ou le nom prérempli de la fixture.
Le nom est relu à l’identique avant validation ; une destination déjà
existante ou étrangère à la fixture est refusée. Si les contrôles ne sont
pas accessibles, seuls des compteurs de contrôles sont journalisés et
le test reste en échec. La présence du fichier réellement exporté et
sa restauration restent requises.

## Diagnostic JSON : contrôle Windows ciblé, dossier fictif

Dans un **compte Windows de test sans dossier réel**, avec un bureau interactif
en 1920×1080 ou plus, un exécutable portable S2 du commit candidat, le pilote
Microsoft EdgeDriver correspondant au runtime WebView2 et un répertoire vide :

```powershell
py -3 scripts/windows-webview-e2e/diagnostic-save.py `
  --application C:/test/PseudoCraft.exe --driver C:/test-tools/msedgedriver.exe `
  --work C:/test-temp/diagnostic-vide --confirm-isolated-account --detector c11
```

Utiliser le pack C11 local déjà vérifié, ou `--detector n0` pour contrôler aussi
la référence. Sans environnement Windows interactif et sans modèle S2 local ce
test ne qualifie rien. Il ne lance pas de CI et ne télécharge pas de poids.
Le témoin TXT est généré par le script, sans corpus : 16 sauvegardes distinctes
(clic / Tab puis Entrée × résumé / détaillé × revue / aperçu × fenêtres natives
1366×768 / 1920×1080). Le test distingue la taille de fenêtre native de la taille
WebView effective et affiche celle-ci avec son DPR. Le détail exige la boîte
d’avertissement et son focus initial sur Annuler. Le test ouvre le véritable
dialogue Windows via l’interface et ne pilote que le dialogue unique du PID de
l’exécutable exact, au titre et au nom prérempli attendus. L’écriture et le
décodage du schéma JSON sont vérifiés dans un répertoire temporaire que le
script nettoie. Les contenus ne sont ni journalisés ni joints et aucun
fichier de la revue ni aucun document pseudonymisé n'est exporté.
