import { type Dirent } from "node:fs";
import { opendir } from "node:fs/promises";

/** Keep the next ordered slice while walking a directory of any width. */
export async function searchDirectoryPage(
  path: string, limit: number, include: (entry: Dirent) => boolean,
  compare: (left: Dirent, right: Dirent) => number, signal?: AbortSignal,
) {
  const entries: Dirent[] = [];
  let more = false;
  for await (const entry of await opendir(path)) {
    signal?.throwIfAborted();
    if (!include(entry)) continue;
    entries.push(entry);
    if (entries.length >= limit * 2) {
      entries.sort(compare).length = limit;
      more = true;
    }
  }
  entries.sort(compare);
  if (entries.length > limit) { entries.length = limit; more = true; }
  return { entries, more };
}

export function compareEntryNames(left: Dirent, right: Dirent): number {
  return left.name < right.name ? -1 : left.name > right.name ? 1 : 0;
}
