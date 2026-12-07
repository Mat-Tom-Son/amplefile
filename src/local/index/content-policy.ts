/**
 * The indexable files of one Connected Folder (docs/index-and-recall.md).
 *
 * This is not a new rule set: it is the walk Search and History already
 * agree on, built from their primitives.
 *
 * - Always-hidden entries (`.amplefile/`, `.pi/`, and the rest of the
 *   built-in hidden set) and Office lock files, as Search leaves out.
 * - The folder's ignore rules, as Search and Files apply them.
 * - Nested registered Connected Folder roots: a parent's index stops at a
 *   nested root, which keeps its own index.
 * - Symbolic links are never followed.
 * - The History capture policy's directory skips: version-control
 *   internals, installed dependencies, virtual environments, `CACHEDIR.TAG`
 *   caches, and gitignored directories.
 *
 * The walk is bounded like the Automation file observer (files, visited
 * entries, depth) and reports which bound stopped it.
 *
 * On macOS a cloud placeholder (a file a sync service has not downloaded)
 * reports `blocks === 0` with `size > 0`. Such a file is listed as not
 * downloaded and is never opened.
 */

import { execFile } from "node:child_process";
import { lstat, opendir } from "node:fs/promises";
import { join } from "node:path";

import { isAlwaysHiddenConnectedFolderEntry, isConnectedFolderIgnored, readConnectedFolderIgnoreState } from "../connected-folder-ignore.js";
import { comparableRelative, nestedRegisteredConnectedFolderPaths, resolveConnectedFolderPath } from "../connected-folder.js";
import { createFullHistoryCapturePolicy, isHistoryAlwaysSkippedSegment } from "../history-capture-policy.js";
import { isOfficeLockFileName } from "../office-lock-files.js";
import { indexFileVersion } from "../file-version.js";

export const connectedFolderIndexWalkBounds = Object.freeze({
  maxFiles: 50_000,
  maxVisitedEntries: 200_000,
  maxDepth: 64,
});

export interface IndexableFile {
  /** Connected Folder–relative, `/`-separated. */
  path: string;
  size: number;
  mtimeMs: number;
  identity: string;
  /** A cloud placeholder: listed, never read. */
  notDownloaded: boolean;
}

export interface IndexWalkExclusions {
  hidden: number;
  lockFile: number;
  ignored: number;
  nested: number;
  generated: number;
  gitignored: number;
  symbolicLink: number;
  nonRegular: number;
  unreadable: number;
}

export interface IndexWalkResult {
  files: IndexableFile[];
  /** Entries left out, each counted once at the entry (a directory's descendants are not counted). */
  excluded: IndexWalkExclusions;
  /** The bound that stopped the walk, or null when it saw everything it could. */
  stoppedBy: "files" | "entries" | "depth" | null;
  /** True when no bound stopped the walk and no directory was unreadable. */
  complete: boolean;
}

export interface IndexWalkOptions {
  signal?: AbortSignal;
  bounds?: Partial<typeof connectedFolderIndexWalkBounds>;
  /** Asked before each directory; true stops the walk as aborted. */
  shouldStop?: () => boolean;
}

/** One policy snapshot per walk or recall. Directory decisions are shared by sibling hits. */
export async function indexFilePolicy(root: string) {
  const { patterns } = await readConnectedFolderIgnoreState(root, true);
  const nested = new Set((await nestedRegisteredConnectedFolderPaths(root)).map(comparableRelative));
  const history = await createFullHistoryCapturePolicy(root, patterns);
  function exclusion(path: string, name: string): keyof IndexWalkExclusions | null {
    if (isAlwaysHiddenConnectedFolderEntry(name)) return "hidden";
    if (isOfficeLockFileName(name)) return "lockFile";
    if (nested.has(comparableRelative(path))) return "nested";
    if (isConnectedFolderIgnored(path, patterns)) return "ignored";
    return null;
  }
  // Load the ancestor rules in walk order, without following a replaced directory symlink.
  const directories = new Map<string, Promise<boolean>>();
  function enter(path: string): Promise<boolean> {
    const cached = directories.get(path);
    if (cached) return cached;
    const result = (async () => {
      const absolute = join(root, path);
      if (path) {
        const slash = path.lastIndexOf("/");
        if (!await enter(slash < 0 ? "" : path.slice(0, slash))) return false;
        if (exclusion(path, path.slice(slash + 1)) || !(await lstat(absolute)).isDirectory() || await history.excludeDirectory(path, absolute)) return false;
      }
      await history.enterDirectory(path, absolute);
      return true;
    })();
    directories.set(path, result);
    return result;
  }
  async function allows(path: string) {
    const slash = path.lastIndexOf("/");
    return !exclusion(path, path.slice(slash + 1)) && !history.excludeFile(path) && await enter(slash < 0 ? "" : path.slice(0, slash));
  }
  async function fileInfo(path: string, signal?: AbortSignal) {
    if (!await allows(path).catch(() => false)) return null;
    let info;
    try { info = await lstat(resolveConnectedFolderPath(root, path), { bigint: true }); } catch { return null; }
    if (!info?.isFile()) return null;
    if (isCloudPlaceholder(info) && (await datalessPaths(root, [path], signal))?.has(path) !== false) return null;
    return indexFileVersion(info);
  }
  return { exclusion, history, allows, fileInfo };
}

export async function listIndexableFiles(connectedFolderRoot: string, options: IndexWalkOptions = {}): Promise<IndexWalkResult> {
  const bounds = { ...connectedFolderIndexWalkBounds, ...options.bounds };
  const excluded: IndexWalkExclusions = { hidden: 0, lockFile: 0, ignored: 0, nested: 0, generated: 0, gitignored: 0, symbolicLink: 0, nonRegular: 0, unreadable: 0 };
  const files: IndexableFile[] = [];
  let visited = 0;
  let stoppedBy: IndexWalkResult["stoppedBy"] = null;
  const stack: Array<{ path: string; depth: number }> = [{ path: "", depth: 0 }];
  const policy = await indexFilePolicy(connectedFolderRoot).catch(() => null);
  if (!policy) { excluded.unreadable++; return { files, excluded, stoppedBy, complete: false }; }
  walk: while (stack.length) {
    stopIfAsked(options);
    const { path: directory, depth } = stack.pop()!;
    const entries = [];
    try {
      const absoluteDirectory = resolveConnectedFolderPath(connectedFolderRoot, directory);
      await policy.history.enterDirectory(directory, absoluteDirectory);
      for await (const entry of await opendir(absoluteDirectory)) {
        if (entries.length % 256 === 255) stopIfAsked(options);
        if (visited + entries.length >= bounds.maxVisitedEntries) { stoppedBy = "entries"; break; }
        entries.push(entry);
      }
    } catch (error) {
      if ((error as Error).name === "AbortError") throw error;
      excluded.unreadable++;
      continue;
    }
    entries.sort((a, b) => a.name < b.name ? -1 : a.name > b.name ? 1 : 0);
    const subdirectories: string[] = [];
    for (const entry of entries) {
      visited++;
      const path = directory ? `${directory}/${entry.name}` : entry.name;
      const excludedBy = policy.exclusion(path, entry.name);
      if (excludedBy) { excluded[excludedBy]++; continue; }
      if (entry.isSymbolicLink()) { excluded.symbolicLink++; continue; }
      if (entry.isDirectory()) {
        const reason = await policy.history.excludeDirectory(path, join(connectedFolderRoot, path)).catch(() => "unreadable");
        if (reason === "unreadable") { excluded.unreadable++; continue; }
        if (reason === "builtin") { excluded.generated++; continue; }
        if (reason === "gitignore") { excluded.gitignored++; continue; }
        if (reason === "connected-folder_ignore") { excluded.ignored++; continue; }
        if (depth + 1 > bounds.maxDepth) { stoppedBy ??= "depth"; continue; }
        subdirectories.push(path);
        continue;
      }
      if (!entry.isFile()) { excluded.nonRegular++; continue; }
      if (policy.history.excludeFile(path)) { excluded.generated++; continue; }
      const info = await lstat(join(connectedFolderRoot, path), { bigint: true }).catch((error: NodeJS.ErrnoException) => error.code === "ENOENT" ? "gone" as const : null);
      // A file removed or renamed since the listing is simply not there.
      if (info === "gone") continue;
      if (!info) { excluded.unreadable++; continue; }
      if (!info.isFile()) { if (info.isSymbolicLink()) excluded.symbolicLink++; else excluded.nonRegular++; continue; }
      if (files.length >= bounds.maxFiles) { stoppedBy = "files"; break walk; }
      files.push({
        path,
        ...indexFileVersion(info),
        notDownloaded: isCloudPlaceholder(info),
      });
    }
    if (stoppedBy === "entries") break;
    // Depth-first in name order: push in reverse so the first name is walked first.
    for (const path of subdirectories.reverse()) stack.push({ path, depth: depth + 1 });
  }
  // No blocks with a size is only a hint (a sparse or compressed file looks
  // the same); the file system's dataless flag says which are placeholders.
  const candidates = files.filter((file) => file.notDownloaded);
  if (candidates.length) {
    const dataless = await datalessPaths(connectedFolderRoot, candidates.map((file) => file.path), options.signal);
    for (const file of candidates) file.notDownloaded = dataless === null || dataless.has(file.path);
  }
  return { files, excluded, stoppedBy, complete: stoppedBy === null && excluded.unreadable === 0 };
}

/**
 * A cheap first check for a file-change event: false when the changed path
 * cannot matter to the index (hidden support folders other than Chat
 * records, Office lock files, version-control internals, installed
 * dependencies and caches by name, ignored paths). An event with no path may
 * matter. The sync itself applies the full policy.
 */
export function mayAffectConnectedFolderIndex(relativePath: string | null, ignorePatterns: readonly string[] = []): boolean {
  if (!relativePath) return true;
  const segments = relativePath.split("/").filter(Boolean);
  if (segments[0] === ".amplefile") return segments[1] === "conversations";
  if (segments.some((segment) => isAlwaysHiddenConnectedFolderEntry(segment) || isOfficeLockFileName(segment) || isHistoryAlwaysSkippedSegment(segment))) return false;
  return !isConnectedFolderIgnored(relativePath, [...ignorePatterns]);
}

/** `SF_DATALESS` in `st_flags`: the file's contents live with a sync service, not on this disk. */
const sfDataless = 0x40000000;

/**
 * Which of these paths macOS marks dataless (a cloud placeholder), read with
 * the system's `stat -f %f` a batch at a time, since Node does not expose
 * `st_flags`. Null when that cannot be read; callers then treat every
 * candidate as not downloaded, which never opens a placeholder.
 */
export async function datalessPaths(root: string, paths: string[], signal?: AbortSignal): Promise<Set<string> | null> {
  const flagsOf = (batch: string[]) => new Promise<string[] | null>((resolve) => {
    execFile("/usr/bin/stat", ["-f", "%f", "--", ...batch.map((path) => join(root, path))], { timeout: 10_000, maxBuffer: 1024 * 1024, ...(signal ? { signal } : {}) }, (error, stdout) => {
      const lines = stdout.trim() ? stdout.trim().split("\n") : [];
      resolve(!error && lines.length === batch.length ? lines : null);
    });
  });
  const dataless = new Set<string>();
  for (let start = 0; start < paths.length; start += 200) {
    const batch = paths.slice(start, start + 200);
    const flags = await flagsOf(batch);
    if (flags) { batch.forEach((path, index) => { if (Number(flags[index]) & sfDataless) dataless.add(path); }); continue; }
    // One file that vanished or could not be read fails the whole batch:
    // each is asked alone, and one that still cannot be read is treated as a
    // placeholder (never opened) for this pass.
    for (const path of batch) {
      if (signal?.aborted) return null;
      const single = await flagsOf([path]);
      if (!single || Number(single[0]) & sfDataless) dataless.add(path);
    }
  }
  return dataless;
}

/** The hint for a cloud placeholder on macOS: a non-empty file holding no blocks on disk. A sparse or compressed file can look the same, so the walk confirms each with the dataless flag. */
export function isCloudPlaceholder(info: { size: number | bigint; blocks: number | bigint }): boolean {
  return process.platform === "darwin" && Number(info.blocks) === 0 && Number(info.size) > 0;
}

function stopIfAsked(options: IndexWalkOptions): void {
  if (options.signal?.aborted || options.shouldStop?.()) {
    throw Object.assign(new Error("Indexing stopped."), { name: "AbortError" });
  }
}
