/**
 * Fitting a picture within a size and an encoded-byte budget: for an image a
 * Chat attaches and a banner image, and reading a generated picture's size. Uses the
 * canvas the thumbnails and the index already ship.
 */
import { createRequire } from "node:module";

export interface ResizedImage {
  /** Base64-encoded bytes. */
  data: string;
  mimeType: string;
  width: number;
  height: number;
  originalWidth: number;
  originalHeight: number;
  wasResized: boolean;
}

export interface ResizeOptions {
  maxWidth?: number;
  maxHeight?: number;
  /** The most base64 bytes the result may take; 4.5 MB leaves room under a provider's 5 MB image limit. */
  maxBytes?: number;
  jpegQuality?: number;
}

type CanvasModule = typeof import("@napi-rs/canvas");
let canvasModule: CanvasModule | undefined;
function canvas(): CanvasModule {
  return canvasModule ??= createRequire(import.meta.url)("@napi-rs/canvas") as CanvasModule;
}

/** A picture's width and height, or null when it cannot be read. */
export async function imageDimensions(bytes: Buffer): Promise<{ width: number; height: number } | null> {
  try {
    const image = await canvas().loadImage(bytes);
    return image.width && image.height ? { width: image.width, height: image.height } : null;
  } catch {
    return null;
  }
}

const base64Size =(bytes: number) => Math.ceil(bytes / 3) * 4;

/**
 * The picture as it is when it already fits; otherwise smaller, as the smaller of
 * PNG and JPEG, then at lower JPEG quality, then smaller again. Null when it
 * cannot be read or made to fit.
 */
export async function resizeImage(bytes: Buffer, mimeType: string, options: ResizeOptions = {}): Promise<ResizedImage | null> {
  const { maxWidth = 2000, maxHeight = 2000, maxBytes = 4.5 * 1024 * 1024, jpegQuality = 80 } = options;
  try {
    const { createCanvas, loadImage } = canvas();
    const image = await loadImage(bytes);
    const originalWidth = image.width, originalHeight = image.height;
    if (!originalWidth || !originalHeight) return null;
    if (originalWidth <= maxWidth && originalHeight <= maxHeight && base64Size(bytes.byteLength) < maxBytes) {
      return { data: bytes.toString("base64"), mimeType, width: originalWidth, height: originalHeight, originalWidth, originalHeight, wasResized: false };
    }
    const scale = Math.min(1, maxWidth / originalWidth, maxHeight / originalHeight);
    let width = Math.max(1, Math.round(originalWidth * scale));
    let height = Math.max(1, Math.round(originalHeight * scale));
    const qualities = [...new Set([jpegQuality, 85, 70, 55, 40])];
    for (;;) {
      const surface = createCanvas(width, height);
      surface.getContext("2d").drawImage(image, 0, 0, width, height);
      const png = surface.toBuffer("image/png");
      const jpegs = qualities.map((quality) => surface.toBuffer("image/jpeg", quality));
      const candidates = [
        ...(jpegs[0]!.byteLength < png.byteLength
          ? [{ bytes: jpegs[0]!, type: "image/jpeg" }, { bytes: png, type: "image/png" }]
          : [{ bytes: png, type: "image/png" }, { bytes: jpegs[0]!, type: "image/jpeg" }]),
        ...jpegs.slice(1).map((jpeg) => ({ bytes: jpeg, type: "image/jpeg" })),
      ];
      const fits = candidates.find((candidate) => base64Size(candidate.bytes.byteLength) < maxBytes);
      if (fits) return { data: fits.bytes.toString("base64"), mimeType: fits.type, width, height, originalWidth, originalHeight, wasResized: true };
      if (width === 1 && height === 1) return null;
      width = Math.max(1, Math.floor(width * 0.75));
      height = Math.max(1, Math.floor(height * 0.75));
    }
  } catch {
    return null;
  }
}
