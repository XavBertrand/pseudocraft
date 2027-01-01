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

## Frontière IBAN / montant adjacent

Le jalon de sûreté suivant la formalisation traite une omission historique :
une continuation numérique faisait rejeter le candidat IBAN, et une plage
monétaire lexicale pouvait également recouvrir ses derniers chiffres. Le
contrôle de publication reprenait ce même filtrage.

La séparation est désormais admise seulement pour un IBAN de longueur et
structure nationales inchangées, checksum mod 97 valide, bornes UTF-8 et
séparateur horizontal, suivi d'un montant lexical complet avec devise explicite.
La preuve ne retire que les octets IBAN de l'exclusion monétaire ; les autres
gardes restent inchangés. Les cas classiques séparés, y compris les IBAN
français formellement complets à clé invalide historiquement masqués, conservent
leurs règles d'origine. Une continuation numérique ambiguë dans un champ IBAN
ou après un préfixe checksum-valide délimité est bloquée, sans masquer un
préfixe arbitrairement tronqué. Le contrôle est rejoué lors de l'approbation et
avant la réécriture directe, y compris pour un ancien plan.

Le témoin précédemment ignoré est actif : il vérifie un IBAN masqué, montant et
séparateurs inchangés, restauration exacte. Des contrastes contrôlent les
espaces Unicode, devises, absence de séparateur, prolongements numériques,
checksum erroné, faux libellé monétaire, retrait d'une protection et montants
ordinaires. Toutes les fixtures sont fictives ; pas de nouvelle inférence.
Le traitement ne s'étend ni aux SIREN, ni aux NIR, ni à d'autres identifiants.

## Champ IBAN malformé entièrement délimité (régression M7)

Les quatre cas publics Gretel M7 sur #57 comportaient un champ IBAN isolé
de 28 ou 30 caractères compacts (France : 27), sans montant adjacent, dont
le préfixe de longueur nationale avait un checksum invalide. L'ancien garde
du correctif IBAN/montant bloquait avant même la revue. L'évaluateur M7
classifie ce type d'erreur de détection comme technique.

Une valeur surlongue dans un champ explicitement étiqueté, entièrement
délimité, à suffixe numérique sans devise et à préfixe national non validé
est désormais proposée **tout entière** en revue obligatoire neutre.
Cette exception ne modifie aucune validation nationale et ne transforme
jamais un préfixe tronqué en IBAN valide. Si une continuation, un champ
adjacent, une plage monétaire ou une observation concurrente rend les
bornes incertaines, le blocage dur demeure. Le contrôle final reconstruit
l'obligation même sur un ancien plan. Les montants réellement distincts
restent littéraux et les règles des autres catégories sont inchangées.

Les quatre lignes fictives d'origine et les contrastes sont dans
`tests/iban_malformed_field.rs`. Le moteur de test est injecté, sans nouvelle
inférence. La décision préalable, l'impossibilité de garder le champ en
clair, son remplacement intégral et la restauration exacte sont vérifiés.
Les conditions de la comparaison M7 ne sont pas modifiées.
