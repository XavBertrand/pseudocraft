# N7–N8 technique : frontière d'intégration

Le choix **M8** reste la valeur par défaut. Les dossiers, les mappings,
la restauration, la revue existante et le garde final sont communs. La
sélection de NeMo ne change ni les seuils ni les modèles de M8. Elle ne
réexécute pas son détecteur, sa propagation, ni son assistance Qwen.

Le parcours NeMo est le suivant :

1. Import TXT, projection PDF déjà acceptée ou transcription OCR approuvée.
2. GLiNER2 FP32, regex et validation/augmentation de NeMo, puis
   réconciliation native. Résultat brut : `final_entities`, sans substitution.
3. Vérification du texte et conversion des positions Unicode en octets UTF-8.
4. Mapping selon le profil et arbitrage avec les règles indépendantes de
   PseudoCraft. Le rapport en mémoire conserve les labels et plages natifs et
   distingue les décisions du produit. Le résumé de revue signale ce que le
   profil préserve et ce que les règles protègent déjà.
5. Les nouvelles mentions Personne et Organisation non couvertes par une règle
   passent en revue : masque neutre, identité distincte ou décision explicite
   selon les options existantes. Ni proximité prénom/patronyme ni graphie
   identique n'établissent un propriétaire. Les décisions issues des anciens
   exports restent rattachées à leurs révisions et sont reprises par le
   mécanisme existant.
6. Préparation et approbation du plan, garde, vérification de la restauration
   et publication durable existants. Aucun masque généré après le garde par
   l'adaptateur.

## Taxonomie

| Sortie native | Catégorie PseudoCraft |
|---|---|
| `first_name`, `last_name`, `person_name` | Personne, bornes distinctes |
| `company_name`, `organization_name`, `university`, `prison_detention_facility` | Organisation |
| `city`, région, pays, lieu | Lieu |
| `street_address`, `address` | Adresse |
| E-mail, téléphone, IBAN, carte, matricule, plaque | Catégorie spécialisée existante |
| Autres labels | Donnée protégée, masque réversible sans type d'identité inventé |

Le **profil de référence** garde les étiquettes NeMo natives et propose de
protéger toutes les entités finales à la frontière produit. Ce n'est pas le
mode Replace de NeMo : les règles indépendantes, le garde, la revue et les
pseudonymes sont ceux de PseudoCraft. Le **profil juridique français** conserve
en plus les détections NeMo de date générique (`date`, `date_time`, `time`),
montant et juridiction ; il ne retire aucune règle indépendante. Une date
explicitement classée `date_of_birth` demeure protégée. Cette politique n'est
pas encore qualifiée sur un corpus métier indépendant.

## Limites de sûreté et de qualification

- Les emplois sensibles ne sont pas prouvés par les seuls labels. Une
  juxtaposition de composants n'est pas reconstruite comme un nom complet.
- Un chevauchement partiel avec une règle indépendante que le produit ne sait
  pas résoudre sans perdre de couverture bloque l'analyse, plutôt que
  d'écarter une protection. Une couverture intégrale par une règle est
  distinguée dans la trace de mapping.
- Annulation, changement de révision, défaillance d'inférence et requête hors
  contexte ne créent aucun jeton de revue NeMo. Il n'y a pas de repli silencieux
  vers M8. Une suggestion rejetée parce que non ancrée après les deux tentatives
  prévues par NeMo n'est pas un masque et n'est pas un gain de rappel.
- Le candidat ne change ni le corpus ni le seuil 0,30. Aucune augmentation
  correctement ancrée n'a été démontrée avec Qwen 1.5B lors de N1/N6. Le
  véritable modèle est ici un témoin technique et non une preuve qualité.
- L'assistance locale est embarquée, pas de serveur ni de client d'inférence
  externe. Le profil de runtime associe le modèle épinglé à son template,
  sa fenêtre, son budget de sortie et son échantillonnage. La limite stricte
  de contexte peut refuser un document long. Le CPU ne dépend pas de CUDA.

Voir [modèles et licences](README.models.md) et
[compilation et qualification Windows](README.windows.md).
