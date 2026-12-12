# Experimental GLiNER2 raw head capture (v1)

The experimental `experimental-capture` feature is off by default. It does
not extend P1, store evidence in a product dossier, change model execution in
the product, or enable any schema campaign. It supports the CPU reference
capture path with product-shaped groups of 32 windows. CUDA capture is not
qualified. Use a fresh process with provisioned verified model, tokenizer and
ORT files; their observed fingerprints are provenance rather than a license
to substitute an untrusted file for a pinned component.

The v1 payload is `PCG2RAW1`, a little-endian 32-bit JSON metadata length,
bounded UTF-8 metadata, then all accepted windows in detector order, followed
by SHA-256 of the preceding bytes. Each window has raw count logits in
`[1,K]` and raw span logits in `[L,W,8]` stored in contiguous little-endian
IEEE-754 binary32 bit form. Count-zero windows still carry both arrays.
No decimal float serialization, lossy quantization or compression is used.
The metadata records ordered requested/output label aliases, exact source
digest and length, window byte and Unicode-scalar intervals, actual per-row
subtoken counts, batch width, threshold bits, and implementation/model/
tokenizer/runtime fingerprints. Original text, prompts, model output strings,
and human decisions are not written by the codec. The source must be supplied
separately, is digest-checked, and word geometry (including any synthetic
terminal period) is recomputed with the same production splitter.

The digest detects corruption, not tampering by a party that can rewrite the
container. Raw tensors and their digests are sensitive and must remain local.
An approved authenticated encrypted storage wrapper must protect any persisted
container; this crate's codec deliberately has no file writer. The 60 MiB
plaintext limit, 2 MiB metadata/source limits, window/tensor limits and strict
layout checks refuse partial or oversized captures rather than marking them
complete. Decoder allocations for tensors are restricted to one window.
Real corpora may exceed the current bounds and are not an excuse to drop
windows.

Replay does not initialize ORT, a tokenizer or a language model. It uses
the same Rust count gate, sigmoid, threshold, exact grounding and overlap
deduplication as detection. This proves reproducibility of deterministic
neural candidates from a valid capture, not CPU/CUDA numeric parity or
coverage quality. It preserves all stored float bits, including span NaN
payloads and negative zero. Product policy and any authentic review decisions
are separate from neural replay; the codec never simulates validation.

## Compression trade-off

For one synthetic 65 × 129 × 8 span head, packed binary32 takes 268,320
bytes. On synthetic uniform floats in [−20, 5], DEFLATE at level 6 used
244,750 bytes (−8.8%); with 15 of every 16 values fixed at −100, it used
20,429 bytes (−92.4%). The same arrays in compact decimal JSON occupied
1,296,209 and 521,233 bytes respectively, without preserving all binary
float distinctions. These two examples (Python `random.Random(384)`, native
little-endian float32) bound no real model compression ratio. Packed v1 avoids
decompression risks and new dependencies; a future compressor would need
a versioned envelope, an authenticated expected uncompressed length and a
strict expansion bound. Encrypt only after any such compression.

## Exemple local Windows : ne pas lancer pendant la préparation

Le binaire expérimental n'est pas empaqueté avec l'application. Sur un checkout
propre du SHA à tester, et seulement après autorisation de la campagne :

```powershell
$env:PSEUDOCRAFT_EXPERIMENT_GIT = (git rev-parse HEAD).Trim()
cargo build --offline --locked --release -p anonym-service --features neural-replay --example nemo_capture_replay
$tool = Join-Path $PWD 'target/release/examples/nemo_capture_replay.exe'
# Tous les chemins passés au binaire sont absolus et sur volume local.
& $tool capture $SourceTxt $FrozenSchemas S0 $VerifiedModelDirectory $VerifiedOrtDll $NewCapturePath
& $tool replay $SourceTxt legal-fr $NewCapturePath
```

Le mode `capture` vérifie le schéma, les trois actifs GLiNER2, ORT et sa DLL
partagée avant l'inférence CPU. Le fichier `.pcncap` est une création atomique
sans écrasement, protégée par DPAPI utilisateur courant. Pas de mode stockage
en clair, ni d'écriture dans la base des dossiers. Aucun téléchargement.
Une annulation du processus avant publication ne sauve pas de capture partielle.

Le mode `replay` exige le même texte canonique. Il n'ouvre ni modèle ni runtime.
Il publie des compteurs et empreintes comparatives, sans texte ni offsets.
Le rejeu détaillé des observations, admissions, candidats et groupes est
accessible en mémoire au protocole via `anonym_core::nemo_replay`. La CLI
emploie un dossier de recherche vide : aucun choix humain, alias d'un dossier
historique ni champ OCR d'une autre révision ne sont appliqués. La CLI
n'exécute ni garde final ni export : toute couverture effective dans un
export doit être mesurée séparément. Traiter ses résultats comme locaux ;
ne publier que le synthétique prévu ou des mesures agrégées anonymes.
