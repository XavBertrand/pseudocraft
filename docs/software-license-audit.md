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
