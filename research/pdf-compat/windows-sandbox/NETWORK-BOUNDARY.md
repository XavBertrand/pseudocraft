# Décision de sécurité : PDFium dans un LPAC sans capacités réseau

## Contrat Windows et périmètre

On suppose le PDF et tout octet produit par le worker non fiables, même si le
worker lui-même est compromis. On se repose sur une version de Windows 11 x64
encore prise en charge et à jour, son noyau, son moteur de filtrage et les
composants système de la frontière AppContainer. Un administrateur, un pilote,
une politique de sécurité volontairement modifiée, une faille du noyau ou des
canaux auxiliaires ne sont pas couverts par cette attestation.

- Microsoft documente le cloisonnement réseau d'[AppContainer](https://learn.microsoft.com/en-us/windows/win32/secauthz/appcontainer-isolation) :
  Internet, accès au réseau privé et rôle serveur sont des accès distincts à
  octroyer. Le [lancement AppContainer/LPAC](https://learn.microsoft.com/en-us/windows/win32/secauthz/implementing-an-appcontainer)
  affecte au processus un SID de conteneur et les capacités demandées.
  Le mode LPAC réduit aussi les droits implicites sur les ressources accordées
  à ALL APPLICATION PACKAGES. Ce n'est pas le LPAC à lui seul qui établit
  l'absence de droits réseau : c'est l'absence de capacités et d'exemption,
  sans canal délégué, sur un OS dont la frontière est opérationnelle.
- [NetworkIsolationGetAppContainerConfig](https://learn.microsoft.com/en-us/windows/win32/api/netfw/nf-netfw-networkisolationgetappcontainerconfig)
  renvoie les SID bénéficiant d'une exemption loopback d'émission. On vérifie
  notre SID neuf avant et après les essais. Une erreur de lecture n'est pas une
  liste vide. Ce contrôle ne prétend pas inventorier toute la politique réseau.
- [WFP et son contrôle d'accès](https://learn.microsoft.com/en-us/windows/win32/fwp/access-control)
  limitent ce qu'un compte peut énumérer. Un [instantané](https://learn.microsoft.com/en-us/windows/win32/api/fwpmu/nf-fwpmu-fwpmfilterenum0)
  précise ce que le compte voit, pas ce que le noyau déciderait sur tous les
  flux. Des règles plus générales et des callouts participent à
  [l'arbitrage](https://learn.microsoft.com/en-us/windows/win32/fwp/filter-arbitration).
  « Aucun filtre visible pour ce SID » ne signifie ni « pas de protection »
  ni « toute sortie bloquée ». Un processus Job Object n'est pas une frontière
  réseau.

## Attestations du kit synthétique

| Contrôle | Statut / signification |
|---|---|
| Jeton effectif | Avant chaque reprise, SID d'AppContainer exact, nombre de capacités effectives égal à zéro, et contrôle d'accès en mémoire : le SID propre ouvre la ressource témoin, ALL APPLICATION PACKAGES ne l'ouvre pas. On ne déduit pas le jeton des arguments du lanceur. |
| Moteur Windows | Le broker vérifie que BFE est en cours d’exécution via [QueryServiceStatus](https://learn.microsoft.com/en-us/windows/win32/api/winsvc/nf-winsvc-queryservicestatus), avec le seul droit de lecture du statut. Ce prérequis n'est pas, seul, une preuve que chaque filtre est chargé ou actif. |
| Exceptions | Lecture du profil par le broker avant et après les essais, sans modification ; exemption présente ou lecture impossible = échec. |
| Politique WFP visible | Lecture seule de six couches ALE (connect, listen, receive/accept, en IPv4 et IPv6). Classification des conditions d'égalité sur le SID exact, sans journaliser les identifiants, noms, chemins, adresses ni le contenu des règles. Un permit explicite visible pour le SID demande examen, même si d'autres conditions peuvent en limiter la portée. Une lecture indisponible ou tronquée est affichée séparément, sans être comptée comme preuve favorable. Les règles plus larges ne sont pas évaluées par le banc. |
| Handles réseau hérités | Liste d'héritage Windows fermée, composée uniquement de trois extrémités de pipes anonymes créés localement. Le lanceur confirme pour chacune le type du handle source et l'identité de l'objet dans l'enfant suspendu. Un événement héritable volontairement hors liste est refusé par le contrôle existant. Ce n'est pas un inventaire de tous les objets jamais ouverts par l'enfant. |
| IPC applicatif | Dans le chemin de rendu synthétique, revue de `validate_worker` et `run_inner` : la commande, la page, la résolution et les octets d'entrée sont décidés par le broker. Celui-ci écrit puis ferme stdin, collecte stdout/stderr sous plafonds et valide uniquement la sortie attendue. Il ne distribue pas de requêtes du worker (URL, chemin, socket, shell, téléchargement ou ouverture de lien). Le pipe nommé est un témoin indépendant, pas un service du broker. Cette revue concerne uniquement ce chemin, pas tout service Windows ou un futur chemin Tauri. |
| Tests indépendants | Fichiers hors zone, DPAPI, événement non hérité, pipe nommé, enfants, mémoire, délai, sortie bornée, crash, et trois rendus réels de la mire PDFium. Les passes historiques sur Windows 11 restent des résultats de l'ancien binaire. |
| Anciennes sondes | Winsock 10107 et WinHTTP 12004 surviennent avant toute connexion. Le refus de lecture du catalogue est compatible avec 10107, sans établir sa cause interne. Aucun drop WFP corrélé n'avait été observé. Ces essais restent **non concluants** et ne sont plus exécutés par le kit par défaut ; ils ne changent pas de verdict. |

Le kit ne modifie ni ACL système, ni pare-feu, ni exemption, ni paramètre
d'audit, et ne crée aucun trafic dans le chemin normal. Les seules ACL
spécifiques existantes servent à préparer le répertoire temporaire du kit.
Les mesures de sécurité ne concernent pas les diagnostics historiques
explicites. Aucune sortie du kit n'autorise à lire des PDF privés.

## Critère d'acceptation et passage à l'application

**Pour la frontière synthétique**, sur un compte Windows 11 standard :
attestations obligatoires du tableau réussies, aucune exception connue pour
le profil, aucun résultat contradictoire observable. Une visibilité WFP
partielle est acceptable en tant que limite documentée des droits du compte,
pas en tant que preuve supplémentaire. Le statut
`synthetic_boundary_attested` est distinct des anciens verdicts de sondes
réseau et de l'autorisation de publier.

**Pour distribuer le parcours PDFium**, le broker de production doit reprendre
ces propriétés pour le vrai processus (sans repli hors LPAC), assurer les
budgets pour l'entrée et les sorties réelles, conserver le chargement de DLL
épinglé, rejeter les trames inconnues/invalides et ne jamais déléguer d'action
ni transmettre les sorties au réseau, même via les téléchargements de modèles
ou la télémétrie. Tester ce contrat sur les deux distributions, avec compte
standard Windows 11, PDF synthétiques multiples, mode hors ligne, crash et
annulation. Ne pas supprimer la restriction d'empreinte du worker synthétique
comme raccourci. Une empreinte d'entrée n'est plus applicable au produit ;
les contraintes doivent porter sur le processus et sur le protocole. Les ZIP
et Setup classiques n'intègrent pas ce worker dans ce changement.

## Alternatives si LPAC échoue sur un poste pris en charge

| Architecture | Coût / risque / verdict |
|---|---|
| LPAC + broker à protocole fermé | Recommandé : même ZIP et Setup, compte standard, sans virtualisation. Réutilise les témoins et le rendu déjà observé ; qualification du binaire exact nécessaire. |
| AppContainer standard sans capacités + broker | Garde le modèle réseau documenté si les mêmes préconditions sont vérifiées. Plus de ressources accessibles par défaut via ALL APPLICATION PACKAGES. Requalifier fichiers, IPC, chargement, DPAPI et démarrage. Aucun repli automatique. |
| Token restreint + Job Object | Simple, mais pas de frontière d'accès réseau équivalente. Un éventuel blocage WFP administré exige déploiement et exploitation par l'administrateur. Incompatible avec les contraintes de ce chantier. |
| [Windows Sandbox sans réseau](https://learn.microsoft.com/en-us/windows/security/application-security/application-isolation/windows-sandbox/windows-sandbox-configure-using-wsb-file) | Frontière VM différente ; éditions et fonctionnalités Windows compatibles requises, virtualisation et activation préalable, coûts de démarrage et d'intégration. Pas un remplacement portable pour les utilisateurs cibles. |

Si le LPAC n'est pas attestable sur un poste, conserver le lecteur existant,
signaler clairement l'indisponibilité du parcours PDFium et ne pas analyser le
document avec PDFium hors confinement.


### Retour du premier run du schéma 2

Sur les deux [runners Windows 2022 et 2025](https://github.com/XavBertrand/pseudocraft/actions/runs/47318357792),
les six couches WFP étaient lisibles et n'exposaient aucune règle d'autorisation
explicite pour le SID testé. Les exemptions, les handles et les rendus passaient.
Le contrôle BFE échouait seul sur l'erreur 127 : le symbole recherché est une
API de pilote, pas un export Win32, ce qui ne renseigne pas sur l'état de BFE.
Le contrôle reste obligatoire et passe désormais par l'API du gestionnaire
de services, avec droits de lecture uniquement. Ce changement ne valide pas
le kit tant qu'il n'a pas été rejoué.
