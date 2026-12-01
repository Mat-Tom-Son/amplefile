import { realpath } from "node:fs/promises";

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
type Subscriber = { change: Listener; error: (error: Error) => void };
const watches = new Map<string, { watcher: FSWatcher; recursive: boolean; subscribers: Set<Subscriber> }>();
import { watch, type FSWatcher } from "node:fs";

/** The window and background indexing share one native subscription per physical root. */
export function subscribeFolderChanges(root: string, change: Listener, error: (error: Error) => void) {
  let entry = watches.get(root);
  if (!entry) {
    const subscribers = new Set<Subscriber>();
    const notify: Listener = (event, name) => { for (const subscriber of subscribers) subscriber.change(event, name); };
    let recursive = true;
    let watcher: FSWatcher;
    try { watcher = watch(root, { recursive: true, persistent: false }, notify); }
    catch { recursive = false; watcher = watch(root, { persistent: false }, notify); }
    entry = { watcher, recursive, subscribers };
    watches.set(root, entry);
    watcher.on("error", cause => {
      // Existing subscribers receive the failure. The next subscriber needs a live handle.
      if (watches.get(root) === entry) watches.delete(root);
      watcher.close();
      for (const subscriber of subscribers) subscriber.error(cause);
    });
  }
  const subscriber = { change, error };
  entry.subscribers.add(subscriber);
  const shared = entry;
  return { recursive: shared.recursive, close() {
    shared.subscribers.delete(subscriber);
    if (!shared.subscribers.size && watches.get(root) === shared) { shared.watcher.close(); watches.delete(root); }
  } };
}
