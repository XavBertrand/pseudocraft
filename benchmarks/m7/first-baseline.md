# Première baseline M7 · TXT

- Moteur : PR #27, `afca7fd346d1866602f0e905ac282f66366fc179` ; aucun
  changement de production dans M7.
- Corpus : `931ecb41962efbe11ed819e760c29e2bfebb5f892b9165f7ccc826acd0d3c342`,
  35 cas historiques M2B et 7 scénarios synthétiques nouveaux (42 documents,
  245 mentions annotées). Ce corpus n’est pas un échantillon de production.
- GLiNER ONNX :
  `aaa003afb6e272691c58f8ca2e22d0d19de35d073bf903af9efebf1d340f9256` ;
  runtime ORT Linux 1.24.3 :
  `12e097b0705253189cd2cde73a091febefb7348edcfe606cd54aec010a4bab2b`.
- Exécution locale Linux x64, Rust 1.95, AMD EPYC 9V74, 9 CPU visibles,
  build debug, 4 threads ORT intra / 1 inter. Validation réelle de qualité,
  mais **pas** une mesure de référence release Windows ni un test de la RAM de
  la chaîne complète. Les scripts CI utilisent un build release et mesurent
  séparément le processus.

## Résultats

| Indicateur | Valeur |
|---|---:|
| TP / FP / FN exacts | 238 / 9 / 7 |
| Précision / rappel / F1 micro exacts | 96,36 % / 97,14 % / 96,75 % |
| P / R / F1 macro exacts (17 classes) | 99,06 % / 99,11 % / 99,05 % |
| Correspondance partielle (F1 micro) | 96,75 % |
| Exports automatiques / documents | 41 / 42 |
| Exports sans résidu annoté / exports produits | 38 / 41 |
| Mentions partiellement ou entièrement non couvertes / mentions des exports | 3 / 243 |
| Restauration exacte / exports produits | 41 / 41 |
| Paires d’identités cohérentes / paires annotées | 1 / 1 |
| Homonymies correctement bloquées pour revue | 1 / 1 |
| Fragments utiles préservés / fragments protégés | 6 / 6 |

Les trois résidus concernent deux mentions de personnes et une organisation.
Le rappel des organisations est de 35/40, celui des personnes de 74/76 ;
les personnes fournissent aussi 8 des 9 faux positifs.
Aucun résidu n’a été observé pour les 5 IBAN et 5 NIR annotés ; le petit
dénominateur interdit une conclusion générale. Les 7 cas ajoutés contribuent
seulement 15 mentions. Le choix de retenir le moteur tel quel au départ
permet d’observer ces écarts sans ajustement après coup.

La passe instrumentée a pris 58,4 s, dont 44,7 s de chargement (contrôles
d’intégrité et préparation inclus), pour 246 ms de médiane et 798 ms de p95
par document, pic RSS d’environ 1,84 Gio. Ces chiffres font référence à un
processus neuf en debug sur l’hôte indiqué, sans purge du cache disque ;
ne pas les comparer aux chiffres commerciaux ou à un poste Windows.

**WARN** sur la qualité observée : trois mentions résiduelles et des
erreurs de détection hors cas critiques. Le score de détection compte des
frontières et classes exactes ; le contrôle de résidu regarde le remplacement
effectif des régions. Un FN n’est donc pas nécessairement un résidu.

### Priorités dictées par les mesures

1. Élargir la mesure indépendante sur les organisations, homonymes, et confusions
   après OCR ; ne pas choisir un seuil à partir de cinq IBAN seulement.
2. Exiger une qualification Windows PDF native/scannée avec dénominateurs
   d’associations numériques, d’erreurs et d’abstentions, distincte du texte seul.
3. Rejouer PseudoCraft et un référentiel Presidio français configuré et figé
   sur le même corpus indépendant. Aucun classement produit à ce stade.
