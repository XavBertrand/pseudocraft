# Caractérisation GLiNER2 locale (expérimentale)

Base produit : 4b1b2efa28ad3eb3a230b5442b6970cba3a4efe0. Moteur, checkpoint,
taxonomie, seuil et garde de production inchangés. Aucun export écrit ou
validé, aucun modèle Qwen chargé. Utiliser uniquement un volume **Windows
local non synchronisé**. Ne pas exécuter sur un runner avec les conclusions
réelles. Rust 1.95.0/MSVC, dépendances Cargo disponibles hors ligne,
Python 3.11+ (bibliothèque standard), pack GLiNER2 FP32 et ORT Windows 1.24.3
déjà provisionnés. Aucun téléchargement par le kit.

Depuis la racine du checkout expérimental, après avoir défini les chemins
absolus Windows $Txt, $Out (inexistant), $ModelDir, $Ort. $Ort désigne
onnxruntime.dll à côté de onnxruntime_providers_shared.dll, conformément
au manifeste ORT :

~~~powershell
& .\tools\nemo-compatible\experiments\calibration\Invoke-Calibration.ps1 -Txt $Txt -Out $Out -ModelDir $ModelDir -Ort $Ort -PrivateReference $PrivateReference
~~~

Si les trois captures « S0.pcncap », « S1.pcncap », « S2.pcncap » existent
déjà, utiliser -Captures $CaptureDir à la place de -ModelDir et -Ort pour
rejouer sans inférence, sur le même compte DPAPI et avec le même commit
et les mêmes empreintes GLiNER2/ORT. Facultatif : -PolicyDir
contient S0.json, S1.json et S2.json de la forme {"first_name": 0.275}.
Ces seuils n'affectent ni le bras de référence ni la production.

Pour reconstruire la référence exacte de sensibilité des 672 annotations,
sélectionner le TXT identique et le dossier de revue historique. $OutilsM73
désigne le dossier d'origine contenant analyze.py, exhaustivite.py et
exhaustivite_html.py. La sortie est privée :

~~~powershell
python .\tools\nemo-compatible\experiments\calibration\bind_legacy.py --txt $Txt --historic-dir $Historique --historic-scripts $OutilsM73 --private-output $PrivateReference
~~~

Sans référence, omettre -PrivateReference : les métriques annotées restent
indisponibles, jamais assimilées à zéro erreur. Les annotations de sensibilité
n'attribuent ni sous-label natif, ni identité, ni décision de revue.
Un chevauchement n'est pas forcément un faux positif. Les mentions manquées
par les trois schémas sont retrouvables parmi les annotations disponibles ;
l'exhaustivité hors annotations n'est pas démontrée.

**Ne partager que les huit JSON terminés du dossier AGREGES_SEULEMENT.**
Ne jamais transmettre le TXT, les captures DPAPI, la référence historique,
le CSV, le HTML ou leur répertoire parent. Les histogrammes partageables
occultent des labels sensibles et les faibles effectifs sont regroupés.
Les positions natives sont converties avant la jointure sans normaliser les
textes. Le score minimal observable dans la grille est 0,05 par conception ;
les têtes brutes complètes sont préservées dans DPAPI, y compris les fenêtres
rejetées par le count gate.

Le rejeu à blanc écarte au plus un motif optionnel explicitement identifié,
dans le binaire expérimental, en amont de l'arbitrage. Aucune exclusion
de protection obligatoire ni modification du garde. Les effets des autres
règles non identifiables indépendamment sont des observations de provenance,
pas des effets causaux. Le temps capture_and_seal_ms inclut les sessions ORT,
les vérifications internes, les têtes et l'enveloppe. Le pic mémoire est le
working set Windows observé, pas un chiffre GPU. L'échange de macro-agrégats
sur un seul document ne permet pas de définir de nouveaux seuils de production.
