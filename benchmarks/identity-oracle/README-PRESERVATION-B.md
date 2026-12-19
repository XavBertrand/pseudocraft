# Proposition de préservation B (non activée)

Ce prototype indépendant travaille sur le plan B1 de la PR57, et uniquement hors produit.
Il propose une confirmation documentaire pour une occurrence `SensitiveData` en revue
dont la plage est exactement l'unique plage native `sensitive_account_id` de repli.
La déclaration autonome de pièce et un autre emploi du même code sous le terme
« repère » sont tous deux requis sur des lignes distinctes. Une occurrence du même
code sous un rôle non démontré, une autre obligation en chevauchement, une protection
indépendante ou un conflit du garde entraîne l'abstention. La forme du code est
seulement une condition d'entrée. Il ne propose rien sur les `state` et `postcode`,
qui sont analysés sans modification. Ce témoin de règles sur les formats documentaires
n'autorise pas de décider automatiquement, en particulier face à un document malformé.

API recherche : `crates/anonym-core/tests/support/preservation_b.rs::propose`
(`text`, `&DetectionReport`, `&ReviewPlan`), sur texte identique à celui qui a servi au
plan. Les indices ne sont valides que dans ce plan. Les propositions n'ont aucune
autorité, ne suppriment aucune ligne de revue et ne changent aucun statut de protection.

Le banc GitHub `.github/workflows/s2-preservation-b.yml` reconstruit uniquement le corpus
public ACC V2 ; annotations absentes au stade Rust. Il compile le test ciblé et exécute
les témoins injectés, puis rejoue la capture publique six dossiers sur le SHA B1.
Le scoreur aval joint les géométries natives projetées et finales, les lignes B1 exactes
et les références. Les seules sorties transférables sont les agrégats. Aucun nouveau
modèle, aucune inférence, aucune donnée privée, aucun accès VAL/TEST.

Deux voies d'export synthétique sont testées : confirmation explicite « conserver »
remise au garde B1 sans exception (un refus préserve la sécurité et signifie que ce
flux n'est **pas exportable**), puis substitution B1, vérification d'un IBAN protégé,
du montant en clair et des octets restaurés à l'identique. Aucun résultat de capture
n'est interprété comme une autorisation d'export ou un gain de gestes mesuré.
