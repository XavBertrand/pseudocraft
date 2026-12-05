# PseudoCraft models-ocr-v1: third-party model notices

These three ONNX model files are redistributed byte-for-byte, not converted
or retrained by PseudoCraft. See the accompanying `ocr-model-release.json`
for the file names, original download locations, sizes and SHA-256 pins.
These licenses apply to the model files, not to the PseudoCraft application.

## text-detection.onnx — CC BY-SA 4.0

Ocrs models (https://github.com/robertknight/ocrs-models), trained on the
HierText dataset by Google Research. Licensed under CC BY-SA 4.0.
The model is published by the Ocrs project (Robert Knight). No changes made.
[Creative Commons Attribution–ShareAlike 4.0 terms and warranty disclaimer](https://creativecommons.org/licenses/by-sa/4.0/legalcode.en).

The maintainer's [download script at 7740d75](https://github.com/robertknight/ocrs/blob/7740d75/ocrs/examples/download-models.sh)
identifies the S3 detector as the project's ONNX export; the maintainer
[recommends hosting copies](https://github.com/robertknight/ocrs/pull/283).
The [license grant for pre-trained models](https://github.com/robertknight/ocrs-models/blob/11352e8/LICENSE.md#pre-trained-models)
is about the models, separate from the training code's license.
The S3 download was checked against the application pin. The newer detector
on the maintainer's Hugging Face model card is **not** the distributed asset.

## latin_PP-OCRv5_rec_mobile.onnx — Apache-2.0

PP-OCRv5 Latin mobile recognizer by PaddlePaddle / PaddleOCR; ONNX conversion
and distribution by RapidAI / RapidOCR. No changes made by PseudoCraft.
The [v3.10.0 model registry](https://github.com/RapidAI/RapidOCR/blob/v3.10.0/python/rapidocr/default_models.yaml)
ties the exact ONNX URL to its SHA-256. RapidOCR's
[model-specific notices](https://github.com/RapidAI/RapidOCR/blob/14d12ff9cc7f7c8354871e49811bd9fbde4860b0/python/MODEL_LICENSES.md)
explicitly cover the registry's converted model assets. The
[upstream Paddle model](https://huggingface.co/PaddlePaddle/latin_PP-OCRv5_mobile_rec)
is Apache-2.0 as well. See the accompanying `Apache-2.0.txt`.

## PP-LCNet_x1_0_doc_ori.onnx — Apache-2.0

PP-LCNet x1.0 document orientation model by PaddlePaddle / PaddleOCR.
The [publisher's pinned ONNX model card](https://huggingface.co/PaddlePaddle/PP-LCNet_x1_0_doc_ori_onnx/tree/7330ab7039123e46af2dc03154b9969aa412c61d)
declares Apache-2.0 for the exact ONNX export. Only the download filename
changes from `inference.onnx`; the bytes are unmodified.
See the accompanying `Apache-2.0.txt`.
