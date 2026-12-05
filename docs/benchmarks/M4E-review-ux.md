# Revue des substitutions : comparaison A/B

Mesure contrôlée des changements de la PR #18 avec les deux entrées
synthétiques [M4E](../../tests/fixtures/m4e), sans modification des entrées,
captures ou annotations gelées. Le point **avant** est `c9cb99150c8f9caa54b850b3d0ed8cc77756c416`.

## Protocole reproductible

Sur les deux arbres, compiler **le même** [banc](../../crates/anonym-core/examples/m4e_identity.rs).
Pour rejouer `avant`, copier seulement le fichier de ce banc dans un
worktree isolé du commit de référence, sans le commiter dans cet arbre.
**Utiliser un `CARGO_TARGET_DIR` distinct par révision** : partager le
répertoire peut réutiliser l’exécutable d’un autre checkout.
Utiliser un chemin absolu pour le répertoire du modèle et la bibliothèque
du runtime. Le banc n'enregistre aucun résultat pseudonymisé si le
troisième argument facultatif est absent.

```sh
cargo run --locked --release -p anonym-core --features native --example m4e_identity -- \
  --desktop-review "$PSEUDOCRAFT_MODEL_DIR" "$PSEUDOCRAFT_RUNTIME"
```

- PseudoCraft GLiNER de la [release](https://github.com/XavBertrand/pseudocraft/releases/tag/model-m2-1fcf13e-aaa003a)
  épinglée, archive SHA-256 `2618396819aecab4f8b9735bb7734455a40539f4e970632ced7634771eb43182`,
  graphe `aaa003afb6e272691c58f8ca2e22d0d19de35d073bf903af9efebf1d340f9256`
  et cinq fichiers internes vérifiés via le manifeste. Linux x64,
  bibliothèque ONNX Runtime 1.24.3 SHA-256
  `12e097b0705253189cd2cde73a091febefb7348edcfe606cd54aec010a4bab2b`.
- Chaque exécution traite A puis B avec la même graine fixe en recréant le
  dictionnaire à partir d'une capture sérialisée entre les deux documents.
  Elle prépare le plan de revue de bureau (`prepare_review`) puis choisit
  systématiquement **Conserver** pour isoler les décisions et les résultats
  réellement automatiques, sans supposer un choix ou une correction humaine.
  La restauration est contrôlée octet pour octet après chaque export et
  depuis le dictionnaire final.
- Les « propositions » de l'interface comptent les propositions automatiques
  et les occurrences manuelles. Les actions manuelles tiennent compte du
  regroupement des IBAN français / NIR de même valeur structurée. Les clics
  sont **modélisés**, en choisissant une action par décision ou groupe
  d'identifiants, sans utiliser le rattachement groupé optionnel d'identités,
  sans revenir en arrière, et en comptant le clic de prévisualisation.
  L'ancien parcours ajoute un « Suivante » entre les décisions ; le nouveau
  n'en ajoute aucun. Import, lecture, défilement, export, clavier et
  corrections libres sont hors de ce compteur.
- La qualité est mesurée sur les [ancres historiques](M4E-txt-baseline.md) :
  les 19 mentions sensibles (253 points de code) dans les listes d'alias
  d'A, huit ancres non sensibles (2 dans A, 6 dans B), trois paires de
  patronymes titrés dans A, quatre paires exactes A–B. Une paire dont les
  deux termes ne sont pas exactement substitués reste **non évaluable**,
  pas correcte par défaut. Les occurrences du docteur Marchand sont suivies
  séparément, de même que deux IBAN synthétiques au mauvais checksum
  (un par document), sans changer les dénominateurs historiques.
- Les audits ne sont pas corpus-exhaustifs : les mentions/associations
  qu'ils ne couvrent pas et les cas qui demandent toujours une décision ne
  sont pas comptés comme des succès. La structure, les montants en euros,
  les positions des lignes vides et les séparateurs CRLF sont vérifiés en plus.

## Périmètre exact de la comparaison

L'arbre source du moteur (`crates/anonym-core/src`) est
`d88e6f2fdb3a05d41595bf5699a6962778211d6c` avant et
`dc31190cb46b1d896e7fe159c0eb07da6d2da4fc` après.
Le banc commun a pour SHA-256
`12db75fb3d8657dbf013a64bd6ffeaf007ffa1a0e0f60a278128ecb8b768562a`.

Cette mesure porte sur les fuites **visibles sur les ancres connues** et
sur le coût de la revue TXT, pas sur la qualité OCR ni sur l'ensemble du
poste Windows. La réversibilité d'une sortie vérifie le dictionnaire et
la mécanique de remplacement ; elle ne démontre ni l'exhaustivité de
détection ni l'exactitude des rapprochements hors des cas annotés.

## Politique retenue et validation

- La revue conserve un bouton clair pour l’aperçu dès l’écran de décision.
  Une réponse complète, individuelle ou groupée, est appliquée immédiatement
  puis la prochaine décision non résolue est ouverte. Une décision déjà prise
  peut toujours être retrouvée et modifiée. Les propositions automatiques
  restent consultables et modifiables ; aucun export ne part tout seul.
- Le titre « docteur/docteure » ne suffit pas à lui seul. Le moteur exige
  un nom complet qualifié, observé auparavant à proximité avec un signal
  fort, et l’absence d’un autre propriétaire plausible. Une contradiction
  explicite de civilité peut retirer un candidat seulement si une autre
  identité est explicitement compatible ; aucune déduction à partir du
  prénom seul, et aucune preuve au travers d’une séparation de cellules.
- Un IBAN français qui respecte intégralement le format national est
  remplacé même si sa clé est invalide. Les profils étrangers vérifiés avec
  une clé valable sont reconnus ; une clé étrangère erronée, un fragment,
  un pays hors profil ou un champ ambigu n’est pas approuvé par simple
  ressemblance. Les profils se réfèrent au
  [registre SWIFT ISO 13616](https://www.swift.com/swift-resource/9606/download?language=en).
  Dans les cas suffisamment typés, la politique couvre aussi NIR, carte
  bancaire ou passeport. La valeur d’origine n’est pas « réparée » :
  le dictionnaire doit la restituer exactement.
- Validation Linux x64 : 52 tests frontend, build TypeScript/Vite, 166 tests
  Rust, les 3 essais Rust optionnels avec GLiNER réel et Clippy strict sur
  les deux crates. Les tests de stockage et du PDF natif vérifient à la
  fois le traitement des identifiants structurés et le blocage des données
  partielles sans décision explicite. Les fichiers gelés M4E n’ont pas
  changé. La [CI Windows](https://github.com/XavBertrand/pseudocraft/actions/runs/47440626386)
  valide séparément le binaire et les tests natifs, pas les clics dans
  WebView2 sur un poste utilisateur ni une session WSL.

## Résultats avant / après

Deux exécutables compilés dans des cibles séparées avec le même banc
ont été exécutés successivement. SHA-256 des exécutables :
`4807c4719cf4ebe5d1c7c3cd2bd0dcc770fc033d995c08fd70dcaa388cd94636`
(référence), `0d19b0655964895600bc615916e05f06c09bc1999ae83d94f9873aa6454425b6`
(candidat). Commit fonctionnel candidat : `8e5f921e92a2f96969f94329d3ebd7554a2f8edd`.

| Mesure | Document A, avant → après | Document B, avant → après |
| --- | ---: | ---: |
| Propositions, automatiques et manuelles | 389 → 389 | 83 → 83 |
| Substitutions automatiques effectuées | 364 → 367 | 79 → 80 |
| Décisions manuelles à résoudre | 25 → 22 | 4 → 3 |
| Clics modélisés, décisions et aperçu | 50 → 23 | 8 → 4 |
| Faux positifs sur les seules ancres négatives mesurées | 0/2 → 0/2 | 0/6 → 0/6 |
| Ancres IBAN à clé invalide encore en clair, avant intervention | 1/1 → 0/1 | 1/1 → 0/1 |
| Restauration octet pour octet | oui → oui | oui → oui |

- **Associations incorrectes observées** : 0/3 → 0/3 pour les patronymes
  titrés mesurés dans A ; 0/3 → 0/3 pour les paires A–B évaluables.
  La quatrième paire A–B n’est évaluable dans aucun des deux cas
  (frontière différente du nom de l’organisation). Les deux mentions
  médicales testées utilisent le même patronyme pseudonymisé que le nom
  complet ; avant le changement, seul « Dr Marchand » était
  automatiquement associé, « docteur Marchand » attendait une décision.
- **Résidus sur les ancres d’alias historiques d’A** : 0/19 → 0/19
  mentions, soit 0/253 → 0/253 points de code. Ce n’est ni un taux de rappel
  corpus-entier ni une affirmation qu’il n’y a plus de donnée en clair :
  le banc conserve volontairement les 22 et 3 occurrences qui exigent
  encore une décision, pour mesurer ce que le moteur fait seul.
- Le passeport synthétique d’A et les deux IBAN caractéristiques sortent
  de la revue. Il reste des conflits ou ambiguïtés d’identité dans A ;
  dans B, deux conflits d’identité et une occurrence de courriel restent
  à vérifier. Les montants contrôlés, les repères de titres, les CRLF et les
  positions de lignes vides n’ont
  pas régressé (24/13 montants, 31/10 titres, 826/189 CRLF).
- **Objectif de cinq décisions : non atteint sur A.** Le nombre de clics
  modélisé baisse de 54 % sans convertir les 22 décisions restantes en
  associations par défaut. À nombre de décisions constant (22), le nouvel
  écran économise à lui seul 21 clics « Suivante » sur A, hors actions
  groupées.
