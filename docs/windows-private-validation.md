# Essais Windows privés pendant le gel des exécutables

Le gel concerne les binaires disponibles publiquement, pas le code de la
[PR #18](https://github.com/XavBertrand/pseudocraft/pull/18), les journaux
ou les releases de modèles. La CI continue à assembler et contrôler les
paquets ; les publications autorisées se limitent aux preuves.

## Circuit recommandé

1. **Compiler sur un Windows 11 x64 que tu contrôles.** Utiliser une
   installation locale de Visual Studio 2022 avec la charge *Desktop
   development with C++*, le toolset VC143 x64 et le SDK Windows. Visual
   Studio Community 2022 peut convenir au développeur individuel pour ses
   propres applications, gratuites ou payantes, si sa licence s’applique
   à la situation. Pour une société, vérifier les critères et limites de
   Community ou utiliser la licence appropriée. Télécharger l’outillage
   chez Microsoft et lire ses conditions ; les droits ne se déduisent pas
   des outils présents sur le runner GitHub. Voir [conditions Visual
   Studio](https://visualstudio.microsoft.com/license-terms/) et
   [Community](https://visualstudio.microsoft.com/vs/community/).
2. **Épingler une révision et reproduire le workflow sans publication.**
   Dans un clone neuf, ouvrir PowerShell 7 à la racine :
   ```powershell
   git fetch origin feat/document-ocr-pipeline
   git switch --detach 47b5d20b5850a06d06c6e73af14a4c6a72a1a8c4
   $env:CARGO_TARGET_DIR = Join-Path (Get-Location) 'target'
   $env:RUNNER_TEMP = Join-Path $env:TEMP ("pseudocraft-local-" + [guid]::NewGuid())
   New-Item -ItemType Directory -Path $env:RUNNER_TEMP | Out-Null
   ```
   Installer Rust 1.95.0 MSVC, Node.js 24 et Python 3 (ce dernier sert
   **uniquement à la fabrication**), ainsi que NSIS 3.10 et 7-Zip pour
   reproduire la qualification de ce candidat. Suivre les blocs PowerShell
   du [workflow à cette révision](https://github.com/XavBertrand/pseudocraft/blob/47b5d20b5850a06d06c6e73af14a4c6a72a1a8c4/.github/workflows/windows-experimental.yml)
   dans le même ordre de compilation/assemblage. Respecter les
   `working-directory` : les étapes npm s’exécutent sous
   `apps/desktop`, les autres à la racine. Dans l’étape PDFium, les
   affectations destinées à `GITHUB_ENV` deviennent des affectations
   locales `$env:PSEUDOCRAFT_PDFIUM_WORKER_SHA256 = $hash` et
   `$env:PSEUDOCRAFT_PDFIUM_TEST_ASSETS = $files`. Ne pas exécuter les
   étapes `Upload`. Ne remplacer ni les DLL épinglées, ni le worker, ni
   le confinement. Les archives se trouvent sous `target/`. Garder
   le SHA Git, les SHA des paquets et le résultat des contrôles avec
   les fichiers locaux.
3. **Tester les paquets sur ton poste ou ta propre VM Windows dûment
   licenciée.** Conserver les exécutables localement. Un dépôt privé,
   disque partagé ou lien protégé ne crée pas de droit sur un binaire
   compilé ailleurs et n’autorise pas à le transmettre à un tiers.
   Un poste déjà connecté peut télécharger les outils et poids
   avant l’essai. Sur la machine préparée, suivre le [guide du packaging
   léger](windows-light-validation.md) : cas prérequis absent ou trop
   ancien, cas prérequis présents, puis import manuel du pack et essai
   hors ligne sur des documents synthétiques. Installer Visual C++ x64
   et WebView2 Evergreen par leurs canaux Microsoft séparés ; ne pas
   retirer une composante Windows pour simuler un cas manquant. Pour
   valider LPAC, conserver les protections Windows et commencer par
   un compte standard. Ce circuit est une procédure, pas une
   attestation que ces VM ont déjà été testées.

Si le build est confié à une autre personne, si les binaires sortent
du périmètre strictement personnel ou si le runner GitHub doit servir
de machine de release, obtenir d’abord une confirmation des termes
applicables. La question est documentée dans l’[audit](software-license-audit.md).

## Compression de Setup : option étudiée, pas appliquée

[Tauri 2.13.0](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.13.0/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi)
prend en charge `bundle.windows.nsis.compression = "zlib"`. Le template
sélectionne le compresseur NSIS ; la documentation [Tauri](https://v2.tauri.app/reference/config/#nsiscompression)
et la [référence NSIS](https://nsis.sourceforge.io/Reference/SetCompressor)
prévoient aussi bzip2 et l’absence de compression. Je privilégierais zlib
pour le premier essai : moins de notices à gérer que bzip2, probablement
un fichier plus gros que LZMA, mais taille/temps à mesurer. La
[licence NSIS](https://nsis.sourceforge.io/License) distingue zlib/libpng,
bzip2 et la CPL avec exception pour LZMA. Changer une valeur de config
ne suffit pas à affirmer que le code LZMA n’est plus livré.

Avant toute adoption : fabriquer deux Setup depuis la même charge
vérifiée ; identifier les stubs et plugins, confirmer l’absence de LZMA
dans le Setup **et** le désinstalleur et conserver les notices qui restent ;
mesurer tailles, temps d’installation et de désinstallation ; vérifier
le diagnostic avec et sans prérequis, hors ligne, l’intégrité des fichiers
et l’IPC du worker LPAC. Les obligations MSVC, SDK, NSIS core et plugins
restent distinctes. La configuration actuelle n’a pas été modifiée.
