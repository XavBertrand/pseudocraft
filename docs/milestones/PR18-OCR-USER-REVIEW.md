# PR #18 : transcription OCR et pseudonymisation en deux revues

> Ce document décrit l’itération précédente. Voir [la revue en un clic et
> l’audit des bulletins](PR18-OCR-SCHOOL-REVIEW.md) pour le comportement actuel.


## Audit et choix

Avant ce changement, le service séparait la revue TXT/PDF natif de l’aperçu
OCR. La fenêtre ne pouvait ni modifier une transcription OCR ni créer une
revue d’entités à partir d’elle ; la commande d’export utilisait le chemin
TXT. Le service disposait déjà d’une transaction d’export PDF neuf,
d’une validation de la projection et d’un contrôle de restauration avec le
dictionnaire de la révision productrice. Ce sont ces composants qui sont
réutilisés, pas un deuxième pipeline de pseudonymisation.

## Parcours ajouté

1. Choisir ou déposer le document au même endroit. Pour l’OCR, comparer
   l’original à gauche et le texte de la page à droite. Corriger le texte,
   y compris les éléments que les avertissements ou surlignages ne
   détectent pas. Le diagnostic reste replié. La rotation change la
   lecture, jamais le fichier d’origine.
2. Confirmer explicitement chaque transcription ou choisir une omission
   visible. La commande native exige une décision pour chaque page de
   l’import courant et rejette les versions obsolètes, les pages non
   visitées et un document entièrement omis. Vérifier de nouveau une page
   après une nouvelle lecture. Une page illisible peut être transcrite
   à la main lorsque son image est accessible ; sinon elle peut être
   omise avec signalement.
3. Continuer vers la revue d’entités commune (GLiNER local et règles
   existantes), vérifier les substitutions et exporter. La projection
   approuvée est liée à l’identité et à l’empreinte du PDF source ; la
   transaction, la révision et la protection DPAPI restent communes.
   Le PDF reconstruit est créé à partir du texte pseudonymisé approuvé,
   jamais par retouche du PDF source. Images, signature en pixels,
   pièces jointes, calques cachés et métadonnées du PDF source ne sont
   pas incorporés. Le TXT et le PDF natif conservent leur chemin existant.
   La restauration doit viser la révision de l’export et restitue la
   transcription corrigée, pas le scan ni les passages omis.

## Dossiers et « Enregistrer sous »

Le formulaire de création ferme et efface sa saisie après succès ;
le résultat de la commande native devient le dossier actif. En cas
d’échec, la saisie est conservée. Le même bandeau latéral reste monté
pendant l’import, la transcription, les décisions, l’aperçu,
l’export et la restauration. Le dossier actif reste affiché,
même si une recherche filtre d’autres entrées. Pour changer de
dossier pendant une revue, continuer ici ou confirmer l’abandon ;
un échec de l’annulation native n’autorise pas le changement.

L’export ouvre la boîte native Tauri de sauvegarde sur le dossier
source avec le nom `<source>.anon.txt` ou `<source>.anon.pdf` proposé
et le filtre du format choisi. Le nom et le dossier sont modifiables
dans cette boîte, pas dans la fenêtre WebView. Le code Tauri reçoit la
destination du dialogue, vérifie son extension puis appelle la
publication protégée existante. Le navigateur ne fournit pas de
chemin de destination. Si le dialogue annule, la révision active,
le brouillon approuvé et le système de fichiers ne changent pas.
Un fichier existant, un alias de l’original, une extension incorrecte
ou une collision concurrente ne sont pas écrasés : réouvrir la boîte
et choisir un autre nom. Un éventuel prompt Windows d’écrasement
ne peut pas autoriser l’application à remplacer un fichier.
Le nom proposé provient de la source ; le renommer dans la boîte
si ce nom contient une information sensible.

## Limites à garder visibles

- La confirmation d’une page est une décision humaine. La détection des
  zones problématiques n’est pas exhaustive. Les passages manuscrits et
  signatures ne sont ni transcrits ni exclus automatiquement : le
  signalement manuel est disponible. Ne jamais présenter le résultat
  comme une anonymisation irréversible ou comme intégralement vérifié
  sur la seule foi d’un modèle.
- Le PDF neuf privilégie le texte lisible ; il ne reconstitue pas la
  mise en page, les tableaux ou les signatures du scan. Certaines écritures
  ou caractères non pris en charge par le PDF neuf entraînent un refus
  d’export, pas une suppression silencieuse : choisir TXT dans ce cas.
  Toute donnée restée dans le texte réellement approuvé peut rester dans le document.
- Les limites de lecture et les refus du worker actuel restent en place ;
  aucune relaxation du confinement, du packaging léger ou de la
  redistribution. Aucun nouveau binaire public.
- Le processus de revue ne sauvegarde pas les corrections en cours dans
  un fichier source ou dans le stockage de la fenêtre. Fermer la revue
  peut donc perdre les corrections non exportées.

## Qualification reproductible

Le [corpus synthétique](../../crates/anonym-service/tests/fixtures/ocr-review/)
couvre imprimé scanné, signature inventée et manuscrit dessiné, multipage,
mixte, dégradation et rotation. Les cas de revue, de révision et de PDF
neuf sont également vérifiés par des tests de logique et de stockage.
Pour un essai d’interface sous Windows 11 standard, suivre le
[guide d’essai privé](../windows-private-validation.md) sur la révision
courante, provisionner les modèles, et utiliser les six fixtures.
Comparer les deux volets, corriger une valeur, tester la navigation et
l’omission, revoir les entités puis restaurer le texte exporté avec son
propre dictionnaire. Tester aussi après déconnexion réseau.

Pour le dialogue Windows natif, essayer d’abord le nom proposé, puis
un nom différent dans un autre dossier local. Annuler et vérifier que
l’aperçu reste en place. Essayer de viser l’original, un fichier
occupé et une extension incorrecte, puis vérifier que ces fichiers
n’ont pas changé. Exporter ensuite sous le nom personnalisé ; dans
l’historique, restaurer avec la révision de cet export, y compris
après une révision plus récente du même dossier.

## Résultats avant qualification Windows interactive

- Linux x64 (ordinateur cloud, **pas** WSL) : 51 tests frontend, build
  TypeScript/Vite, et 157 tests Rust d’`anonym-core` / `anonym-service`
  avec `ocr-preview` réussis ; 14 tests Rust optatifs ignorés dans cette
  exécution. Clippy strict du service réussi.
- Banc OCR optatif Linux : 2 tests de corpus réussis, dont le rendu
  et la reconnaissance des huit pages avec les modèles épinglés et
  ONNX Runtime 1.24.3. Ce passage utilise le lecteur de compatibilité,
  pas le worker Windows confiné.
- Interface Chromium avec backend synthétique : contrôles de présence
  et sélection du bandeau, défilement, et conservation de l’aperçu à
  1280×800, 640×620 et 390×590. Ce test n’est pas un essai WebView2.
- Les tests Rust du store génèrent et réextraient le PDF neuf,
  contrôlent les objets et marqueurs sources interdits, et restaurent
  la transcription corrigée avec la révision productrice. La protection
  Linux de test ne qualifie pas DPAPI. GitHub Actions Windows rejoue
  les tests Rust et frontend, le test IPC et le packaging sans publier
  d’exécutables ; les interactions avec le dialogue natif et la
  recette hors ligne sur Windows 11 standard restent distinctes.
