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

### Audit des résidus OpenPII encore visibles

Le rejeu apparié compare les mêmes occurrences annotées, dans 447
documents qui restent tous exportables et intégralement restaurables.
À l’étape `f0823fa`, 114 des 314 résidus historiques de permis sont
résolus. Il reste 200 résidus, dans 200 documents (192 encore visibles
littéralement et 8 résidus non littéraux selon la métrique). Aucun des
173 résidus historiques de cartes n’est résolu à cette étape.

**Cartes :** les 173 valeurs sont des suites compactes de chiffres.
Toutes sont entièrement visibles dans 165 documents. Le banc ne relève
ni remplacement de carte partiel ni erreur de substitution. Une trace
locale agrégée, enveloppant l’appel ONNX de production sans modifier le
modèle ni sa configuration, confirme **0 proposition `credit_card`
en chevauchement au seuil de production** pour ces 173 occurrences
(2 propositions concurrentes `iban`, non retenues). Aucun candidat
carte n’atteint non plus l’arbitrage final ou la revue. L’échec est donc
en amont du remplacement : absence de proposition du modèle et de
preuve déterministe de champ, pas rejet systématique après Luhn.
Quatre libellés de paiement forts se trouvent à
moins de 80 caractères, mais sans lien de champ immédiat ; aucune valeur
identique ne réapparaît sous un autre libellé dans le même texte.

| Diagnostic textuel, classes exclusives dans cet ordre | Occurrences | Luhn valide |
|---|---:|---:|
| Symbole monétaire ou de pourcentage adjacent | 21 | 5 |
| Longueur hors profil de 13 à 19 chiffres | 2 | 0 |
| Indice de paiement large dans les ±80 caractères, sans les obstacles ci-dessus | 30 | 3 |
| Aucun indice de paiement même large dans les ±80 caractères, sans les obstacles ci-dessus | 120 | 12 |
| **Total** | **173** | **20** |

143/173 (82,7 %) présentent ainsi un signal contradictoire, un format
hors profil ou aucune corroboration locale, selon ce protocole. Les 30
autres ne sont pas prouvées pour autant : proximité ne signifie pas
association à un champ. Cinq valeurs suivies d’un symbole métier passent
Luhn. Ni ce contrôle seul ni le préfixe numérique ne justifie de
masquer sans contexte. Conserver les annotations et la mesure. Examiner
à terme les libellés fermés et les colonnes de paiement validées, plutôt
que d’élargir aux suites de chiffres quelconques. Pour 43 des 165
documents affectés, la carte est la seule **catégorie** encore visible :
c’est la borne haute du gain d’une correction limitée aux cartes sur
cette sous-cohorte, pas une prévision sur toute la campagne.

**Permis :** en classant par l’indice le plus fort, 61/200 présentent
un libellé explicite tout près de la valeur, 36 un indice de conduite
plus faible, 31 seulement un libellé générique de référence ou de code,
et 72 aucun indice selon le lexique testé. En particulier, 103/200
(51,5 %) n’ont qu’un libellé générique ou aucun indice. Cela ne démontre
pas une impossibilité absolue ; la seule forme alphanumérique longue
n’est pas discriminante vis-à-vis des références métier. Onze champs
directement accolés à un libellé explicite contiennent des lettres
latines accentuées, huit avec un marqueur de numéro. Il s’agit d’une
limite de l’alphabet du détecteur, pas du remplacement. Ne pas franchir
un texte intermédiaire arbitraire pour relier un libellé à une valeur.

**Dernière nouvelle fuite critique dans le rejeu des 56 anciens cas de
revue :** un permis OpenPII est annoté mais présenté à l’utilisateur
comme un simple numéro d’identification, sans marqueur de conduite
discriminant. Le résidu reste compté et le contrôle de confidentialité
reste bloquant. Il n’y a ni exception par document ni changement
d’annotation ; aucune règle ne masque toutes les références similaires.

**Correction limitée et mesure.** Les champs de permis explicitement
numérotés ou délimités reconnaissent désormais les lettres latines
accentuées et les caractères combinés dans une valeur continue. La
normalisation ne sert qu’à valider la forme ; l’intervalle UTF-8
original est conservé. Pas de rapprochement à travers des mots
arbitraires, de fusion de groupes ambigus ni d’élargissement du seul
libellé « numéro d’identification ». Les tests négatifs couvrent un
dossier, une facture, un suffixe ambigu et un permis de construire.

Sur les 447 documents appariés avec le vrai moteur ONNX, sept permis
supplémentaires sont entièrement protégés. Depuis M7.0, **121/314**
occurrences historiques sont protégées et 193 restent résiduelles.
Le nombre de documents sans résidu passe de 40 à 45 depuis l’itération
précédente. Les 447 dossiers restent exportables, restaurés à
l’identique et leurs dictionnaires intègres. Aucun nouveau résidu n’est
mesuré dans ce sous-ensemble. Les 173 cartes historiques demeurent
inchangées. Ce sous-ensemble ne porte pas d’annotations métier ;
la mesure de conservation vient du lot indépendant : 64 exports,
4 revues, 29 exports sans résidu, 64 restaurations et dictionnaires
valides ; 69 fragments métier conservés sur 73 évaluables, les 4 pertes
préexistantes inchangées. Le schéma, les gardes et GLiNER ne changent pas.
