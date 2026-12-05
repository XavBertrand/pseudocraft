# M6 · PseudoCraft, atelier de confidentialité

## Audit et décisions

La page principale de référence mélangeait dossiers, modèles, import,
historique et restauration dans un même écran. Les actions secondaires
concurrençaient l'import ; la restauration pouvait rester loin sous le pli.
La revue et l'export disposaient déjà de garde-fous solides qu'il ne fallait
pas remplacer. M6 sépare la navigation, pas les contrats métier.

| Situation | Décision |
| --- | --- |
| Aucun dossier ouvert | Un accueil explique le lien dossier/dictionnaire et propose de commencer. |
| Dossier ouvert | Trois destinations nommées par intention : **Pseudonymiser**, **Documents**, **Restaurer une réponse**. |
| Import | Une zone centrale TXT/PDF. L'aperçu des scans est adjacent, mais conserve un parcours distinct : il ne permet pas l'export. |
| Revue et export | Progression Importer → Vérifier → Exporter. La revue conserve les groupes, les ambiguïtés, l'ajout manuel et la langue. Après l'export, le fichier se retrouve dans Documents. |
| Historique | Recherche par nom, sans masquer les opérations non publiées ni les interventions. Les informations techniques du fichier restent repliables. |
| Restauration | Deux colonnes clairement étiquetées. Le dossier courant reste la référence par défaut ; l'action sur un export sélectionne sa révision et place le focus sur la restauration. Le texte saisi reste présent entre les destinations du même dossier et est supprimé au changement de dossier. |
| Paramètres et erreurs | La langue de revue et la vérification des exports sont dans Options. Les échecs nécessitant une action restent visibles, indépendamment de ce panneau. |

L'interface n'affiche pas un nouveau registre de valeurs d'origine ou un
sélecteur de révision : les règles d'accès du dictionnaire et le lien à
l'export ne changent pas. Pas de mode sombre dans cette PR : il faudrait
valider séparément les contrastes des surlignages et la lecture des scans
sans altérer les pixels présentés.

## Design system

- **Couleurs** : papier `#f7f6f0` et blanc chaud `#fffefa` pour la lecture,
  encre `#1d2c28`, vert forêt `#16483b` pour l'action privilégiée,
  menthe `#e6f0e9` pour la sélection. L'ambre signale une décision ou
  une limite ; le rouge une erreur ou une action destructive.
- **Typographie locale** : Georgia pour les titres de dossier et de revue,
  Segoe UI pour les commandes, avec repli système. Pas de polices distantes.
- **Composants** : boutons natifs, focus visible, destinations avec état
  courant annoncé, limites et erreurs indiquées par du texte (pas seulement
  par une couleur). Les confirmations conservent leurs comportements.
- **Adaptation** : barre latérale compacte et colonnes de lecture empilées
  aux petites largeurs. Les transitions respectent la préférence de mouvement.
- **Implémentation** : couches communes dans `style.css`, identité M6 et
  disposition du bureau dans `desk.css`, navigation dans
  `WorkspaceNavigation.tsx`. Aucune dépendance de production ajoutée.

## Garanties et limites

Changements frontend uniquement. Pas de modifications des commandes
Tauri/Rust, de DPAPI, SQLite, des révisions, de la publication des fichiers,
du téléchargement des modèles ou de la portée de l'OCR. Pas de réseau ajouté
ni de changement de packaging. Le parcours d'import n'unifie pas les
dialogues natifs : les sélectionner automatiquement en toute sécurité
nécessiterait une intégration backend hors périmètre.

La revue française et anglaise est conservée. Le reste du bureau, déjà
principalement francophone, n'est pas présenté comme intégralement traduit.

## Vérifications

- Build TypeScript/Vite et 42 tests Vitest réussis sous Linux. Les tests
  couvrent notamment les décisions obligatoires, PDF/OCR, les erreurs, les
  conflits d'export, les portées de restauration et la préservation des
  caractères exacts au collage. Un cas vérifie que le filtre des documents
  ne masque jamais une intervention.
- Chromium réel, à 1 280 × 800 et 640 × 620 : accueil, ouverture d'un
  dossier, revue, aperçu, export explicitement déclenché, restauration et
  sélection d'une ligne OCR (sans commande d'export OCR). Le tout utilise
  des réponses simulées et des données fictives, pas le moteur Windows.
  Pas de débordement horizontal constaté sur l'espace dossier.
- L'analyse axe sur l'espace dossier n'a signalé aucune violation WCAG A/AA
  testée aux deux tailles. Ce n'est pas une certification d'accessibilité.
- Un essai avec un backend simulé à réponse immédiate a révélé que le bouton
  Aperçu pouvait devenir un bouton de soumission pendant le même clic.
  La revue et l'export ont maintenant deux boutons distincts, et le clic
  Aperçu annule l'action native. Le navigateur a vérifié que seul le clic
  explicite Exporter publie le résultat simulé.
- Le test de l'exécutable Windows et la mesure mémoire sur une machine
  cible restent à faire. La CI Windows préexistante doit produire les
  distributions ZIP et Setup de la branche si elle réussit. Aucune
  validation du moteur ou de la couverture OCR n'est revendiquée ici.

Pour ouvrir le scénario fictif : depuis `apps/desktop`, exécuter `npm ci`
puis `npm run dev` et ouvrir `/dev/m6-preview.html` dans le navigateur.
Cette page de développement n'est pas une entrée du build distribué.

## Captures avant/après

Référence avant : `0e9731a`. Même scénario fictif dans les deux versions.
Cliquer sur les planches pour agrandir les vues.

- [Accueil et dossiers](m6-captures/accueil.jpg)
- [Import du document](m6-captures/dossier.jpg)
- [Revue des substitutions](m6-captures/revue.jpg)
- [Restauration](m6-captures/restauration.jpg)
- [Aperçu d'export, historique, OCR et fenêtre compacte](m6-captures/annexes.jpg)
