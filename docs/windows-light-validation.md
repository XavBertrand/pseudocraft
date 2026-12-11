# Distribution Windows légère : installation et validation

> **Version d’évaluation NeMo/CUDA** (branche `integration/nemo-cuda-evaluation`).
> M8 est le moteur par défaut. NeMo est expérimental : NO-GO métier sur
> la qualification synthétique existante, notamment la couverture incomplète
> du témoin long. Faites une revue exhaustive de vos sorties et n’envoyez aucun
> document ni export à un service externe.
>
> Dans **Options → Modèles locaux**, choisissez le moteur, puis le modèle de
> langue. Qwen2.5 1.5B permet le profil de référence ou le profil compact ;
> Qwen3 4B utilise uniquement le compact. Le profil de génération reste distinct
> du profil métier NeMo. Attendez la vérification des actifs téléchargés avant
> d’importer des données privées.
>
> **Automatique / CPU uniquement / CUDA** s’applique après redémarrage. Sur un
> poste NVIDIA compatible, le premier démarrage peut utiliser CPU durant
> l’approvisionnement CUDA. Redémarrez ensuite, ouvrez un petit témoin synthétique,
> puis vérifiez le périphérique utilisé et la cause éventuelle de repli dans
> **Modèles locaux**. La présence du pilote et des packs ne prouve pas l’exécution
> CUDA. Aucun Toolkit, serveur, DLL copiée à la main ni Python n’est requis
> pour lancer le ZIP. Les outils de compilation ne servent qu’à produire le ZIP.
> [Sources officielles et intégrité des composants GPU](../tools/m8/CUDA-EVAL-PROVISIONING.md).

**Cible : Windows 11 x64.** Le ZIP et le Setup utilisent le runtime **Visual C++ x64**
et **Microsoft Edge WebView2 Evergreen** déjà installés sur Windows. Aucun
installateur de runtime Microsoft ni DLL Visual C++ app-local ne fait partie de
ces paquets. Ni le Setup ni le lanceur du ZIP ne téléchargent ou n’installent
un runtime. PDFium et ONNX Runtime restent fournis par PseudoCraft ; ne les
remplacez pas par des fichiers récupérés ailleurs.

## Installer et démarrer

1. **ZIP portable** : extraire le ZIP entier, puis ouvrir **`PseudoCraft.exe`**
   à la racine. C’est le lanceur qui vérifie Windows avant de lancer
   l’application. Ne pas lancer directement l’exécutable interne.
2. **Setup.exe** : lancer le Setup. Il vérifie les prérequis **avant** de
   commencer l’installation. Si l’un est manquant ou incompatible, lisez
   le diagnostic puis relancez le même Setup après correction.
3. Si un prérequis manque, demandez à votre service informatique de le
   provisionner, ou utilisez la documentation officielle :
   [Visual C++ x64 pris en charge](https://learn.microsoft.com/fr-fr/cpp/windows/latest-supported-vc-redist)
   et [Microsoft Edge WebView2 Evergreen](https://learn.microsoft.com/fr-fr/microsoft-edge/webview2/concepts/distribution#offline-deployment).
   Une version x86 de Visual C++ ne remplace pas le runtime x64 requis.
   Pour une machine isolée, faites préparer les installateurs autonomes
   officiels sur un poste autorisé avant le transfert. Ne modifiez pas
   les politiques de sécurité et ne copiez pas des DLL à la main.
4. Si nécessaire, préparez les poids sur un poste autorisé à accéder aux
   releases GitHub de PseudoCraft, puis suivez le
   [guide d’import des modèles hors ligne](models-hors-ligne.md).
   Dans **Options → Modèles locaux**, importez le ZIP GLiNER intact et,
   pour l’aperçu des PDF numérisés, le dossier contenant les deux poids OCR.
   Le fichier d’orientation est facultatif. L’application continue à
   vérifier les empreintes des fichiers. Les téléchargements explicites
   utilisent les releases dédiées, pas un miroir ou un repli vers d’autres
   hébergeurs.

**Hors ligne** signifie que l’application peut être lancée et traiter les
documents **après** préparation des runtimes et des modèles nécessaires.
Le runtime Evergreen reste un composant Microsoft géré par Windows ;
cet essai ne promet pas qu’il n’émettra jamais de trafic une fois reconnecté.
Voir les [données et avis SmartScreen](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/data-privacy#smartscreen).

## Install and start (English)

- **Portable ZIP**: extract the entire ZIP and run **`PseudoCraft.exe`** at
  the root. This checks prerequisites before starting the application.
  Do not start the internal app executable directly.
- **Setup.exe**: run Setup. It checks prerequisites before installing
  PseudoCraft, reports missing or incompatible ones, and does not install
  or download the Microsoft runtimes. Rerun Setup after fixing the reported
  prerequisite.
- On **64-bit Windows 11**, use the official
  [Visual C++ x64 runtime documentation](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist)
  and [WebView2 Evergreen Runtime guidance](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution#offline-deployment)
  or ask your IT administrator to prepare them. On an isolated computer,
  arrange authorized transfer of the official offline installers and model
  files in advance; do not copy DLLs by hand or weaken system policy.
- Import the required models manually via **Options → Modèles locaux**
  (Local models), following the [offline model guide](models-hors-ligne.md). GLiNER and the OCR pair
  address different document paths; automatic orientation is optional.
  Test offline only **after** the required runtimes and models are ready.

## Protocole de validation Windows

Utiliser des instantanés de VM **Windows 11 x64 propres**, compte standard
et sans données personnelles ; noter la version de Windows, l’architecture,
les versions des runtimes réellement présents et le SHA du commit. Ne
supprimer ni DLL système ni clés du registre, ne désactiver ni pare-feu, ni
ACL/BFE/LPAC, ni SmartScreen, et ne contourner ni la politique d’exécution
ni les contrôles du poste. Si Windows fournit déjà Evergreen, ne pas
l’arracher de l’image pour provoquer un échec : consigner le cas comme
non reproductible dans cette VM et compléter par un test de logique
déterministe. Un test simulé n’est pas un échec réel sur une image propre.

| État de départ ou essai | Résultat attendu, pour le ZIP **et** le Setup |
| --- | --- |
| CRT x64 absent, seul CRT x86 présent, ou version x64 trop ancienne | Diagnostic lisible en français et anglais nommant Visual C++ x64 et renvoyant à la documentation Microsoft. Pas de lancement de l’application ni d’installation PseudoCraft par le Setup ; pas d’installation Microsoft. |
| Evergreen absent ou version incompatible | Même principe, avec le nom WebView2 Evergreen et son lien de documentation propre. Tester chaque manque séparément ; tester les deux à la fois si une image le permet. |
| Prérequis valides, profil utilisateur neuf | L’installation/le démarrage passe sans téléchargement de runtime ; aucune absence de modèle n’est présentée comme une absence de runtime. Ne pas conclure de ce seul test sur un runner prééquipé que les cas précédents ont été testés. |
| Profil neuf, prérequis présents, réseau indisponible | Sans demander un téléchargement, importer manuellement les packs officiels. Vérifier la réouverture et le réemploi du cache. Sur fichiers synthétiques, tester un TXT, un PDF textuel, un aperçu de PDF numérisé et l’orientation si importée. Aucun appel réseau n’est requis pour ces opérations. |
| Parcours PDFium confiné | Exécuter le test IPC contre le vrai worker épinglé, puis la [qualification Windows PDFium](../.github/workflows/pdfium-windows-qualification.yml). Rejouer les refus, crashs et délais ; confirmer qu’aucun chemin non confiné n’est utilisé. Vérifier que les fichiers privés et leurs empreintes sont préservés dans chaque paquet. |
| Paquets extraits | Inspecter le ZIP et le Setup sans exécuter ce dernier pour l’inspection : aucune DLL CRT app-local ni installateur WebView2, lanceur/garde présent, avis et sources tiers applicables, et empreintes des composants privés. Vérifier séparément l’installation réelle. |

Vérifier que les liens de diagnostic ne sont ouverts qu’à la demande, qu’ils
mènent à des pages Microsoft Learn et qu’ils ne sont pas des liens directs
vers des exécutables. Noter ce qui a été vérifié en CI, en VM ou en simulation
et ce qui reste à faire. Pour l’essai hors ligne, utiliser une VM déjà isolée
ou la déconnexion normale du réseau sur un poste autorisé, sans affaiblir
ses protections.

### Mesurer les paquets

Comparer des **fichiers applicatifs** de même format/architecture, pas la
taille comptabilisée pour une archive enveloppe de GitHub Actions. Sous
PowerShell, relever taille brute et SHA-256 :

```powershell
Get-Item .\PseudoCraft-Windows-x64-Portable.zip, .\PseudoCraft-Windows-x64-Setup.exe |
  Select-Object Name, Length
Get-FileHash .\PseudoCraft-Windows-x64-Portable.zip, .\PseudoCraft-Windows-x64-Setup.exe -Algorithm SHA256
```

| Windows x64 | Précédent [build de référence](https://github.com/XavBertrand/pseudocraft/actions/runs/47383991187) | Nouveau |
| --- | ---: | --- |
| ZIP portable | 24 110 144 octets | 25 407 377 octets (+5,38 %) |
| Setup | 315 373 094 octets | 16 708 992 octets (−94,70 %) |

Mesures du [candidat `083de90`](https://github.com/XavBertrand/pseudocraft/actions/runs/47411174870/artifacts/15884511170).
Les paquets et les notices ont passé le contrôle CI. Le runner
Windows Server 2022 a exercé le refus du Setup sans prérequis valide.
Il n’a pas exercé l’installation interactive avec prérequis valides,
le démarrage en VM Windows 11 propre ou le traitement hors ligne complet.

**Statut de publication :** un build ou un test réussi n’autorise pas à
redistribuer les binaires. Maintenir le verrou tant que les droits
d’outillage, le CRT statique du worker, le loader WebView2 ou les autres
obligations résiduelles ne sont pas qualifiés. Voir l’[audit de
conformité](software-license-audit.md). Ce protocole ne constitue pas un
relevé de tests ni une déclaration de conformité.
