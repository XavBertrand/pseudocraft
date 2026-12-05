# M3B — TXT expérimental sur Windows

La stabilisation du flux TXT et son acceptation Windows se poursuivent en [M4](M4-tasks.md).

## Livré

- Deux exécutables Windows distincts. Le build par défaut reste la démonstration. Le Cargo feature `experimental` sélectionne le moteur Rust TXT et ouvre un espace vide. L’aperçu Vite reste simulé.
- Chargement asynchrone du modèle CPU épinglé avec quatre threads. Un seul moteur est conservé par instance. Les ressources locales sont vérifiées au démarrage, avec les états chargement, prêt et échec. La sélection et le glisser-déposer utilisent la même analyse native sérialisée.
- Revue obligatoire du TXT UTF-8 avant réécriture. Le texte intégral reste transitoire. Les passages surlignés peuvent être exclus. Un passage sélectionné peut être ajouté avec une catégorie. Le backend revalide les plages UTF-8 et les chevauchements.
- Export explicite après revue et vérification inverse. Le moteur exige au moins une substitution. Une session correspond à un seul TXT approuvé et à sa révision de dictionnaire. L’application conserve les octets émis et la révision en mémoire.
- Restauration exacte par dossier sélectionné, surlignage et comptage. Les opérations utilisent la génération de sélection renvoyée par Rust. L’ouverture du dossier et la copie du fichier requièrent un export dont l’identité et les octets sont encore valides. Le dialogue natif de fermeture confirme la perte des dictionnaires.

## Obtenir et lancer

Le workflow **PseudoCraft Windows TXT experimental** produit deux fichiers après un push pertinent ou un lancement manuel. `PseudoCraft-Windows-x64-Portable.zip` contient l’application prête à extraire et `PseudoCraft-Windows-x64-Setup.exe` installe l’application avec NSIS. Tous deux utilisent les mêmes DLL ONNX Runtime vérifiées, redistribuables Visual C++ x64 et notices. `SHA256SUMS` inventorie les fichiers du ZIP. Les fichiers GLiNER sont distribués séparément. [Workflow](../../.github/workflows/windows-experimental.yml)

### Publier une fois les ressources M2

Les révisions épinglées autorisent la redistribution sous Apache 2.0 pour GLiNER et MIT pour mDeBERTa. L’archive conserve les licences, l’attribution, les modifications apportées pour l’export et les manifestes de provenance. Elle contient les cinq fichiers de la provision M2, dont les deux configurations exportées. Créez l’archive depuis le répertoire permanent avec Python 3.11 ou ultérieur sur la machine de préparation. Le script vérifie chaque fichier et reproduit l’empreinte de l’archive enregistrée. [GLiNER épinglé](https://huggingface.co/urchade/gliner_multi_pii-v1/tree/1fcf13e85f4eef5394e1fcd406cf2ca9ea82351d) · [mDeBERTa épinglé](https://huggingface.co/microsoft/mdeberta-v3-base/tree/a0484667b22365f84929a935b5e50a51f71f159d) · [Manifeste de l’archive](../../tools/m3b/model-release.json)

```bash
python3 tools/m3b/prepare-model-release.py \
  "$HOME/.local/share/pseudocraft/models/gliner_multi_pii-v1/1fcf13e85f4eef5394e1fcd406cf2ca9ea82351d" \
  target/model-release
```

Sur le dépôt public PseudoCraft, créez un brouillon avec le tag `model-m2-1fcf13e-aaa003a`, joignez le fichier exact `pseudocraft-gliner-m2-1fcf13e-aaa003a.zip` (1 173 164 465 octets), puis publiez la release. Activez l’immutabilité avant publication si elle est disponible. L’empreinte SHA-256 attendue est `2618396819aecab4f8b9735bb7734455a40539f4e970632ced7634771eb43182`. Vérifiez le lien sans session GitHub et conservez le tag et le fichier pour les versions déjà distribuées. Le workflow exige que l’URL renvoie une réponse de téléchargement sans authentification avant de produire les deux paquets. [Releases immuables](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases) · [Lien de téléchargement épinglé](https://github.com/XavBertrand/pseudocraft/releases/download/model-m2-1fcf13e-aaa003a/pseudocraft-gliner-m2-1fcf13e-aaa003a.zip)

### Lancer sur Windows

Téléchargez l’un des deux fichiers depuis une exécution réussie. Lancez `PseudoCraft-Windows-x64-Setup.exe` pour installer l’application. Avec le paquet portable, extrayez le ZIP complet dans un dossier local puis lancez l’exécutable.

```powershell
.\PseudoCraft-TXT-EXPERIMENTAL.exe
```

Au premier lancement, PseudoCraft télécharge l’archive GitHub si `model.onnx` ou `tokenizer.json` est absent ou corrompu dans `%USERPROFILE%\.pseudocraft\models\gliner`. Il vérifie l’empreinte de l’archive et des fichiers extraits avant installation. L’interface affiche la progression et propose **Réessayer le chargement** en cas d’échec. Prévoyez environ 2,4 Go d’espace libre pour le téléchargement et l’extraction. Le cache vérifié est réutilisé après mise à jour et fonctionne hors ligne. Pour préparer un poste hors ligne ou tester avant l’ouverture du dépôt, copiez les deux fichiers vérifiés de l’archive M2 ou d’un ancien paquet autonome vers ce cache. [Empreintes des fichiers](../../tools/m2/local-model.sha256)

Les paquets ciblent Windows 11 x64 et restent réservés aux données synthétiques. Le portable utilise WebView2 Evergreen système. L’installateur réutilise la configuration NSIS avec installation hors ligne de WebView2 si nécessaire. Pour un assemblage local, le script prend l’exécutable compilé, les DLL et notices ONNX Runtime vérifiées et une nouvelle destination. Il trouve les redistribuables de Visual Studio 2022 ou accepte leur dossier via `-CrtDirectory`. Utilisez `target/experimental-package` comme destination si vous lancez ensuite la commande NSIS du workflow. [Script PowerShell](../../tools/m3b/assemble-experimental.ps1) · [Workflow](../../.github/workflows/windows-experimental.yml) Pour l’assemblage actuel, lancer d’abord `py -3 tools/m3b/collect-distribution-notices.py target/distribution-notices` après l’installation npm, puis passer `-NoticeDirectory target/distribution-notices` au script. Les binaires ne sont pas publiés si la redistribution est bloquée dans l’[audit de licences](../software-license-audit.md).

Pour une compilation native Windows avec les outils de développement du projet, utilisez le profil expérimental depuis `apps/desktop`.

```powershell
npm ci
npm run check:tauri
npm run test
npm run tauri -- build --target x86_64-pc-windows-msvc --features experimental --config src-tauri/tauri.m3b-experimental.conf.json --no-bundle --ci -- --locked
```

## Garanties et limites

Un fichier doit être un TXT UTF-8 d’au plus 1 Mio sur un disque local. Les lecteurs réseau, chemins de périphériques, liens et jonctions sont refusés. Les formats Office restent indisponibles. Les fichiers UTF-8 BOM et CRLF sont préservés. Le dialogue de revue utilise des sélections de texte, ajustables en excluant une détection puis en ajoutant une plage. Le contrôle natif refuse une plage périmée, invalide ou chevauchante. Une revue sans substitution reste ouverte jusqu’à correction ou annulation.

L’application ouvre la source en lecture seule. La boîte d’export propose `<nom source>.anon.txt` dans son dossier. L’export crée et vérifie un fichier temporaire dans le dossier de destination choisi, puis publie par déplacement atomique. Un TXT existant peut être remplacé après confirmation explicite. Les fichiers sources et leurs liens physiques sont protégés. Les fichiers déjà exportés restent à leur emplacement après réinitialisation d’un dossier ou fermeture. La réinitialisation supprime le dictionnaire actif. Le texte collé et sa restauration sont effacés au changement de dossier. Un arrêt brutal au cours de l’export peut laisser le fichier intermédiaire pseudonymisé dans le dossier choisi. Les clics de copie et d’ouverture contrôlent l’identité et le contenu du fichier avant d’appeler Windows. Les formats d’exclusion de l’historique et de la synchronisation sont ajoutés aux opérations de copie par l’application.

Le résultat est une pseudonymisation réversible à contrôler. Les deux omissions complètes de M3A restent des limites connues. Une substitution vérifiée et une revue humaine ne garantissent pas la détection exhaustive. Les réponses modifiées par un LLM ne peuvent être restaurées que pour les clés exactes reconnues. [Résultats M3A](../benchmarks/M3A-hybrid-evaluation.md) · [Exigences de sécurité](../security.md)

## Acceptation Windows 11 x64 à exécuter sur l’exécutable livré

Utilisez un compte standard et des textes inventés. Notez la version de Windows, WebView2, la référence du build, la configuration matérielle et les résultats. Exemple de texte UTF-8 avec BOM et CRLF pour la sélection et le glisser-déposer.

```text
Mme Élise d’Aubrecourt a écrit à Mme Zoé Vandel.
Contact : essai@bureau.invalid.
Code privé synthétique : LUMIÈRE-27. 📎
```

1. **Modes et état.** Lancez la démonstration et vérifiez ses sessions et le marquage historique. Lancez l’exécutable expérimental depuis un dossier séparé et vérifiez son espace vide, son avertissement et le passage à « Moteur local prêt ». Sur un compte de test, vérifiez l’installation, la réparation après suppression ou corruption du cache et la reprise après une coupure réseau. Retirez aussi une DLL d’une copie du paquet pour vérifier que l’import reste bloqué.
2. **Import et revue.** Sélectionnez le TXT dans le dialogue Windows, puis essayez un deuxième TXT par glisser-déposer. Le surlignage et les catégories correspondent aux plages visibles. Sélectionnez `LUMIÈRE-27` et ajoutez-le comme identifiant de connexion. Tentez un chevauchement, excluez puis réintégrez une détection, et annulez une revue. Vérifiez l’absence d’export avant confirmation. Essayez un PDF, DOCX, XLSX, PPTX, UTF-16, TXT vide, un dépôt multiple et un lien vers la source. Après un échec, vérifiez que l’ancien dossier reste accessible avec son propre dictionnaire.
3. **Export.** Confirmez la revue et annulez une première boîte de sauvegarde. Exportez ensuite vers un nouveau TXT local. Comparez l’empreinte de l’original avant et après, et contrôlez BOM, CRLF, caractères non substitués et résultat restauré. Tentez le chemin original, un alias de casse, un lien physique vers l’original, une destination existante et un dossier en lecture seule. Pour un TXT de destination existant, annulez le remplacement et vérifiez son empreinte. Réessayez et confirmez, puis vérifiez que le contenu a été remplacé et que l’original est intact. Ouvrez le dossier, collez le fichier copié dans Explorer et comparez au résultat exporté. Modifiez ou remplacez la copie exportée et vérifiez que ces actions échouent jusqu’à un nouvel export valide.
4. **Restaurer et fermer.** Copiez les pseudonymes émis et collez-les dans le panneau de réponse. Vérifiez le surlignage, les occurrences et la copie du texte restauré. Traitez deux dossiers, changez de sélection pendant une restauration puis supprimez le premier. Vérifiez qu’un résultat tardif ne peut être affiché ou copié sous le dossier suivant. Fermez par la croix et par Alt+F4, annulez puis confirmez. Relancez et constatez l’espace vide et la présence des exports existants. Vérifiez aussi la fermeture pendant une revue.
5. **Hors ligne.** Déconnectez le PC avant le lancement avec les ressources déjà en place. Répétez démarrage, import, revue, export et restauration. Sur un essai séparé avec connexion, inspectez les connexions du programme et de WebView2 avec les outils Windows disponibles. Le test déconnecté vérifie l’autonomie fonctionnelle. L’observation connectée sert à rechercher des tentatives de connexion. Recherchez des marqueurs synthétiques dans les journaux et données locales du WebView.
6. **Mesures.** Lancez le script ci-dessous dans PowerShell. Relevez le premier échantillon de fenêtre, puis utilisez une capture d’écran horodatée ou une vidéo à 60 images/s pour marquer le premier affichage et le statut « Moteur local prêt ». Faites une première analyse et cinq répétitions du même TXT sans redémarrer. Mesurez entre la validation du sélecteur et l’ouverture de la revue, puis entre confirmation et résultat. Pour la restauration, collez une réponse identique à chaque essai et relevez le délai jusqu’au surlignage. La mesure interactive inclut le délai de 140 ms avant le démarrage de la restauration. Consignez la taille des entrées, la médiane des répétitions et le maximum échantillonné. La somme du working set de l’arbre peut compter des pages partagées plusieurs fois. Indiquez la présence des processus WebView2 dans le CSV. [Script de mesure](../../tools/m3b/measure-experimental.ps1)

```powershell
.\tools\m3b\measure-experimental.ps1 -Executable .\PseudoCraft-TXT\PseudoCraft-TXT-EXPERIMENTAL.exe -Csv .\mesure-m3b.csv
```

## Statut de vérification

L’acceptation interactive sur Windows et la qualification de confidentialité restent des étapes distinctes. Une mesure de mémoire du moteur seul ne représente pas l’arbre de l’application. La validation de données fraîches et des cas absents des familles synthétiques reste ouverte.

WSL2 a produit les deux exécutables PE x64 ciblant MSVC. Les vérifications locales ont couvert le formatage Rust, Clippy avec avertissements bloquants, les 23 tests frontend, la compilation Vite et la validation du workflow YAML. Les 26 tests Rust ont été exécutés sur Windows, avec les ressources réelles, dont cinq tests d’intégration du service expérimental et les tests TXT de M3A.

Sur Windows 11 build 26300, un lancement du paquet assemblé a affiché une fenêtre à 369 ms et le statut moteur prêt à 3 931 ms. Un échantillon pris après le chargement a mesuré 1 718 Mio de working set et 1 554 Mio de mémoire privée pour sept processus, dont six WebView2. C’est un échantillon au repos, avec résolution de sondage et frais d’interrogation UI Automation. Le maximum sous charge et les latences interactives restent à relever par la procédure ci-dessus. La fermeture de l’espace vide a réussi. L’acceptation interactive complète reste ouverte.

Les mesures ci-dessus concernent les anciens paquets contenant le modèle. Les vérifications du cache et du nouveau paquet Windows sont suivies en M4. [Acceptation M4](M4-tasks.md)
