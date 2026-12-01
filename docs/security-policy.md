# Politique de confidentialité documentaire proposée

La [sécurité existante](security.md) reste le socle pour IPC, fichiers, presse-papiers et diagnostics. Cette politique s’applique à tout nouvel adaptateur, y compris au profil d’extraction TXT. L’inférence obligatoire, la revue prévue au profil et la validation sont des conditions de publication.

## Classification des surfaces

| Classe | Condition |
| --- | --- |
| Traité et vérifié | Les spans approuvés sont reliés aux ancres, les substitutions émises sont attestées et le vérificateur indépendant inspecte le résultat. |
| Conservé après validation | Un handler reconnaît le type, contrôle le contenu et démontre que sa conservation est autorisée dans le profil. Pour un média, couvrir aussi métadonnées, miniatures, masques, autres images ou pistes selon le cas. |
| Supprimé | Retrait des données et de toutes leurs références, puis contrôle de leur absence dans le fichier écrit. Signaler les pertes significatives avant approbation. |
| Non maîtrisé | Partie inconnue, incohérente, budget épuisé, modèle absent ou preuve insuffisante. Échec bloquant de l’export. |

Inventorier aussi les mécanismes de fidélité `KeptPart`, `PreservedPart`, passthrough XML et les objets non atteints par le modèle métier. Une sortie doit être entièrement classée. En export TXT d’un PDF, les surfaces omises peuvent être classées supprimées si leur absence dans le TXT est vérifiée et la perte annoncée. Une extraction textuelle obligatoire incomplète bloque le résultat pour le profil demandé.

## Vérification de sortie et ressources

Relire les octets après encodage par un parcours qui n’utilise ni les résultats du plan ni le handle modifié comme preuve. Croiser parseur structurel, inventaire de parties ou d’objets et réextraction. Scanner les originaux approuvés, les variantes pertinentes, encodages logiques et marqueurs injectés. Contrôler chaque substitution aux destinations prévues et la révision inverse. Inspecter les surfaces conservées, les métadonnées et les flux décodés. Examiner en plus la sortie rendue et son OCR selon le profil. Une occurrence connue conservée volontairement par la revue reste traçable et ne compte pas comme suppression. L’acceptation expérimentale utilise en plus des lecteurs indépendants. L’absence de marqueurs connus et le traitement réussi ne permettent pas d’affirmer une absence absolue de PII.

Pour PDF, réécrire en entier avec purge des objets orphelins. Un rectangle opaque, une couche texte invisible et une sauvegarde incrémentale ne constituent pas une suppression. Contrôler le graphe structurel, les anciennes xref, flux, métadonnées, pièces jointes, figures, actions, formulaires, commentaires et contenus facultatifs. Pour Office, contrôler ZIP, OPC, XML et médias, y compris parties orphelines. Neutraliser ou refuser les macros, scripts, connexions, objets actifs et effets externes sans les exécuter. Ne jamais résoudre une URL fournie par le document.

Avant parsing, appliquer des plafonds propres au profil sur les octets, entrées ZIP, inflation, profondeur et nombre de nœuds, pages, objets, images, pixels, flux, CPU et temps. Limiter les budgets cumulés et réserver la mémoire par travail admis. Toute limite atteinte est une erreur et non une troncature silencieuse. Les minima expérimentaux figurent dans la [stratégie de test](testing-strategy.md). Charger le strict nécessaire, désactiver la télémétrie, refuser les accès distants et isoler les tâches qui ne se laissent pas borner proprement. Les diagnostics publics sont des codes structurés et métriques grossières. Ils excluent noms, chemins, empreintes de dossiers, texte, stderr natif, dumps et traces OCR. Tenir compte du pagefile, des crash dumps et des limites d’effacement sous Windows.

## Dossiers et frontière transactionnelle

C01A–C01B stockent les noms, dates et dictionnaires sous enveloppes DPAPI utilisateur courant. Les identifiants opaques, liens de révision et versions de schéma servent à l’intégrité relationnelle et restent visibles. Le journal d’export, ses empreintes et les métadonnées documentaires relèvent de C01C. [Classification champ par champ et limites de suppression](milestones/C01-tasks.md#classification-et-protection)

C01 doit établir un identifiant opaque stable indépendant du chemin, des identifiants document/opération, l’historique, les empreintes des sources et artefacts, les versions du profil, moteur et modèle et des révisions de dictionnaire immuables. Enregistrer les affectations et alias autorisés pour assurer la cohérence interdocuments. Les originaux et leurs textes complets restent hors base. Chiffrer avant insertion les mappings, graines, empreintes et métadonnées sensibles (dont chemins et titres si nécessaires) sous DPAPI utilisateur courant, sans fallback clair. Lier l’enveloppe chiffrée à l’identifiant du dossier, à sa version et à la révision, puis vérifier ces champs après déchiffrement. Stocker sous LocalAppData avec ACL restreintes. Versionner le schéma SQLite et la sérialisation des blocs. Le même utilisateur Windows est la frontière de confiance. Une autre installation ou un autre compte peut être incapable de récupérer les données. Tester sauvegarde chiffrée, permissions, corruption et migrations avant qualification.

1. Lire la dernière révision, préparer en privé, vérifier l’artefact et l’inverse. Sérialiser la réservation et valider la révision attendue dans SQLite.
2. En transaction SQLite, enregistrer la révision protégée, les métadonnées minimales et l’intention de publication avec l’empreinte. Terminer durablement la transaction avant toute publication. Utiliser un staging app-local protégé ou une recette reproductible de reprise nécessitant une nouvelle lecture et validation. Un dictionnaire prêt peut exister sans fichier public.
3. Recontrôler l’identité des sources et la destination. Stager sur le volume cible, avec ACL et nom temporaire sûr, puis publier atomiquement sous la politique de confirmation et de non-écrasement des originaux. Vérifier l’identité et les octets publiés. Cette opération et SQLite ont des frontières distinctes.
4. Inscrire l’état publié après contrôle d’identité et d’empreinte. Au redémarrage, réconcilier une intention restée ouverte avec le fichier réel. Si preuve incomplète, laisser le statut en reprise, demander un nouveau choix de destination si nécessaire et ne jamais remplacer ou supprimer automatiquement un fichier utilisateur. Nettoyer uniquement les temporaires vérifiés sous contrôle applicatif. Tester crash avant/après chaque frontière et publication concurrente, y compris l’association à la bonne révision après redémarrage.

Conserver le contrôle de fichiers Windows de PseudoCraft. `craft-atomic` peut fournir un mécanisme d’écriture après comparaison de ses garanties, sans résoudre les courses chemins/identités, ACL ou reprise interressources. `craft-sqlite` est une bibliothèque d’analyse binaire et ne remplace pas un moteur SQLite transactionnel.
