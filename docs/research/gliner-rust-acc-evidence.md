# Rejeu ACC V2 : mesure du contrat et référence expérimentale

Comparer séparément (i) les sorties gelées ACC, (ii) les témoins synthétiques Rust et (iii) les gestes WebView2. Aucun accès VAL/TEST, aucune inférence, aucun changement de N0, S2 ou C11.

## Référence A + A5

A (propositions de personnes) et A5 (organisations) ont été recalculés indépendamment à partir du même état gelé, sans consulter les références avant émission des propositions. A5 accepte `company_name` et `organization_name` aux **mêmes bornes exactes**, dans la **même catégorie**, en disposition **ReviewRequired**, avec les mêmes vetos et toujours sous confirmation humaine. Pas de généralisation aux autres labels. [Correctif de recherche 798a3e5](https://github.com/XavBertrand/pseudocraft/commit/798a3e52586420976648dfd067cfbeb0b63957d8).

| Capture | Revue B1 | Potentiel A | Potentiel A5 | Actions idéales restantes |
|---|---:|---:|---:|---:|
| ACC-01 | 208 | 44 | 24 | 140 |
| ACC-02 | 360 | 167 | 21 | 172 |
| ACC-03 | 147 | 36 | 12 | 99 |
| ACC-04 | 5 | 0 | 0 | 5 |
| ACC-05 | 7 | 1 | 0 | 6 |
| ACC-06 | 6 | 1 | 0 | 5 |
| **Total** | **733** | **249** | **57** | **427** |

Intersections exactes et chevauchements A/A5 : **0** sur ce panel. Potentiel cumulé 306/733 = 41,7 %, environ 71 % du potentiel O5 gelé. Les groupes non évaluables ou contaminés ne sont pas crédités; aucun chiffre de gestes ou d'export n'est dérivé de cette table. Tous les 733 contrôles Rust demeurent. [Exécution et résultat agrégé](https://github.com/XavBertrand/pseudocraft/actions/runs/50480656590/artifacts/17306607334).

A5 : 93 membres proposés = 81 parmi les 89 mentions d'organisation B1 ayant une référence certaine aux bornes exactes, plus 12 recouvrements de référence non exacts. Huit des 89 restent non proposés. Les cinq groupes A5 non évaluables contiennent ces 12 plages et quatre membres exacts associés, soit 16 (ACC-01 : 8/0, ACC-02 : 2/1, ACC-03 : 2/3 pour non exact/exact co-groupé). Le recensement confirme la provenance finale `fallback` de tous les candidats de ce panel; le désaccord constaté est post-projection, entre bornage proposé et référence, pas une absence de référence ni une raison de lui substituer une annotation. Les 12 écarts sont des **témoins de comparaison future**, pas des cas à optimiser. Le détail exact, si extrait, est une annexe d'audit séparée.

## Recensement structurel sans références

[Sortie agrégée du recensement](https://github.com/XavBertrand/pseudocraft/actions/runs/50480791049/artifacts/17306857926).

- **1 408** observations natives : 1 394 détecteur initial, 14 regex intégrées ; 1 044 publiées, 364 supprimées après conflit de recouvrement. **22 des 54** labels demandés sont observés sur ce panel.
- **1 032** entités finales traitées par Rust, **18 labels finaux**, toutes de source finale `fallback`. Jointure structurelle libellé effectif et bornes : 1 020 relations uniques, 12 relations multiples liées aux emails. Ce n'est pas une reconstruction complète de provenance, et **ces 12 relations ne sont pas les 12 écarts de bornage A5**.
- Dispositions : **712 ReviewRequired**, **21 CivilTitleReview**, **33 Accepted**, **12 CoveredByIndependentRule**, **254 PreservedByProfile**. Les préservés du profil sont 192 dates génériques, 56 montants et 6 noms de juridiction. « Préservé » n'est ni un négatif annoté, ni une assertion d'absence de donnée sensible.
- Revue obligatoire préparée : **733** lignes, dont 461 Person, 127 Organization, 103 SensitiveData, 36 Location et 6 EmployeeId. Une ligne en revue n'est pas forcément du coût humain irréductible; une disposition `Accepted` n'est pas le nombre de substitutions du plan exportable.
- Les suggestions spécialisées S2 liées au dictionnaire historique ont une voie nominale dédiée. En revanche, la préparation générique dans `pseudonyms/review_assignments.rs` peut construire des candidats historiques exacts pour Person **et** Organization. L'absence de propositions actuelles sur un panel de sessions vierges n'établit pas l'absence de support historique.

## Contrastes et réutilisation

- [Contrat identité + quatre témoins](https://github.com/XavBertrand/pseudocraft/blob/65d4e0dd86ad78e9524b46106c6f10fbe4160af8/docs/research/pr57-identity-stage-contract.md), [run ciblé](https://github.com/XavBertrand/pseudocraft/actions/runs/50480700417). Le contraste civilité externe/incluse conserve la civilité et peut différer sur l'attribution du même nom. Ce n'est pas une permission de réutiliser une frontière plus large.
- [Inventaire localisation, adresse et identifiants](https://github.com/XavBertrand/pseudocraft/blob/931d6fc6def831cdcba53e3a15d3359938160bf2/docs/research/pr57-location-identifier-contract.md). Les provenances, vérifications et catégories de protection ne sont pas interchangeables, même si deux surfaces sont identiques.
- Les témoins ordonnés et Unicode se rejouent en amont et en aval séparément : contrat de projection native versus validation du flux final. Pour un futur comparatif N0/C11, garder les mêmes invariants en aval sur les mêmes octets source, le même décideur humain et les mêmes refus. Ne jamais présenter la projection d'une observation synthétique comme une différence de capteur mesurée.
