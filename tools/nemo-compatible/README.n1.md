# N1 – référence NeMo officielle hors ligne (Linux x86_64 / WSL2)

Ce harnais n'est relié ni au moteur Rust ni à M8. Entrée unique :
`fixtures/n1.json` (synthétique), utilisée sans annotations. Le chemin de
référence est le SDK amont à `9fbf71351c4a5b9c94334eb655e6c8f6f7579bc9`;
`Detect + Redact` n'utilise le remplacement déterministe que parce que le
point d'entrée public l'exige. Le livrable compare les entités finales **avant**
pseudonymisation. Aucune exécution de `Substitute` ni de `Rewrite`.

## Provisionnement (avec réseau, avant toute inférence)

Utiliser Python 3.12.16 et uv 0.13.13. Dans un répertoire extérieur au dépôt
PseudoCraft, récupérer le SHA exact de NeMo et provisionner son environnement.
Les dépendances SDK suivent son `uv.lock`; les versions d'inférence non
présentes dans le verrou amont sont indiquées ci-dessous. Le manifeste
enregistre aussi les versions réellement installées.

```bash
git init nemo
git -C nemo fetch --depth=1 https://github.com/NVIDIA-NeMo/Anonymizer.git 9fbf71351c4a5b9c94334eb655e6c8f6f7579bc9
git -C nemo checkout --detach FETCH_HEAD
(cd nemo && uv sync --locked --no-dev --python 3.12.16)
uv pip install --python nemo/.venv/bin/python \
  --extra-index-url https://download.pytorch.org/whl/cpu 'torch==2.14.1+cpu' \
  'gliner2==2.1.0' 'transformers==5.8.0' 'tokenizers==0.22.2' \
  'fastapi==0.141.1' 'uvicorn==0.40.0' \
  'safetensors==0.8.0' 'sympy==1.14.0' 'mpmath==1.3.0' 'huggingface-hub==1.33.0'
uv pip check --python nemo/.venv/bin/python
```

PyTorch CPU est la contrainte du notebook NeMo épinglé, et Transformers
correspond à la métadonnée du checkpoint. La recette nécessite les dépôts
d'artefacts CPU/PyPI ; ni les poids ni les exécutables ne sont ajoutés à Git.

- Préparer GLiNER2 `59894c0…` et le GGUF Qwen épinglé avec le provisionneur
  du dossier. Fournir `HF_HUB_CACHE` absolu vers le répertoire `hf`.
- Préprovisionner le vocabulaire facultatif de statistiques Data Designer.
  Il n'est utilisé par aucun des deux modèles. Sans ce fichier, le profilage
  amont peut demander un téléchargement pendant une exécution apparemment hors ligne
  et produire un avertissement, même si les étapes d'inférence réussissent.

  ```bash
  TIKTOKEN_CACHE_DIR=/absolute/tiktoken
  mkdir -p "$TIKTOKEN_CACHE_DIR"
  curl -fL https://openaipublic.blob.core.windows.net/encodings/cl100k_base.tiktoken \
    -o "$TIKTOKEN_CACHE_DIR/9b5ad71b2ce5302211f9c61530b329a4922fc6a4"
  printf '%s  %s\n' 223921b76ee99bde995b7ff738513eef100fb51d18c93597a113bcffe865b2a7 \
    "$TIKTOKEN_CACHE_DIR/9b5ad71b2ce5302211f9c61530b329a4922fc6a4" | sha256sum -c
  export TIKTOKEN_CACHE_DIR
  ```

- Utiliser le [lot officiel llama.cpp b13146, Linux x64 CPU](https://github.com/ggml-org/llama.cpp/releases/download/b13146/llama-b13146-bin-ubuntu-x64.tar.gz)
  SHA-256 `804a500dba2cd0096970128fa826a8ba9b60c614ec190407d6ca520183aa9dda`.
  Extraire ensemble les bibliothèques et le serveur. Le harnais refuse un
  exécutable différent de celui épinglé dans `n1.py`.

## Exécution

```bash
# Test isolé, sans bibliothèque d'inférence ni modèle.
python tools/nemo-compatible/n1.py --probe
(cd tools/nemo-compatible && python -B -m unittest -v test_n1)

HF_HUB_CACHE=/absolute/assets/hf /absolute/nemo/.venv/bin/python -B \
  tools/nemo-compatible/n1.py \
  --nemo /absolute/nemo \
  --llama /absolute/llama/llama-b13146/llama-server \
  --gguf /absolute/assets/qwen2.5-1.5b-instruct-q4_k_m.gguf \
  --out /absolute/results/n1-run-001
```

Le parent et les deux serveurs tournent dans un seul espace réseau Linux frais
(`unshare --user --map-root-user --net`), loopback seul, testé par une connexion
locale réussie et deux connexions IPv4/IPv6 externes impossibles. Un hôte
interdisant cet espace ou le montage du loopback est un blocage, pas un mode
dégradé. Deux fournisseurs définis explicitement, sans openrouter ni secours
externe ; télémétrie désactivée par configuration et variables. Aucun fetch
n'est requis pendant l'exécution.

NeMo charge le checkpoint via son serveur officiel, CPU/FP32/attention standard
contrôlés par `/v1/models`. Les valeurs du profil local Qwen sont température
0,30, top-p 0,95, délai de 300 s, **une** requête à la fois sur un contexte
16 384 tokens et plafond de sortie 2 048 (au lieu de 16 384 / 16 requêtes
dans la configuration GPT-OSS). Seed serveur 42, pas de claim de déterminisme.
Chaque appel exploite le rendu de template du serveur et sa tokenisation
réelle ; réserve conservatrice de 32 tokens, pas de découpage silencieux.
Le profil local garde aussi les valeurs effectives de llama.cpp, dont
top-k 40 et min-p 0,05, distinctes des valeurs non exposées du fournisseur
GPT-OSS d'origine. Le véritable protocole de NeMo épinglé transmet le schéma
dans le prompt via la recette Pydantic, sans `response_format` API.
Le harnais n'ajoute pas de grammaire qui modifierait le contrat ; il
archive la réponse avant son analyse par NeMo, y compris les fenced JSON.

Dans le dossier de résultats neuf, `manifest.json` porte les empreintes des
modèles et de la fixture, les versions, la preuve réseau et les propriétés
effectives des serveurs. `*.nemo.json` conserve le trace dataframe officiel et
les entités finales. `*.http.jsonl` contient les requêtes NeMo et leurs réponses
brutes en base64, code HTTP, index de tentative, empreintes et données d'usage.
Une erreur HTTP, une réponse invalide ou un record non exporté ne sont pas
comptés comme une réussite. Vérifier les traces sans relancer les modèles :

```bash
python -B tools/nemo-compatible/verify_n1_evidence.py /absolute/results/n1-run-001
```

Le contrôle recalcule les empreintes des réponses, confronte les budgets
aux compteurs du runtime et signale les troncatures et les échecs ainsi que les
offsets finaux. Ne jamais archiver de contenu réel dans GitHub.
