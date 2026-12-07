# M7.1 — nouvelle qualification indépendante

Lot synthétique créé et figé avant la prochaine modification du moteur M7.1,
sans utiliser les cas individuels des campagnes précédentes. Il n'est ni un
ensemble de développement ni une source de règles. Exécuter le même fichier
sur la révision précédant la correction et sur le candidat ; comparer d'abord
les agrégats, sans ajuster les règles à partir des cas de ce lot.

- **68 textes** au total : 47 cas à mention unique, 5 cas multiclasse, 1 cas de
  répétition et 15 témoins métier négatifs. Les 68 textes sont distincts et
  ne réutilisent aucun texte du lot précédent (contrôle par empreintes).
- **59 mentions à protéger** : 13 NIR, 14 permis, 10 cartes d'identité,
  10 passeports et 12 cartes de paiement. **77 fragments métier à conserver** :
  références, quantités, dates, catégories, libellés, montants et taux.
- Supports variés : prose, tableaux séparés par des tabulations, champs sur
  plusieurs lignes, guillemets, tirets, espaces insécables et variantes
  alphanumériques. Les codes métier de forme proche sont explicitement
  protégés. Une répétition constitue deux mentions distinctes.
- Aucune pièce ni valeur personnelle réelle : les NIR suivent la
  [structure publiée par l'Insee](https://xml.insee.fr/schema/nir.html),
  avec numéro d'ordre fictif `000` et clés correctes, invalides ou absentes.
  Les permis, cartes d'identité et passeports utilisent des chaînes
  inventées ; les longueurs et les graphies sont des familles d'essai,
  pas une liste des formats administrativement valides. Le rapprochement
  du NEPH avec le permis est documenté par
  [Service Public](https://www.service-public.gouv.fr/particuliers/vosdroits/R70625).
  Les cartes de paiement sont des PAN réservés au
  [bac à sable Stripe](https://docs.stripe.com/testing) ou une variante à
  clé de contrôle rendue volontairement invalide, jamais des données actives.

`holdout.json` suit le format M7 v1. Les intervalles sont demi-ouverts et
comptés en **octets UTF-8**, vérifiés sans chevauchement ni découpe de
caractère. Les mentions CNI utilisent la catégorie `identity_card`, prise
en charge depuis M7.1. La référence doit donc inclure ce type ; ne pas
comparer le lot à une exécution qui substituerait l'ancien `case_id`.

```sh
python3 benchmarks/m7/critical/blind-v2/generate.py --check
(cd benchmarks/m7/critical/blind-v2 && sha256sum --strict -c holdout.sha256)
m7_qualification -- run full benchmarks/m7/critical/blind-v2/holdout.json MODEL ORT OUT.json OUT.md
```

Noter couverture des exports et restaurations en plus des résidus et pertes
métier. Un document non exporté ne prouve ni le masquage ni la conservation
des informations annotées. La préservation directe ne porte que sur les
77 intervalles annotés ; le lot ne représente pas la fréquence du risque
en production. Les cas sources restent à l'identique, quel que soit le
résultat.
