# Corpus TXT de régression

Ces trois documents sont inventés ; aucun ne provient d’un dossier utilisateur.
Les identifiants bancaires et sociaux ont des clés volontairement invalides.
Les tabulations représentent de vraies séparations de cellules.

- **identifiants.txt** : NIR sur deux lignes, IBAN répété en texte et en tableau, montant, référence non sensible et limite de cellule.
- **identites.txt** : personne et société répétées, deux personnes du même nom de famille, choix humain explicite pour une mention ambiguë.
- **contexte.txt** : intitulés et termes génériques malgré des suggestions erronées du modèle, identifiant de connexion et données à masquer juste à côté.

Lancer : « cargo test --locked -p anonym-core --test txt_regression_corpus ».

Le test utilise la détection, la revue, la réécriture et la restauration réelles. Les sorties de GLiNER sont absentes ou simulées selon le cas, afin d’isoler les règles et la cohérence du moteur. L’oracle couvre les passages exacts à modifier et vérifie que le reste ne change pas ; il ne fige pas les pseudonymes produits.

Ce corpus ne mesure pas le rappel du modèle GLiNER réel sur des documents inconnus, ni les erreurs d’extraction PDF. Les fichiers peuvent aussi être ouverts manuellement dans le portable Windows pour vérifier ce parcours.

Pour un contrôle manuel dans le portable Windows, importer les mêmes trois TXT
avec GLiNER actif, traiter les décisions en revue puis comparer au texte source :
compter séparément les valeurs sensibles restées en clair, les passages
ordinaires modifiés et les alias incohérents. La suite automatique vérifie le
moteur après réception des suggestions, pas la qualité du modèle sur un document
inédit.
