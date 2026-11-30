// The package publishes these types but its ESM export map omits the declaration entry.
declare module "tesseract-wasm" {
  export function createOCREngine(options: { wasmBinary: Uint8Array }): Promise<{
    loadModel(bytes: Uint8Array): void;
    loadImage(image: ImageData): void;
    setVariable(name: string, value: string): void;
    getText(): string;
    clearImage(): void;
    destroy(): void;
  }>;
}
