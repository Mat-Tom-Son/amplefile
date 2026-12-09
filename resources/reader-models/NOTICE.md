# AmpleFile document reader models

The native document reader embeds the following unmodified ONNX model files from
the verified build cache. Fetch them with `python3 scripts/fetch-reader-models.py`.
The exact download URLs and digests are in [manifest.json](manifest.json).

| File | Model and source | License | SHA-256 |
| --- | --- | --- | --- |
| text-detection-ssfbcj81.onnx | [OCRS detector, ssfbcj81](https://huggingface.co/robertknight/ocrs/blob/df0edd170279ab971b53e094c627255a87e1a503/text-detection-ssfbcj81.onnx) | CC-BY-SA-4.0 | `c15df092060abe9417929b04eaf552b98946e15144036b3c83b09a3bf4d5d5a7` |
| text-rec-checkpoint-s52qdbqt.onnx | [OCRS recognizer, s52qdbqt](https://huggingface.co/robertknight/ocrs/blob/df0edd170279ab971b53e094c627255a87e1a503/text-rec-checkpoint-s52qdbqt.onnx) | CC-BY-SA-4.0 | `3774cdfe8ba082a17c181d5ab0698f3ff2fd0def07cd2b9134faec9b1a191919` |
| ch_PP-OCRv4_det_infer.onnx | [PaddleOCR text detector, paddle-ocr-onnx-models 0.2.0](https://www.npmjs.com/package/paddle-ocr-onnx-models/v/0.2.0) | Apache-2.0 | `d2a7720d45a54257208b1e13e36a8479894cb74155a5efe29462512d42f49da9` |
| en_PP-OCRv4_rec.onnx | [PaddleOCR English recognizer, paddle-ocr-onnx-models 0.2.0](https://www.npmjs.com/package/paddle-ocr-onnx-models/v/0.2.0) | Apache-2.0 | `870d81b658bb0ba59ae4a2aecf21f879e4921002be29d208cdcdb977af6e0959` |

OCRS models by Robert Knight, distributed under the Creative Commons
Attribution-ShareAlike 4.0 International license. [Model source and license](https://huggingface.co/robertknight/ocrs/tree/df0edd170279ab971b53e094c627255a87e1a503)

PP-OCRv4 models and English character dictionary by PaddleOCR contributors.
The RapidOCR ONNX models come from the `paddle-ocr-onnx-models` npm
repackage, the same distribution used by AmpleFile 0.4.1.
The SHA-256 of the [official npm archive](https://registry.npmjs.org/paddle-ocr-onnx-models/-/paddle-ocr-onnx-models-0.2.0.tgz)
is `c5963af98ab495884b01ed05bd39d35c0ebb5fa7253bdd45c493936affead817`.
[PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR) · [Model distribution](https://github.com/ocavue/paddle-ocr-onnx-models)

The native AVIF container parser uses the unmodified avif-parse 2.1.0
crate under the Mozilla Public License 2.0. The exact source archive
has SHA-256 `048e72663e14be27bfd8a9e01e8a0bf27610511ffd5f74c7955f4e4847ce2530`.
[Download the source archive from crates.io](https://static.crates.io/crates/avif-parse/avif-parse-2.1.0.crate).
