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
