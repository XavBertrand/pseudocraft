# Revue et export direct : mesure des interactions

Référence : premier candidat de la PR UX, `7d0aed7`. Les clics sont comptés du
premier écran de revue jusqu’à la demande d’ouverture du dialogue natif
« Enregistrer sous ». L’import/OCR initial et la validation du dialogue
Windows sont exclus : ce sont les mêmes étapes avant et après. Les scénarios
sont des interactions du composant desktop avec réponses IPC simulées ;
ils ne mesurent ni un temps humain ni le dialogue Windows réel.

| Scénario | Avant | Après |
| --- | --- | --- |
| PDF avec substitutions mais sans ambiguïté | Aperçu, Exporter : **2** | Exporter en Markdown : **1** |
| Deux décisions, une conservation et un remplacement | Ouvrir la conservation, confirmer, remplacer, aperçu, exporter : **5** | Conserver en clair, remplacer, exporter : **3** |

Un rattachement d’identité est déjà une décision à un clic et reste ainsi ;
le focus avance automatiquement jusqu’à la décision suivante ou à l’export.
« Conserver en clair » est un choix explicite, associé à un avertissement
visible avant le clic. Aucune valeur n’est conservée par défaut.

Le raccourci direct n’est activé que lorsque toutes les décisions signalées
sont prises et qu’une substitution existe. Il appelle la même approbation
native puis le même export, sans passer par l’affichage intermédiaire. Un
conflit ou un échec d’approbation n’ouvre pas le dialogue. Une annulation
du dialogue laisse le plan approuvé réutilisable. L’aperçu reste accessible
et le choix PDF/TXT demeure disponible là où il l’était.

La progression affiche les phases de l’import, de la transcription et des
contrôles. En l’absence de compteur natif pour les pages en cours de
traitement, l’indicateur reste indéterminé, sans pourcentage inventé.
