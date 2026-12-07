# Suite de M7 · Priorité à la sûreté puis à la couverture

Ce plan ne déclenche aucun changement moteur dans la PR #28. Les mesures
référentes sont [la campagne multicorpus](campaign-results.md), [les
combinaisons observées](campaign-impact.md) et [l’isolement causal du
NIR](risk-qualification.md).

1. **M7.1 – Identifiants critiques directs.** Commencer par les deux familles
   de libellés NIR prouvées non reconnues (56 exports dans le corpus juridique).
   À périmètre séparé, caractériser puis couvrir permis, cartes et passeports
   des corpus financiers et OpenPII. Ne pas traiter une étiquette générique comme
   un identifiant français, ni conclure à partir d’un seul gabarit. Mesurer
   rappel ciblé, faux masquages de nombres utiles, maintien de la revue en
   cas ambigu, restauration et faux négatifs au niveau de l’export.
2. **M7.2 – Coexpositions critiques.** Tester DOB explicite et adresses dans
   des gabarits différents. Selon le résultat confirmé, traiter la
   combinaison DOB–NIR–SIREN des contrats. Dans le lot observé, **NIR + adresses**
   est le plus petit lot annulant toutes les fuites critiques projetées ;
   **NIR + DOB** est meilleur pour récupérer le plus de dossiers sans
   aucun résidu avec deux axes. Les dates génériques des autres corpus
   nécessitent leurs propres décisions de confidentialité.
3. **M7.3 – Cohérence et rendement opérationnel.** Adresses complètes, noms,
   et autres résidus selon leur impact marginal ; qualifier à part les
   11 erreurs et 669 blocages sur OpenPII. Réduire les blocages inutiles
   seulement quand la sûreté est démontrée, pas pour relever la couverture.
   Clarifier les classes non projetées (FISCAL, IDCARDNUM, SOCIALNUM,
   etc.) avant toute nouvelle assertion de protection. Contrôler le taux
   de documents protégés parmi tous les tentés et parmi les exports.
4. **M7.4 – Qualification indépendante et PDF.** Contrôle aveugle sur
   familles documentaires non utilisées au développement ; qualification
   PDF/OCR jusqu’à l’export et restauration avec les mêmes dénominateurs ;
   détacher la preuve LPAC et la qualité de l’OCR des métriques TXT.
   Garder un diagnostic source distinct pour TAB, PII-Bench et RAT-Bench,
   dont les unités officielles diffèrent.

## Prévenir le surapprentissage

- Geler version des corpus, SHA, mappages, annotations et profils de scoring.
  Le sous-ensemble public de PR (48+48) est **imbriqué** dans les campagnes
  complètes : ce sont des jeux de régression, pas des tests indépendants
  entre eux. FR-PII-Bench ne possède qu’une partition auteur `train`.
- Écrire les cas de développement sans reprendre au mot près les textes
  annotés publics. Définir les familles de gabarits et d’identités **avant**
  tirage ; répartir par famille pour séparer dev et qualification. Chercher
  en plus les quasi-doublons : le contrôle exact normalisé ne détecte pas
  des variantes d’un même gabarit.
- Constituer un nouveau lot scellé (gold et protocole figés, textes hors
  réglage quotidien), critères par catégorie pré-enregistrés. Ne faire
  remonter que les agrégats ; ne pas ajuster les seuils sur ce lot. En cas
  d’exposition d’exemples individuels, le lot devient régression et un lot
  indépendant prend le relais.
- Comparer chaque changement à la même référence de code et de modèle,
  en apportant les effectifs et les blocages. Ne pas déclarer généralisé
  un gain mesuré uniquement sur les trois sources déjà diagnostiquées.
