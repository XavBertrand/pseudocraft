# N2/N3 · qualification Rust/ONNX isolée

Le binaire n'est lié à aucune crate de production de PseudoCraft. Il
reproduit le profil entités du backend NeMo épinglé, `flat_ner=false`, 128
mots, recouvrement 32, scores float32 et seuil inclusif 0,30. Ni moteur
de validation LLM ni remplacement de texte. Les autres schémas GLiNER2
et politiques de recouvrement ne sont pas portés dans ce jalon.

Le workflow qualifie A/B d'abord. Il n'exécute ensuite C qu'après le
verdict fonctionnel A/B, avec les deux mêmes graphes issus du checkpoint
épinglé et exactement la bibliothèque ORT 1.24.3 CPU du wheel Python.
Il compare fenêtres et bornes caractères/octets, IDs, masques, positions
de collecte et ordre des labels, empreintes des tenseurs FP32 avant
et après la tête, classes non finies, décisions au seuil, candidats et
scores. Les poids, graphes et sorties intermédiaires volumineuses
restent sur le runner ; seul le rapport sur témoins synthétiques est
archivé. Le test ne mesure pas un gain métier ni la portabilité Windows.

Compilation locale (Rust 1.95.0) :

```sh
cargo +1.95.0 test --locked --manifest-path tools/nemo-compatible/rust/Cargo.toml
cargo +1.95.0 clippy --locked --manifest-path tools/nemo-compatible/rust/Cargo.toml --all-targets -- -D warnings
cargo +1.95.0 build --locked --manifest-path tools/nemo-compatible/rust/Cargo.toml
```

Le harnais `gliner2_ab.py` accepte `--rust-executable` après provisionnement
identique à N2. Sans cette option, il exécute seulement A/B. Ne pas
soumettre de document réel à ce harnais.
