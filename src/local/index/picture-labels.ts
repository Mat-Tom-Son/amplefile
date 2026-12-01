// Sparse and rotated lettering in photos and artwork often has no document layout.
// This second pass runs only inside the disposable reader, using packaged model bytes.
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { createCanvas, ImageData as CanvasImageData, type Canvas } from "@napi-rs/canvas";
import { initDet, initRec, setOCREnv } from "esearch-ocr";
import * as ort from "onnxruntime-web";

const require = createRequire(import.meta.url);
const maxLines = 96;
// PaddleOCR's en_dict.txt, in model output order. eSearch supplies the final space.
const alphabet = "0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~!\"#$%&'()*+,-./";
async function loadLabelReader() {
  const dist = dirname(require.resolve("onnxruntime-web"));
  const models = dirname(require.resolve("paddle-ocr-onnx-models/models/en_PP-OCRv4_rec.onnx"));
  ort.env.wasm.numThreads = 1;
  ort.env.wasm.wasmBinary = await readFile(join(dist, "ort-wasm-simd-threaded.wasm"));
  setOCREnv({ canvas: createCanvas, imageData: (data: Uint8ClampedArray, w: number, h: number) => new CanvasImageData(data, w, h) });
  const runtime = { ort, ortOption: { executionProviders: ["wasm"], enableCpuMemArena: false, enableMemPattern: false } };
  const { det } = await initDet({ ...runtime, input: await readFile(join(models, "ch_PP-OCRv4_det_infer.onnx")) });
  const { rec } = await initRec({ ...runtime, input: await readFile(join(models, "en_PP-OCRv4_rec.onnx")), decodeDic: [...alphabet].join("\n") });
  return { det, rec };
}
let loading: ReturnType<typeof loadLabelReader> | undefined;

export function preparePictureLabels() { return loading ??= loadLabelReader(); }

export async function pictureLabels(source: Canvas): Promise<{ text: string; truncated: boolean }> {
  const { det, rec } = await preparePictureLabels();
  const scale = Math.min(3, 1200 / Math.max(source.width, source.height));
  const w = Math.max(1, Math.round(source.width * scale)), h = Math.max(1, Math.round(source.height * scale));
  // Detection tensors grow with pixel area. Limit each inference and retain a close-up
  // pass for small lettering that disappears when the whole picture is reduced.
  async function recognize(x: number, y: number, width: number, height: number, rotated = false) {
    const resize = Math.min(1, Math.sqrt(400_000 / (width * height)));
    const dw = Math.max(1, Math.round(width * resize)), dh = Math.max(1, Math.round(height * resize));
    const canvas = createCanvas(rotated ? dh : dw, rotated ? dw : dh);
    try {
      const ctx = canvas.getContext("2d");
      if (rotated) { ctx.translate(dh, 0); ctx.rotate(Math.PI / 2); }
      ctx.drawImage(source, x / scale, y / scale, width / scale, height / scale, 0, 0, dw, dh);
      const pixels = ctx.getImageData(0, 0, canvas.width, canvas.height);
      const regions = await det(pixels as unknown as ImageData);
      const lines = await rec(regions.slice(0, maxLines));
      const text = lines.filter(line => line.mean >= 0.80 && /[a-z0-9]{2}/i.test(line.text)).map(line => line.text).join("\n");
      // Isolated pairs on icons and portraits are often shapes mistaken for letters.
      const hasWord = /[a-z0-9]{3}|[a-z0-9]{2}[^a-z0-9]+[a-z0-9]{2}/i.test(text);
      return { text: hasWord ? text : "", truncated: regions.length > maxLines };
    } finally { canvas.width = canvas.height = 1; }
  }
  const first = await recognize(0, 0, w, h);
  if (/[a-z0-9]{3}/i.test(first.text) || Math.min(source.width, source.height) < 120) return first;
  const width = Math.min(w, 624), height = Math.min(h, 624);
  const lines = new Set(first.text.split("\n").filter(Boolean));
  let truncated = first.truncated;
  // Corner crops overlap at this image bound and preserve the original letter size.
  // Turning them also gives vertical product labels a horizontal reading direction.
  for (const y of new Set([0, h - height])) {
    for (const x of new Set([0, w - width])) {
      const crop = await recognize(x, y, width, height, true);
      for (const line of crop.text.split("\n")) if (line) lines.add(line);
      truncated ||= crop.truncated;
    }
  }
  return { text: [...lines].join("\n"), truncated };
}
