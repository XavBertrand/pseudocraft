# Vérification de l’interface native Windows

Ce contrôle ouvre l'exécutable Tauri Windows x64 déjà assemblé. Il exige un bureau Windows interactif et utilise le WebView2 Evergreen du poste avec Microsoft Edge WebDriver de la même version. Les deux boîtes de fichier passent par Windows UI Automation, pas par Chromium autonome ni par un mock. Il n'ajoute aucun port, option de débogage ni chemin d'import à PseudoCraft ; EdgeDriver sert uniquement en local pendant le test. Le lecteur PDFium reste confiné selon le réglage de production.

La fixture PDF synthétique est celle déjà versionnée dans `crates/anonym-service/tests/fixtures/ocr-review/printed.pdf`, vérifiée par SHA-256. Le test ouvre le PDF, passe par l’aperçu OCR, crée une vraie sélection DOM dans le texte original, puis utilise les boutons de l'interface pour ajouter la mention, régénérer son alias, exporter en Markdown à un nouveau chemin, et restaurer cette mention avec le dictionnaire du dossier. La sélection est reproductible sans déplacement physique de la souris ; son handler et le clic du formulaire restent ceux de l'interface réelle. Cela ne qualifie ni l'écrasement de fichiers, ni toutes les interactions de glisser/déposer, ni l'installateur, ni Windows 11 physique.

Sur GitHub Actions, le bootstrap est réservé aux machines hébergées jetables. Il identifie le runtime WebView2, obtient EdgeDriver de Microsoft, contrôle sa signature et sa version, prépare les modèles épinglés hors ligne, puis lance le test. Le déroulé et le verdict sont indépendants des tests d’interface simulés et des tests Rust/IPC. Aucun contenu, modèle ou exécutable n'est téléversé.

Pour rejouer dans un compte Windows de test, extraire le paquet de développement, installer les modèles locaux vérifiés comme pour l'application habituelle, préparer un dossier temporaire vide et fournir EdgeDriver officiel de version identique à WebView2 :

```powershell
py -3 scripts/windows-webview-e2e/run.py `
  --application C:/test/PseudoCraft-TXT-EXPERIMENTAL.exe `
  --driver C:/test-tools/msedgedriver.exe `
  --work C:/test-temp/webview-qualification `
  --fixture crates/anonym-service/tests/fixtures/ocr-review/printed.pdf
```

[Documentation Microsoft WebView2 / WebDriver](https://learn.microsoft.com/en-us/microsoft-edge/webview2/how-to/webdriver)
