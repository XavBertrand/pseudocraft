# Development and Windows distribution

## Development environments

M1 provides a Cargo workspace with `crates/anonym-core` as the default member and the native app at `apps/desktop/src-tauri`. The frontend uses React, TypeScript, Vite, TailwindCSS v4 and lucide-react. Keep toolchain and frontend dependencies pinned with Cargo and package-manager lockfiles.

- Develop core and frontend in the WSL Ubuntu filesystem using RustRover and Codex. Run Cargo format, lint and headless tests plus frontend type checks, tests and production asset build. Run native-only tests separately on Windows. Keep development caches and later model dumps out of source control.
- Run Vite's local development server with synthetic mock data only. Open the forwarded loopback URL in a Windows browser, using WSL localhost forwarding where enabled. Keep HMR and browser-preview packages out of the release. The browser preview displays mock mode prominently.
- Build native Tauri on Windows using the `x86_64-pc-windows-msvc` Rust target, Microsoft C++ Build Tools/Windows SDK, Node and the Tauri CLI. Develop in WSL and let the Windows GitHub Actions runner build the native executable. M1 tests native IPC and window startup with synthetic data. Linux frontend preview does not validate Windows packaging. [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)
- For Python parity, use an isolated copy outside the reference repo with its own environment, synthetic fixtures, pinned local models, working/cache directories outside the reference tree and disabled egress. Inspect tests for runtime writes before executing. Store only synthetic baselines, metadata and hashes in the Rust repo. Python may support development export and comparison; Windows end users need no Python.

## Milestone 1 commands

Use Rust 1.95.0 and Node.js 22.12+ (22.x) or 24.x. Use the checked-in Cargo and npm lockfiles.

The Tauri Rust crate and `@tauri-apps/api` must share a major and minor release. The desktop manifests pin the API, CLI, Rust crate, build helper, and direct Rust plugins to exact versions. When updating them, keep the Rust and JavaScript APIs on the same release line and commit the resulting lockfile changes. Run `npm run check:tauri` after `npm ci` in `apps/desktop`. Windows CI runs this check before compilation and keeps Tauri's own build-time validation enabled.

From the repository root in WSL Ubuntu:

```bash
cargo fmt --all -- --check
cargo clippy -p anonym-core --all-targets -- -D warnings
cargo test -p anonym-core
cd apps/desktop
npm ci
npm run test
npm run build
npm run dev
```

Open `http://localhost:1420` from Windows using WSL NAT networking and localhost forwarding. Use synthetic data in preview.

## Obtain the M1 Windows demonstration build

1. From WSL, publish the committed branch with `git push -u origin HEAD`. Ensure the repository’s default branch contains the workflow. If you published a separate branch, merge the workflow onto the default branch before using manual dispatch. Manual dispatch requires repository write access. [GitHub manual workflow runs](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow)
2. Open the repository’s [Actions tab](https://github.com/XavBertrand/pseudocraft/actions), select **PseudoCraft Windows demonstration**, then **Run workflow**. Select the branch containing the changes. Leave **installer** off for the executable only, or enable it to request the optional NSIS installer.
3. Open the run for that commit and wait for the native release and workspace test steps to pass. Under **Artifacts**, download **PseudoCraft-Windows-x64-DEMONSTRATION**. If requested, the installer is in **PseudoCraft-Windows-x64-DEMONSTRATION-installer**. If the optional installer step fails, the executable artifact is already uploaded once the release and tests have passed. [Download workflow artifacts](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/download-workflow-artifacts)
4. On Windows 11 x64, extract the ZIP to a local folder. With WebView2 available, double-click `PseudoCraft-DEMONSTRATION.exe`, or run `.\PseudoCraft-DEMONSTRATION.exe` from a PowerShell window in the extracted folder. To test installation, extract the optional ZIP, run `PseudoCraft-DEMONSTRATION-setup.exe`, and then launch PseudoCraft from the Start menu.
5. Complete the [manual Windows acceptance checklist](milestones/M1-tasks.md#manual-ui-acceptance) with synthetic files and text. Record the run URL, commit, Windows and WebView2 versions, and any failures. Repeat startup with networking disconnected.

The [workflow](../.github/workflows/windows.yml) builds on a Windows runner using MSVC. Tauri runs the production frontend build, embeds the assets and links `pseudocraft.exe` in release mode. The uploaded filename and the in-app warning identify the M1 demonstration. These CI builds are unsigned and subject to local Windows execution policy.

### Windows runtime prerequisites

- **Microsoft Edge WebView2 Evergreen Runtime, x64.** The standalone executable uses the installed Windows runtime. Check **Settings → Apps → Installed apps** for Microsoft Edge WebView2 Runtime. If it is absent, use Microsoft's x64 **Evergreen Standalone Installer** before testing offline. The optional NSIS package includes the offline WebView2 installer and can install the runtime if needed. [Microsoft WebView2 downloads](https://developer.microsoft.com/en-us/microsoft-edge/webview2/#download-section) · [Tauri offline installer mode](https://v2.tauri.app/distribute/windows-installer/)
- **Windows system runtimes.** If Windows reports a missing `VCRUNTIME140*.dll` or `MSVCP140*.dll`, install the Microsoft Visual C++ x64 Redistributable before retrying. Record the missing dependency in the acceptance run. The M1 download needs no Node.js, Rust, Python, model files, or local Vite server. [Microsoft Visual C++ Redistributable](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist)

## Deployment choices

| Area | Proposed Windows strategy |
| --- | --- |
| Installer | Evaluate signed NSIS as the primary per-user installer and MSI for managed deployments. Tauri supports online bootstrap modes, an Evergreen offline installer and Fixed Version packaging. Prefer Fixed Version for predictable app-owned offline operation, with an offline update/rebuild cadence for WebView2 security fixes. Evergreen offline install works without internet during setup but automatic runtime servicing belongs to Windows policy and requires validation against the runtime network boundary. [Tauri Windows installer](https://v2.tauri.app/distribute/windows-installer/) · [Microsoft WebView2 distribution](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution) |
| Portable | Evaluate a signed executable in a ZIP alongside fixed WebView2, CPU ORT DLLs, model assets and notices, with resources resolved relative to a trusted install directory. Extract the full bundle before running. Keep reversible state in LocalAppData under the current Windows account. Portable binary distribution does not promise portable dictionaries. Validate directory permissions and a clean machine before offering it. |
| ONNX Runtime | Pin `ort`, native CPU runtime version/ABI, architecture and required DLLs. Prefer a pinned app-local runtime subject to loader and ABI tests. Compare static linking only if build, licensing and diagnosability warrant it. Load shipped libraries with constrained search paths and no user/environment override in production. Inspect MSVC/UCRT dependencies and provide any needed redistributable offline in accordance with its terms. Record provenance, hashes and sizes, and test missing/wrong DLLs. [ONNX Runtime installation](https://onnxruntime.ai/docs/install/) · [ort](https://github.com/pykeio/ort) |
| Models | Provision only in the build/release pipeline. Bundle the model graph, external tensors if used, tokenizer/config, manifest and license/notice files. Pin source commit, backbone assets, exporter versions and transformation recipes. Verify digests and formats on startup before a real inference probe. No user cache discovery, PATH-dependent inference engine or model bootstrap at runtime. Assess installation size, first-launch disk I/O, cold/warm latency and peak RSS on representative Windows hardware. |
| Paths and clipboard | Use LocalAppData for SQLite session storage with DPAPI-protected mapping data and for app-owned WebView data, install resources for model/runtime assets and native save dialogs for exports. Support non-ASCII and long paths within the tested platform settings. Native text copy uses Unicode and file copy uses `CF_HDROP` with completed user-selected output paths. Test paste into Explorer and selected target editors. Text-only clipboard plugins do not satisfy file copy. [Windows known folders](https://learn.microsoft.com/en-us/windows/win32/shell/knownfolderid) · [Windows clipboard formats](https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats) |

Track distribution license notices for bundled Microsoft and model assets separately from Rust crates. Produce an SBOM, sign executable/installer, and verify bundle checksums. Do not let startup fetch any missing prerequisites. Scope first release tests to Windows 11 x64, with any architecture expansion independently qualified.

## Provisional performance objectives

Use an ordinary Windows 11 x64 office PC with 8 GB RAM and no dedicated GPU for M6 performance acceptance. Aim for shell startup in approximately 2 seconds, excluding model initialization, live restoration in approximately 100 ms for typical LLM responses, and peak application memory below 2 GB where practical.

Measure time to an interactive window separately from model-ready time. Measure restoration from input change to visible result, recording debounce and Rust processing separately. In M3, record peak process-tree memory including WebView2 and ONNX Runtime under representative workload. In M6, record latency and memory on the reference configuration. Document synthetic input and dictionary sizes alongside hardware and model details.

## Clean-machine acceptance

Use a clean Windows 11 VM snapshot, standard user, no Python, Node, Rust, Office or model caches for the core run. Test each shipped distribution both with networking blocked and under observation with networking available. Audit application process-tree traffic and listening sockets, including child runtimes. Exercise fixed runtime startup without relying on a machine-wide WebView2 install where feasible. Test restart, package upgrade, uninstall behavior, Unicode paths, clipboard, model/DLL removal, reopening protected sessions and original-file integrity. Use a separate licensed Office VM for open/repair and visual-format checks. Capture only synthetic evidence and record package size, model hash, cold/warm latency and peak memory. Gate every advertised format and distribution independently.

## Construire le ZIP portable Windows x64 depuis WSL

Depuis la racine du dépôt, dans le terminal WSL de RustRover, sur un arbre
qui contient le packaging Windows léger et le worker PDFium de la PR #18 :

Installez LLVM pour Windows x64 sur la machine de build. Le runtime Qwen CPU et, s’il est demandé, le worker CUDA
utilisent la DLL `libclang.dll` à la compilation. Depuis WSL, indiquez son
dossier Windows dans `LIBCLANG_PATH` et transmettez la variable avec
`WSLENV`.

```bash
export LIBCLANG_PATH='C:\Program Files\LLVM\bin'
export WSLENV="${WSLENV:+$WSLENV:}LIBCLANG_PATH/w"
./scripts/build-portable-windows-from-wsl.sh --backend cpu
```

Le lanceur transmet par défaut `C:\Users\bertr\miniforge3\envs\py311_llm\python.exe`
à PowerShell. Sans argument, le build se replie sur `py.exe -3` si ce fichier
est absent. Avec `--python-exe`, passez un chemin Windows absolu entre
apostrophes dans WSL. Si le fichier indiqué est introuvable, le build s’arrête.

```bash
./scripts/build-portable-windows-from-wsl.sh --python-exe 'C:\Users\bertr\miniforge3\envs\py311_llm\python.exe'
```

Le build vérifie que l’interpréteur sélectionné est en version 3.11 ou
supérieure, puis l’utilise pour extraire PDFium et collecter les notices.

Le build est CPU-only par défaut. Utilisez `--backend cuda` pour compiler
le worker facultatif et autoriser le choix CUDA à l’exécution.
Voir [les variantes CPU/CUDA et leur qualification](windows-optional-cuda.md).

Le résultat est `target/portable-windows/build-*/PseudoCraft-Windows-x64-Portable-DEV.zip`.
Git ignore ce dossier. Le script affiche le chemin absolu WSL, la taille en
octets et le SHA-256 du ZIP. Il ne fait aucun envoi à GitHub et ne produit
aucun installateur.

- **WSL** avec interopérabilité Windows active, `pwsh.exe` dans le PATH du terminal, Git, rsync et les utilitaires GNU usuels. Rouvrez le terminal WSL si une installation Windows a modifié le PATH.
- **Hôte de compilation Windows 11 x64** avec PowerShell 7.4+ x64, Node.js 24 x64 avec npm, Rustup avec le toolchain `1.95.0-x86_64-pc-windows-msvc` déjà installé et Python 3.11+.
- **Outils de compilation Windows** avec Ninja dans le PATH Windows, MSVC v143 x64/x86, un SDK Windows x64 complet, les DLL VC143 x64 et le compilateur Windows .NET Framework x64 `csc.exe`. Visual Studio Community 2026 peut fournir le toolset via le composant MSVC v143 x64/x86 de Visual Studio Installer. Le script vérifie les chemins des en-têtes et bibliothèques, puis transmet le même toolset aux compilateurs C et C++, à l’hôte CUDA et au linker Rust. Le lanceur lit les versions des DLL VC143 de l’installation.
- **Espace disque et réseau de build** pour la compilation Rust, les dépendances verrouillées et les actifs HTTPS épinglés. Le dossier temporaire Windows doit être accessible en écriture depuis WSL sur un lecteur Windows local.

Le script copie les fichiers suivis présents et les fichiers non suivis
non ignorés dans un nouveau dossier temporaire Windows. Enregistrez vos
modifications avant le lancement et attendez la fin de la copie avant de
modifier des fichiers ou de changer de branche. Cette copie donne à
`npm.cmd` un répertoire de travail sur un lecteur local et isole les
fichiers générés de l’arbre WSL.

Le build réutilise la chaîne Windows MSVC du workflow expérimental.
Il compile le worker avec `windows-confined` et le CRT statique, intègre son
empreinte dans le build Tauri, vérifie les actifs PDFium et ONNX Runtime,
collecte les notices, construit le lanceur et contrôle les imports PE.
Il utilise les scripts existants pour assembler le ZIP et compare les
fichiers archivés à l’assemblage par SHA-256. Le ZIP de développement ne
remplace pas les tests IPC sous LPAC, la vérification conjointe ZIP/Setup
du CI ni la qualification Windows 11 sur machine propre.
Le workflow de référence utilise l’image `windows-2022`. Pour reproduire
ce périmètre de validation, relancez le workflow sur cette image.
[Workflow Windows expérimental](../.github/workflows/windows-experimental.yml)

Sur le **poste cible Windows 11 x64**, extrayez le ZIP complet sur un
lecteur local et ouvrez `PseudoCraft.exe` à sa racine. Le lanceur vérifie
les runtimes Visual C++ x64 et WebView2 Evergreen déjà installés. Le ZIP
ne contient ni DLL redistribuable Visual C++ ni installateur WebView2.
[Guide de validation Windows](windows-light-validation.md)

## Publier une version

La mise à jour automatique n’installe que ce qui est signé par la clé du
propriétaire. La publication reste soumise à la qualification et à
l’accord explicite prévus dans `AGENTS.md`.

### La clé, une seule fois

Sur la machine du propriétaire, dans un dossier hors du dépôt :

```bash
scripts/sign-release.sh creer-cle <dossier hors dépôt>/pseudocraft-release.key
```

Choisissez un mot de passe fort. Sauvegardez le fichier de la clé sur deux
supports hors ligne, le mot de passe à part. Copiez la clé publique affichée
(64 caractères) dans `apps/desktop/src-tauri/update-public-key.txt`, à la
place de `absente`, par le circuit normal de revue. Ne copiez jamais la clé
privée dans le dépôt, sur GitHub ou dans un message. Tant que le fichier
contient `absente`, la mise à jour est indisponible et `--release` refuse de
construire.

Si la clé ou son mot de passe est perdu, aucune version ne peut plus être
signée pour les copies installées : il faut publier une version avec une
nouvelle clé publique, que chacun installe à la main. Pour changer de clé
tant que l’ancienne est disponible, publiez une version qui contient la
nouvelle clé publique, signée avec l’ancienne. Si la clé est volée, faites
de même sans attendre et prévenez les utilisateurs.

### Chaque version

1. Mettez la version à jour (`tauri.conf.json`, `package.json`,
   `package-lock.json`, `Cargo.toml` de l’application, `Cargo.lock`), le
   `LISEZ-MOI` et `MODELS.md`.
2. Sur un arbre Git propre : `./scripts/build-portable-windows-from-wsl.sh --names --release`.
   Le ZIP et son `.sha256` sont dans `target/portable-windows/build-*/`.
3. Signez : `scripts/sign-release.sh signer <zip> <clé privée>`. La
   description `PseudoCraft-X.Y.Z-update.json` et sa signature `.sig` sont
   créées à côté du ZIP.
4. Vérifiez : `scripts/sign-release.sh verifier <zip>`, avec la clé
   publique du dépôt.
5. Créez sur GitHub un **brouillon** de release, étiquette exacte `vX.Y.Z`,
   et joignez les quatre fichiers : ZIP, `.sha256`, `-update.json` et
   `-update.json.sig`. Ne les renommez pas.
6. Quand les quatre sont présents, publiez la release, sans la marquer
   comme préversion. L’application ignore les brouillons, les préversions et
   les releases incomplètes. Elle lit les 100 releases les plus récentes du
   dépôt, celles des modèles comprises.

## Essayer la mise à jour sans publier

La fonction Cargo `update-trial`, jamais publiée, remplace GitHub par un
serveur sur `127.0.0.1` et la clé du dépôt par une clé jetable. `--release`
la refuse. La version d’essai utilise les mêmes dossiers, réglages et
modèles que PseudoCraft : faites l’essai avec des données synthétiques, de
préférence sur un compte Windows de test.

```bash
scripts/update-trial.sh cle ~/essai-mise-a-jour            # affiche la clé publique d’essai
./scripts/build-portable-windows-from-wsl.sh --names \
    --update-trial http://127.0.0.1:8765 <clé publique> --trial-version 0.2.0
./scripts/build-portable-windows-from-wsl.sh --names \
    --update-trial http://127.0.0.1:8765 <clé publique> --trial-version 0.2.1
```

La version n’est changée que dans la copie temporaire du build. Extrayez le
ZIP 0.2.0 dans un dossier Windows modifiable, puis servez le ZIP 0.2.1
depuis WSL :

```bash
scripts/update-trial.sh servir ~/essai-mise-a-jour target/portable-windows/ESSAI-MISE-A-JOUR-0.2.1-*/PseudoCraft-0.2.1-Windows-x64.zip
```

Ouvrez `PseudoCraft.exe`, cliquez sur **Mettre à jour**, fermez puis
relancez. Les options `--hors-ligne`, `--zip-altere`, `--signature-fausse`
(aucune version n’est alors proposée) et `--lent` (environ une minute, pour
annuler ou fermer en cours) simulent les échecs. Le port se change avec
`--port`, à la construction comme au service. Windows atteint le serveur de
WSL par `localhostForwarding`, actif par défaut. Supprimez ensuite le
dossier d’essai : sa version ne demande ses mises à jour qu’à ce serveur.

## Experimental Windows TXT build

A separate Windows workflow builds the TXT experimental variant on relevant pushes and manual dispatch. It uses the same verified ONNX Runtime and Visual C++ files in `PseudoCraft-Windows-x64-Portable.zip` and `PseudoCraft-Windows-x64-Setup.exe`. Both packages automatically provision the per-user GLiNER and OCR caches at startup. Public builds check anonymous access to the pinned GLiNER release. Verified caches are reused offline across compatible upgrades. [M3B build and provisioning](milestones/M3B-tasks.md) · [OCR models and pins](milestones/M5D-ocr-preview.md)

For M4, run the pinned-model integration test with `PSEUDOCRAFT_ASSETS_TEST` pointing to a test fixture containing the verified model files and ONNX Runtime. Run the cache integration test with `PSEUDOCRAFT_MODEL_ARCHIVE_TEST` pointing to the verified release archive. Both tests are ignored during ordinary CI runs. Use the exact candidate for native review, durable export and historical restoration. Record both distribution hashes. [C01E qualification report](milestones/C01E-qualification.md) · [Windows checklist](milestones/C01E-validation.md)
