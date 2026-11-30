import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { gunzipSync } from "node:zlib";
import { createCanvas, loadImage } from "@napi-rs/canvas";
import { readImageHeader } from "../image-header.js";

const require = createRequire(import.meta.url);
const maxDecodePixels = 32_000_000;
export const maxOcrPixels = 4_000_000;

async function openEngine() {
  const { createOCREngine } = await import("tesseract-wasm");
  const wasm = await readFile(join(dirname(require.resolve("tesseract-wasm")), "tesseract-core.wasm"));
  const engine = await createOCREngine({ wasmBinary: wasm });
  const model = await readFile(require.resolve("@tesseract.js-data/eng/4.0.0_best_int/eng.traineddata.gz"));
  engine.loadModel(gunzipSync(model));
  return engine;
}
let loading: ReturnType<typeof openEngine> | undefined;
/** WebAssembly memory never shrinks and grows with each page recognized: a batch's engine is dropped after it. */
export function releaseEngine(): void { loading = undefined; }
export async function recognizeCanvas(canvas: ReturnType<typeof createCanvas> | import("@napi-rs/canvas").Canvas): Promise<string> {
  const engine = await (loading ??= openEngine());
  try {
    const pixels = canvas.getContext("2d").getImageData(0, 0, canvas.width, canvas.height);
    engine.loadImage(pixels as unknown as ImageData);
    engine.setVariable("tessedit_pageseg_mode", "3");
    const text = engine.getText().trim();
    if (text) return text;
    // A small receipt against a busy background can have no page-sized text block.
    engine.setVariable("tessedit_pageseg_mode", "6");
    engine.loadImage(pixels as unknown as ImageData);
    return engine.getText().trim();
  } finally { engine.clearImage(); }
}
/** A TIFF's first image, decoded by UTIF.js once its size is within the bound; null when it is not a TIFF or too large. */
async function tiffCanvas(bytes: Uint8Array) {
  const order = String.fromCharCode(bytes[0] ?? 0, bytes[1] ?? 0, bytes[2] ?? 0, bytes[3] ?? 0);
  if (order !== "II*\0" && order !== "MM\0*") return null;
  const { default: UTIF } = await import("utif");
  const buffer = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
  const [image] = UTIF.decode(buffer);
  const width = image?.t256?.[0] ?? 0, height = image?.t257?.[0] ?? 0;
  if (!image || !(width > 0) || !(height > 0) || width * height > maxDecodePixels) return null;
  UTIF.decodeImage(buffer, image);
  const canvas = createCanvas(image.width, image.height);
  const pixels = canvas.getContext("2d").createImageData(image.width, image.height);
  pixels.data.set(UTIF.toRGBA8(image).subarray(0, pixels.data.length));
  canvas.getContext("2d").putImageData(pixels, 0, 0);
  return canvas;
}

export async function pictureText(bytes: Uint8Array): Promise<string | null> {
  const tiff = await tiffCanvas(bytes);
  const header = tiff ? { width: tiff.width, height: tiff.height } : readImageHeader(bytes);
  if (!header || header.width * header.height > maxDecodePixels) return null;
  const scale = Math.min(1, 2048 / Math.max(header.width, header.height), Math.sqrt(maxOcrPixels / (header.width * header.height)));
  const canvas = createCanvas(Math.max(1, Math.floor(header.width * scale)), Math.max(1, Math.floor(header.height * scale)));
  const ctx = canvas.getContext("2d");
  ctx.fillStyle = "white";
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.drawImage(tiff ?? await loadImage(Buffer.from(bytes)), 0, 0, canvas.width, canvas.height);
  if (tiff) tiff.width = tiff.height = 1;
  return recognizeCanvas(canvas);
}
