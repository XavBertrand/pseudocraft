# M6A : analyse de mise en page et préparation du Markdown

Étude de recherche, base [`ee7bcfb`](https://github.com/XavBertrand/pseudocraft/commit/ee7bcfb7ea6f5fa1400c5620d1b030096ccc36be). M6 ici désigne la piste structure documentaire, distincte du précédent jalon d'interface. Aucun changement de code produit, d'IPC, de workflows, de packaging ou de dépendances produit.

- [Résultats et recommandation](RAPPORT.md)
- [Audit, contrat intermédiaire et étapes M6B+](ARCHITECTURE.md)
- [Avant/après Markdown, corpus principal](EXEMPLES.md), [cas difficiles et replis](EXEMPLES-STRESS.md)
- [Mesures par page, corpus principal](results.json), [lot de résistance](results-stress.json)
- SLANet+ : [4 px](slanet-4.json), [12 px](slanet-12.json), [résistance](slanet-stress.json). DocLayoutV3 : [principal](doclayout.json), [résistance](doclayout-stress.json).

## Reproduire sur Linux x86-64

Les bancs génèrent eux-mêmes leurs PDF fictifs en mémoire ou en dossier temporaire. Aucun chemin d'entrée pour des documents réels. Les sorties Markdown sont des **projections de recherche sur des données inventées**, pas un export pseudonymisé activé. N'exécutez pas les prototypes OCR et PDFium de laboratoire sur des pièces privées.

1. Préparer Python 3.12/3.13, Tesseract 5.5.0, les packs `fra` et `eng` [épinglés dans le benchmark antérieur](../ocr-benchmark/baseline-assets.tsv), la chaîne Rust du dépôt, les actifs OCRS, PP-OCRv5 Latin et LCNet [épinglés](../../docs/models-hors-ligne.md), et ONNX Runtime CPU 1.24.3. Python et Tesseract ne sont pas ajoutés à la distribution.
2. Depuis ce répertoire :

   ```bash
   python -m venv /tmp/m6a-venv
   source /tmp/m6a-venv/bin/activate
   pip install -r requirements-lab.txt
   bash build-reader.sh /tmp/m6a-reader
   python -m unittest -v test_layout
   python corpus.py /tmp/m6a-public
   python stress.py /tmp/m6a-stress
   export OMP_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1 RAYON_NUM_THREADS=1
   common=(--reader /tmp/m6a-reader --models /path/ocr-models
           --ort /path/libonnxruntime.so.1.24.3 --tessdata /path/tessdata)
   python bench.py "${common[@]}" --output /tmp/layout-results.json --examples /tmp/layout-examples.md
   python bench.py "${common[@]}" --output /tmp/layout-stress.json --stress --examples /tmp/layout-stress.md
   ```

3. Comparateurs facultatifs, en venv de recherche :

   ```bash
   pip install -r requirements-models.txt
   mkdir -p /tmp/m6a-slanet /tmp/m6a-doclayout
   sla=https://huggingface.co/PaddlePaddle/SLANet_plus_onnx/resolve/7dbe640e127602bf506815e822c09758de73c482
   doc=https://huggingface.co/PaddlePaddle/PP-DocLayoutV3_onnx/resolve/46bbdf188bb0a772c08aed74882ce7e51a8f1ea6
   for f in inference.onnx inference.yml; do
     curl -fL "$sla/$f" -o "/tmp/m6a-slanet/$f"
     curl -fL "$doc/$f" -o "/tmp/m6a-doclayout/$f"
   done
   # Les scripts contrôlent les SHA-256 avant d'ouvrir la session ONNX.
   python model_probe.py --assets /tmp/m6a-slanet --margin 4 --output /tmp/slanet-4.json
   python model_probe.py --assets /tmp/m6a-slanet --margin 12 --output /tmp/slanet-12.json
   python model_probe.py --assets /tmp/m6a-slanet --margin 12 --stress --output /tmp/slanet-stress.json
   python layout_probe.py --assets /tmp/m6a-doclayout --output /tmp/doclayout.json
   python layout_probe.py --assets /tmp/m6a-doclayout --stress --output /tmp/doclayout-stress.json
   ```

La connexion sert uniquement à approvisionner les dépendances et poids publics. Les inférences ne nécessitent pas de réseau et aucun poids, rendu PDF ou binaire n'est versionné. Ce banc Linux n'est pas le worker Windows confiné : il ne qualifie ni LPAC, ni l'empreinte de l'application entière sur 8 Gio.
