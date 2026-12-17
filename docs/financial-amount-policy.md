# Politique de protection des montants financiers (S2)

Cette version conserve les montants financiers isolés en clair par défaut
(salaire, indemnité, prix, montant procédural). Un montant ne supprime
aucune autre protection existante. Les dates, coordonnées, IBAN, identifiants
et données sensibles restent soumis à leurs contrats actuels. Un nombre nu,
un code ou un identifiant ne sont pas un montant par simple ressemblance.

## Mise en œuvre

Le profil produit `ExperimentalS2` et le profil `LegalFr` excluent déjà
le libellé neuronal `monetary_amount` dans
`anonym-core/src/txt/nemo_adapter.rs::product_category`.
Le profil de référence `Reference` reste intact. Le moteur historique S0
ne demande pas de catégorie monétaire ; les formats à devise ont déjà une
protection lexicale de préservation dans `txt/protected.rs`. Ne pas élargir
l'exclusion à `SensitiveData`, aux dates privées ou aux catégories
financières qui représentent des identifiants.

Une observation au libellé monétaire n'autorise pas de retrait d'une
protection indépendante. Lorsqu'une plage mixte comprend une autre protection,
conserver celle-ci et les obligations de revue/export ; ne laisser en clair que
la portion monétaire si elle est séparable avec des limites sûres. Sinon,
conserver la protection ou le blocage existant. Ne pas modifier le générateur
de pseudonymes, l'identité, les décisions explicites ni les références gelées.

## Contrôle de non-régression

Les tests de `txt/nemo_adapter.rs` injectent des observations fictives, sans
modèle. Ils vérifient les trois profils historiques, les formes monétaires
courantes, les faux libellés monétaires sur identifiants indépendants, la
géométrie et les états de protection, les obligations de revue, la sortie
réécrite et sa restauration byte-à-byte. Ils ne constituent pas une
qualification native Windows ou de la détection neuronale réelle.

Limite préexistante à traiter séparément : lorsqu'un IBAN numérique est suivi
d'un montant sans séparateur, la détection déterministe peut refuser la plage
comme prolongement numérique et aucun autre indice ne reconstitue l'IBAN.
Le témoin synthétique
`s2_monetary_policy_unseparated_iban_and_amount_must_not_export_clear_iban`
est marqué ignoré dans la suite nominale car il échoue sur cette base.
Le lancer explicitement avec `-- --ignored`. Une réussite nominale ne
qualifie pas cette anomalie ; ne pas retirer le témoin sans correction ou
arbitrage explicite. Les cas comprenant un identifiant suivi d'un suffixe de
devise ambigu ne doivent pas être convertis en un filtrage générique des
identifiants. Le correctif de cette frontière relève d'une qualification
de sûreté distincte, pas d'une modification du profil monétaire.
