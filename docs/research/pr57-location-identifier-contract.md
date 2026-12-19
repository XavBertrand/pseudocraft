# Contrat S2 non nominatif : adresses, localisations, identifiants

Périmètre : B1 `0ffd0511464133e0e5d624ef0c43ecaac0d62c23`, modèle non chargé.
La table CSV décrit les 54 requêtes réellement utilisées par
`nemo_runtime.rs::analyze_s2_cpu` et `nemo_s2_labels.json`, pas le catalogue
générique plus large de l'adaptateur NeMo. Elle indique la catégorie à bornes
valides, avant rapprochement avec les détections indépendantes. Les dispositions
réelles sont conditionnelles, pas une constante par label.

## Chaîne et autorités

1. **N0 / projection.** `txt/experimental_s2.rs::admission_threshold` conserve
   les seuils historiques ; `route` normalise les alias documentés ;
   `reconcile` déduplique à la clé (plage UTF-8, label projeté). Une détection
   d'adresse intégrale et une composante locale n'ont pas la même géométrie.
2. **Arbitrage NeMo.** `tools/nemo-compatible/rust/src/n6.rs::representative_source`
   distingue l'origine indépendante qualifiée du simple fallback ; le fallback
   ne relève pas d'une provenance indépendante. Le produit attend une liste
   finale ordonnée et non superposée. Une permutation ou duplication *injectée
   après* cet arbitrage est invalide (échec fermé) et ne doit pas servir de test
   de permutation *avant* projection.
3. **Rust.** `txt/nemo_adapter.rs::product_category` distingue type métier et
   étiquette littérale. `integrate` arbitre les conflits avec les règles
   indépendantes, absorbe une plage entièrement couverte si la couverture a
   l'autorité requise, ou propose des fragments neutres strictement séparables.
   Si le générateur typé ne convient pas, la plage exacte devient revue neutre
   obligatoire si elle est sûre ; sinon le plan est bloqué. Sans LLM, un
   fallback conservé devient une revue, et non un masque automatique. Une
   origine univoque non-fallback peut être acceptée sans revue dans les
   catégories non nominatives, sous réserve de géométrie et de générateur.
4. **Rapprochement.** `txt/review.rs::{identity_category,mapping_category}` :
   les suggestions d'identités et les décisions Link/Separate concernent
   personnes et organisations. Location admet le mapping explicite, pas la
   suggestion d'une identité personnelle à partir d'une carte géographique.
   Address et les identifiants ont un générateur de format, pas cette
   autorité de rapprochement. Le dictionnaire et les réouvertures utilisent la
   catégorie, l'original et les bornes, pas la seule chaîne du label
   (`txt/pseudonyms/snapshot.rs`, `txt/review_snapshot.rs`).
5. **Export.** `txt/export_guard.rs::Category::requires_masking` et
   `resolve_export_review` recontrôlent la couverture des plages sensibles
   connues et des identifiants vérifiés/suspects relevés indépendamment.
   L'export est lié à une décision et à la source ; une annotation externe
   n'est pas une autorité de mise en clair.

## Frontières importantes

| Famille | Traitement exact | Ce qu'on peut conclure |
|---|---|---|
| `address/street_address` | Deux labels projetés ; même Address, même générateur, même règle de revue pour la même plage et origine. | Pas de filtre littéral aval analogue à company_name vs organization_name. Une adresse complète et un fragment restent distincts. Aucune adresse finale dans ACC, aucune économie démontrée. |
| `state_or_region/state` ; `city/country` | Location, hors liste des catégories obligatoirement masquées par le seul type ; fallback : revue, Keep explicitement possible sans garde indépendante. | Pas une exemption globale. Une localisation publique et une adresse personnelle ne sont pas équivalentes. Surveiller la confusion de bornes/étiquettes ; aucune modification de politique proposée. |
| `postal_code→postcode` | SensitiveData générique, dans la liste obligatoire ; pas le même contrat que Location. | Différence de politique à documenter : code postal public vs information géographique personnelle ne se résout pas au type seul. Les 11 cas ACC annotés exclusivement à préserver ne justifient pas un relâchement. |
| `payment_card→credit_debit_card` vs `card_number` | CreditCard typée vs SensitiveData, tous deux obligatoires. | Format et réconciliation peuvent diverger sur les mêmes octets. Pas une perte d'obligation ; auditer les alias typés explicitement justifiés. 2 card_number finaux et aucun credit_debit_card final sur ACC ; 0 décision évitable démontrée. |
| `iban`, email, téléphone, matricule, passeport, plaque | Catégorie typée obligatoire. | Les indices déterministes et le contrat de bornes l'emportent sur une prédiction seule. L'absence de label neuronal n'autorise pas une mise en clair. |
| Identifiants fiscaux, administratifs, financiers ou médicaux génériques (`government_id`, `tax_number`, `bank_account`, `account_number`, `sensitive_account_id`, etc.) | SensitiveData tant que les règles indépendantes ne déterminent pas un type vérifié ; restent obligatoires. | Détection vérifiée et hypothèse fallback ne sont pas deux représentations équivalentes. Ne pas unifier des familles simplement parce que la catégorie de garde est la même. |
| IBAN complet / adjacent / malformé | Recalcul indépendant `rules::iban_amount_boundaries`; tout IBAN malformé borné exige un masque SensitiveData exact, ambiguïté non résolue → blocage ; l'argent seul n'est pas l'IBAN. | Pas de mise en clair ni de fusion sur la seule confiance d'une étiquette. Les garde-fous PR57 ne changent pas ici. |
| URL et pseudonyme de compte `username→user_name` | Url/Username, ne sont pas obligatoires par la seule catégorie. `account_id`, secrets et jetons restent SensitiveData obligatoire. | Une URL publique, un jeton et un nom d'utilisateur ne sont pas interchangeables, même s'ils peuvent coïncider lexicalement ; le cas mixte doit être examiné, pas automatiquement préservé. |

Les compteurs de captures ne sont pas des nombres de mentions véritables et
ne créditent aucune action économisée. Une catégorie optionnelle n'est pas
synonyme de contenu à préserver. Toutes les lignes de preuve récupérées sans
annotation doivent garder la possibilité de cas mixtes et inconnus.

## Rejeu et témoins autonomes

`cargo test --locked -p anonym-core --test s2_location_identifier_contract`
teste les entrées de plan réellement injectées, le rendu et la restauration.
Les alias documentés de projection restent indiqués séparément des entrées
de frontière Rust (les tests injectent les sorties finales, pas N0). Les
différences d'autorité, le caractère obligatoire vérifié et les rejets
d'ordre/de doublon sont des contrôles négatifs du contrat, pas des propositions
de correction de production.

Le workflow ciblé prépare uniquement les six textes ACC publics et la capture
SHA-256 scellée, puis publie des fréquences agrégées par étape, document,
catégorie, source et décision. Aucune annotation ne quitte la préparation et
aucune n'est lue par Rust. Ni DEV privé, ni VAL, ni TEST, ni nouvelle inférence.
