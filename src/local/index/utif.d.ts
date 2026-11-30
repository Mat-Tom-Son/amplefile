// UTIF.js publishes no types: the part the picture reader uses. Tags are `t` and their number.
declare module "utif" {
  interface Image { width: number; height: number; data?: Uint8Array; t254?: number[]; t255?: number[]; t256?: number[]; t257?: number[] }
  const UTIF: {
    decode(buffer: ArrayBuffer): Image[];
    decodeImage(buffer: ArrayBuffer, image: Image): void;
    toRGBA8(image: Image): Uint8Array;
  };
  export default UTIF;
}
