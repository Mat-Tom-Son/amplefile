import { watch, type FSWatcher } from "node:fs";
import { realpath } from "node:fs/promises";
import { basename } from "node:path";
import { watchConnectedFolderTree } from "./connected-folder-tree-watch.js";
import { isAlwaysHiddenConnectedFolderEntry, isConnectedFolderIgnored, readConnectedFolderIgnoreState } from "./connected-folder-ignore.js";
import { isHistoryAlwaysSkippedSegment } from "./history-capture-policy.js";

/**
 * Resolve the physical directory before handing it to libuv's Windows watcher.
 * Node 24's bundled libuv can abort when a watched root uses an 8.3 path but a
 * changed child is reported with its long path. Keep the logical Connected Folder root for
 * policy checks; only the native watcher needs this canonical path.
 */
export async function canonicalConnectedFolderWatchRoot(connectedFolderRoot: string): Promise<string> {
  try {
    return await realpath(connectedFolderRoot);
  } catch {
    return connectedFolderRoot;
  }
}

type Listener = (event: string, name: string | Buffer | null) => void;
type Subscriber = { change: Listener; error: (error: Error) => void; rulesChanged?: () => void; index?: boolean };
interface FolderWatch {
  ready: Promise<void>;
  readonly recursive: boolean;
  close(): void;
  show?(path: string): Promise<void>;
  rescan?(): void;
}

const watches = new Map<string, { folderId: string; watcher: FolderWatch; subscribers: Set<Subscriber> }>();

function openFolderWatch(root: string, logicalRoot: string, change: Listener, error: (error: Error) => void, followsChats: () => boolean): FolderWatch {
  if (process.platform === "linux") {
    let rules: ReturnType<typeof readConnectedFolderIgnoreState> | undefined;
    const tree = watchConnectedFolderTree(root, {
      onChange: change,
      onError: cause => error(cause instanceof Error ? cause : new Error(String(cause))),
      skipDirectory: async path => {
        // The index follows portable Chats, the only hidden tree it reads.
        if (path === ".amplefile" || path === ".amplefile/conversations" || path.startsWith(".amplefile/conversations/")) return !followsChats();
        if (isAlwaysHiddenConnectedFolderEntry(path) || isHistoryAlwaysSkippedSegment(basename(path))) return true;
        rules ??= readConnectedFolderIgnoreState(logicalRoot);
        return isConnectedFolderIgnored(path, (await rules).patterns);
      },
    });
    return {
      ready: tree.ready,
      get recursive() { return tree.complete(); },
      close: tree.close,
      show: tree.show,
      rescan() { rules = undefined; void tree.rescan(); },
    };
  }
  let recursive = true;
  let watcher: FSWatcher;
  try { watcher = watch(root, { recursive: true, persistent: false }, change); }
  catch { recursive = false; watcher = watch(root, { persistent: false }, change); }
  watcher.on("error", error);
  return { recursive, ready: Promise.resolve(), close: () => watcher.close() };
}

/** The window and background indexing share one native subscription per physical root. */
export function subscribeFolderChanges(root: string, folder: { id: string; connectedFolderRoot: string }, change: Listener, error: (error: Error) => void, options: Pick<Subscriber, "rulesChanged" | "index"> = {}) {
  const subscriber = { change, error, ...options };
  let entry = watches.get(root);
  if (!entry) {
    const subscribers = new Set<Subscriber>([subscriber]);
    const watcher = openFolderWatch(root, folder.connectedFolderRoot,
      (event, name) => { for (const subscriber of subscribers) subscriber.change(event, name); },
      cause => {
        if (watches.get(root)?.watcher === watcher) watches.delete(root);
        watcher.close();
        for (const subscriber of subscribers) subscriber.error(cause);
      },
      () => [...subscribers].some(item => item.index));
    entry = { folderId: folder.id, watcher, subscribers };
    watches.set(root, entry);
  } else {
    const addsIndex = options.index && ![...entry.subscribers].some(item => item.index);
    entry.subscribers.add(subscriber);
    if (addsIndex) entry.watcher.rescan?.();
  }
  const shared = entry;
  return {
    ready: shared.watcher.ready,
    get recursive() { return shared.watcher.recursive; },
    close() {
      if (!shared.subscribers.delete(subscriber)) return;
      if (!shared.subscribers.size && watches.get(root) === shared) { shared.watcher.close(); watches.delete(root); }
      else if (options.index && ![...shared.subscribers].some(item => item.index)) shared.watcher.rescan?.();
    },
  };
}

/** Watch a directory on screen even when it falls outside the Linux tree budget. */
export function noteConnectedFolderDirectoryShown(id: string, relativePath: string): void {
  for (const entry of watches.values()) if (entry.folderId === id) void entry.watcher.show?.(relativePath);
}

export function noteConnectedFolderIgnoreRulesChanged(id: string): void {
  for (const entry of watches.values()) {
    if (entry.folderId !== id) continue;
    for (const subscriber of entry.subscribers) subscriber.rulesChanged?.();
    entry.watcher.rescan?.();
  }
}
