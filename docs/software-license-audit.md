# Audit des licences logicielles avant un choix de MPL-2.0

**4 décembre 2026.** Arbre audité : `939b52e` (PR #18). Les deux
paquets Windows examinés proviennent du [run 47383991187](https://github.com/XavBertrand/pseudocraft/actions/runs/47383991187),
commit applicatif `6b8d26f` ; entre ces deux commits, seuls le rapport sur
les modèles, LICENSE et le README ont changé. Cet audit ne choisit pas de
licence, ne republie aucun artefact et n’est pas un avis juridique.

## Verdict

**MPL-2.0 est un choix envisageable pour les fichiers dont PseudoCraft
détient les droits. Les distributions Windows auditées ne sont toutefois
pas prêtes à être déclarées conformes.** Aucun copyleft fort obligatoire
n’a été identifié dans le graphe Rust/JS du produit Windows ; la lacune
concrète se situe dans les paquets : notices de dépendances intégrées
incomplètes, avis BSD spécifiques des polices Foxit et CMaps Adobe absents,
et pas d'indication explicite vers la source MPL d’`option-ext`. Ceci vaut
déjà pour la distribution actuelle et n’est pas causé par un futur choix
MPL. Certains éléments natifs Microsoft restent soumis à leurs propres
conditions.

## Ajout du 24 décembre 2026 : lecteur DOCX

La crate `anonym-docx` ajoute au verrou `craft-zip`, `craft-xml`, `zip` 9.10.1,
`quick-xml` 0.41.0 et quelques transitives, toutes sous licences permissives
(lignes ajoutées à [l’inventaire Rust](license-audit/rust.tsv), sans refaire les
comptes ci-dessous). Depuis le raccordement, `anonym-service` en dépend : ces
paquets sont dans le graphe Windows des variantes `experimental` et
`names-dictionary`, et leurs notices sont à joindre à la prochaine
distribution. `zip` 9.10.1 n’active que DEFLATE ; il coexiste avec le `zip`
4.6.1 de l’application, `craft-zip` imposant la version 9. `nix` et
`cfg_aliases` sont verrouillés sans entrer dans le graphe Windows.

## Ajout du 28 décembre 2026 : décodage audio

La crate `anonym-audio` ajoute au verrou `symphonia` 0.6.1 et ses huit
sous-crates (**MPL-2.0**), `extended` (MIT), `lazy_static` et `regex-lite`
(MIT ou Apache-2.0) ; les autres dépendances étaient déjà inventoriées (lignes
ajoutées à [l’inventaire Rust](license-audit/rust.tsv), sans refaire les comptes
ci-dessous). `symphonia` est utilisée sans modification, avec les seuls lecteurs
AAC, MP4, MP3, WAV et PCM. Elle n’est liée qu’aux constructions faites avec la
fonction `audio`, désactivée par défaut. Une distribution qui l’active doit
joindre le texte de la MPL-2.0 et indiquer où obtenir ses sources.

## Ajout du 28 décembre 2026 : processus de transcription

`crates/audio-worker` (verrou séparé, lié à aucun paquet publié) ajoute
`transcribe-cpp`, `transcribe-cpp-sys` et `transcribe-cpp-types` 0.6.0 (**MIT**),
qui compilent `ggml` et `miniz` (MIT) dans l’exécutable, CPU seul. Les fichiers
Apache-2.0 du paquet source appartiennent aux moteurs SYCL et OpenVINO, non
compilés. La distribution devra joindre ces notices, ainsi que celles des
modèles (CC-BY-4.0 pour Parakeet Ultra, OpenMDW-1.1 pour Nemotron).

## 1. Inventaire verrouillé et méthode

| Inventaire | Résultat et périmètre |
| --- | --- |
| [Rust : 712 identités de paquets](license-audit/rust.tsv) | Dédupliquées par nom, version et source sur cinq Cargo.lock : application, worker PDFium, confinement, outils de recherche M5B/M5D. Relation directe annotée par crate du projet et type d’arête résolue (normal/build/dev). 322 identités (dont cinq internes) dans le graphe Windows normal ; 411 (internes incluses) avec les dépendances de build et proc-macros. Le reste est verrouillé sans constituer une preuve de livraison. |
| [JS/TS : 257 entrées verrouillées](license-audit/javascript.tsv) | 4 dépendances directes de production, 11 directes de développement. 5 entrées dans le graphe npm de production, dont `scheduler` transitif. Les 252 autres comprennent l’outillage, les tests et les variantes natives du frontend pour d’autres plateformes. |
| [Modèles séparés](model-license-audit.md) | Les poids ne sont ni statiquement liés, ni livrés dans le ZIP applicatif ou le Setup. Leurs licences et obligations sont traitées dans un audit distinct. |

Méthode : Cargo.lock + `cargo metadata --locked --format-version 1` pour
les manifestes principaux et de recherche, avec `--all-features` pour
compléter les licences du workspace et quelques manifestes de registre
lus hors graphe. Pour les deux exécutables de production, `cargo tree
--locked --target x86_64-pc-windows-msvc -e normal,build` puis
`-e normal,no-proc-macro` ; cible `-p anonymapp --features experimental`
pour l’app, et `--manifest-path crates/pdfium-worker/Cargo.toml --features
windows-confined` pour le worker. C’est une mesure de résolution, pas une
preuve que chaque symbole a survécu à l’édition des liens. Les lignes
`OR` sont des choix et les lignes `AND` cumulent les conditions ; les anciennes
déclarations avec une barre oblique ont été conservées telles quelles.
Pour le frontend : les chemins, versions, licences et options de
`package-lock.json`, puis vérification des fichiers de licence des
paquets frontend utilisés. Les sorties de build qui reproduisent du
code ou des données, notamment le CSS Tailwind, ne doivent pas être
écartées parce que leur outil figure dans les dépendances dev.

### Résultats Rust et JS qui influent sur la distribution

- Tauri/Wry, OCRS (code), RTen, PDFCraft, Hayro et la majorité des crates
  offrent MIT et/ou Apache-2.0 ; les notices de copyright et exclusions
  de garantie ne sont pas remplacées par une licence racine. Le moteur
  OCR est constitué de crates Rust et d’inférence ONNX ; aucun Tesseract,
  PaddlePaddle Runtime ou Python n’a été trouvé dans les paquets. Les
  poids Paddle utilisés séparément ne sont pas le runtime Paddle.
- `option-ext` **0.2.0, MPL-2.0**, est dans le graphe Windows normal
  via `dirs`. Joindre son texte de licence et indiquer comment obtenir
  le [source exact](https://crates.io/crates/option-ext/0.2.0), même si le
  code PseudoCraft est finalement MIT ou Apache. Dans ce périmètre
  Windows, `cssparser`, `cssparser-macros`, `dtoa-short` et
  `selectors` sont dans le graphe de build, pas dans le graphe normal.
  Pour une future livraison sur une autre cible, refaire le tri.
- Unicode et les jeux de données de confiance ne doivent pas disparaître
  d’une notice générée : notamment Unicode-3.0 et
  `webpki-roots` CDLA-Permissive-2.0. Pour les variantes avec `AND`,
  vérifier les deux textes. Les deux versions de `r-efi` ont une option
  LGPL mais aussi des options permissives et sont hors graphe Windows
  du produit ; ce n’est pas une dépendance LGPL imposée.
- SQLite est compilé avec `bundled` (code SQLite déclaré du
  [domaine public](https://www.sqlite.org/copyright.html), bindings MIT).
  Les bindings `onig_sys` MIT contiennent du C Oniguruma avec sa propre
  notice : conserver le `COPYING` de la version vendue. Appliquer le
  même contrôle aux sources natives ou de données incluses par les
  autres crates plutôt que de se fonder seulement sur leur champ SPDX.
- Frontend : React, React DOM, Scheduler et Tailwind (le CSS importé)
  sont MIT ; l’API Tauri offre MIT ou Apache-2.0 ; Lucide est ISC et
  son fichier upstream inclut aussi l’attribution de Feather sous MIT.
  Aucun GPL imposé n’a été isolé dans ce périmètre ; les entrées npm MPL
  du lock appartiennent au graphe dev. Ne pas traiter les simples
  bannières minifiées éventuelles comme une notice exhaustive.

## 2. Code repris et ressources embarquées

Les manifests épinglent [PDFCraft `a3d4c3c`](https://github.com/storytold/pdfcraft/blob/a3d4c3c38e909c13173439542df486e1eaa4816e/Cargo.toml)
et [Craft-libs `6afe03f`](https://github.com/storytold/craft-libs/blob/6afe03f5b6de3c288ddcd3dbf0bb0320a2b20ca8/Cargo.toml)
sous MIT ou Apache-2.0 pour leur code de workspace. `lopdf` vendorié
reste MIT ; Vello et Hayro MIT ou Apache-2.0. Les deux dépôts portent
leurs textes ; conserver les avis propres aux fichiers ou crates
effectivement utilisés. Les dépendances et ressources ainsi importées
ne deviennent pas MPL par le choix d'une licence pour le code propre.

Le graphe de production active `embed-fonts` et `embed-cmaps`. Une
comparaison octet par octet dans l’exécutable récupéré confirme **les
14 polices Foxit de substitution** et **`cmaps.brotli` d’Adobe** aux
révisions ci-dessus ; leur [attribution amont](https://github.com/storytold/pdfcraft/blob/a3d4c3c38e909c13173439542df486e1eaa4816e/ATTRIBUTION.toml)
est BSD-3-Clause et distincte de celle du code. Ni `LICENSE_FOXIT` ni
le texte spécifique des CMaps Adobe n’ont été identifiés dans les
notices livrées. Le profil ICC `CGATS001Compat-v2-micro.icc`, CC0, est
également présent dans l’EXE. Ne pas étendre cette conclusion à toute
la collection typographique amont : le catalogue facultatif du build
PDFCraft n’est pas activé dans le workflow audité.

L’export PDF côté service référence
[DejaVu Sans et sa notice](../crates/anonym-service/assets/fonts/DejaVu-NOTICE.txt)
(licence de fonte Bitstream Vera/DejaVu, non MPL ; le paragraphe GPL
du fichier est pour les fichiers de packaging Debian). La police
complète n’a pas été retrouvée par recherche de ses octets dans
l’EXE livré, et la notice n’est pas dans les paquets. Il ne faut donc
pas déclarer ce binaire non conforme **au titre de DejaVu** sur la
seule présence de `include_bytes!` dans le code. Conserver la notice
dans la distribution source et l’inclure pour toute variante qui livre
la fonte ou permet de l’incorporer dans des PDF. Les polices système
référencées par CSS ne sont pas des fichiers livrés.

Le dépôt référence l’ancien projet Python AnonymApp dans sa
[traçabilité](requirements-traceability.md). Les verrous et le contenu
public ne prouvent pas qu’un fragment, jeu de données ou motif de ce
projet a été copié sous une licence transférable. Avant d’ajouter des
en-têtes MPL, confirmer la provenance et les droits des éventuels
fragments repris ; n’appliquer aucun en-tête global aux sources tierces,
aux fixtures ou aux polices.

## 3. Vérification du ZIP et du Setup, sans les exécuter

J’ai téléchargé [le ZIP](https://github.com/XavBertrand/pseudocraft/actions/runs/47383991187/artifacts/15869172298)
et [le Setup](https://github.com/XavBertrand/pseudocraft/actions/runs/47383991187/artifacts/15868646618),
vérifié les SHA-256 publiés par Actions et extrait statiquement la
charge NSIS. Toutes les lignes de `SHA256SUMS` du ZIP passent. Les
six fichiers sous `assets/`, les **41 notices** sous `licenses/`,
les quatre DLL CRT et l’exécutable applicatif sont identiques dans
les deux charges utiles. La présence d'un dossier de notices ne prouve
pas que tous les composants intégrés sont couverts.

| Composant | Vérification et reste à faire |
| --- | --- |
| **PDFium 159.0.8149.0**, roue x64 pypdfium2 5.15.2 | `assets/pdfium.dll` vérifie le pin `42d87f68…`. Les deux paquets contiennent les `BUILD_LICENSES` et `LICENSES` recopiés de la roue : [PDFium BSD-3-Clause](https://pdfium.googlesource.com/pdfium/+/refs/heads/chromium/8149/LICENSE), autres avis (FreeType sous option FTL, ICU, JPEG, OpenJPEG, etc.). Les notices Linux/musl, Android et V8/XFA présentes dans le dossier ne prouvent pas qu’un binaire Windows donné incorpore ces variantes ; ne pas déduire une obligation GPL à partir du texte musl ou des scripts ICU distribués par précaution. Les avis PDFium de la DLL ne couvrent pas par eux-mêmes la copie Hayro indépendante des ressources Foxit/Adobe dans l’EXE. |
| **ONNX Runtime 1.24.3 CPU** | `onnxruntime.dll` et `onnxruntime_providers_shared.dll` correspondent aux SHA du [manifeste](../tools/m2/runtime-assets.json). [MIT Microsoft](https://github.com/microsoft/onnxruntime/blob/main/LICENSE) et `assets/ThirdPartyNotices.txt` sont livrés, y compris les conditions tierces et le mécanisme de source indiqué par Microsoft. Le fichier contient Eigen MPL et des mentions LGPL/Intel. La DLL contient un symbole RTTI Eigen et l’identifiant de build ONNX Runtime `3a728b7506` ; cela confirme la présence d’Eigen, pas celle des autres composants simplement cités. Le texte de Microsoft donne un moyen générique de demander la source ; l’accès effectif à la révision exacte d’Eigen n’a pas été vérifié. Confirmer l’inventaire effectivement lié et documenter la source exacte des composants MPL/LGPL concernés ; conserver les avis et droits applicables. |
| **MSVC/CRT** | Les quatre DLL Microsoft app-local sont présentes dans les deux paquets : `msvcp140{,_1}.dll`, `vcruntime140{,_1}.dll`. La CI exige des signatures valides et des DLL x64 ; `Microsoft-CRT.txt` est présent. La [liste REDIST](https://learn.microsoft.com/en-us/visualstudio/releases/2022/redistribution) documente la provenance par famille. Vérifier aussi les conditions de l’édition Visual Studio effectivement utilisée et du canal de redistribution, y compris la portée du CRT statique du worker ; le fichier de notice seul ne démontre pas ces droits. |
| **WebView2 Evergreen** | Le ZIP s’appuie sur le runtime du système et ne contient pas l’installeur. Le Setup contient le Standalone Installer de Microsoft (294 666 976 octets, SHA `e5b687c6ac28691e4d367f2f697e702f387cac7d41c3eacb28a81af1661ad81b`). La ressource PE de l’updater indique `1.3.323.19` : ce n’est pas la version du moteur. [Microsoft documente l’intégration hors ligne](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution#offline-deployment). Conserver le composant séparé, ses termes et mentions ; suivre la provenance et vérifier la signature et les conditions exactes de cet installeur et du loader utilisé avant publication. Contrôle statique seulement, pas d’exécution de l’EULA ni de vérification Authenticode locale. |
| **Stub et plugins NSIS, Setup seul** | L’archive contient un stub LZMA et les plugins `System.dll`, `nsDialogs.dll`, `StartMenu.dll` et `nsis_tauri_utils.dll`. [NSIS](https://nsis.sourceforge.io/License) est principalement zlib/libpng, module LZMA avec exception de liaison ; [Tauri NSIS utils](https://github.com/tauri-apps/nsis-tauri-utils) est MIT/Apache. Établir la correspondance des binaires avec leurs versions et notices exactes. Aucun dossier de notices spécifiques de l’installateur n’a été trouvé dans sa charge. Cela ne transforme pas le code installé en code sous licence du stub. |
| **Application Rust/JS et ressources intégrées** | Aucun inventaire général de redistribution avec textes/copyrights Rust et frontend, aucun avis spécifique Foxit/CMaps Adobe ni indication relative à la source `option-ext` n’a été trouvé dans les fichiers livrés. Les notices modèles présentes ne les remplacent pas ; la ligne DejaVu reste conditionnelle pour ce candidat. |

## 4. Choix de licence et ordre de mise en conformité

| Licence envisagée pour le code propre | Effet et compatibilité pratique |
| --- | --- |
| **MPL-2.0** | Copyleft au niveau des fichiers : les fichiers couverts et leurs modifications distribuées restent disponibles sous MPL, sans étendre automatiquement cette licence aux fichiers séparés d’un ensemble plus large. Les §§3.1–3.4 imposent les avis, les droits sur la source et, pour l’exécutable, une indication durable et exacte de la manière d’obtenir la source correspondante. C’est le choix que je privilégierais si l’objectif est que les modifications aux fichiers PseudoCraft restent ouvertes. |
| **MIT** | Choix permissif simple (avis à préserver), sans clause de brevet explicite dans le texte. Ne supprime aucune obligation des composants tiers ni celle d’accès aux sources MPL effectivement distribuées. |
| **Apache-2.0** | Choix permissif avec concession de brevets et conditions de redistribution plus explicites, notamment pour notices et modifications. Compatible avec les composants permissifs recensés conservant leurs mentions, et coexistence possible avec le MPL des fichiers tiers. Apache-2.0 est compatible avec GPLv3, pas avec GPLv2-only selon la FSF/ASF. |
| **GPL-3.0** | Copyleft plus étendu si le logiciel forme un tout combiné. La voie de licence secondaire MPL §3.3 est conditionnelle ; vérifier l’absence de déclaration d’incompatibilité (Exhibit B) et ne pas supposer que le simple lien dynamique ou une séparation de fichiers suffit. Les binaires et conditions Microsoft ainsi que la source correspondante et les exceptions système demanderaient un examen plus poussé. Pas mon choix par défaut ici. |

Références : [texte MPL-2.0](https://www.mozilla.org/en-US/MPL/2.0/),
[FAQ Mozilla](https://www.mozilla.org/en-US/MPL/2.0/FAQ/),
[combinaison MPL/GPL](https://www.mozilla.org/en-US/MPL/2.0/combining-mpl-and-gpl/),
[Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0),
[GPLv3](https://www.gnu.org/licenses/gpl-3.0.html) et
[compatibilité Apache/GPL selon l’ASF](https://www.apache.org/licenses/GPL-compatibility.html).

Avant une diffusion publique en binaire :

1. Livrer dans les deux charges un inventaire de redistribution lisible
   **et les textes/copyrights applicables**, dont Foxit et Adobe, les
   notices Rust et npm réellement incluses et les ressources natives
   ou de données. Le TSV de cet audit est un inventaire, pas une
   liasse de notices à lui seul.
2. Ajouter un accès source versionné pour `option-ext` et les éventuels
   composants MPL confirmés du runtime. Si MPL est adopté pour le code
   propre, fournir aussi le texte, les en-têtes/scope choisis et le lien
   vers la source exacte du prochain binaire ; ne pas limiter les
   droits sur les sources ni ceux portant sur les modèles.
3. Vérifier et consigner les conditions REDIST/loader/WebView2 exactes
   et les versions/conditions du stub et des plugins NSIS. Qualifier
   la provenance du code repris avant d’y apposer une licence.
4. Reconstruire puis réextraire les deux artefacts. Faire vérifier en CI
   la présence des notices, les liens de source et les mêmes SHA
   dans les deux paquets.

Aucun de ces changements de licence, de packaging ou d’exécution
n’est appliqué par cet audit.

## 5. Correctifs de packaging et décision de redistribution

La PR met en œuvre la collecte des notices au moment du build, sans changement
du code applicatif, des modèles, des moteurs ou du confinement. Les notices
Rust et npm proviennent des versions verrouillées ; pour les crates qui ne
les mettent pas dans leur archive, la collecte emploie les fichiers du dépôt
amont au commit de publication avec SHA-256 épinglé. Le ZIP et le Setup
reçoivent la même arborescence `licenses/distribution/`. L’index indique
la provenance et les éventuels avis encore introuvables. Le contrôle CI
réextrait les deux charges sans exécuter le Setup, compare tous les SHA-256
des notices au dossier de staging et publie le relevé, pas les binaires
tant que la redistribution est bloquée.

### Droits des ressources vérifiés

- **Foxit :** les 14 PFB de Hayro ont été comparés octet par octet aux
  tableaux C++ [du PDFium officiel à 2b675cf](https://pdfium.googlesource.com/pdfium/+/2b675cf15ab4b68bf1ed4e0511ba2479e11f1605/core/fxge/fontdata/chromefontdata/).
  Les fichiers source identifient le copyright Foxit. Les
  [conditions BSD reprises avec les PFB](https://github.com/storytold/craft-libs/blob/6afe03f5b6de3c288ddcd3dbf0bb0320a2b20ca8/vendor/hayro-interpret/assets/LICENSE_FOXIT)
  autorisent la redistribution source et binaire avec ou sans modification,
  sous conservation du copyright, des conditions et de l’exclusion de
  garantie, sans implication d’approbation. La notice complète et
  l’attribution Foxit/PDFium sont maintenant collectées.
- **Adobe :** le blob de 250 740 octets a le SHA-256
  `ddf37af521d904d5646c2fc37b2e912dc1b56f0d210190b61f598154758e46`.
  L’inventaire décompressé donne 61 tables prédéfinies et quatre tables
  Adobe UCS2 (CNS1, GB1, Japan1, Korea1) ; Adobe-KR est dans le dépôt
  générateur, pas dans le blob. La
  [licence Adobe des CMaps](https://github.com/adobe-type-tools/cmap-resources/blob/f5cf3bca7fdfeaceb77aa82847e974f2306c20b4/LICENSE.md)
  et [celle de mapping-resources-pdf](https://github.com/adobe-type-tools/mapping-resources-pdf/blob/2dd5e53fb74a01718b9dfd448a0d1cce6fff2aa5/LICENSE.txt)
  autorisent la copie et la redistribution, y compris binaire et
  transformée par compression, aux conditions BSD analogues. Le texte,
  les copyrights applicables et le lien vers le générateur sont conservés.
- **option-ext 0.2.0 :** le texte MPL et le fichier source `.crate`
  exact sont livrés ; le SHA-256 de Cargo.lock
  `04744f49eae99ab78e0d5c0b603ab218f515ea8cfe5a456d7629ad883a3b6e7d`
  est vérifié lors de l’assemblage. Le destinataire peut accéder aux
  sources localement sans compilation ni compte, ou via le lien amont.

- **Eigen dans ONNX Runtime :** l’identifiant du binaire Microsoft et
  le manifeste NuGet corroborent le commit ORT. Le pipeline Windows
  CPU à cette révision utilise vcpkg et épingle Eigen à `1d8b82b` ;
  aucune rustine de code Eigen n’est appliquée par ce port (uniquement
  un renommage de fichier de configuration CMake et les options du build).
  [La source exacte et le SHA-256 de son archive vérifiée](../tools/m3b/licenses/WINDOWS-NATIVE-SOURCES.md)
  sont indiqués dans les paquets, sans réutiliser les patches s390x de
  l’autre chemin de build. Les notices et l’offre de source Microsoft
  pour les autres composants natifs de la roue sont conservées.

### Points bloquants avant diffusion

- **Redistribuables Visual Studio/CRT :** l’image de CI indique Visual
  Studio Enterprise 2022 et fournit les DLL sous REDIST. Le
  [§5 des termes Enterprise/Professional](https://visualstudio.microsoft.com/wp-content/uploads/2021/11/Visual-Studio-2022-Enterprise-Professional-License-EN.docx)
  ne se limite pas à la signature Microsoft ni à la présence dans REDIST :
  établir que le distributeur bénéficie des droits, et que les conditions
  applicables, notamment la protection contractuelle et l’assentiment
  requis du destinataire, sont correctement traitées. Le worker emploie
  aussi le CRT statique. Aucun contrat, choix de licence pour le code propre
  ou changement de prérequis n’est introduit ici.
- **WebView2 :** l’étape de contrôle relève le SHA-256, la version de
  l’installeur et sa signature. Cela ne remplace ni les termes exacts
  de redistribution de l’Evergreen Standalone Installer téléchargé, ni les
  termes du loader. L’avis de confidentialité Microsoft est référencé.
- **NSIS :** l’image de référence fournit NSIS 3.10, Tauri CLI 2.13.0
  référence son plugin 0.6.1, et le fichier Setup inspecté est LZMA.
  Conserver le relevé exact de version et de provenance de la prochaine
  génération et les conditions du stub/plugins. L’exception LZMA permet
  la liaison mais ne dispense pas de l’obligation d’accès à la source du
  module CPL. Le pointeur vers les sources et les termes est livré ; la
  correspondance complète des binaires est encore à attester.

Ce blocage concerne **les nouvelles publications d’exécutables**. Il ne
modifie pas les anciennes livraisons, et ne constitue pas un jugement
rétroactif sur les droits de PseudoCraft. Le rapport du contrôle du prochain
build permettra de documenter les paquets effectivement générés, indépendamment
de leur aptitude à la diffusion.

## 6. Qualification ciblée : Visual C++, WebView2 Evergreen et NSIS

**Décision : une distribution hors ligne, éventuellement commerciale, n'est
pas exclue. La publication publique demeure bloquée par les points
contractuels Microsoft ci-dessous.** Cette section précise la qualification
du §5 ; elle ne vaut ni acceptation de contrat, ni autorisation de diffusion.
Les observations binaires se rapportent au [Setup déjà inspecté](https://github.com/XavBertrand/pseudocraft/actions/runs/47383991187/artifacts/15868646618)
et au [journal de son build](https://github.com/XavBertrand/pseudocraft/actions/runs/47383991187/job/145219321005).
Le [candidat avec notices étendues](https://github.com/XavBertrand/pseudocraft/actions/runs/47390486701)
doit être revérifié pour les identités susceptibles de changer, même à code
applicatif identique.

### Visual C++ : séparer le droit de compiler de celui de redistribuer

**Compilation.** Le workflow utilise l'image GitHub hébergée
[x64 Windows Server 2022, win22/20261129.381](https://github.com/actions/runner-images/blob/win22/20261129.381/images/windows/Windows2022-Readme.md),
avec Visual Studio **Enterprise 2022** préinstallé. Cela prouve l'origine
de l'outillage, pas la licence personnelle de l'éditeur de PseudoCraft.
Les [conditions GitHub Actions](https://docs.github.com/en/site-policy/github-terms/github-terms-for-additional-products-and-features#actions)
prévoient le build et la publication du logiciel du dépôt ; je n'y ai pas
trouvé de concession qui transfère à son propriétaire un droit autonome
de redistribuer les binaires propriétaires de l'image. Le fait que le runner
soit gratuit pour un dépôt public n'est pas une preuve de ce droit.

Le [contrat des Build Tools 2022, mise à jour mars 2024](https://visualstudio.microsoft.com/wp-content/uploads/2024/03/Visual-Studio-2022-Diagnostic-Build-Tools-Agent-License_Update-March-2024_EN.docx)
distingue l'utilisation avec une licence Visual Studio applicable
(Community, Professional ou Enterprise) et l'exception sans licence
pour compiler des **dépendances C++ de tiers** sous licence approuvée par
l'OSI et raisonnablement nécessaires. Cette exception n'autorise pas à
supposer que le build de PseudoCraft lui-même est couvert, même si son dépôt
est public. Elle ne donne aucun droit de publier les outils de build.
Voir la [section Visual Studio Build Tools du guide Microsoft](https://www.microsoft.com/licensing/guidance/Visual-Studio#visual-studio-build-tools).
Le contrat définit aussi les machines de build admissibles pour son
propre usage ; cela ne tranche pas les droits attachés à la copie
préinstallée sur un service GitHub. Même une licence personnelle ne
doit pas être présentée comme une autorisation automatique de tout
hébergement ou comme une régularisation rétroactive.

**Distribution.** La [liste REDIST 2022](https://learn.microsoft.com/en-us/visualstudio/releases/2022/redistribution#visual-c-runtime-files)
et le [§5 Enterprise/Professional](https://visualstudio.microsoft.com/wp-content/uploads/2021/11/Visual-Studio-2022-Enterprise-Professional-License-EN.docx)
autorisent le titulaire éligible à distribuer le code objet désigné, avec
l'application qui y ajoute une fonctionnalité principale significative.
Les quatre DLL app-local du candidat sont prises dans
`VC/Redist/MSVC/.../x64/Microsoft.VC143.CRT`, signées par Microsoft et non
modifiées. L'audit inclut aussi le CRT statique du worker : valider la
provenance des bibliothèques liées et les droits sur leur code objet lié ;
la licence ne permet pas de publier des `.lib` séparés. Les conditions
applicables comprennent des termes protecteurs à faire accepter aux
distributeurs et utilisateurs externes et un engagement de
défense/indemnisation dans la portée du contrat (exception pour une
réclamation fondée exclusivement sur le code redistribuable). Ne pas
redistribuer les outils ou runtime preview/debug, ne pas suggérer une
approbation Microsoft, ne pas imposer de licence de type « Excluded
License » au code Microsoft. Ce dernier point ne choisit pas la licence
des fichiers propres à PseudoCraft.

Le [contrat Visual C++ Runtime 2015–2022 destiné à l'installation et à l'usage](https://visualstudio.microsoft.com/wp-content/uploads/2021/09/Visual-C-Runtime-2015-2022-License-1.docx)
n'est **pas** la concession de redistribution du §5. Télécharger
`VC_redist.x64.exe` ou inclure un fichier de notice ne remplace ni cette
concession ni l'acceptation requise.

**À faire par le distributeur avant une publication autonome :**

1. Identifier qui expédie juridiquement le binaire (toi à titre individuel
   ou une société) et quel contrat/quelle édition couvre effectivement son
   utilisation de l'outillage. À titre individuel, pour tes propres
   applications gratuites **ou payantes**, vérifier la clause individuelle
   de [Visual Studio Community 2022](https://visualstudio.microsoft.com/wp-content/uploads/2021/11/Visual-Studio-2022-Community-License-EN.docx)
   et son §5 : cette piste ne nécessite pas d’acheter Enterprise par
   principe. Pour une organisation, vérifier les critères et limites
   de Community ou la licence professionnelle/volume applicable.
2. Si tu veux garder **le runner hébergé** pour les builds distribués,
   faire confirmer par écrit, via le support licence Microsoft ou le
   support GitHub, que ton entité et le montage exact sont couverts.
   Demande précise : « Puis-je redistribuer avec mon application les DLL
   de `VC/Redist` dans l'image GitHub Actions windows-2022 avec VS
   Enterprise préinstallé, et le CRT statique de mon worker ? Quel contrat
   me concède ce droit et quelle acceptation dois-je recueillir ? »
   Joindre le lien du run, les quatre noms de DLL, le worker statique,
   et préciser que l'application pourra être payante. Aucun identifiant
   ni justificatif d'achat ne doit être publié dans le dépôt.
3. Si cette base reste incertaine, la voie initiale la plus simple est
   de **générer le binaire de diffusion sur une machine Windows que
   tu contrôles**, avec Visual Studio 2022 correctement licencié pour
   ton usage (ou des Build Tools dans le cadre effectivement autorisé
   par cette licence), le toolset C++ desktop x64 et le SDK Windows.
   Conserver l'édition, la version, les chemins REDIST et les hashes
   dans le relevé de build. L'assemblage autonome hors ligne ne change
   pas en passant de la CI hébergée à une machine de release admissible.
4. Si tu choisis d'embarquer le CRT, approuver les obligations du
   §5 applicables à ton entité et faire mettre en place une acceptation
   explicite des termes protecteurs **pour les deux canaux** : par
   exemple une étape d'acceptation offline dans le Setup et un portail
   d'acceptation avant téléchargement pour le ZIP. Un lien simple vers
   un fichier de notices ne constitue pas un assentiment constaté.
   Faire valider leur portée, y compris si un tiers distribue le
   paquet. Si tu ne veux pas mettre cette acceptation en place, le
   prérequis Microsoft ou un installateur fourni séparément par l'IT
   est une autre architecture, à qualifier séparément ; le sujet du
   CRT lié statiquement ne disparaît pas automatiquement.

### WebView2 Evergreen : mode hors ligne autorisé en principe, contrat exact à conserver

Le Setup observé contient le **Standalone Installer Evergreen x64**,
issu du [fwlink Microsoft 2124701](https://go.microsoft.com/fwlink/?linkid=2124701),
pas le bootstrapper réseau ni la distribution Fixed Version. L'installeur
intégré faisait 294 666 976 octets, SHA-256
`e5b687c6ac28691e4d367f2f697e702f387cac7d41c3eacb28a81af1661ad81b`.
La version `1.3.323.19` observée est celle de l'**updater**, pas
celle du moteur. Le ZIP utilise le runtime déjà installé. Le lien
Evergreen tourne : sa version actuelle peut différer de l'EXE audité.

Microsoft [documente explicitement l'empaquetage du Standalone Installer
pour les postes hors ligne](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution#offline-deployment).
L'équipe WebView2 [confirme avoir retiré l'ancienne interdiction d'usage
commercial](https://github.com/MicrosoftEdge/WebView2Feedback/issues/907?timeline_page=1) ;
ce message historique ne remplace pas le texte actuel. La
[documentation Microsoft sur les données et SmartScreen](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/data-privacy#smartscreen)
demande un avis aux utilisateurs si SmartScreen reste activé ; distinguer
les diagnostics Microsoft requis et facultatifs du traitement local des
documents. L'installation hors ligne ne signifie pas que le runtime
Evergreen, s'il retrouve Internet, n'a jamais de mises à jour ou de
communications propres à Microsoft.

**Texte Evergreen identifié le 4 décembre 2026.** La transcription
fournie par le distributeur provient de la boîte « Download the Evergreen
WebView2 Runtime Standalone Installer », avec le titre contractuel
« Microsoft Edge WebView2 Runtime » et les sections 8 (mises à jour) et
9 (avis). Ce n'est pas le contrat Fixed Version. Source de consultation :
[page développeur WebView2 de Microsoft](https://developer.microsoft.com/en-us/microsoft-edge/webview2/#download).
Cette transcription est une preuve du texte affiché lors de cette démarche,
pas la preuve d'une acceptation ni de la version exacte du contrat lors
d'un téléchargement CI antérieur.

- **§2(a)–(b) : droit conditionnel, pas d'interdiction commerciale
  générale.** Le droit porte sur le code objet fourni avec une application
  qui apporte une fonctionnalité principale significative. L'acquisition
  doit être directe auprès de Microsoft. Les distributeurs et utilisateurs
  externes doivent accepter des conditions protégeant le code et Microsoft
  au moins autant que le contrat ; un fichier de notice seul ne matérialise
  pas cet accord. Le distributeur doit aussi décider s'il peut assumer
  l'obligation de défense et d'indemnisation, sauf pour une réclamation
  fondée exclusivement sur le code redistribuable non modifié.
- **§2(c) et §4 : restrictions.** Ne pas présenter un installeur Microsoft
  autonome comme une offre PseudoCraft, ni suggérer l'approbation de
  Microsoft. Éviter de livrer aux tiers des sites ou raccourcis Microsoft
  donnant accès au redistribuable en lieu et place d'un Setup conforme
  (§2(c)(iii)). Préserver les avis et les droits des composants tiers ;
  ne pas soumettre le code Microsoft à la licence du code propre de
  PseudoCraft. Le droit spécifique du §2 ne doit pas être lu comme une
  autorisation générale de partage autonome au sens du §4.
- **§5 : AVC.** L'avis vise la portée d'une licence de brevets H.264/AVC,
  pas une interdiction générale de vendre PseudoCraft. Conserver l'avis.
  Si l'application devait exploiter AVC ou diffuser des contenus AVC,
  qualifier séparément les droits de brevet et le scénario ; ne pas
  traiter le §2 comme une concession de ces droits.
- **§3(b), §8 et §9.** Garder SmartScreen et fournir l'avis à tous les
  utilisateurs : WebView2 inclut Microsoft Defender SmartScreen et
  collecte/transmet à Microsoft des informations décrites dans la
  [déclaration de confidentialité Microsoft](https://aka.ms/privacy)
  et le [livre blanc Edge, rubrique SmartScreen](https://learn.microsoft.com/en-us/microsoft-edge/privacy-whitepaper#smartscreen).
  Ne pas promettre un runtime sans aucune communication quand le réseau
  est disponible. Les mises à jour Evergreen viennent de Microsoft ou
  de sources autorisées ; la mention supplémentaire du §9(b) vise les
  utilisateurs de Windows 7/8.1, hors cible Windows 11 de ce candidat.

**Action du distributeur avant une publication autonome :** décider,
pour l'entité qui publie, d'accepter les obligations applicables ; conserver
le texte intégral daté et l'associer au binaire Microsoft intact obtenu
directement (URL d'origine, version, SHA-256 et signature) ; prévoir un
assentiment explicite aux termes protecteurs et un avis SmartScreen
visible avant utilisation. Le Setup hors ligne peut recueillir cet accord
sans réseau ; cela n'est pas implémenté par ce rapport. Conserver séparément
les conditions du loader WebView2 SDK. Pour le ZIP, qui n'embarque pas le
Standalone Installer, distinguer l'usage d'un runtime déjà installé des
droits sur les composants effectivement livrés, dont le loader et le CRT.

**État :** le texte Evergreen n'est plus manquant et la redistribution
avec le Setup est prévue sous conditions. Leur exécution et leur preuve
par le distributeur restent ouvertes, de même que les points CRT/CI et
NSIS exposés dans ce rapport. Le verrou de publication n'est pas levé.
Aucune acceptation n'a été effectuée au nom du distributeur.

### NSIS : conditions documentaires, pas de licence Microsoft à accepter

La trace du build et l'image précédemment identifiées concordent sur
**NSIS 3.10**, installé sur le runner, et non le NSIS 3.13 que Tauri
télécharge en repli s'il ne trouve pas l'outil. [Tauri CLI 2.13.0 et
son bundler](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.13.0/crates/tauri-bundler/src/bundle/windows/nsis/mod.rs)
et [le script NSIS du tag](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.13.0/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi)
expliquent le choix du binaire, du stub Unicode et la compression.
L'extraction statique du Setup confirme **stub x86 Unicode, LZMA solide**
et charge applicative x64. Le mode Evergreen offline n'utilise pas le
plugin réseau NSISdl du chemin bootstrapper.

| Élément effectivement extrait | Origine et conditions |
| --- | --- |
| Stub NSIS et interface, `System.dll`, `nsDialogs.dll`, `StartMenu.dll` | NSIS 3.10, [commit dcc3cbc et COPYING complet](https://github.com/nsis-dev/nsis/blob/dcc3cbce29f380c1883cbae7b2fb78b78132ee3c/COPYING), texte zlib/libpng pour le cœur, nsDialogs et StartMenu. System combine Zlib **et MIT** : sa [routine x86 Call.S](https://github.com/nsis-dev/nsis/blob/dcc3cbce29f380c1883cbae7b2fb78b78132ee3c/Contrib/System/Source/Call.S), [compilée dans ce plugin](https://github.com/nsis-dev/nsis/blob/dcc3cbce29f380c1883cbae7b2fb78b78132ee3c/Contrib/System/SConscript), contient un avis MIT de Thomas Gaugler et des contributeurs NSIS. Le livrer intégralement en plus de COPYING : le candidat de notices précédent ne l'ajoute pas séparément. SHA-256 dans le Setup observé : System `23d618a0…6933d6`, nsDialogs `89a82c48…ca72a912`, StartMenu `e74f4427…a81`. Le modèle Tauri appelle ces plugins de dialogue/installation. |
| Module LZMA du stub | [NSIS](https://nsis.sourceforge.io/License) donne la **CPL 1.0 avec exception LZMA** ([SPDX](https://spdx.org/licenses/LZMA-exception.html)) : elle n'étend pas la CPL au code PseudoCraft simplement lié/emballé. Pour la partie CPL en binaire, conserver la licence/les notices et indiquer comment obtenir les sources exactes, suivant le [§3 CPL](https://opensource.org/license/cpl1-0). La [release source officielle NSIS 3.10](https://sourceforge.net/projects/nsis/files/NSIS%203/3.10/nsis-3.10-src.tar.bz2/download) et le commit ci-dessus sont les pointeurs à livrer ; revalider leur accessibilité et la correspondance au prochain build. Ne pas réutiliser cette source si la CI choisit 3.13. |
| `nsis_tauri_utils.dll` | Plugin x86 Unicode [Tauri 0.6.1, commit 0e7fc3e](https://github.com/tauri-apps/nsis-tauri-utils/tree/0e7fc3e4bb8abef88a58c2f8a0644c75bf4334ab), MIT ou Apache-2.0. SHA-256 du DLL extrait `fc918620b9b0cf5166bf2d341e961c60a10b27161f668225e6bff41e5371a8b9`, paquet de plugin validé par le bundler avant assemblage. Conserver les notices, copyrights et exclusions de garantie de l'amont. |

Cela établit la provenance et les termes du candidat observé, sous
réserve de revalider les versions et avis pour le binaire finalement
diffusé. La licence de l'installateur NSIS n'interdit pas la vente de
l'application. **Aucune acceptation personnelle séparée n'est attendue
pour NSIS** : c'est une obligation de conserver les notices, les sources
accessibles et la preuve de correspondance. Elle ne vaut pas levée
automatique du verrou de publication. Aucun code, packaging, moteur ni
choix de licence de PseudoCraft n'est changé par cette qualification.

## 7. Mise en œuvre du candidat Windows léger

- **Graphe du candidat précédent vérifié sur l’artefact exact** (run
  47383991187) : les imports PE de l’application demandent
  VCRUNTIME140 et VCRUNTIME140_1 avant tout code de l’interface ;
  ONNX Runtime demande ces deux DLL plus MSVCP140 et MSVCP140_1.
  Le worker PDFium et la DLL PDFium n’ont pas d’import direct VC.
  La qualification est rejouée sur les nouveaux PE. L’absence d’import
  direct du worker n’efface pas le CRT statique déjà lié.
- Le ZIP démarre un diagnostic indépendant des deux runtimes et
  l’indication FR/EN précède l’application. Le Setup utilise le même
  diagnostic avant de copier l’application. Les paquets ne contiennent
  plus ni les quatre DLL app-local ni un installateur Microsoft ;
  aucun bootstrapper, téléchargement ou installation de runtime.
  Les liens ouverts par l’utilisateur mènent à la documentation Microsoft.
  Les paquets conservent les DLL locales épinglées PDFium et ONNX Runtime,
  leurs chemins de chargement, le worker LPAC et les notices.
- **Chargeur WebView2 qualifié :** le x64 statique verrouillé par
  webview2-com-sys 0.38.2 correspond octet pour octet au
  [SDK 1.0.3650.58 officiel](https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3650.58).
  Ses conditions BSD-3-Clause et ses notices originales (non traduites)
  sont ajoutées aux deux paquets. Le chargeur livré ne nécessite pas
  l’assentiment ni l’indemnisation du contrat distinct de redistribution
  de l’installateur Evergreen. Le runtime système et SmartScreen restent
  soumis à leurs propres conditions et avis.
- **NSIS :** le paquet de notices ajoute la notice MIT complète de la
  routine x86 de System.dll, séparément de COPYING, du lien vers la
  source LZMA et des notices du plugin Tauri. La provenance du stub
  et la correspondance avec les plugins de la version effectivement
  utilisée restent des éléments du dossier de diffusion.
- **Outillage et CRT statique : blocage conservé.** Le contrat
  d’utilisation GitHub Actions et le fait que Visual Studio soit
  préinstallé ne prouvent pas les droits de cet éditeur sur le code
  objet Microsoft déjà incorporé au worker, ni une acceptation des
  conditions REDIST. Faire confirmer le montage par le titulaire des
  droits ou choisir une machine de release admissible et documenter
  les termes acceptés ; il ne s’agit pas d’une obligation nouvelle
  imposée aux modèles. Aucun droit n’est présumé, aucun code propre
  n’est relicencié. La CI génère les deux paquets pour vérification
  interne et n’en publie que le relevé lorsque ce blocage subsiste.

[Procédure FR/EN et matrice Windows propre / hors ligne](windows-light-validation.md).
Les tests synthétiques du diagnostic et un contrôle sur le runner Windows
n’équivalent pas aux deux VM Windows 11 vierges, avec et sans prérequis, ni
à l’essai interactif déconnecté de l’application. La CI publie un relevé
des tailles et des notices réellement extraites, sans assimiler ce résultat
à l’autorisation de distribuer les exécutables.

## 8. Audit résiduel du candidat léger

Périmètre : Windows 11 x64 ; le nouvel assemblage ne fournit ni VC++
Redistributable, ni installateur ou runtime WebView2 Evergreen. Il faut
distinguer le **droit d'utiliser l’outillage de build** du **droit de
diffuser le code Microsoft effectivement présent dans un binaire**.
La documentation ci-dessous n’est pas une acceptation contractuelle.

### Visual Studio 2022 et runner hébergé

Le [journal du premier candidat léger](https://github.com/XavBertrand/pseudocraft/actions/runs/47394946459/job/145257875349)
identifie l’image [win22/20261129.381](https://github.com/actions/runner-images/blob/win22/20261129.381/images/windows/Windows2022-Readme.md),
VS Enterprise 2022 préinstallé et le plancher VC143 observé
`14.44.35211.0` (version des DLL de référence, pas une identification
de chaque membre statique). Les [termes GitHub Actions](https://docs.github.com/en/site-policy/github-terms/github-terms-for-additional-products-and-features#actions)
prévoient l’usage du service pour créer, tester et publier le logiciel
du dépôt. Ils ne documentent pas, à eux seuls, une concession REDIST
au propriétaire du dépôt. Le [contrat des Build Tools 2022](https://visualstudio.microsoft.com/wp-content/uploads/2024/03/Visual-Studio-2022-Diagnostic-Build-Tools-Agent-License_Update-March-2024_EN.docx),
le [guide Microsoft](https://www.microsoft.com/licensing/guidance/Visual-Studio#visual-studio-build-tools)
et la [licence Community 2022](https://visualstudio.microsoft.com/wp-content/uploads/2021/11/Visual-Studio-2022-Community-License-EN.docx)
décrivent des voies pour un utilisateur éligible. Community permet
notamment à un développeur individuel de travailler sur ses propres
applications gratuites ou payantes, sous ses conditions. L’exception
Build Tools pour certaines dépendances C++ de tiers ne couvre pas
automatiquement le build de l’application elle-même ; elle ne confère
pas un droit général de redistribution.

**À faire confirmer, pas interdit par défaut :** quel contrat couvre
l’éditeur de PseudoCraft qui utilise les binaires produits par VS
Enterprise déjà installé sur un runner GitHub Actions hébergé standard,
y compris la production d’un exécutable destiné à la vente ? Quelle
concession couvre les membres statiques MSVC et Windows SDK effectivement
retenus, et quels termes faut-il faire accepter par les destinataires ?
La mention des objets C++ dans le guide Microsoft ne remplace pas
l’identification de la concession applicable à ce binaire. Fournir
l’image exacte, le dossier de preuve du link, le mode de distribution
léger et l’entité de publication. Les réponses et l’acceptation doivent
être conservées par le distributeur. Ne pas traiter une licence Community
personnelle comme la preuve qu’elle s’étend à la copie Enterprise
préinstallée sur GitHub. À défaut, préparer un build de publication à
partir du même code sur une machine Windows de l’éditeur, avec l’édition,
le toolset et le SDK admissibles et leurs termes enregistrés. Cette voie
clarifie la provenance et le droit d’utiliser les outils ; elle ne
dispense pas de qualifier le code lié ni les conditions de diffusion.
Aucun support ni tiers n’a été contacté dans le cadre de cet audit.

### Worker : empreinte, archives et liaison dynamique

| Élément | Vérifié / limite |
| --- | --- |
| `pseudocraft-pdfium-worker.exe` | Le workflow compile Rust 1.95.0 pour `x86_64-pc-windows-msvc` avec `+crt-static`, et le [code Rust de cette version](https://raw.githubusercontent.com/rust-lang/rust/1.95.0/library/core/src/ffi/mod.rs) désigne `/defaultlib:libcmt`. L’exécutable épinglé du premier candidat léger a pour SHA-256 `9d9d0075e021e9975afd0980377fbb90580099753cb72d96ba0118210e538154`. Le graphe du worker Windows n’annonce pas de dépendance C++ compilée localement. |
| Familles statiques | Microsoft [documente](https://learn.microsoft.com/fr-fr/cpp/c-runtime-library/crt-library-features?view=msvc-170) `libcmt.lib` (initialisation CRT), `libvcruntime.lib` (support du compilateur) et `libucrt.lib` (bibliothèque C universelle) pour cette voie. `libcpmt.lib` correspond à la STL C++ statique : ne pas l’attribuer au worker par analogie. Les archives disponibles et l’absence d’import DLL ne prouvent pas quels objets ont été retenus. |
| Preuve par binaire | Le workflow extrait maintenant les noms des bibliothèques/membres CRT visibles dans la carte de liens du worker effectivement livré, associée à son SHA-256. Une carte ne recense pas nécessairement les éléments inlinés/optimisés ni l’origine juridique de chaque ligne. Compléter si nécessaire par [`/VERBOSE:LIB`](https://learn.microsoft.com/en-us/cpp/build/reference/verbose-print-progress-messages?view=msvc-170) (bibliothèque, objet et symbole résolu) et l’identité des archives MSVC/SDK. Un membre non visible n’est pas prouvé absent. |
| `pdfium.dll` et ONNX Runtime | Binaires amont séparés. Leurs notices et leurs conditions propres restent applicables. La carte ne porte ni sur leur link, ni sur celui de l’EXE principal, du SDK WebView2 statique ou des stubs ; aucune affirmation de « zéro objet Microsoft embarqué » à l’échelle de l’ensemble. |

**Remplacement techniquement possible, non appliqué.** Sur cette cible,
le [mode dynamique Rust](https://doc.rust-lang.org/reference/linkage.html)
sélectionne `msvcrt.lib`, qui peut encore fournir une initialisation
statique, et le binaire peut demander les DLL UCRT / VCRUNTIME fournies
par l’OS et le runtime Microsoft installé. Cela réduirait normalement
le volume de code CRT incorporé dans le worker, sans garantir qu’il n’en
reste absolument aucun et sans résoudre la question de l’outillage.
L’application légère exige déjà VC++ x64 ; le prérequis serait nouveau
pour le **worker pris isolément** (notamment le kit de qualification).
Une copie présente sur l’hôte ne prouve pas qu’elle est accessible au
processus LPAC. Les imports de démarrage arrivent avant le code du
worker : un réglage tardif de recherche de bibliothèques ne suffit pas
à prouver leur provenance. Voir [ordre de recherche Windows](https://learn.microsoft.com/en-us/windows/win32/dlls/dynamic-link-library-search-order).

Gains attendus, pas mesurés : EXE potentiellement plus petit, pages DLL
éventuellement partagées, maintenance de la DLL système indépendante ;
coût possible au démarrage (résolution/initialisation d’imports) et
sensibilité aux versions, aux politiques et aux ACL. Aucun bénéfice de
rendu PDF n’est établi. Il faudrait mesurer démarrage à froid/chaud,
taille et mémoire avec les mêmes PDF synthétiques, et requalifier le
chargement d’images depuis l’emplacement système attendu, le jeton
LPAC, l’IPC réel et tous les refus (prérequis absent/incompatible,
chargement refusé, crash, délai, annulation). Ne pas élargir les
droits ni livrer une DLL de secours pour que le test passe. Aussi
vérifier que le ZIP et le Setup acceptent la version réellement
qualifiée et que le pack préprovisionné reste utilisable hors ligne.
**Recommandation au stade actuel : garder la liaison qualifiée** ;
ne prototyper le mode dynamique qu’après validation, si Microsoft ne
confirme pas les droits ou si ce changement réduit un risque réel.

### Diagnostic : aucune redistribution du Framework

Le lanceur compile uniquement nos sources C#, plus deux constantes de
versions générées localement. `csc.exe` et les assemblies
`System.Windows.Forms`, `System.Drawing` sont des composants fournis
par Windows/.NET Framework ; ni le compilateur, ni les assemblies, ni
l’installateur .NET ne sont copiés dans les paquets. Le lanceur utilise
le [.NET Framework fourni avec Windows 11](https://learn.microsoft.com/fr-fr/dotnet/framework/install/on-windows-and-server)
et les API de Windows. Le code de vérification importe des API système
à l’exécution ; comparer un fichier de version ou vérifier une DLL
de System32 ne redistribue pas la DLL. Pas d’assentiment REDIST distinct
identifié pour **ce lanceur**. Cette conclusion ne règle pas l’usage
de la chaîne MSVC sur le même runner. Le premier candidat a réussi les
tests du diagnostic, mais l’inspection PE supposait à tort un import
natif obligatoire de `mscoree.dll`. Le contrôle actualisé exige une
image CLR x64 IL-only et n’accepte que l’import natif facultatif
`mscoree.dll` ; l’absence d’une table d’import native n’est pas ignorée
pour les autres binaires.

### NSIS 3.10 / LZMA : distinguer avis, source et conditions de vente

Le `COPYING` de la version 3.10 inclut la CPL 1.0, les exclusions,
les avis et l’exception LZMA. S’ajoutent la notice MIT de `System.dll`
x86 et celles de `nsis_tauri_utils` 0.6.1. Le nouveau contrôle lit la
méthode de compression du Setup réellement généré et relève les
empreintes des plugins ; les trois plugins NSIS doivent être
identiques aux fichiers x86 Unicode du NSIS 3.10 installé, et le plugin
Tauri doit correspondre à l’empreinte déjà auditée. Une notice
recopiée du paquet de staging seule ne prouve pas la bonne version
du binaire.

- Le module LZMA lui-même demeure sous CPL ; l’exception n’étend pas
  la CPL à PseudoCraft relié/emballé et ne supprime pas les obligations
  sur le module. Conserver les avis et les droits des destinataires.
  Les paquets incluent les pointeurs vers la [release source officielle
  NSIS 3.10](https://sourceforge.net/projects/nsis/files/NSIS%203/3.10/)
  et [le commit source exact](https://github.com/nsis-dev/nsis/tree/dcc3cbce29f380c1883cbae7b2fb78b78132ee3c).
  En cas de rediffusion du module sous des termes binaires propres, le
  [§3 de la CPL](https://github.com/nsis-dev/nsis/blob/dcc3cbce29f380c1883cbae7b2fb78b78132ee3c/COPYING#L536)
  impose notamment de protéger les autres contributeurs par des
  exclusions, d’attribuer les conditions différentes à l’éditeur et
  d’indiquer comment obtenir la source auprès de celui-ci. La voie
  recommandée : distribuer le module sous sa CPL et l’exception,
  séparément des conditions de PseudoCraft ; conserver aussi une copie
  exacte de la source, disponible aux destinataires, sans dépendre
  d’un lien externe pour la maintenir.
- Le [§4 de la CPL](https://github.com/nsis-dev/nsis/blob/dcc3cbce29f380c1883cbae7b2fb78b78132ee3c/COPYING#L559)
  prévoit, pour une offre commerciale incluant le module, une obligation
  ciblée de défense/indemnisation au profit des autres contributeurs
  pour les actes ou omissions du distributeur ; les réclamations de
  propriété intellectuelle en sont exclues. Ce n’est ni une redevance
  ni une interdiction de vente, ni un point à faire confirmer par
  Microsoft. L’éditeur devra l’évaluer avant vente, et ne pas imposer
  à la partie CPL des conditions propres incompatibles.
- Le dossier documentaire et la source sont identifiés, mais la
  conformité du **dernier Setup** n’est déclarée qu’après lecture
  du relevé de son build ; une commercialisation ajoute la décision
  de l’éditeur au titre du §4. Le verrou de diffusion reste fermé.

### Premier résultat du nouveau relevé CRT

Le [run 47399517080, commit `82b44cd`](https://github.com/XavBertrand/pseudocraft/actions/runs/47399517080/job/145273846266)
confirme **172 entrées bibliothèque:membre distinctes** visibles dans
la carte de liens du worker `5317c8a1eab817d8910ec1fbb120d9b32a144dd9022a8151b6e39ba348f00e6a`,
attribuées à **`libcmt`, `libucrt` et `libvcruntime`**. Aucun membre
`libcpmt` n’a été relevé. Le test IPC du véritable worker confiné, les
tests du diagnostic, les téléchargements OCR et le contrôle PE ont réussi.
Le ZIP et le Setup ont été produits (Tauri indique **15,94 Mio** pour le
Setup, valeur arrondie), mais une erreur de syntaxe du vérificateur a
empêché le relevé exact et la validation finale des deux charges. Ne pas
présenter ce run comme une preuve de conformité ni de bon fonctionnement
du Setup. Le contrôle de syntaxe s’exécute désormais avant compilation ;
les tailles, empreintes et rapports intermédiaires sont collectés à
part de la validation complète. Seules ces preuves, jamais les binaires
sous blocage, peuvent être publiées par ce chemin.

### Mesures et contrôles observés du candidat léger

[Run 47406179910](https://github.com/XavBertrand/pseudocraft/actions/runs/47406179910),
commit `47b5d20` ; [relevés JSON, imports PE et carte CRT](https://github.com/XavBertrand/pseudocraft/actions/runs/47406179910/artifacts/15880802764).
Ces mesures sont celles des fichiers générés, indépendamment du contrôle
final de l’installeur. Référence : run 47383991187.

| Paquet x64 | Référence (octets) | Candidat (octets) | Écart |
| --- | ---: | ---: | ---: |
| ZIP portable | 24 110 144 | 25 407 329 | +1 297 185 (+5,38 %) |
| Setup | 315 373 094 | 16 712 741 | −298 660 353 (−94,70 %) |

- ZIP : `d5ad5fba17ad5f43ca4f3588669cf3087190f585384075bc1d70f9eaa51e4406`.
- Setup : `177de2ccab24c6d5ec464ec271ce83421f9cf7e9367e4b71a7837eb53478ca44`.

Ce run a franchi le contrôle de version NSIS, de compression LZMA et
d’empreintes des quatre plugins. L’inspection statique a ensuite échoué :
le répertoire `licenses/` n’a pas été retrouvé au chemin attendu dans
la charge extraite du Setup. Le hook restaure à présent explicitement
`$INSTDIR`, comme le fait le modèle Tauri avant le hook, plutôt que
d’utiliser un registre NSIS (non résolu par l’extracteur statique).
La correction ne dispense d’aucun contrôle : les notices, empreintes et
le refus réel du Setup en absence de prérequis sont rejoués. Ceci ne
constitue ni un test des deux profils Windows 11 vierges, ni un essai du
bureau hors ligne, ni une autorisation de redistribution. Le retrait des
132 anciens artefacts est documenté par [le run de retrait et ses
preuves](https://github.com/XavBertrand/pseudocraft/actions/runs/47406947658/artifacts/15879263523).

### Qualification CI du paquet Windows léger terminé

[Run 47411174870](https://github.com/XavBertrand/pseudocraft/actions/runs/47411174870), commit `083de9045aa55a739f448b6e7c82d255e35a839e`.
[Preuves JSON, sans exécutables](https://github.com/XavBertrand/pseudocraft/actions/runs/47411174870/artifacts/15884511170).
Runner GitHub hébergé Windows Server 2022, image `win22/20261129.381`.

| Paquet x64 | Référence (octets) | Candidat vérifié (octets) | Écart |
| --- | ---: | ---: | ---: |
| ZIP portable | 24 110 144 | 25 407 377 | +1 297 233 (+5,38 %) |
| Setup | 315 373 094 | 16 708 992 | −298 664 102 (−94,70 %) |

- ZIP SHA-256 : `c0752e66a1bb4b050d28cfc69f5682afd83a7b96a9eee79f38c1f621f1db4e2d`.
- Setup SHA-256 : `7c04ffe3d042539d253fb2e142359e9b888869f89607d0b18242a1238fb5c28b`.

Le contrôle a réextrait les deux charges, retrouvé **723 fichiers
de notices identiques à la préparation** et vérifié la charge
applicative, le diagnostic dans les deux paquets, l’absence des binaires
Microsoft exclus, la compression NSIS et les empreintes des plugins.
L’inspection PE et l’IPC du worker réel ont passé. La carte du worker
confirme 172 entrées bibliothèque:membre distinctes, pour `libcmt`,
`libucrt` et `libvcruntime`. Les 49 tests frontend et le téléchargement
des trois modèles OCR/orientation verrouillés ont passé ; la disponibilité
de GLiNER est contrôlée par une requête HEAD dans ce run, distincte du
téléchargement complet vérifié auparavant.

Le diagnostic a renvoyé **3** sur le runner (au moins un prérequis
non satisfait). Le Setup silencieux a donc testé le refus avant
l’installation et **pas** le parcours d’installation sur une machine
prête. Les cas simulés du diagnostic ont passé ; le parcours interactif
Windows 11 x64 avec runtimes valides, le démarrage du portable sur ce
poste et le traitement complet hors ligne après import des modèles
restent à valider selon le [protocole](windows-light-validation.md).

La preuve de conformité des notices n’est pas une autorisation de
diffuser le code objet statique. Le droit d’utiliser l’outillage hébergé,
la concession de distribution du CRT statique et les éventuelles
conditions d’acceptation doivent encore être confirmés. La clause CPL
applicable à une offre commerciale LZMA reste distincte. Aucun binaire
public ; le [parcours local d’essai](windows-private-validation.md)
reste la voie proposée.

## 9. Listes de noms embarquées (21 décembre 2026)

Le profil expérimental « dictionnaire des noms » embarque deux listes dérivées
de données ouvertes, décrites dans
[LICENSES.md](../crates/anonym-core/data/names/LICENSES.md) :

| Fichier | Source | Licence | Obligation |
| --- | --- | --- | --- |
| `given_names.tsv` | Insee, fichier des prénoms, édition 2025 | Licence Ouverte 2.0 | Mentionner la source et la date de mise à jour |
| `common_words.txt` | Lexique 3.83 | CC BY-SA 4.0 | Attribution ; le fichier dérivé reste sous CC BY-SA 4.0 ; signaler les modifications |
| `function_words.txt` | Lexique 3.83 | CC BY-SA 4.0 | Mêmes obligations que `common_words.txt` |

Le partage à l’identique porte sur `common_words.txt`, `function_words.txt` et
leurs adaptations. Ils sont distribués comme fichiers de données distincts dans le dépôt ; leur inclusion
dans l’exécutable n’a pas fait l’objet d’un avis juridique, à obtenir avant une
diffusion officielle. Le collecteur de notices copie `LICENSES.md` dans la
distribution sous `NAME-LISTS-LICENSES.md`.

Les listes de lieux sont décrites dans
[leur notice](../crates/anonym-core/data/places/LICENSES.md) : communes,
départements, régions et pays viennent du Code officiel géographique de l’Insee
(Licence Ouverte 2.0, mentionner la source et le millésime) ; les abréviations,
institutions et numéros publics sont rédigés pour PseudoCraft. Le collecteur la
copie sous `PLACE-LISTS-LICENSES.md`. Ce point complète l’audit ci-dessus,
qui ne couvrait pas ces données.
