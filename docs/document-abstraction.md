# Contrat documentaire proposé

Un registre explicite inspecte signature, type de conteneur et format déclaré à partir d’une entrée lue sous l’autorité du service. L’extension aide au diagnostic. Les ambiguïtés et les formats chiffrés hors profil donnent un refus typé. La préinspection borne les allocations et inventorie les surfaces présentes avant de déclarer les capacités de cette instance.

| Opération | Responsabilité et données échangées |
| --- | --- |
| `inspect` puis `open` | L’adaptateur prend une vue bornée en lecture seule du snapshot identifié par le service. Il rend un handle opaque, profil, inventaire et limitations. Aucune résolution de relations distantes. |
| `extract` | Le handle produit des groupes ordonnés et bornés, leurs localisations et leur carte, ainsi qu’un bilan de couverture. Les modèles et DOM restent privés à l’adaptateur. |
| Détecter et revoir | Le service appelle le core sur des fenêtres, reprojette et déduplique les détections, puis laisse la revue exclure ou ajouter des spans vérifiables. Les offsets envoyés par une UI sont reconvertis et contrôlés. |
| `plan` et `apply` | Le core réserve des substitutions uniques sur une révision de dossier. Le handle vérifie qu’il peut poser chaque remplacement et construit les modifications structurales. Une incompatibilité de police, de géométrie ou de référence produit une limitation bloquante ou un mode alternatif explicite à réviser. |
| `sanitize`, encoder et vérifier | L’adaptateur classe chaque surface, applique le plan, encode en staging privé et fournit un manifeste de couverture. Le validateur rouvre les octets et vérifie structure, émissions et suppression. Seul un artefact vérifié est éligible à la publication par le service. |

Des méthodes internes simples ou un trait `DocumentAdapter` avec handle opaque conviennent. Débuter avec l’implémentation TXT et un adaptateur factice de test. Chaque capacité associe une opération à un profil et aux propriétés du fichier courant. Exemples de valeurs indépendantes : extraction, géométrie, OCR, modification native, fidélité conditionnelle, export original, export TXT, conversion PDF, accès protégé, prévisualisation et inventaire des surfaces non maîtrisées. Un rapport distingue indisponible, possible avec perte déclarée et qualifié. Une capacité technique seule ne permet pas la publication.

## Segments et correspondance

- Un segment contient un identifiant opaque stable dans le snapshot, `text: String` UTF-8, provenance (texte natif, OCR, métadonnée ou champ), groupe, rôle, ordre de lecture, ancre logique et géométrie éventuelle. La géométrie indique page, référentiel, orientation, unités et polygone. Une confiance OCR optionnelle garde moteur et méthode. Un contexte borné porte section, langue ou rôle du champ.
- La carte relie des intervalles UTF-8 demi-ouverts à une ou plusieurs ancres opaques avec leur sous-plage ou emprise. Un glyphe peut donner plusieurs caractères. Une cellule peut référencer une entrée partagée. Un mot OCR peut couvrir toute une région sans sous-géométrie fiable. Les ancres contiennent selon le format opérateur/glyphe, run XML, cellule et consommateur de chaîne, forme et run, pixels et transformation inverse. Elles sont vérifiables par l’adaptateur sur le snapshot.
- Coalescer les runs contigus d’un paragraphe, d’une cellule ou d’une zone. Marquer les séparateurs synthétiques comme sans ancre et conserver leur rôle. Chercher à travers les runs du même groupe et utiliser un recouvrement borné entre fenêtres. Une détection traversant une frontière non continue ou recouvrant un glyphe/word indivisible passe en revue pour extension sûre ou bloque. Une plage ne peut se convertir sur le seul critère de proximité spatiale.
- Normaliser pour l’inférence ou la comparaison uniquement avec carte inverse vers les surfaces originales. Vérifier bornes de caractères, contexte, snapshot, cardinalité, recouvrements et liaisons multiples. La première version doit tester combinaisons Unicode, ligatures, bidi, fragments, séparateurs et dédoublement OCR/texte natif sans perdre de surface à effacer.
- Lors d’une substitution traversant des runs, attribuer le texte au premier run couvert selon le profil, préserver les portions extérieures et valider l’absence de caractère d’origine dans les autres runs ainsi que les effets de style. Adapter les pseudonymes aux contraintes de présentation via une réservation métier et une nouvelle vérification inverse. Toute substitution réellement émise doit revenir à la valeur prévue.

## Orchestration

```mermaid
stateDiagram-v2
    [*] --> Inspection
    Inspection --> Detection
    Detection --> Revue
    Revue --> Preparation
    Preparation --> Verification
    Verification --> Pret
    Pret --> Publication
    Publication --> Publie
    Publication --> Pret: échec récupérable
    Detection --> Abandon: annulation ou échec
    Revue --> Abandon: annulation
    Verification --> Abandon: échec
```

Une opération possède dossier, document, snapshot, jeton et révision attendue. Progression par phase et unité bornée, sans path ni contenu. L’annulation est coopérative entre unités de travail. Une opération native non interruptible garde ses ressources jusqu’au retour ou jusqu’à l’arrêt confirmé d’un worker isolé. Un résultat obsolète ne devient jamais visible. Publication et récupération suivent la [transaction durable](security-policy.md#dossiers-et-frontière-transactionnelle). En batch, limiter l’admission centrale, sérialiser les écritures d’un même dossier, rendre chaque résultat individuellement et permettre une annulation entre documents.
