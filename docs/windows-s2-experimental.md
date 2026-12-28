# PseudoCraft S2 n°2 expérimental · Windows 11 x64

Ce portable est destiné aux essais locaux. Au démarrage, S2 n°2 est sélectionné et utilise GLiNER2 sur le processeur. Le réglage **S0 historique (repli)** est disponible dans les modèles locaux pour les prochains imports. Qwen est désactivé. Aucun modèle n’est téléchargé sans un clic sur son bouton ; le démarrage et les réglages ne font que vérifier les fichiers présents.

Extrayez le ZIP complet et lancez **PseudoCraft.exe**. La version des noms n’a qu’un bloc **Modèles** et un bouton qui installe tout, ou **Importer depuis un dossier** sur un poste sans réseau ([liste des fichiers](models-hors-ligne.md)). Elle utilise toujours GLiNER2.5 et le dictionnaire des noms : les réglages ci-dessus ne la concernent pas. Le profil S0 ou GLiNER2 N0 garde son propre pack, téléchargé ou importé depuis les Options. Une fois les modèles installés, ils sont réutilisés hors ligne. Les dossiers d’essai et les réglages sont isolés de la version habituelle. Le stockage des dossiers reste protégé par DPAPI.

## Limite de confidentialité connue

La confidentialité après export n'est pas qualifiée. Dans le témoin synthétique **REG-04** du corpus gelé SynthDoc-Juridique-FR v0.1, une position critique protégée par S0 reste en clair dans une sortie de S2 n°2. Une restauration exacte ou un contrôle technique réussi ne couvre pas une occurrence que le détecteur a manquée.

Vérifiez indépendamment le document pseudonymisé avant toute transmission extérieure. Gardez les dossiers, les captures et les décisions de revue en local. Aucun document ni modèle n'est fourni dans le ZIP.

## Témoin à conserver

Générez et vérifiez le corpus avec le script benchmarks/legal-fr-synth/corpus.py. Le test Windows explicite **s2_portable_known_critical_regression_reg04** compare les sorties publiées et restaurables. L'assertion de confidentialité reste attendue en échec tant que la position n'est pas couverte.

Variables de test locales PSEUDOCRAFT_NEMO_TEST_GRAPH_DIR, PSEUDOCRAFT_NEMO_TEST_ORT_DLL et PSEUDOCRAFT_S2_TEST_CORPUS. Exécutez le test avec la feature s2-portable et l'option --ignored.

Compilation depuis PowerShell Windows : `./scripts/build-portable-windows.ps1 -Backend cpu -S2`.
