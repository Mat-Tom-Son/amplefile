export type SearchTextEncoding = "utf-8" | "utf-16le" | "utf-16be";

export function looksBinary(bytes: Buffer): boolean {
  if (bytes.includes(0)) return true;
  let controls = 0;
  for (const byte of bytes) if (byte < 9 || (byte > 13 && byte < 32)) controls++;
  return bytes.length > 0 && controls / bytes.length > 0.1;
}

/** Bounded encoding evidence that can cross a page boundary without carrying file text. */
export function encodingSample() {
  return { bytes: 0, prefix: [] as number[], hasNull: false, controls: 0, little: 0, big: 0, lastZero: false, lastAscii: false };
}

export function sampleSearchBytes(sample: ReturnType<typeof encodingSample>, bytes: Buffer): void {
  for (const byte of bytes) {
    if (sample.bytes < 4) sample.prefix.push(byte);
    if (byte === 0) sample.hasNull = true;
    if (byte < 9 || (byte > 13 && byte < 32)) sample.controls++;
    if (sample.bytes % 2 === 0) {
      sample.lastZero = byte === 0;
      sample.lastAscii = asciiText(byte);
    } else {
      if (sample.lastAscii && byte === 0) sample.little++;
      if (sample.lastZero && asciiText(byte)) sample.big++;
    }
    sample.bytes++;
  }
}

/** An explicit Unicode signature wins. Without one, accept UTF-16 only with repeated ASCII in one byte lane. */
export function sampledSearchEncoding(sample: ReturnType<typeof encodingSample>, path: string): SearchTextEncoding | null {
  const [a, b, c, d] = sample.prefix;
  if ((a === 0xff && b === 0xfe && c === 0 && d === 0) || (a === 0 && b === 0 && c === 0xfe && d === 0xff)) return null;
  if (a === 0xff && b === 0xfe) return "utf-16le";
  if (a === 0xfe && b === 0xff) return "utf-16be";
  const logWithNul = sample.hasNull && /\.log$/i.test(path);
  const utf8Bom = a === 0xef && b === 0xbb && c === 0xbf;
  if (!sample.hasNull && sample.controls <= (sample.bytes - (utf8Bom ? 3 : 0)) * 0.1) return "utf-8";
  if (!utf8Bom) {
    const pairs = Math.floor(sample.bytes / 2);
    if (pairs >= 4 && sample.little >= pairs * 0.65 && sample.big <= pairs * 0.05) return "utf-16le";
    if (pairs >= 4 && sample.big >= pairs * 0.65 && sample.little <= pairs * 0.05) return "utf-16be";
  }
  return logWithNul ? "utf-8" : null;
}

export function searchTextEncoding(bytes: Buffer, path: string): SearchTextEncoding | null {
  const sample = encodingSample();
  sampleSearchBytes(sample, bytes);
  return sampledSearchEncoding(sample, path);
}

function asciiText(byte: number): boolean {
  return (byte >= 32 && byte < 127) || byte === 9 || byte === 10 || byte === 13;
}

/** Strict decoding shared by whole-file indexing and paged search. */
export function decodeSearchChunk(bytes: Buffer, encoding: SearchTextEncoding, partial = false): string | null {
  let text: string;
  try { text = new TextDecoder(encoding, { fatal: true, ignoreBOM: true }).decode(bytes, { stream: partial }); }
  catch { return null; }
  if (encoding !== "utf-8" && /[\u0001-\u0008\u000e-\u001f\u007f-\u009f]/u.test(text)) return null;
  return text;
}

export function logTextStats() {
  return { characters: 0, nulls: 0, newline: false, controls: false };
}

export function countLogText(stats: ReturnType<typeof logTextStats>, text: string): void {
  stats.characters += text.length;
  stats.newline ||= text.includes("\n");
  stats.controls ||= /[\x01-\x08\x0e-\x1a\x1c-\x1f]/u.test(text);
  for (let at = text.indexOf("\0"); at >= 0; at = text.indexOf("\0", at + 1)) stats.nulls++;
}

/** Each remaining byte can add at most one decoded character to the final count. */
export function readableLog(stats: ReturnType<typeof logTextStats>, remainingBytes = 0): boolean {
  if (!stats.nulls) return true;
  const maxCharacters = stats.characters + remainingBytes;
  return !stats.controls && (stats.newline || remainingBytes > 0) && maxCharacters >= 32 && stats.nulls <= Math.max(1, maxCharacters / 1024);
}

export function decodeSearchText(bytes: Buffer, encoding: SearchTextEncoding, path: string, partial = false): string | null {
  const text = decodeSearchChunk(bytes, encoding, partial);
  if (!text?.includes("\0")) return text;
  if (!/\.log$/i.test(path)) return null;
  const stats = logTextStats();
  countLogText(stats, text);
  return readableLog(stats) ? text.replaceAll("\0", " ") : null;
}

export function readSearchText(bytes: Buffer, path: string, partial = false): string | null {
  const encoding = searchTextEncoding(bytes.subarray(0, 8192), path);
  if (!encoding) return null;
  const text = decodeSearchText(bytes, encoding, path, partial);
  return text === null ? null : text.replace(/^\uFEFF/u, "");
}
