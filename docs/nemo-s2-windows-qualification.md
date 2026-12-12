# Contrôles locaux du portable S2 n°2

Le portable expérimental a été compilé depuis l'arbre de `7a3c5239882b879f8c0f254c57da1ba53211e594` avec la feature `s2-portable`. La base de calibration `4329b609` contient `4b1b2ef`, tête vérifiée d'Integration Nemo Next lors de la préparation. S2 n°2 est actif au démarrage. S0 LegalFr reste disponible comme repli explicite. Le portable bloque Qwen et les téléchargements automatiques, et ouvre un stockage d'essai distinct protégé par DPAPI.

| Contrôle | Résultat |
| --- | --- |
| Build Windows x64, versions Tauri et surface IPC | Réussi |
| Tests React | 110 réussis |
| Intégrité et démarrage du portable extrait | Tous les membres vérifiés. Lanceur et fenêtre S2 observés. |
| Imports PE | Vérifiés. Aucun import CUDA obligatoire. |
| Pipeline applicatif S2 réel sur témoin synthétique | Inférence CPU, publication protégée, intégrité, source préservée et restauration exacte après réouverture. |
| REG-04, témoin synthétique de confidentialité | Échec reproduit sur l'assertion de confidentialité. S0 masque la position critique et S2 la laisse en clair. Les deux sorties ont été publiées puis restaurées exactement. |

Le ZIP local n'est pas publié. SHA-256 de l'archive vérifiée :

```
a895432be74c938eb9b8a7d73e985efe97f1f066702e309b0f090c32663054db
```

Le test `s2_portable_known_critical_regression_reg04` est exécutable explicitement avec le corpus synthétique gelé. Il reste en échec tant que cette position est révélée. La restauration prouve la réversibilité des substitutions effectuées. La confidentialité après export reste non qualifiée.

Aucun document privé, référence privée, capture DPAPI, trace détaillée, modèle ou archive binaire n'est suivi dans les commits de cette modification. Aucune nouvelle optimisation des seuils ou de la politique n'a été effectuée.

## Candidat de consolidation vers develop

La branche de consolidation repart de `integration/nemo-next` à
`4b1b2efa28ad3eb3a230b5442b6970cba3a4efe0`, descendant direct de la lignée
de `develop` à `1220675d1ee197bf14d1cfbb7614ed8261c7efd2`. La PR #44
reste la trace du portable compilé localement. Les nouveaux outils de
calibration, de comparaison des candidats et de rejeu de cette PR ne sont
pas repris. La distribution habituelle n'active pas S2 ; le portable
construit avec `-S2` active S2 n°2 et garde S0 LegalFr en repli explicite.

Le seul raccord géométrique supplémentaire transpose les clés du modèle
(indices de caractères Unicode) en clés d'octets UTF-8 avant les recherches
d'indices S2. Un test non neuronal montre la perte d'une corroboration sur
espaces et trait d'union non ASCII sans ce raccord. Les scores et règles S2
restent ceux du candidat : admission 0,15 pour `person`/`full_name`, 0,30
sinon ; certaines preuves réservées à la revue sont lues jusqu'à 0,05.
Les gains mesurés sur le candidat précédent ne sont pas un nouveau résultat
du candidat de consolidation. Le registre P1 reçoit les observations
issues du seed natif après la préparation S2 et ne contient pas toutes
les alternatives GLiNER2 brutes.

La qualification du portable teste le cache absent, l'autorisation
explicite de téléchargement, les empreintes des modèles, l'absence de
Qwen, le redémarrage avec le réseau du processus bloqué, et le repli S0.
Le témoin natif positif vérifie l'export et la restauration (un courriel
couvert indépendamment ne prouve pas l'apport neuronal). REG-04 reste un
verdict négatif s'il est reproduit ; les autres échecs restent distincts.
