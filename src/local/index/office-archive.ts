import { indexExtractionBounds } from "./extract.js";
import { inflateRaw } from "node:zlib";
import { promisify } from "node:util";

const inflateRawAsync = promisify(inflateRaw);

export interface ZipEntry {
  name: string;
  method: 0 | 8;
  dataStart: number;
  compressedSize: number;
}

/**
 * The wanted members of an in-memory ZIP archive, from its central
 * directory. Encrypted members, other compression methods, and stored
 * members past the member bound are left out (and the archive marked
 * truncated); so are wanted members past the count bound. Wanted members
 * whose bytes overlap (one local header, or one deflate stream, behind
 * several entries) make the archive unreadable: that is how one small file
 * claims many large members. Returns null for a damaged archive.
 */
export function listZipEntries(bytes: Buffer, wanted: (name: string) => boolean): { entries: ZipEntry[]; truncated: boolean } | null {
  if (bytes.length < 22) return null;
  const minimumEnd = Math.max(0, bytes.length - 0xffff - 22);
  let end = -1;
  for (let offset = bytes.length - 22; offset >= minimumEnd; offset--) {
    if (bytes.readUInt32LE(offset) === 0x06054b50) { end = offset; break; }
  }
  if (end < 0) return null;
  const count = bytes.readUInt16LE(end + 10);
  let offset = bytes.readUInt32LE(end + 16);
  if (offset === 0xffffffff) return null;
  const entries: ZipEntry[] = [];
  /** Each wanted member's bytes from its local header to the end of its data. */
  const ranges: Array<[number, number]> = [];
  let truncated = false;
  for (let index = 0; index < count; index++) {
    if (offset + 46 > bytes.length || bytes.readUInt32LE(offset) !== 0x02014b50) return null;
    const flags = bytes.readUInt16LE(offset + 8);
    const method = bytes.readUInt16LE(offset + 10);
    const compressedSize = bytes.readUInt32LE(offset + 20);
    const nameLength = bytes.readUInt16LE(offset + 28);
    const extraLength = bytes.readUInt16LE(offset + 30);
    const commentLength = bytes.readUInt16LE(offset + 32);
    const localOffset = bytes.readUInt32LE(offset + 42);
    const name = bytes.subarray(offset + 46, offset + 46 + nameLength).toString("utf8");
    offset += 46 + nameLength + extraLength + commentLength;
    if (!wanted(name)) continue;
    if (flags & 1 || (method !== 0 && method !== 8)) { truncated = true; continue; }
    if (method === 0 && compressedSize > indexExtractionBounds.maxArchiveMemberBytes) { truncated = true; continue; }
    if (entries.length >= indexExtractionBounds.maxArchiveMembers) { truncated = true; continue; }
    if (localOffset + 30 > bytes.length || bytes.readUInt32LE(localOffset) !== 0x04034b50) return null;
    const dataStart = localOffset + 30 + bytes.readUInt16LE(localOffset + 26) + bytes.readUInt16LE(localOffset + 28);
    if (dataStart + compressedSize > bytes.length) return null;
    entries.push({ name, method: method as 0 | 8, dataStart, compressedSize });
    ranges.push([localOffset, dataStart + compressedSize]);
  }
  // Members whose bytes overlap (a shared header, or headers whose extra
  // field points at one stream) are how a small file claims many large
  // members: such an archive is unreadable.
  ranges.sort((a, b) => a[0] - b[0]);
  for (let index = 1; index < ranges.length; index++) if (ranges[index]![0] < ranges[index - 1]![1]) return null;
  return { entries, truncated };
}

/**
 * One member's bytes, inflated on the thread pool to at most the member
 * bound and what is left of the archive's total budget, which it spends.
 * Null when it would exceed either or does not inflate.
 */
export interface ZipBudget {
  remaining: number;
  /** `performance.now()` past which reading the document stops (`too-large`). */
  deadline?: number;
  signal?: AbortSignal;
}

export function zipBudget(options: { signal?: AbortSignal; deadline?: number } = {}): ZipBudget {
  return { remaining: indexExtractionBounds.maxArchiveTotalBytes, ...(options.deadline !== undefined ? { deadline: options.deadline } : {}), ...(options.signal ? { signal: options.signal } : {}) };
}

export async function inflateZipEntry(bytes: Buffer, entry: ZipEntry, budget: ZipBudget): Promise<Buffer | null> {
  aborted(budget.signal);
  if (budget.deadline !== undefined && performance.now() > budget.deadline) throw new Error("Document reading timed out.");
  const data = bytes.subarray(entry.dataStart, entry.dataStart + entry.compressedSize);
  const limit = Math.min(indexExtractionBounds.maxArchiveMemberBytes, budget.remaining);
  if (limit <= 0) return null;
  let out: Buffer;
  if (entry.method === 0) {
    if (data.length > limit) { budget.remaining -= limit; return null; }
    out = data;
  } else {
    // A member that inflates past its bound did that much work before it was
    // stopped: the budget is charged for it, so a run of such members ends.
    try { out = await inflateRawAsync(data, { maxOutputLength: limit }); } catch { budget.remaining -= limit; return null; }
  }
  aborted(budget.signal);
  budget.remaining -= out.length;
  return out;
}

/**
 * Every wanted member at once, within the same bounds as extraction (a total
 * inflated budget, a member count, no shared local headers). Extraction
 * itself reads one member at a time; this is for callers that want a map.
 */
export async function readZipMembers(bytes: Buffer, wanted: (name: string) => boolean): Promise<Map<string, Buffer> | null> {
  const archive = listZipEntries(bytes, wanted);
  if (!archive) return null;
  const budget = zipBudget();
  const members = new Map<string, Buffer>();
  for (const entry of archive.entries) {
    const data = await inflateZipEntry(bytes, entry, budget);
    if (data) members.set(entry.name, data);
  }
  return members;
}

function aborted(signal?: AbortSignal): void {
  if (signal?.aborted) throw Object.assign(new Error("Indexing stopped."), { name: "AbortError" });
}
