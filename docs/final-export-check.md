# Vérification du texte avant export

Le bouton « Aperçu avant export » exécute la vérification locale. L'utilisateur
peut revoir ses décisions ou passer directement à l'aperçu. Une identité
incertaine sans décision reçoit un repère neutre réversible plutôt qu'un alias
rattaché à une autre personne. Pour un identifiant à masquer, le moteur
réutilise le générateur du type concerné. S'il ne peut pas couvrir un identifiant
critique repéré, il refuse l'aperçu et n'écrit aucun fichier.

Le contrôle compare les mots et noms connus aux plages du texte source qui
seraient **recopiées**. Un prénom qui apparaît seulement dans un alias généré
ne déclenche pas d'alerte. La comparaison ignore la casse et les accents, mais
ne rapproche pas les variantes approximatives ni les homonymes. Un composant
isolé est une indication plus faible : les occurrences en minuscules dans la
prose ne sont pas automatiquement masquées. Les mots entièrement recopiés
restent examinés même lorsque le nom complet chevauche une substitution.
Les protections de mise en page et les décisions manuelles explicites sur les
noms restent applicables.

Les repères ne créent pas un propriétaire d'identité dans le dictionnaire. Ils
restaurent le passage exact par la révision productrice, après réouverture.
Seules les révisions contenant des repères neutres utilisent le format de
dictionnaire v6 ; les formats existants restent lisibles. Un ancien exécutable
ne sait pas ouvrir une révision v6. Exporter une seconde fois réexécute les
vérifications et compare le texte aux octets approuvés dans l'aperçu.

Le contrôle ne garantit pas la détection des noms totalement inconnus et ne
peut pas vérifier le contenu non lu par l'OCR. Les marqueurs d'omission restent
distincts. Le contenu des documents, décisions et dictionnaires reste local.

## Noms mal transcrits par l’OCR

Une passe complémentaire compare les mentions encore libres aux noms déjà
détectés. Elle tolère les séparateurs d’un nom composé et une coupure de
ligne simple. Pour une confusion de glyphes prédéfinie (par exemple O/0 ou
rn/m), l’autre partie du nom doit correspondre exactement. Les noms isolés
et quelques champs de personne explicites sont aussi candidats à une seconde
lecture de GLiNER. Les indices d’un même modèle ne constituent pas une preuve
d’identité indépendante.

Cette seconde lecture se limite à huit extraits de 256 octets au maximum
par document et accepte uniquement une prédiction qui couvre le passage
visé. Elle ne modifie ni les substitutions existantes ni les cellules voisines.
Les nouvelles mentions restent dans le parcours de revue facultative : le
choix automatique produit un repère neutre, même si un alias est proposé.
La reconnaissance des noms jamais détectés et sans indice local demeure
incomplète.
