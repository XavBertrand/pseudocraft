# PseudoCraft : quatre stratégies de distribution Windows

**Étude de décision, 4 décembre 2026. Aucune mise en œuvre.** Référence :
[PR #18, révision étudiée](https://github.com/XavBertrand/pseudocraft/tree/5ff09c62fa7f1c228b50b7abd9378ac70eb589d5),
Windows 11 x64 et [audit des licences](software-license-audit.md), dont
le contrat Evergreen Standalone relevé dans la boîte officielle. La
qualification juridique définitive appartient au distributeur.

## Ce que l'on compare

Le **Setup actuel** embarque le Standalone Installer WebView2 Evergreen x64
et quatre DLL Visual C++ app-local. Le **ZIP actuel** contient les quatre DLL,
mais s'appuie déjà sur un WebView2 installé. Les deux livrent l'application,
le worker PDFium et son DLL épinglé, ainsi que les DLL ONNX Runtime. Le
worker est déjà compilé avec son CRT statique. Les poids GLiNER, OCR et
orientation sont **séparés** et contrôlés par empreinte. Les quatre options
ci-dessous concernent surtout les prérequis Microsoft : aucune ne supprime
les obligations PDFium, ONNX Runtime, NSIS et des autres tiers pour les
composants qui restent effectivement livrés. Aucune n'est un pack de
première utilisation tout-en-un si les modèles n'ont pas été provisionnés.

Trois sens de « hors ligne » à garder distincts : installer l'application,
provisionner les prérequis et modèles, puis traiter les documents. Après
provisionnement, les quatre options peuvent viser le traitement sans
réseau ; cela ne signifie ni qu'un ordinateur vierge peut installer tous
les prérequis sans préparation, ni que le runtime système Evergreen cesse
de vérifier ses mises à jour quand il retrouve un accès réseau.

## 1. Tous les prérequis Microsoft embarqués (Setup actuel)

- **Droits et risques.** Redistribuer le CRT app-local et l'installeur
  Evergreen déclenche les obligations Microsoft correspondantes : droit
  du distributeur sur le CRT, périmètre du §5 Visual Studio, acquisition
  directe de l'installeur Evergreen, termes protecteurs à faire accepter
  aux utilisateurs et éventuels distributeurs, indemnisation selon chaque
  contrat et ses exceptions, avis SmartScreen si activé. Les clauses
  concernant Microsoft ne doivent pas être étendues aux modèles ni aux
  fichiers libres. Les notices NSIS et la source du module LZMA restent
  à traiter comme dans l'audit.
- **Commercialisation.** Possible en principe, mais c'est l'option dont
  la couverture contractuelle et l'organisation de l'assentiment sont les
  plus exigeantes. Le ZIP et le Setup n'ont pas exactement les mêmes
  obligations WebView2 : le ZIP ne redistribue pas l'installeur Evergreen.
- **Hors ligne et simplicité.** Meilleur confort sur poste neuf :
  le Setup prépare le runtime sans accès réseau. Installer/importer
  les modèles séparément avant le premier usage hors ligne. Le Setup
  audité pèse environ 315 Mo, dont environ 295 Mo pour l'installeur Microsoft.
- **GitHub Actions et technique.** Déjà construit et testé en CI. Cela ne
  donne pas à l'éditeur de droit de redistribution ni d'usage du compilateur
  pour un scénario donné. Avant diffusion : documenter le build de release,
  l'origine/version/hash du runtime, matérialiser l'assentiment même en
  installation hors ligne et revalider les notices dans l'artefact.
- **Sécurité.** Le confinement actuel n'a pas à changer. La provenance de
  l'installeur ajouté et son intégrité restent à vérifier à chaque build ;
  Evergreen conserve le cycle de maintenance Microsoft.

## 2. Runtimes déjà présents sur Windows

- **Droits et risques.** Ne livrer ni les DLL CRT app-local, ni l'installeur
  Evergreen écarte les obligations attachées à ces copies redistribuées.
  Cela ne prouve rien quant au CRT statique du worker ni au loader
  WebView2 s'il reste incorporé ou livré ; qualifier leurs termes et
  conserver les avis applicables à l'usage de WebView2, dont SmartScreen.
  Les droits sur l'outillage de compilation restent distincts.
- **Commercialisation.** Bon point de départ pour les parcs Windows 11
  standards ou gérés qui ont déjà le bon environnement. Risque surtout
  opérationnel : OS compatible ne signifie pas que le CRT x64 requis
  et la bonne version de WebView2 sont présents et utilisables sur chaque
  image d'entreprise.
- **Hors ligne et simplicité.** Installation légère et sans réseau
  sur poste déjà prêt ; échec explicite sur un poste incomplet, sans
  résolution en environnement isolé sans prérequis déjà disponibles.
  Une vérification claire avant lancement évite de découvrir le manque
  sous forme d'un message d'erreur Windows.
- **GitHub Actions et technique.** Un candidat peut être produit en CI
  avec un Setup n'embarquant pas WebView2 et un paquet sans DLL CRT
  app-local. Changer les règles de staging, pas les DLL locales PDFium/ONNX,
  et tester des images propres. Une CI verte sur le runner pré-équipé
  ne constitue pas un test de poste utilisateur dépourvu de runtime.
  Un lanceur chargé lui-même par le CRT manquant ne peut pas afficher
  le diagnostic : prévoir un contrôle avant lui, côté installateur ou
  procédure, sans changer l'application à ce stade.
- **Sécurité.** Garder les chemins et empreintes des DLL privées et
  les attestations LPAC. Les imports CRT d'une image propre et l'ordre
  de chargement Windows doivent être vérifiés : pas de recherche dans le
  dossier courant ou d'ajout de dossiers inscriptibles au PATH du worker.
  Qualifier la charge et les versions avant de supprimer les DLL app-local.

## 3. Application légère, prérequis officiels installés séparément

- **Droits et risques.** Même paquet applicatif que l'option 2. Le poste
  ou l'IT se procure directement les installateurs auprès de Microsoft,
  par son propre canal autorisé : PseudoCraft ne les héberge pas, ne les
  remet pas dans un ZIP joint et n'automatise pas un téléchargement via
  raccourci direct. Cela évite de traiter un « pack séparé » fourni par
  PseudoCraft comme s'il n'était pas une redistribution. Les zones
  résiduelles (CRT déjà lié au worker, WebView2Loader, avis SmartScreen et
  licence d'outillage) restent à fermer. Les clauses d'assentiment et
  d'indemnisation du Setup autonome ne doivent pas être déclarées
  supprimées pour tout composant Microsoft sans cet inventaire.
- **Commercialisation.** Bon compromis si l'on vend ou distribue
  l'application, pas la fourniture des prérequis Microsoft. Un guide de
  poste prêt et un parcours IT rendent cette option praticable pour une
  profession réglementée ou un ordinateur à accès restreint.
- **Hors ligne et simplicité.** Pas de seconde étape sur un poste prêt.
  Sinon, une installation officielle séparée par l'utilisateur ou l'IT,
  puis utilisation hors ligne. Un poste isolé peut être préparé avec les
  installateurs autonomes **obtenus par cette personne ou cet IT sous ses
  propres droits**, et le transfert de modèles approuvé. Ne pas promettre
  l'absence de droits administrateur (les politiques locales déterminent
  le mode d'installation). Un poste vierge sans installateurs prépositionnés
  ne peut pas être rendu utilisable sans réseau.
- **GitHub Actions et technique.** Même build applicatif que l'option 2,
  avec une documentation utilisateur/IT et un contrôle de disponibilité
  et version des prérequis. CI sur runner hébergé pour les tests ; pour
  la release, établir les droits du build sur ce runner ou utiliser une
  machine Windows contrôlée avec une licence d'outillage adaptée. Ne rien
  publier sur la seule foi d'un succès CI.
- **Sécurité.** Recourir aux installateurs officiels et aux mises à jour
  gérées, pas à une copie de DLL récupérée sur Internet. Maintenir les
  validations du worker véritable LPAC sur une machine préparée et une
  machine hors ligne. Aucune exception réseau, ACL, BFE ou désactivation
  de SmartScreen pour faciliter la distribution.

## 4. Liaison statique là où elle est possible

- **Droits et risques.** `/MT` côté MSVC et `+crt-static` côté Rust
  peuvent déplacer du CRT vers l'EXE ; le CRT incorporé n'est pas pour
  autant libre de toute condition REDIST. Vérifier la concession sur
  le code objet lié, l'assentiment et l'indemnisation applicables :
  disparition de DLL sur disque n'est pas disparition de l'obligation.
  La méthode Microsoft de liaison statique concerne **WebView2Loader**,
  pas le moteur Chromium WebView2. Elle ne permet ni de se passer du
  runtime ni de le redistribuer sous la licence de l'application.
- **Commercialisation et hors ligne.** Pas de gain contractuel garanti ;
  un EXE pourrait avoir moins de prérequis CRT pour son propre code,
  mais les DLL tierces déjà compilées gardent leurs propres imports
  et WebView2 reste requis. Après provisionnement, l'usage hors ligne
  est possible, sans amélioration décisive pour l'utilisateur.
- **GitHub Actions et technique.** Le worker emploie déjà cette technique.
  Mesurer d'abord les imports PE de l'application, du worker, de PDFium
  et d'ORT, puis l'inventaire des bibliothèques liées. Passer tout le reste
  au statique pourrait exiger de rebâtir des composants natifs, repinner
  les binaires et retester les frontières C/Rust et les allocations
  entre modules. On ne peut pas relier statiquement des DLL précompilées
  par le seul choix d'un flag Rust. Traiter un PDFium statique **dans
  le worker seulement** serait une autre architecture, hors périmètre ;
  le mettre dans le processus principal dégraderait la séparation.
- **Sécurité et maintenance.** Pour un CRT incorporé, une correction peut
  imposer un rebuild et une nouvelle diffusion : ne pas présumer que
  la mise à jour du runtime système corrige toutes les copies liées.
  Requalifier le worker, sa provenance, son chargement et le comportement
  sur crash/annulation ; ni méthode de liaison ni simplicité d'installation
  ne justifient un repli non confiné.

## Recommandation

**Choisir l'option 3 pour la première distribution, avec l'option 2 comme
chemin normal sur un poste déjà prêt.** C'est un même produit, pas deux
branches : télécharger un paquet applicatif léger, puis avoir un parcours
de prérequis officiel et séparé seulement si le contrôle en révèle un
manquant. On conserve l'usage hors ligne une fois préparé, le confinement
inchangé et une voie vers la commercialisation, sans porter d'emblée
les conditions associées à la redistribution des DLL CRT et de l’installeur
Evergreen. Cette recommandation n'est pas une autorisation de publier :
le CRT statique, le loader, les autres notices et l'usage de l'outillage
doivent encore être qualifiés.

Je réserverais **l'option 1** à une édition ultérieure si l'installation
sur un poste vierge sans aucune préparation est une exigence réelle et
si l'éditeur choisit en connaissance de cause d'accepter et de mettre
en œuvre les obligations correspondantes. Je ne retiendrais **pas
l'option 4** comme stratégie générale ni comme raccourci juridique.

### Conditions d'une décision de mise en œuvre, pas de changements aujourd'hui

1. Confirmer l'identité du distributeur et le canal autorisé de build ;
   obtenir les preuves contractuelles résiduelles et ne pas lever
   le verrou de publication sur la seule base de ce rapport.
2. Si l'option 3 est retenue, définir le contrôle des prérequis et
   la procédure Windows 11 x64 en deux chemins, prêt / incomplet.
   Documenter la source officielle et le rôle de l'IT sans fournir
   une copie des exécutables Microsoft ni un raccourci de téléchargement
   automatisé. Livrer les avis utilisateurs applicables.
3. Vérifier sur des VM propres : runtimes présents et absents,
   prérequis installés par le canal officiel, puis essai sans réseau
   après import des modèles, compte standard et poste administré.
   Tester le même PDFium confiné, ses refus, crashs, annulations, budgets
   et accès restreints ; comparer les empreintes des composants privés et
   confirmer qu'aucune heuristique de recherche de DLL n'a été affaiblie.
4. Vérifier dans les artefacts le retrait effectif des redistribuables
   non voulus, les notices et sources restantes (notamment le plugin
   System et le module LZMA si NSIS reste). Séparer le résultat du build,
   la preuve de sécurité et l'autorisation de diffuser.

### Références primaires

- [Microsoft : déploiement Evergreen et hors ligne, détection et loader](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution) ;
  [liaison statique du loader uniquement](https://learn.microsoft.com/en-us/microsoft-edge/webview2/how-to/static) ;
  [données et avis SmartScreen](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/data-privacy#smartscreen).
- [Microsoft : REDIST 2022](https://learn.microsoft.com/en-us/visualstudio/releases/2022/redistribution) ;
  [contrat Visual Studio §5](https://visualstudio.microsoft.com/wp-content/uploads/2021/11/Visual-Studio-2022-Enterprise-Professional-License-EN.docx) ;
  [distinction CRT statique / DLL et frontières de modules](https://learn.microsoft.com/en-us/cpp/c-runtime-library/crt-library-features).
- [Tauri : modes WebView2 du Setup Windows](https://v2.tauri.app/distribute/windows-installer/) ;
  [GitHub : conditions d'Actions](https://docs.github.com/en/site-policy/github-terms/github-terms-for-additional-products-and-features#actions)
  et [runners contrôlés par leur opérateur](https://docs.github.com/en/actions/concepts/runners/self-hosted-runners).
