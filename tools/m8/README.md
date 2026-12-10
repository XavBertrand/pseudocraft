# Distribution du modèle contextuel (M8.7)

`contextual-model.json` épingle le fichier GGUF officiel Q4_K_M, sa version, sa
source (révision exacte), sa licence et son empreinte. Le tag de distribution
du projet est réservé dans ce manifeste ; la présence du manifeste ne publie
ni ne garantit l’existence d’une release. La release d’actifs devra fournir
le fichier binaire non modifié, le texte Apache-2.0 et les notices applicables
avant la qualification d’un démarrage à cache vide. Aucun poids n’est stocké
dans Git ou dans le ZIP applicatif.

Le gestionnaire M8.7 prépare ce modèle facultatif en arrière-plan, uniquement
si la fonction a été activée dans les préférences persistantes. Hors ligne
ou si le téléchargement automatique est interdit, le fichier déjà vérifié
reste utilisable ; sans fichier valide, la préparation déterministe reste
disponible et l'assistance est indiquée comme indisponible. L’import de secours
accepte uniquement les octets épinglés. Versions séparées, verrou de processus,
taille + SHA-256 avant publication atomique dans le même répertoire. Aucun
document ne passe dans le gestionnaire de téléchargement. Les modes et caches
GLiNER et OCR existants ne sont pas migrés dans ce jalon.

## Provenance et mise en service

Le [texte de licence officiel](licenses/Qwen2.5-1.5B-Instruct-Apache-2.0.txt)
est la copie byte pour byte du fichier `LICENSE` à la révision source du
manifeste. Blob Git : `6634c8cc3133b3848ec74b9f275acaaa1ea618ab`, SHA-256 :
`832dd9e00a68dd83b3c3fb9f5588dad7dcf337a0db50f7d9483f310cd292e92e`.
La release d’actifs devra conserver ce fichier et la provenance du GGUF sans
modification. La licence du runtime llama.cpp est séparée ; elle doit
figurer dans les notices du paquet qui l’embarque.

La compilation Windows `experimental` de PseudoCraft embarque le runtime CPU
via la fonctionnalité Cargo `local-llm`, pas les poids. L’assistance et
la recherche à l’import restent désactivées par défaut. Le modèle n’est téléchargé
que si la compilation, le CPU, l’option d’assistance et la politique réseau le
permettent. L’avis, demandé depuis une décision de la revue courante, n’applique
aucune action et ne modifie ni les seuils, ni les gardes, ni l’export.

## Registre commun (M8.9)

`model-registry.json` rassemble les rôles et les références aux manifestes de
distribution existants de GLiNER et de l’OCR. Sans opt-out, ces deux lots de base
sont réparés automatiquement. L’orientation, SLANet+ et le LLM sont facultatifs :
aucun téléchargement automatique sans activation de la fonction de
provisionnement correspondante. Un modèle optionnel déjà importé et valide
reste utilisable hors ligne, même si sa réparation automatique est désactivée.

La distribution de SLANet+ vise exclusivement le tag dédié du projet indiqué
dans le registre. Aucun poids ni notice n’est publié par ce changement.
Le fichier actuellement épinglé conserve exactement la provenance et le SHA-256
du cache existant. Avant de mettre en ligne le fichier, joindre Apache-2.0 et
les notices applicables et contrôler les droits de cet export officiel.

Les lots utilisent des verrous interprocessus. Le téléchargement est borné et
haché avant publication atomique de chaque fichier. Tous les fichiers d’un lot
OCR de base sont préparés avant la première publication ; l’état utilisable
requiert la validation de l’ensemble. Un échec de renommage sur un fichier
ne retire aucun fichier précédemment valide, et le lancement suivant vérifie et
répare ce qui manque. Les noms et les emplacements historiques sont conservés.
