# Admission expérimentale des PDF pour la revue OCR

Ce document décrit le filtre local d’admission, pas la couverture de
reconnaissance. L’aperçu ne produit pas une pièce pseudonymisée et n’active ni
publication, ni import natif, ni restauration.

## Budgets et indices

| Limite | Import natif de production | Revue OCR expérimentale |
| --- | ---: | ---: |
| Budget des octets lus via un descripteur sécurisé | 1 Mio | 16 Mio |
| Nombre maximal de pages | 32 | 32 |
| Surface / côté du rendu en revue | sans objet | 6 millions de pixels / 3 000 px à 200 ppp |
| Travail de décodage des ressources de l’alternative raster | sans cette alternative | 128 Mio document, dont 32 Mio de travail d’image par page et 32 opérations directes d’image au plus dans son profil mixte |
| Arbre alternatif | inchangé | arêtes Parent vérifiées, aucun doublon/cycle, profondeur ≤ 6 et ≤ 96 nœuds |
| Flux isolé dans l’alternative | sans cette alternative | 12 Mio au plus, encodages autorisés et expansion vérifiée |

La voie stricte JPEG continue de vérifier la cohérence des dimensions et de la
longueur avant rendu (jusqu’à 10 millions de pixels source par image, avec
imputation document à quatre octets par pixel). La longueur du fichier à elle
seule ne constitue plus une mesure de la mémoire nécessaire à l’OCR. Les
valeurs de cette table sont des plafonds d’entrée et de travail, pas une mesure
RSS de l’application.

La classification est par page : natif, scan, mixte ou indéterminé. Dans
l’alternative raster, les opérateurs de peinture témoignent de la présence
d’une source, pas de sa visibilité, de son exhaustivité, ou de la fidélité de
l’extraction. Seule la voie stricte produit un rectangle d’image vérifié dans
les points du PDF et susceptible d’autoriser une fusion native/OCR par zone.
Un scan hors du budget de rendu ou une page non déterminée peut être conservé
dans la navigation comme « non traité » quand le reste du document passe les
contrôles ; dans ce cas, son flux de contenu visuel est remplacé par un flux
vide avant d’être confié au moteur de rendu. Aucun original n’est réécrit.

## Contrôles conservés

Le xref est vérifié à ses positions, puis réconcilié avec les objets parsés.
Le profil alternatif ne neutralise pas une structure invalide, une source
chiffrée, une action active, un contenu externe, un encodage inconnu ou une
ressource non bornée. Une arborescence ou un flux non interprétable dans ce
profil reste refusé. Un scan alternatif sans texte doit employer une seule
image directe grise ou RVB, sans masque, avec des opérations de peinture
bornées ; une deuxième peinture d’image ou conversion arbitraire du PDF
n’est pas un mécanisme de réparation. Les liens URI passifs déjà permis en
revue sont retirés de la copie en mémoire avant rendu ; ils ne sont pas suivis.

Une correction de compatibilité en mémoire est réservée aux petits flux
de peinture JPEG où le scanner a compté des fins de ligne LF au lieu de
CRLF. Le moteur vérifie la séquence unique de peinture et conserve la largeur
de chaque champ de longueur, le nombre d’octets du fichier et tous ses
offsets. Il collecte au plus 32 corrections avant de les appliquer,
puis rejoue l’intégralité du profil strict. Un décalage d’objet xref n’est pas
corrigé par ce mécanisme.

Les tests synthétiques du module vérifient notamment qu’un scan de plus d’un
Mio peut entrer en revue sans ouvrir la voie native, que l’héritage d’un
arbre conforme n’autorise pas des comptes contradictoires, qu’un numéro de
page n’est pas perdu en cas de dépassement isolé, et que les ressources
masquées et les documents à xref invalide ne gagnent pas un chemin de repli.
La qualification d’empreinte mémoire doit néanmoins être faite avec
l’application, le modèle et la WebView actifs sur le poste Windows cible.
