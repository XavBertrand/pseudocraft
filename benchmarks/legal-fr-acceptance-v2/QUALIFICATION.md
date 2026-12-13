# Acceptation juridique FR v2 — protocole gelé avant rejeu

## Périmètre et filiation

Cette version reste dans un répertoire et un workflow séparés. Le corpus
v1, les fixtures de son pilote natif, son historique Git et les rapports de sa
campagne ne sont ni réécrits ni annulés. Le présent benchmark ne lit aucun
dossier réel ; son dimensionnement utilise uniquement les objectifs chiffrés.

Les trois dossiers longs sont appréciés sur le texte juridique, les types de
mentions, les patrons de répétition et la diversité des cas ambigus, pas sur les
erreurs des moteurs. Les trois dossiers courts restent des points de contrôle.
Les offsets UTF-8 du TXT canonique ne sont pas un oracle d'extraction PDF/OCR.
La pagination des PDF natifs donne une indication de longueur.

## Avant la première exécution

1. Vérifier le manifeste figé, régénérer les six TXT, annotations et PDF depuis
   un dossier vide deux fois, vérifier tous les hashes et comparer les octets.
2. Exécuter les tests du corpus et du verdict. Figer la version Git du corpus,
   la politique de notation, les configurations et la version des outils.
   Aucun déplacement de mentions, changement d'annotation ou remplacement de
   témoin après observation des résultats.
3. Les artefacts de CI contiennent des compteurs et SHA de fixtures publiques
   uniquement. Aucun export, texte, span nominatif ou pseudonyme n'est joint.

Le workflow vise Windows x64 CPU avec quatre configurations figées :
M8 (GLiNER v1, sans Qwen), S0 LegalFr et S2 du commit de référence
1aeb67545bd7e5f0f34f7b537db7d541a3f1343b, puis S2 du commit de PR #46
6f69bcc4d4b572995e11433fd6a0eb474b0d14f8. La détection ne reçoit pas les
annotations. Le harnais Rust est uniquement compilé dans les tests de la copie
de travail. Le parcours UI vérifie le ZIP CPU-only réel sur ACC-02.

## Contrat et critères bloquants

Tous les critères fonctionnels v1 restent identiques : six documents dans le
dénominateur, préparation réussie, substitutions actives, vraie écriture
protégée et restauration exacte après réouverture ; zéro critique ou invariant
métier manqué ; mêmes seuils de précision, rappel, couverture et charge de
revue. Le budget, les seuils et le principe de blocage en cas d'échec sont
importés du comparateur v1. Le cas critique REG-04 garde son contrôle séparé.
Un échec de préparation est une défaillance produit, pas une omission du
rapport. Les mesures disponibles avant un blocage restent visibles.

Cette version ajoute une preuve de cohérence entre formes. Pour chaque portée
(toutes les formes, formes différentes, graphies différentes), la population de
paires annotées est répartie entre propriétaires correctement associés, fusions
erronées, séparations erronées et paires non observées. La comparaison porte sur
les remplacements réellement émis et le propriétaire canonique du dictionnaire
qui a produit l'export. Elle n'assimile pas un même pseudonyme à une preuve
d'identité ; un masque neutre, une portée non exacte ou une attribution non
vérifiable restent non observables. Les cas à plusieurs lectures ne sont pas
forcés dans un propriétaire certain.

Dans le candidat, une fusion de propriétaires certains ou une séparation
confirmée entre deux formes d'une même identité bloque le verdict. Sur chacun
des trois dossiers longs, zéro paire de même identité observable entre formes
ne permet pas de déclarer ce contrôle réussi. Les taux observés ne sont jamais
présentés sans leurs dénominateurs. Cette exigence supplémentaire ne relâche
aucune porte v1 et ne modifie aucun contrôle applicatif.

## Quatre unités de compte

- **Occurrences sensibles** : intervalles annotés ; une personne peut en
  occuper plusieurs dizaines.
- **Identités distinctes** : propriétaires connus dans l'oracle, et cas
  d'identité ambiguë comptés séparément ; aucune déduction à partir du compte
  des détections ou des pseudonymes.
- **Décisions obligatoires** : charge signalée par le chemin applicatif ; les
  conflits et les faux positifs peuvent en ajouter.
- **Gestes** : actions effectivement déclenchées dans le scénario WebView2,
  et estimations distinctes dans le harnais Rust. Une suggestion groupée au
  niveau Rust ou une confirmation guidée par l'oracle n'est pas un gain de
  temps utilisateur. Le seul parcours UI ACC-02 ne représente pas quatre
  parcours UI comparatifs.

Ce protocole n'ordonne aucune nouvelle optimisation du résolveur. Un profil
rouge sur les données gelées doit le rester jusqu'à une décision explicite
sur un travail distinct.

## Densité d'entrée mesurée avant tout moteur

| Dossier | Pages PDF | Mots | Intervalles sensibles | Personnes | Organisations | Mentions des identités principales |
|---|---:|---:|---:|---:|---:|---|
| ACC-01 · travail | 24 | 5 970 | 204 | 15 | 7 | 62 |
| ACC-02 · famille | 22 | 6 712 | 322 | 19 | 7 | 90 et 68 |
| ACC-03 · commercial | 22 | 5 164 | 145 | 12 | 12 | 24 et 24 |

ACC-02 contient 249 invariants explicites. Les trois dossiers longs comportent
des identités secondaires rares (une ou deux mentions), des interventions plus
fréquentes, et chacune une mention sensible avec une identité indéterminable.
Les répétitions apparaissent aussi sous des formes distinctes. Les octets des
trois dossiers courts, annotations et PDF compris, sont identiques à la v1.

Il n'y a pas de paragraphe long recopié à l'identique, mais certaines tournures
de bordereau restent récurrentes : le corpus est conçu pour la pression sur les
identités et sur le parcours de revue, pas pour représenter toute la diversité
rédactionnelle des conclusions réelles.

### Verdicts indépendants

Le contrat technique est partagé avec la v1. Une qualification réussie de
l'infrastructure prouve que les résultats sont exploitables, pas que le
produit a passé les critères. Les blocs produit observés sont rapportés sans
passer en vert. Les erreurs non classées, rapports manquants ou contrôles
omis restent bloquants. Les seules PR de démarrage #47 et #49, sans
modification du produit, utilisent #46 comme candidat épinglé et peuvent
intégrer l'infrastructure malgré un résultat produit rouge. Pour une future
PR, son SHA est testé comme bras candidat et le contrôle d'intégration exige
aussi l'acceptation produit. Les comparateurs historiques et leurs critères
restent épinglés.
