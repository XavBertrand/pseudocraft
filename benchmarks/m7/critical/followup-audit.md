# M7.1 — causes et corrections après la première qualification

## Sorties rendues exportables

Sur les rapports des 3 143 mêmes textes, les 56 changements de statut
sont des passages de **une** revue obligatoire à **zéro** : 46 OpenPII et
10 Gretel. Rejouer l’inférence réelle et comparer les intervalles (sans
journaliser les surfaces) montre que les revues supprimées sont :

| Revue proposée par le modèle, M7.0 | Règle du premier candidat M7.1 | Revues |
|---|---|---:|
| Carte de paiement | Carte de paiement, intervalle couvert | 45 |
| Passeport | Passeport, intervalle couvert | 8 |
| Immatriculation | Permis, intervalle couvert | 2 |
| Passeport | Passeport, intervalle partiel : le suffixe de la proposition modèle est un saut de ligne et une lettre | 1 |

La réservation d’un intervalle typé écarte les candidats modèle en
chevauchement avant validation. Ces détections ont résolu la revue
initiale, mais elles ne prouvent rien sur **les autres mentions** du
document. Sur les nouveaux exports, 15 permis OpenPII restent exposés
(14 ignorés, 1 partiel), ainsi qu’un identifiant de salarié Gretel et un
cas Gretel adresse/personne. Dans ce dernier, le nom sans civilité est
bien remplacé ; le gold de personne imbriqué ne laisse que la civilité,
mais l’adresse annotée reste réellement visible. La métrique de cette
combinaison n’est pas changée. Ni blocage global, ni masquage de tout
identifiant de même forme.

Le banc TXT appelle `detect` puis `rewrite`. Cette observation n’est
pas assimilée à un contournement du garde dans l’application Windows :
le parcours hôte est qualifié séparément jusqu’au TXT durable.

## Limites par famille

- **NIR (38 encore visibles).** La source épinglée et le format mod 97
  confirment 38 clés valides, de deux groupements. Le domaine précède le
  marqueur de numéro, alors que la règle le cherchait généralement dans
  l’ordre inverse. La règle accepte les deux ordres, avec des
  connecteurs fermés et une valeur bornée ; elle ne recherche pas de
  chiffres autour d’une mention médicale non typée.
- **Permis (314 historiques OpenPII).** 294 ignorés, 20 partiellement
  couverts, aucun échec de substitution connu. Le type externe se
  projette correctement vers `DrivingLicence`, mais les valeurs
  synthétiques compactées excèdent toutes les 16 caractères utiles de
  l’ancien profil. Le lexique de conduite est absent à proximité de
  nombreux cas. La règle distingue désormais un identifiant mixte plus
  long dans un champ explicitement typé, compact ou segmenté. Les
  séparateurs visuels et la fin complète du champ sont validés ; pas de
  masquage non typé des références mixtes arbitraires. Leur format
  synthétique n’est pas une norme de permis français.
- **Cartes (173 historiques OpenPII).** Toutes étaient ignorées ; le
  remplacement n’est pas en cause. Sur la source épinglée, 145 sont
  sans contexte de paiement proche, 20 passent Luhn et 2 sont hors
  longueur. La grammaire accepte davantage de groupements cohérents
  et de libellés de paiement, mais sans accepter comme PAN invalide un
  code non typé. Un numéro commercial ambigu ou un suffixe à un
  numéro complet ne doit pas être avalé.
- **Autres fuites critiques.** Identifiant de personnel dans un champ
  explicite et adresse dans le contexte fermé de domiciliation. Les
  nouveaux contrôles laissent visibles les montants, factures et
  références non typées. Le garde d’export, la restauration et le
  modèle GLiNER ne sont pas modifiés.

## Qualification

Le nouveau [lot indépendant](blind-v2/) a été figé dans le commit
[`7ad78fd`](https://github.com/XavBertrand/pseudocraft/commit/7ad78fd261e2f2600b70194f0b1fcc2c7247a052)
avant ces corrections. Mesurer séparément la conservation des 77
fragments métier ; ni ce lot ni les 49 cas du premier lot indépendant
ne servent au réglage individuel des règles. La [politique CI distincte](privacy-gate.md)
est comparée au même corpus public et au même modèle de référence ; ne
pas conclure tant que les artefacts correspondants et Windows ne sont
pas disponibles.

### Mesures intermédiaires non décisives

Comparaison avant/après sur des sous-cohortes, avec le modèle ONNX
épinglé. Les 56 nouvelles sorties sensibles de la première itération
restent toutes exportables et restaurables ; celles avec fuite critique
passent de **17 à 3** (deux permis et une combinaison adresse/personne).
Les 300 textes FR-PII-Bench donnent **0 NIR résiduel sur 94 annotés et
exportés**, contre 38 après la première itération, avec 290 exports et
10 revues inchangés. Il ne faut pas extrapoler aux autres corpus.

Le lot indépendant v2, jamais utilisé pour régler les règles, donne
64 exports et 4 revues dans les deux versions. Les exports sans résidu
annoté passent de 27 à 29. Tous les exports sont restaurés à l’identique.
Sur les 77 fragments métier annotés, 73 sont effectivement vérifiables
dans les sorties produites : 69 restent visibles et 4 pertes sont
historiques et inchangées. Aucun nouveau masquage d’un fragment métier
annoté n’a été observé pour ce lot.

Ne pas comparer les latences de ces relectures rapides ; le référent et le
candidat de la campagne complète sont mesurés dans le même job CI.
