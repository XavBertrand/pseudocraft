# Models used by PseudoCraft 0.2.0 · Modèles utilisés

No model is inside the ZIP. The application downloads these files once, when the
user asks, and checks each of them. Each model keeps its own licence.
Aucun modèle n'est dans le ZIP ; chacun garde sa propre licence.

The `models/` folder beside this file holds the notices and licence files of the
detection and transcription models, copied byte for byte from the pinned
repositories.

## GLiNER2.5 Multi (Base): names and personal data

- Authors: Fastino (https://fastino.ai). Encoder mDeBERTa-v3-base by Microsoft.
- Licence: Apache-2.0; encoder MIT.
- Source: https://huggingface.co/fastino/gliner2.5-multi-v1 at 7b005274e82da37dcf1f5fd9d6a2ef413c6a004c
- Downloaded from: https://huggingface.co/XB82/gliner2.5-multi-onnx-fp32 at 91d4c68798622f719ef028f72fc00313f182741d
- Changes: converted to ONNX (FP32) and split into several graphs; no fine-tuning.
- Files: `models/gliner25/`

## Parakeet Ultra: speech recognition

- Authors: Moondream (https://moondream.ai), post-trained from
  parakeet-tdt-0.6b-v3 by NVIDIA. GGUF conversion by handy-computer.
- Licence: CC-BY-4.0, https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/moondream/parakeet-ultra at 73175eb7aeb0d82f1e2a6b53b3aabc10a90bcd0b
- Downloaded from: https://huggingface.co/XB82/parakeet-ultra-gguf at 4ad33538f55fbeee1ccb0f02acebf6ad0fce43e3
- Changes: post-trained by Moondream; converted to GGUF (Q8_0, reduced precision)
  by handy-computer; not retrained by the conversion.
- Files: `models/parakeet-ultra/`

## Nemotron 3 Diarization: who speaks when

- Authors: NVIDIA Corporation. GGUF conversion by handy-computer.
- Licence: OpenMDW-1.1, https://openmdw.ai/license/1-1/
- Source: https://huggingface.co/nvidia/Nemotron-3-Diarization at f667ed73aee57d40cc39428eb768b4fd87a0a29e
- Downloaded from: https://huggingface.co/XB82/nemotron-3-diarization-gguf at 34b2ef0db8952bc1ed72f16802d3a09c85413219
- Changes: converted to GGUF (Q8_0); not retrained.
- Files: `models/nemotron-diarization/`

## Reading of scanned pages, orientation and tables

- Ocrs text detector (`text-detection.onnx`): Ocrs project (Robert Knight),
  trained on HierText by Google Research. CC-BY-SA-4.0. Unchanged.
- PP-OCRv5 Latin recognition: PaddlePaddle / PaddleOCR, ONNX export by RapidAI.
  Apache-2.0. Unchanged.
- PP-LCNet x1.0 document orientation: PaddlePaddle / PaddleOCR. Apache-2.0.
  Renamed only.
- SLANet+ table structure: PaddlePaddle / PaddleOCR. Apache-2.0.
  https://huggingface.co/PaddlePaddle/SLANet_plus_onnx at 7dbe640e127602bf506815e822c09758de73c482. Renamed only.
- Links and file checksums: `models/ocr/`
