# M8.7 · Avis contextuel local facultatif

Le validateur ne reçoit que des ambiguïtés d'identité déjà en revue, avec
96 octets de contexte de chaque côté (coupés sur des frontières UTF-8).
Trois occurrences au plus par lot, huit lots au plus par document, dans
l'ordre du texte. Les autres contrôles et les identifiants critiques ne
sont pas transmis comme cibles. Le texte source reste local. L'avis émis
n'est ni une décision d'export, ni une preuve de rattachement. Il ne
modifie pas un garde, une décision obligatoire, le dictionnaire, un
pseudonyme, l'historique ou le texte. Les avis peuvent être ignorés
sans modifier le traitement déterministe.

Le seul modèle autorisé est le fichier officiel Qwen2.5-1.5B-Instruct
GGUF Q4_K_M
([fiche et licence Apache-2.0](https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF/tree/91cad51170dc346986eccefdc2dd33a9da36ead9)),
révision `91cad51170dc346986eccefdc2dd33a9da36ead9`, taille
`1117320736`, SHA-256
`6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e`.
Le core vérifie de nouveau le fichier local avant l'ouverture native.
Les poids ne sont ni inclus, ni téléchargés par le moteur.

La fonctionnalité Cargo facultative `anonym-core/local-llm` compile
les bindings [llama-cpp-rs 0.1.161](https://crates.io/crates/llama-cpp-2/0.1.161)
(MIT ou Apache-2.0) et la version de llama.cpp (MIT) présente dans le
paquet source verrouillé. La compilation nécessite CMake, un compilateur
C/C++ et libclang ; l'application n'exige pas de serveur ni de runtime
llama.cpp installé séparément. Les options GPU et réseau ne sont pas
activées. Le backend x86 de ce build demande notamment AVX2, et une
vérification préalable évite toute initialisation sur les CPU incompatibles.
Une seule inférence s'exécute à la fois, au maximum 4 threads, 1536 jetons
en contexte, 240 jetons générés par lot.

Les extraits du document sont sérialisés comme données JSON et les
délimiteurs de rôles du modèle y sont échappés. Une grammaire de génération
limite le schéma ; le Rust valide ensuite séparément le nombre de réponses,
l'unicité et l'appartenance de chaque identifiant au lot et les
combinaisons permises de sensibilité, catégorie et suggestion. Le modèle
peut néanmoins être influencé sémantiquement par un texte adversarial :
aucune suggestion n'autorise une modification ni un export. Les réponses
hors schéma, refus, abstentions, limites, modèle indisponible ou absent et
incompatibilités n'empêchent pas la revue déterministe. Aucun extrait ni
résultat brut n'est journalisé.

Rejeu d'intégration synthétique local, sans téléchargement automatique :

```sh
PSEUDOCRAFT_CONTEXTUAL_GGUF=/chemin/local/qwen2.5-1.5b-instruct-q4_k_m.gguf \
cargo test --locked -p anonym-core --features local-llm --test final_export_guard \
  real_contextual_model_advice_does_not_authorize_review_or_change_restoration \
  -- --ignored --test-threads=1
```

Le test vérifie les suggestions nominatives, l'interdiction d'exporter
sans décision de revue, la décision humaine explicite, la conservation
d'une somme et la restauration exacte.

Premier résultat de qualification sur Linux x86_64 : sur ce témoin
unique, les deux avis Personne ont été produits, l'export sans décision
a été refusé, puis le texte a été restauré à l'octet près après les
décisions explicites. Le test a duré 43,28 s (chargement et vérification
du modèle compris), avec environ 1,86 Gio de mémoire résidente au pic
du processus. Ce résultat ne mesure ni la précision sur un corpus, ni
les performances ou la compatibilité natives Windows.

## M8.8 · Recherche indépendante dans la source

Le même modèle et le même runtime ont un deuxième rôle et une grammaire
distincte. Ils reçoivent uniquement des fenêtres du texte original, sans
liste de détections, d'homonymes, d'identités ou de pseudonymes existants.
Le budget est de quatre fenêtres de 768 octets de source (limites UTF-8)
avec 128 octets de chevauchement, et de quatre propositions par fenêtre.
L'interface peut signaler une recherche incomplète ; elle ne signifie
jamais que le document a été qualifié comme exhaustivement couvert.

Rust exige une graphie réellement présente aux frontières lexicales du
texte original. Si plusieurs occurrences correspondent dans la même
fenêtre, les extraits immédiatement avant/après doivent les départager
exactement ; sinon, la proposition est écartée. Une proposition inventée,
tronquée, hors catégorie ou avec des bornes invalides n'apparaît pas.
Les doublons issus des fenêtres sont consolidés. La validation contextuelle
et l'arbitrage partagés sont appliqués au résultat, sans comparer un score
du LLM à celui de GLiNER. Une observation existante ne peut pas être remplacée
par une proposition facultative. Les recouvrements partiels ou conflits de
catégorie non tranchés sont comptés et écartés. Une indisponibilité n'altère
pas le rapport déterministe.

Les pistes localisées restent des avis en mémoire (bornes et catégorie
uniquement), jamais des masques ni des décisions de revue ajoutées
automatiquement. L'utilisateur garde les contrôles manuels existants. Mettre
directement les pistes dans le plan de remplacement risquerait de faire d'un
simple masque un ancrage du garde ou de tronquer une plage historiquement
protégée. Ce jalon n'applique donc aucune modification au garde, à la revue,
aux mécanismes d'export ou à l'historique.

```sh
PSEUDOCRAFT_CONTEXTUAL_GGUF=/chemin/local/qwen2.5-1.5b-instruct-q4_k_m.gguf \
cargo test --locked -p anonym-core --features local-llm --lib \
  real_model_finds_a_missed_synthetic_name_without_rewriting \
  -- --ignored --test-threads=1
```

Le premier témoin Linux a retrouvé le nom synthétique omis par le
détecteur simulé, sans modifier l'export témoin. Une action manuelle
distincte a ensuite protégé la graphie, conservé le montant et restauré
exactement la source. Temps observé : 40,01 s, pic du processus ≈1,83 Gio.
Cette preuve valide le raccord et la séparation des pouvoirs, pas un
gain de rappel en production ni une qualification Windows.
