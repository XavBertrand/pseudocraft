# M6B : géométrie et provenance du document

Cette étape pose un contrat Rust interne, version 1. Elle ne modifie ni le texte choisi par les extracteurs, ni son ordre, ni les résultats des substitutions. Aucun nouveau modèle, export, format d’interface, message d’erreur utilisateur, appel réseau, ou changement IPC/LPAC.

## Parcours et invariants

| Point du parcours | Données conservées |
| --- | --- |
| PDF natif strict | Les quadrilatères PDFCraft, la boîte de rognage, le quart de tour déclaré et les séparateurs existants sont transférés sans recalcul du texte. Chaque quadrilatère est exprimé dans le repère de la page rendue par PDFCraft, en points, et non dans le repère brut opérateur PDF. |
| PDF scanné ou mixte | La géométrie d’une ligne existante est une boîte normalisée sur la page affichée d’origine. On ne la transforme pas en boîtes par mot. Le texte natif déjà certifié peut conserver ses quadrilatères : chaque fragment est lié par identité de ligne, pas par recherche de chaîne. Les lignes dupliquées ou superposées restent distinctes. |
| Rendu et orientation | Métadonnées disponibles : étendue affichée, dimensions raster, recadrage OCR exact en pixels, correction effective antihoraire, et, quand attestés, le crop d’origine et la rotation PDF horaire. La transformation inverse de la zone OCR utilise des coordonnées de bords de pixels. Pas de deskew actif dans ce pipeline. PDFium sans preuve de viewport conserve les boîtes affichées, pas de fausse correspondance vers le PDF brut. |
| Projection | Octets UTF‑8 inchangés. Chaque élément pointe vers un intervalle demi-ouvert non vide, validé aux frontières de caractères. Les éléments ordonnés partitionnent la projection ; les séparateurs sont explicites, sans géométrie propre. Une ligature et ses caractères peuvent partager un seul quadrilatère. Les IDs sont des ordinaux valables uniquement dans ce snapshot. |
| Revue OCR | Les pages non modifiées viennent du backend, après la vérification d’identité et de version existante. Une correction manuelle remplace toute la géométrie textuelle de la page par un élément `UserCorrection` sans boîte. Le frame observé de la page est conservé. Pas de diff hasardeux fondé sur la similarité. Les offsets des pages suivantes sont recalculés à partir de la longueur réelle. Les pages omises conservent leur marqueur neutre, sans boîte. |
| Mise en page | À ce stade, le contrat contient des blocs non structurés. Il réserve les éléments, tableaux, spans de lignes/colonnes, cellules vides ou incertaines, et références multiples pour les cellules multilignes. Les propositions d’alignement actuelles ne deviennent pas des cellules certifiées. |
| Pseudonymisation | Le moteur enregistre les deux intervalles UTF‑8 pendant chaque remplacement réellement écrit. Pour un TXT avec BOM, les deux plages excluent le BOM. Les portions littérales correspondent si et seulement si leurs octets sont identiques. Aucune recherche par valeur de pseudonyme. Le service différencie une substitution contenue dans un élément d’une substitution à ne pas attribuer automatiquement ; traverser des éléments ou une cellule reste atomique. Une attribution à un élément ne prouve pas l’appartenance à une cellule. |

Une boîte invalide est écartée, et la page porte une anomalie ; le texte reste disponible. Une page peu ou mal lue n'est pas déclarée complète. En l’absence de correspondance exacte avec la projection de revue, le service conserve le texte sans réutiliser une boîte incertaine. Les anomalies sont internes : aucune nouvelle validation à faire dans l’interface.

## Confidentialité et révisions

La projection et l’index géométrique sont liés dans le même brouillon à la source vérifiée (identité/empreinte), à l’opération et à la révision inspectée du dossier. Ce n’est **pas** encore la révision productrice. Cette dernière est assignée lors de la transaction d’export existante et lie le document, son empreinte de projection et son dictionnaire de restauration. Le test d’export OCR corrigé rouvre la base et restaure exactement cette projection à partir de la révision productrice.

V1 ne sérialise pas l’index : pas de cache disque, de journal, de sortie IPC, ni d’ajout en clair à SQLite. L’index n’est pas récupérable après la fermeture d’un brouillon. Les révisions et métadonnées existantes restent sous le protecteur du dossier (DPAPI sous Windows, substitut des tests Linux). Pour une future persistance de l’index, n’utiliser qu’un payload documentaire versionné, borné, scellé pour le dossier et lié à la source, aux empreintes avant/après et à la révision productrice véritable. Ne pas ajouter la géométrie au dictionnaire partagé.

## Reproduire

```text
cargo test --locked -p anonym-core -p anonym-service --features anonym-service/ocr-preview
cargo clippy --locked -p anonym-core -p anonym-service --features anonym-service/ocr-preview --all-targets -- -D warnings
```

Sous Windows lancer les mêmes commandes avec la toolchain MSVC, puis le workflow Windows expérimental pour la compilation et les tests desktop natifs et le dialogue LPAC existant. Ne pas utiliser de PDF personnel dans les tests publics. Voir [le banc CPU/RAM](../research/layout-md/geometry-cost/METHODOLOGIE.md) et [la feuille de route M6C](../research/layout-md/geometry-cost/ROADMAP-M6C.md).

## Suite

M6C utilise les preuves géométriques natives en premier. Les grilles incertaines se replient vers le texte intégral, avec signalement, pas vers des associations spéculatives. SLANet+ reste le premier secours à évaluer sur des zones détectées automatiquement ; pas de modèle ajouté ici. Une éventuelle extraction de traits via l’IPC du worker sera une **PR séparée**, avec requalification Windows. Aucun appel PDFium non confiné.
