export type SearchTextEncoding = "utf-8" | "utf-16le" | "utf-16be";

export function looksBinary(bytes: Buffer): boolean {
  if (bytes.includes(0)) return true;
  let controls = 0;
  for (const byte of bytes) if (byte < 9 || (byte > 13 && byte < 32)) controls++;
  return bytes.length > 0 && controls / bytes.length > 0.1;
}

/** An explicit Unicode signature wins. Without one, accept UTF-16 only with repeated ASCII in one byte lane. */
export function searchTextEncoding(sample: Buffer, path: string): SearchTextEncoding | null {
  const [a, b, c, d] = sample;
  if ((a === 0xff && b === 0xfe && c === 0 && d === 0) || (a === 0 && b === 0 && c === 0xfe && d === 0xff)) return null;
  if (a === 0xff && b === 0xfe) return "utf-16le";
  if (a === 0xfe && b === 0xff) return "utf-16be";
  if (a === 0xef && b === 0xbb && c === 0xbf) {
    return !looksBinary(sample.subarray(3)) || (sample.includes(0) && /\.log$/i.test(path)) ? "utf-8" : null;
  }
  if (!looksBinary(sample)) return "utf-8";

  const pairs = Math.floor(sample.length / 2);
  let little = 0, big = 0;
  for (let i = 0; i < pairs * 2; i += 2) {
    const lo = sample[i]!, hi = sample[i + 1]!;
    if (hi === 0 && asciiText(lo)) little++;
    if (lo === 0 && asciiText(hi)) big++;
  }
  if (pairs >= 4) {
    if (little >= pairs * 0.65 && big <= pairs * 0.05) return "utf-16le";
    if (big >= pairs * 0.65 && little <= pairs * 0.05) return "utf-16be";
  }
  return sample.includes(0) && /\.log$/i.test(path) ? "utf-8" : null;
}

function asciiText(byte: number): boolean {
  return (byte >= 32 && byte < 127) || byte === 9 || byte === 10 || byte === 13;
}

/** Strict decoding; arbitrary bytes never get replacement characters or a guessed single-byte encoding. */
export function decodeSearchText(bytes: Buffer, encoding: SearchTextEncoding, path: string, partial = false): string | null {
  let text: string;
  try { text = new TextDecoder(encoding, { fatal: true, ignoreBOM: true }).decode(bytes, { stream: partial }); }
  catch { return null; }
  if (encoding !== "utf-8" && /[\u0001-\u0008\u000e-\u001f\u007f-\u009f]/u.test(text)) return null;
  if (!text.includes("\0")) return text;
  if (!/\.log$/i.test(path) || !text.includes("\n") || text.length < 32 || /[\x01-\x08\x0e-\x1a\x1c-\x1f]/u.test(text)) return null;
  let nulls = 0;
  for (let at = text.indexOf("\0"); at >= 0; at = text.indexOf("\0", at + 1)) {
    if (++nulls > Math.max(1, text.length / 1024)) return null;
  }
  return text.replaceAll("\0", " ");
}

export function readSearchText(bytes: Buffer, path: string, partial = false): string | null {
  const encoding = searchTextEncoding(bytes.subarray(0, 8192), path);
  if (!encoding) return null;
  const text = decodeSearchText(bytes, encoding, path, partial);
  return text === null ? null : text.replace(/^\uFEFF/u, "");
}
