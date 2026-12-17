codex# Éditeur de substitutions : associations, affichage et validation

La carte présente la mention source à gauche et le remplacement à droite. Les
courbes convergent vers l’alias canonique ; le contexte et le survol indiquent le
remplacement exact de l’occurrence (civilité, prénom seul, graphie, etc.). Les
éléments dont la valeur n’est pas encore vérifiée ne sont jamais présentés comme
actifs. La préparation Rust, l’empreinte et le contrôle avant publication restent
la référence : un changement de résultat doit être montré avant l’export.

## Gestes

- Glisser une mention sur une autre mention déjà rattachée ou sur son alias
  conserve l’alias destinataire. Une occurrence est déplacée ; les autres ne le
  sont que si elles ont été explicitement sélectionnées. Ctrl/⌘ partage la
  sélection entre le texte et la carte ; le sélecteur recherche les destinations
  compatibles, pas seulement celles suggérées. Le clic révèle l’occurrence ;
  le survol ne déplace pas le document.
- Les répétitions ne sont repliées ensemble que si la surface, l’association et
  le remplacement concordent. Les homonymes rattachés à des identités
  différentes restent séparés. Le compteur de substitutions porte sur les
  occurrences, pas sur les lignes repliées.
- La sélection du nom complet peut réunir plusieurs fragments éligibles dans
  une seule opération. La commande conserve les véritables intervalles UTF-8.
  Un fragment critique, une plage partielle, un chevauchement étranger ou un
  séparateur ambigu ne sont pas forcés. L’ajout d’un passage libre reste distinct.
- La croix d’un alias de groupe dissocie ses mentions, sans les écarter. Rust
  refuse l’approbation tant que ces plages sont non associées ; une édition ne
  peut donc pas transformer la dissociation en autorisation de publier en clair.
  Annuler ou rattacher les occurrences ne touche pas aux anciennes révisions.
- Le masquage neutre groupé utilise exclusivement les occurrences marquées
  éligibles par Rust : mention personnelle complète, attribution concurrente
  attestée. Il conserve un marqueur réversible distinct par occurrence. Il ne
  prend pas de décision sur des limites numériques incertaines, un identifiant
  réglementé ou une autorisation de conserver en clair.

## Limites de ce candidat

Les regroupements éditables concernent les personnes, les organisations et les
lieux. Les autres catégories figurent dans la même carte avec leurs véritables
remplacements, mais n’acceptent pas une association arbitraire à un alias ; un
champ bancaire, une date ou une adresse structurée doit garder ses gardes et
ses règles de format. Les rôles comme « son père » peuvent rester littéraux ; un
lien contextuel sans substitution n’est pas encore un type d’association.
Le remplacement journalisé d’un fichier Markdown au même chemin reste non
qualifié : préférer une nouvelle destination, sans affaiblir la protection du
fichier existant. Voir [l’audit du remplacement](export-replacement-qualification.md).

Les tests de composants incluent des homonymes et 350 mentions repliables.
Ils ne mesurent pas la latence native. Le scénario réel WebView2 et ses mesures
d’actions utilisent des données exclusivement synthétiques ; voir
[les instructions Windows](../scripts/windows-webview-e2e/README.md).

## Derniers gestes et qualification Windows

Le glissement interne utilisait les événements HTML5, alors que la fenêtre
active `dragDropEnabled` pour l’import de fichiers. Sur Windows, Tauri remplace
le gestionnaire WebView2 qui reçoit ces glissements
([configuration officielle](https://v2.tauri.app/reference/config/#dragdropenabled)).
Les événements de pointeur et la détection de la cible dans la carte évitent
ce canal pour les associations, sans désactiver l’import natif depuis l’Explorateur.

Après une sélection multiple, « Regrouper » prend la dernière sélection comme
destination. Le pseudonyme n’est pas régénéré. « Associer à une autre identité »
conserve la recherche libre. Le crayon vise le pseudonyme d’export ; le nom
canonique de travail se modifie dans les détails de l’identité. Le lien
« À décider » ouvre les actions autorisées pour cette occurrence ; l’exclusion
d’un faux positif en attente exige une éligibilité indépendante côté Rust et
n’équivaut pas à consentir à laisser une donnée sensible en clair.

Pour un prochain jalon moteur : mesurer indépendamment la fragmentation
civilité/patronyme et prénoms multiples, puis évaluer la consolidation des
plages contiguës et la résolution de mentions partielles avec homonymes. Mesurer
coréférence, faux regroupements, fidélité des civilités, fuite résiduelle et
restauration ; geler un corpus indépendant avant d’ajuster les règles. Cette PR
conserve la fusion manuelle explicite, sans changer l’admission OCR ni GLiNER.
