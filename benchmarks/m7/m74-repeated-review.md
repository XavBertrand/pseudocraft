# M7.4 — qualification finale de `RepeatedUncertain`

**Verdict : ne pas intégrer la suppression proposée.** La production conserve
son comportement. Le seul sélecteur expérimental est compilé avec `cfg(test)`,
désactivé par défaut. Il n'est ni une option du produit, ni un candidat de
production. Cette branche d'audit est issue de `develop` à `ccb4e42`.

## Cause et contraste testé

Dans `propagate`, `person_name(surface).is_some()` valide la forme de
plusieurs mots, pas le caractère nominatif local. L'autre voie structurelle
est « majuscule initiale et fin bornée ». `repeated_person_context` contrôle les
frontières et les incompatibilités, pas la nomination. Sans propriétaire
applicable, cette combinaison peut ouvrir une revue de répétition faible.

Le test ne retire que les propositions faibles qui n'empruntent que la voie du
parseur, sans autre propriétaire, contradiction ni preuve historique. Il
réutilise les civilités, champs, salutations et titres déjà reconnus. La voie
majuscule/fin bornée, les répétitions exactes et les conflits restent intacts.
Aucun seuil, libellé, garde ni mécanisme de récupération n'est modifié.

## Deux contre-exemples jusqu'au TXT

| Témoin synthétique | Historique, décision du test | Expérience, sans décision |
| --- | --- | --- |
| Réemploi générique « au juge », après une proposition modèle sur « Au juge » | 1 revue ; `Keep` conserve le réemploi | 0 revue ; le garde masque à tort le réemploi |
| Nom « Li Brune », répété « li<TAB>brune » après une séparation interne OCR | 1 revue ; `Mask` protège le nom | 0 revue ; le TXT laisse le nom en clair |

Les choix de la colonne historique sont des actions explicites des tests,
pas des validations de cas réels. Les deux bras exécutent la détection,
la récupération, la préparation de revue, le garde, la réécriture, la
relecture du TXT écrit sur disque et la restauration. Les 4 restaurations
sont exactes. Dans le premier témoin, l'adresse e-mail est protégée dans les
deux bras. Le résultat ne préjuge pas de la fréquence de ces cas.

Le garde ne connaît un `Keep` que si la revue existe encore. Il peut remasquer
un homographe sur une clé entière, même en minuscules. À l'inverse,
la propagation peut rapprocher une tabulation d'une espace et le garde
conserve cette différence. La récupération ne fournit pas d'obligation de
remplacement dans ces deux témoins. Protéger seulement les cas que le garde
peut remasquer éviterait le premier défaut, mais pas le second. Une absence
de preuve contextuelle n'est pas une preuve de non-sensibilité.

## Reproduction publique

```sh
cargo test --locked -p anonym-core --lib weak_multiword
M74_MODELS=/chemin/modeles M74_ORT=/chemin/libonnxruntime.so \
  cargo test --locked -p anonym-core --features native,identity-diagnostics \
  --lib public_onnx_checks -- --ignored --nocapture
```

Le panel ONNX est constitué des huit textes synthétiques publics
d'`identity-diagnostic/oracle_cases.json`. Les marqueurs d'annotation sont
retirés avant l'inférence. Les décisions requises bloquent l'export ; le test
n'approuve aucune ambiguïté. Ce panel complète les deux témoins, dont l'entrée
modèle est contrôlée pour isoler le mécanisme aval.

Résultat Linux, modèle du pack épinglé `aaa003a…`, ONNX Runtime 1.24.3 :
7/8 cas s'exportent dans les deux bras, avec des TXT identiques octet pour
octet et 14/14 restaurations exactes. Le cas de patronyme partagé reste
bloqué sur 2 décisions dans les deux bras. Aucun gain de revue observé
dans ce panel ; les deux contre-exemples ciblés suffisent à réfuter la
sûreté de la suppression. Les tests de civilités, noms composés et
homonymes restent utiles, mais ne permettent pas d'extrapoler la sécurité
à un dossier réel.

Aucune donnée privée, qualification Q3, qualification Windows, ni validation
du candidat sur le cas réel n'est déduite de ce rapport. Ne pas mettre
l'expérience en production ni contourner les choix existants.
