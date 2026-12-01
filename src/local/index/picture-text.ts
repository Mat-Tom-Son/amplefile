import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { gunzipSync } from "node:zlib";
import { createCanvas, loadImage } from "@napi-rs/canvas";
import { indexReaderBounds } from "./reader-contract.js";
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
export async function releaseEngine(): Promise<void> {
  const previous = loading;
  loading = undefined;
  (await previous?.catch(() => undefined))?.destroy();
}
export async function recognizeCanvas(canvas: ReturnType<typeof createCanvas> | import("@napi-rs/canvas").Canvas, page = true): Promise<string> {
  const engine = await (loading ??= openEngine());
  try {
    const pixels = canvas.getContext("2d").getImageData(0, 0, canvas.width, canvas.height);
    engine.loadImage(pixels as unknown as ImageData);
    engine.setVariable("tessedit_pageseg_mode", "3");
    const text = engine.getText().trim();
    if (text || !page) return text;
    // A small receipt against a busy background can have no page-sized text block.
    engine.loadImage(pixels as unknown as ImageData);
    engine.setVariable("tessedit_pageseg_mode", "6");
    return engine.getText().trim();
  } finally { engine.clearImage(); }
}
function ocrCanvas(width: number, height: number) {
  const scale = Math.min(1, 2048 / Math.max(width, height), Math.sqrt(maxOcrPixels / (width * height)));
  return createCanvas(Math.max(1, Math.floor(width * scale)), Math.max(1, Math.floor(height * scale)));
}

export async function pictureText(bytes: Uint8Array, labels: boolean): Promise<{ text: string; truncated: boolean } | null> {
  const header = readImageHeader(bytes);
  if (!header || header.width * header.height > maxDecodePixels) return null;
  const canvas = ocrCanvas(header.width, header.height);
  try {
    const ctx = canvas.getContext("2d");
    ctx.fillStyle = "white";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.drawImage(await loadImage(Buffer.from(bytes)), 0, 0, canvas.width, canvas.height);
    if (!labels) return { text: await recognizeCanvas(canvas, false), truncated: false };
    const { pictureLabels } = await import("./picture-labels.js");
    return await pictureLabels(canvas);
  } finally { canvas.width = canvas.height = 1; }
}

/** Decode only this batch's full-resolution TIFF directories. Reduced-resolution previews are not pages. */
export async function readTiff(bytes: Uint8Array, from: number, limit: number): Promise<Record<string, unknown>> {
  const { default: UTIF } = await import("utif");
  const buffer = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
  try {
    const images = UTIF.decode(buffer).filter(image => !((image.t254?.[0] ?? 0) & 5) && image.t255?.[0] !== 2);
    if (!images.length) return { type: "not-read", reason: "damaged" };
    const pages: string[] = [];
    let truncated = false, characters = 0;
    for (const image of images.slice(from - 1, from - 1 + limit)) {
      const width = image.t256?.[0] ?? 0, height = image.t257?.[0] ?? 0;
      if (!(width > 0 && height > 0) || width * height > maxDecodePixels) {
        pages.push("");
        truncated = true;
        continue;
      }
      const canvas = createCanvas(width, height);
      const target = ocrCanvas(width, height);
      try {
        UTIF.decodeImage(buffer, image);
        const ctx = canvas.getContext("2d"), pixels = ctx.createImageData(width, height);
        pixels.data.set(UTIF.toRGBA8(image));
        ctx.putImageData(pixels, 0, 0);
        target.getContext("2d").drawImage(canvas, 0, 0, target.width, target.height);
        const text = await recognizeCanvas(target);
        const kept = text.slice(0, indexReaderBounds.maxPdfCharacters - characters);
        truncated ||= kept.length < text.length;
        characters += kept.length;
        pages.push(kept);
      } catch { pages.push(""); truncated = true; }
      finally {
        delete image.data;
        canvas.width = canvas.height = target.width = target.height = 1;
      }
    }
    if (truncated && from === 1 && pages.length === images.length && pages.every(text => !text)) return { type: "not-read", reason: "damaged" };
    return { type: "read", pages, pageCount: images.length, truncated };
  } catch { return { type: "not-read", reason: "damaged" }; }
}
