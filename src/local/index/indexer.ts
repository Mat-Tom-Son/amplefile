/**
 * Keeps each Connected Folder's index current (docs/index-and-recall.md).
 *
 * A sync walks the folder's metadata, compares size and modification time
 * with what the index holds, hashes, extracts, and embeds what changed, and
 * drops what is gone. Then it does the same for the folder's Chats.
 *
 * It is a good citizen:
 * - one Connected Folder at a time, in small steps, abortable at every await;
 * - no file is held open across an await beyond one bounded read;
 * - while a deletion, restore, Eject, or any other Connected Folder
 *   reservation is held, it stops at the next step and holds no handle on
 *   the folder; it never reserves anything itself, so it never causes a busy
 *   refusal;
 * - it checks the folder is still registered at that root right before it
 *   opens the index, so it never recreates the state of a folder being
 *   removed.
 */

import { existsSync } from "node:fs";
import { lstat, readdir, stat } from "node:fs/promises";
import { join } from "node:path";

import { conversationsDir, listConversations, readConversation } from "../agent/chat-store.js";
import { indexFilePolicy, listIndexableFiles, type IndexWalkOptions, type IndexWalkResult } from "./content-policy.js";
import { createDefaultConnectedFolderIndexEmbedder, embeddedVector, isEmbedMiss, type ConnectedFolderIndexEmbedder } from "./embedder.js";
import { chunkChatMessage, extractIndexableFile, indexedContentKindForPath, type ExtractOptions } from "./extract.js";
import { IndexReader } from "./reader.js";
import { indexReaderVersion, isPdfNotReadReason } from "./reader-contract.js";
import { clearRecallMemo, disabledRecall, recallConnectedFolder, readConnectedFolderIndexCoverage, type RecallCoverage, type RecallOptions, type RecallResult } from "./recall.js";
import { ampleFileAgentRoot, ampleFileAgentScopeId, ampleFileStateRoot } from "../state-paths.js";
import { chatMessageDigest, ConnectedFolderIndexStore, connectedFolderIndexDir, deleteIndexDirectory, type IndexedFileRow } from "./store.js";
import { drainVectorCache, forgetCachedVectors } from "./vector-cache.js";

export interface IndexedConnectedFolder {
  id: string;
  connectedFolderRoot: string;
  /**
   * A scope with Chats and no files to walk: the AmpleFile Agent's own
   * transcripts. Its root is application state, never walked as a Connected
   * Folder; only its Chats are synced. The Agent's scope id is always this.
   */
  chatsOnly?: boolean;
}

/** An empty, complete walk: a Chats-only scope has no files to read, and says so. */
const noFiles: IndexWalkResult = { files: [], excluded: { hidden: 0, lockFile: 0, ignored: 0, nested: 0, generated: 0, gitignored: 0, symbolicLink: 0, nonRegular: 0, unreadable: 0 }, stoppedBy: null, complete: true };

export interface ConnectedFolderIndexServiceOptions {
  embedder?: ConnectedFolderIndexEmbedder;
  onStart?: (connectedFolderId: string) => void;
  /** True while any reservation is held on the folder; the indexer stops and waits. */
  isReserved?: (connectedFolderId: string) => boolean;
  /** The folder as registered now, or null when it is no longer registered. */
  resolve?: (connectedFolderId: string) => Promise<IndexedConnectedFolder | null>;
  extract?: ExtractOptions;
  walkBounds?: IndexWalkOptions["bounds"];
  /** Debounces for the background triggers. */
  delays?: Partial<{ shownMs: number; changedMs: number; turnMs: number; retryMs: number }>;
  /** How long `forget` and `quiesce` wait for a stopped sync before letting it go. */
  stopWaitMs?: number;
}

export interface ConnectedFolderIndexStatus extends RecallCoverage {
  connectedFolderId: string;
  /**
   * A sync is due (waiting out a debounce or a retry pause) but has not
   * started; `running` covers one running or queued. A window that follows
   * the index is notified when its pass starts.
   */
  scheduled?: boolean;
  queued?: true;
  /** Set when the last sync stopped for a reservation and will try again. */
  stoppedFor?: "reserved";
  /** The last failure the index worker reported (bounded, no file content), for diagnosing words-only ranking. */
  embedderDetail?: string;
  /** Whether the index worker embeds on the GPU or the CPU (now, or last time it ran). */
  embedderMode?: "gpu" | "cpu";
}

export type ConnectedFolderIndexTrigger = "query" | "shown" | "changed" | "turn" | "stale" | "retry";

const chatMessageKindsLeftOut = new Set(["conversation_lifecycle", "conversation_title", "assistant_continuation", "context_compaction"]);
const maxConversations = 2_000;
const maxMessagesPerConversation = 5_000;
const embedBatch = 16;
/** A folder's wait after a pass that only ended the worker: a minute, doubling with each such pass, at most an hour. */
const firstEmbedHoldMs = 60_000;
const maxEmbedHoldMs = 60 * 60_000;
/** Chunks that ended the worker, with no vector made between them, before a folder's pass leaves the rest for its next one. */
const maxStrikesPerPass = 9;
/** Contents dropped per transaction when their files are gone. */
const garbageSlice = 100;
/** Rows compared or dropped per transaction. */
const compareSlice = 2_000;
/** Unseen rows checked against the disk after an incomplete walk, per pass. */
const maxGoneChecks = 5_000;
/** Passes a file is retried after its extraction helper failed, before it is recorded unreadable. */
const maxExtractionAttempts = 3;
/**
 * A file given up on after reads that failed for reasons that can pass is
 * tried again later, backing off each time: six hours, a day, then weekly.
 */
function slowRetryDelayMs(slowRetries: number): number {
  return [6 * 60 * 60_000, 24 * 60 * 60_000][slowRetries] ?? 7 * 24 * 60 * 60_000;
}
/** Reads in all of a file whose reading never finished (it stopped the app), before it is given up on until its bytes change. */
const maxStoppedTheAppReads = 5;
/** Chunks written per transaction when a file's content is stored. */
const contentSlice = 250;
/** The wait before retry `attempt`: a minute, then five. */
function retryDelayMs(attempt: number): number {
  return attempt <= 1 ? 60_000 : 5 * 60_000;
}

export class ConnectedFolderIndexService {
  readonly embedder: ConnectedFolderIndexEmbedder;
  readonly #isReserved: (connectedFolderId: string) => boolean;
  readonly #resolve: (connectedFolderId: string) => Promise<IndexedConnectedFolder | null>;
  readonly #extract: ExtractOptions;
  readonly #walkBounds: IndexWalkOptions["bounds"];
  readonly #delays: { shownMs: number; changedMs: number; turnMs: number; retryMs: number };
  readonly #stopWaitMs: number;
  readonly #queue = new Map<string, IndexedConnectedFolder>();
  readonly #timers = new Map<string, NodeJS.Timeout>();
  readonly #due = new Map<string, number>();
  readonly #waiters = new Map<string, Array<() => void>>();
  readonly #stoppedFor = new Map<string, "reserved">();
  readonly #syncedThisRun = new Set<string>();
  #running: { folder: IndexedConnectedFolder; controller: AbortController; done: Promise<void> } | null = null;
  readonly #lifetime = new AbortController();
  readonly #openWork = new Set<Promise<unknown>>();
  readonly #onStart?: (id: string) => void;

  get enabled(): boolean { return !this.#lifetime.signal.aborted; }

  /** Shutdown waits for every open search or Chat-index handle. */
  async whileEnabled<T>(run: (signal: AbortSignal) => Promise<T>): Promise<T | undefined> {
    if (!this.enabled) return;
    const work = run(this.#lifetime.signal);
    this.#openWork.add(work);
    try { return await work; } finally { this.#openWork.delete(work); }
  }

  constructor(options: ConnectedFolderIndexServiceOptions = {}) {
    this.#onStart = options.onStart;
    this.embedder = options.embedder ?? createDefaultConnectedFolderIndexEmbedder();
    this.#isReserved = options.isReserved ?? (() => false);
    this.#resolve = options.resolve ?? (async () => null);
    // PDFs are read by a reader process of the index's own unless the caller passes one (or none).
    this.#extract = { ...options.extract, pdf: options.extract?.pdf !== undefined ? options.extract.pdf : new IndexReader() };
    this.#walkBounds = options.walkBounds;
    this.#delays = { shownMs: 2_000, changedMs: 5_000, turnMs: 3_000, retryMs: 15_000, ...options.delays };
    this.#stopWaitMs = options.stopWaitMs ?? 3_000;
  }

  /** Asks for a sync after the trigger's debounce; a later request for the same folder replaces an earlier one. */
  schedule(folder: IndexedConnectedFolder, trigger: ConnectedFolderIndexTrigger, delayMs?: number): void {
    if (!this.enabled) return;
    // A timer past Node's 32-bit limit would fire at once; anything that far off waits for another trigger.
    if (delayMs !== undefined && delayMs > 2 ** 31 - 1) return;
    const delay = delayMs !== undefined ? delayMs : trigger === "shown" ? this.#delays.shownMs
      : trigger === "changed" ? this.#delays.changedMs
      : trigger === "turn" ? this.#delays.turnMs
      : trigger === "retry" ? this.#delays.retryMs
      : 0;
    const due = Date.now() + Math.max(0, delay);
    const existing = this.#timers.get(folder.id);
    // A burst of changes keeps the earliest pending sync rather than pushing it back.
    if (existing && (this.#due.get(folder.id) ?? Infinity) <= due) return;
    if (existing) clearTimeout(existing);
    this.#timers.delete(folder.id);
    this.#due.delete(folder.id);
    if (delay <= 0) { this.#enqueue(folder); return; }
    const timer = setTimeout(() => { this.#timers.delete(folder.id); this.#due.delete(folder.id); this.#enqueue(folder); }, delay);
    timer.unref();
    this.#timers.set(folder.id, timer);
    this.#due.set(folder.id, due);
  }

  /** Syncs now (queued behind the folder being synced, if any) and resolves when that sync ends, or after `waitMs`. */
  async sync(folder: IndexedConnectedFolder, options: { waitMs?: number } = {}): Promise<void> {
    if (!this.enabled) return;
    const done = new Promise<void>((resolve) => {
      const list = this.#waiters.get(folder.id) ?? [];
      list.push(resolve);
      this.#waiters.set(folder.id, list);
    });
    this.schedule(folder, "query");
    if (options.waitMs === undefined) return done;
    let timer: NodeJS.Timeout | undefined;
    await Promise.race([done, new Promise<void>((resolve) => { timer = setTimeout(resolve, options.waitMs); timer.unref(); })]);
    clearTimeout(timer);
  }

  /**
   * Ranked search: brings the index up to date (waiting at most `waitMs`),
   * then queries it. A stale hit queues its folder for another pass.
   */
  async recall(folder: IndexedConnectedFolder, query: string, options: Omit<RecallOptions, "embedder" | "onStale" | "running"> & {
    waitMs?: number;
    /**
     * `wait` (the default) syncs first, waiting at most `waitMs`; `background`
     * answers from the index as it is and asks for a sync after the shown
     * debounce, so a search across many folders never queues a pass per query.
     */
    refresh?: "wait" | "background";
  } = {}): Promise<RecallResult> {
    const { waitMs = 1_500, refresh = "wait", ...recallOptions } = options;
    if (refresh === "background") this.schedule(folder, "shown");
    else if (!this.#isReserved(folder.id)) await this.sync(folder, { waitMs });
    let stale = false;
    const result = await this.whileEnabled((lifetime) => recallConnectedFolder(folder.connectedFolderRoot, query, {
      ...recallOptions,
      signal: options.signal ? AbortSignal.any([options.signal, lifetime]) : lifetime,
      embedder: this.embedder,
      running: this.#isRunning(folder.id),
      onStale: () => { stale = true; },
    })).catch((error) => { if (this.enabled) throw error; });
    if (!result || !this.enabled) return disabledRecall(query, options.similarTo);
    // Debounced like a file change: a stale top hit seen on every keystroke asks for one walk, not one per keystroke.
    if (stale) this.schedule(folder, "changed");
    return { ...result, coverage: { ...result.coverage, ...this.#pdfReaderCoverage() } };
  }

  status(folder: IndexedConnectedFolder): ConnectedFolderIndexStatus {
    if (!this.enabled) return { connectedFolderId: folder.id, ...disabledRecall("").coverage };
    const stoppedFor = this.#stoppedFor.get(folder.id);
    const detail = this.embedder.lastFailure?.() ?? null;
    const mode = this.embedder.mode?.() ?? null;
    return {
      connectedFolderId: folder.id,
      ...readConnectedFolderIndexCoverage(folder.connectedFolderRoot, this.embedder, this.#isRunning(folder.id)),
      scheduled: this.#timers.has(folder.id),
      ...(this.#queue.has(folder.id) && this.#running?.folder.id !== folder.id ? { queued: true } : {}),
      ...(stoppedFor ? { stoppedFor } : {}),
      ...(detail ? { embedderDetail: detail } : {}),
      ...(mode ? { embedderMode: mode } : {}),
      ...this.#pdfReaderCoverage(),
    };
  }

  /** Said while the PDF reader would not start: PDFs stay pending until the app is launched again. */
  #pdfReaderCoverage(): { pdfReader?: "unavailable" } {
    return this.#extract.pdf?.available() === false ? { pdfReader: "unavailable" } : {};
  }

  /** Stops any work on the folder and deletes its index; used when the folder is removed or disconnected. */
  async forget(folder: IndexedConnectedFolder): Promise<void> {
    const timer = this.#timers.get(folder.id);
    if (timer) clearTimeout(timer);
    this.#timers.delete(folder.id);
    this.#due.delete(folder.id);
    this.#queue.delete(folder.id);
    this.#stoppedFor.delete(folder.id);
    const running = this.#running;
    // A read stuck on a drive that stopped answering cannot be aborted: the
    // index is deleted after a short wait either way. The stopped sync sees
    // its signal when it wakes and writes nothing more.
    if (running?.folder.id === folder.id) await this.#stopRunning(running);
    this.#release(folder.id);
    await this.#forgetDirectory(connectedFolderIndexDir(folder.connectedFolderRoot));
  }

  async #forgetDirectory(dir: string): Promise<void> {
    forgetCachedVectors(join(dir, "index.sqlite"));
    await deleteIndexDirectory(dir);
  }

  /** Includes state left by folders that are no longer registered. */
  async forgetAll(): Promise<void> {
    await this.close();
    // A previously quiesced drive read may still own its SQLite handle.
    await Promise.allSettled(this.#openWork);
    await drainVectorCache();
    clearRecallMemo();
    const parent = join(ampleFileStateRoot(), "state", "connected-folders");
    const entries = await readdir(parent, { withFileTypes: true }).catch((error: NodeJS.ErrnoException) => {
      if (error.code === "ENOENT") return [];
      throw error;
    });
    for (const entry of entries) if (entry.isDirectory()) await this.#forgetDirectory(join(parent, entry.name, "index"));
    await this.#forgetDirectory(connectedFolderIndexDir(ampleFileAgentRoot()));
  }

  /**
   * Stops work on these folders now and waits until nothing of the indexer
   * touches them: a queued sync is dropped and a running one is aborted and
   * awaited, its bounded read included, for a few seconds at most. Returns
   * the folders it could not let go of in that time (a read stuck on a drive
   * that stopped answering). Unlike `forget`, the index is kept. Called with
   * the folders reserved, so no new sync starts meanwhile.
   */
  async quiesce(connectedFolderIds: readonly string[]): Promise<string[]> {
    const ids = new Set(connectedFolderIds);
    const running = this.#running;
    for (const id of ids) {
      if (this.#queue.delete(id) && running?.folder.id !== id) this.#release(id);
    }
    if (running && ids.has(running.folder.id) && !await this.#stopRunning(running)) return [running.folder.id];
    return [];
  }

  /**
   * Aborts a running sync and waits a short while for it to end. True when it
   * ended; false when it is stuck (a read on a drive that stopped answering),
   * in which case it is let go: the indexer moves on, and the stopped sync,
   * when it wakes, sees its signal and writes nothing more.
   */
  async #stopRunning(running: { folder: IndexedConnectedFolder; controller: AbortController; done: Promise<void> }): Promise<boolean> {
    running.controller.abort();
    let timer: NodeJS.Timeout | undefined;
    const ended = await Promise.race([
      running.done.then(() => true, () => true),
      new Promise<false>((resolve) => { timer = setTimeout(() => resolve(false), this.#stopWaitMs); timer.unref(); }),
    ]);
    clearTimeout(timer);
    if (!ended && this.#running === running) {
      this.#running = null;
      this.#pump();
    }
    return ended;
  }

  async close(): Promise<void> {
    this.#lifetime.abort();
    for (const timer of this.#timers.values()) clearTimeout(timer);
    this.#timers.clear();
    this.#queue.clear();
    this.#due.clear();
    this.#stoppedFor.clear();
    this.#syncedThisRun.clear();
    const running = this.#running;
    const readerClosed = this.#extract.pdf?.close();
    running?.controller.abort();
    for (const id of [...this.#waiters.keys()]) this.#release(id);
    await Promise.all([running?.done, readerClosed, this.embedder.close()]);
  }

  #isRunning(connectedFolderId: string): boolean {
    return this.#running?.folder.id === connectedFolderId || this.#queue.has(connectedFolderId);
  }

  #enqueue(folder: IndexedConnectedFolder): void {
    if (!this.enabled) return;
    // A sync already running picks up later changes on its next pass.
    this.#queue.set(folder.id, folder);
    this.#pump();
  }

  #release(connectedFolderId: string): void {
    const waiters = this.#waiters.get(connectedFolderId);
    this.#waiters.delete(connectedFolderId);
    for (const resolve of waiters ?? []) resolve();
  }

  #pump(): void {
    if (this.#running || !this.enabled) return;
    const next = this.#queue.entries().next();
    if (next.done) return;
    const [id, folder] = next.value;
    this.#queue.delete(id);
    const controller = new AbortController();
    const done = (async () => {
      try {
        const firstThisRun = !this.#syncedThisRun.has(id);
        this.#syncedThisRun.add(id);
        const outcome = await syncConnectedFolderIndex(folder, {
          // The first pass after the app starts is a new launch: it tries again
          // a pending retry at once, and gives a file whose reading stopped the
          // app its next try if it has one. Slow retries keep their own schedule.
          retryDueNow: firstThisRun,
          onNextRetry: (at) => this.schedule(folder, "retry", Math.max(1_000, at - Date.now())),
          signal: controller.signal,
          shouldStop: () => !this.enabled || this.#isReserved(id),
          resolve: this.#resolve,
          embedder: this.embedder,
          extract: this.#extract,
          walkBounds: this.#walkBounds,
        });
        if (outcome === "reserved") {
          this.#stoppedFor.set(id, "reserved");
          this.schedule(folder, "retry");
        } else {
          this.#stoppedFor.delete(id);
        }
      } catch (error) {
        if ((error as Error).name !== "AbortError") console.warn(`AmpleFile could not update a Connected Folder's index: ${(error as Error).message}`);
      }
    })();
    this.#openWork.add(done);
    this.#running = { folder, controller, done };
    this.#onStart?.(id);
    void done.finally(() => {
      this.#openWork.delete(done);
      if (this.#running?.done === done) this.#running = null;
      if (!this.#queue.has(id)) this.#release(id);
      this.#pump();
    });
  }
}

interface SyncContext {
  signal: AbortSignal;
  shouldStop: () => boolean;
  resolve: (connectedFolderId: string) => Promise<IndexedConnectedFolder | null>;
  embedder: ConnectedFolderIndexEmbedder;
  extract: ExtractOptions;
  walkBounds?: IndexWalkOptions["bounds"];
  /** Treat every waiting retry as due (the first pass after the app starts). */
  retryDueNow?: boolean;
  /** Told when the earliest retry this pass left waiting falls due. */
  onNextRetry?: (at: number) => void;
}

/**
 * One pass over one Connected Folder. Returns `reserved` when it stopped for
 * a reservation, `gone` when the folder is no longer registered at that root,
 * and `done` otherwise.
 */
export async function syncConnectedFolderIndex(folder: IndexedConnectedFolder, context: SyncContext): Promise<"done" | "reserved" | "gone"> {
  const root = folder.connectedFolderRoot;
  const stop = (): "reserved" | null => {
    if (context.signal.aborted) throw Object.assign(new Error("Indexing stopped."), { name: "AbortError" });
    return context.shouldStop() ? "reserved" : null;
  };
  if (stop()) return "reserved";
  const walk = folder.chatsOnly || folder.id === ampleFileAgentScopeId ? noFiles : await listIndexableFiles(root, { signal: context.signal, shouldStop: context.shouldStop, bounds: context.walkBounds })
    .catch((error: Error) => { if (error.name === "AbortError" && !context.signal.aborted) return null; throw error; });
  if (!walk || stop()) return "reserved";
  const registered = await context.resolve(folder.id).catch(() => null);
  if (!registered || registered.connectedFolderRoot !== root) return "gone";
  // Nothing is awaited between this check and opening the index.
  if (stop()) return "reserved";
  const store = ConnectedFolderIndexStore.open(root);
  if (!store) return "gone";
  try {
    // Compare metadata and queue what changed.
    const known = new Map(store.listFiles().map((row) => [row.path, row]));
    const work: Array<{ path: string; size: number; mtimeMs: number; previous?: IndexedFileRow }> = [];
    const seen = new Set<string>();
    const now = Date.now();
    let nextRetryAt = Number.POSITIVE_INFINITY;
    // Launches are counted per index: the first pass of each app run is a new launch.
    const launch = context.retryDueNow ? Number(store.getMeta("launch") ?? 0) + 1 : Number(store.getMeta("launch") ?? 0);
    if (context.retryDueNow) store.setMeta("launch", String(launch));
    // In slices of rows, each its own transaction, so a large folder's first
    // pass never holds the event loop for long.
    for (let start = 0; start < walk.files.length; start += compareSlice) {
      if (stop()) return "reserved";
      store.transaction(() => {
        for (const file of walk.files.slice(start, start + compareSlice)) {
          seen.add(file.path);
          const previous = known.get(file.path);
          if (file.notDownloaded) {
            if (previous?.status !== "not-downloaded" || previous.size !== file.size || previous.mtimeMs !== file.mtimeMs) {
              store.putFile({ path: file.path, size: file.size, mtimeMs: file.mtimeMs, sha256: null, status: "not-downloaded", indexedAt: null });
            }
            continue;
          }
          const sameVersion = Boolean(previous && previous.size === file.size && previous.mtimeMs === file.mtimeMs);
          // A retry waits for its time: a pending file not due yet, or a file
          // given up on whose slow retry is not due, is left as it is.
          const retryDue = previous?.retryAfter == null || previous.retryAfter <= now || context.retryDueNow === true;
          // A slow retry keeps its own schedule, launches included; a file
          // whose reading stopped the app, with tries left, waits for a later launch.
          const slowDue = previous?.retryAfter != null && previous.retryAfter <= now;
          const crashTryLeft = previous?.reason === "stopped-the-app" && (previous.crashes ?? 0) < maxStoppedTheAppReads && context.retryDueNow === true;
          if (previous && sameVersion && previous.status === "unreadable" && ((previous.reason === "failed" && slowDue) || crashTryLeft)) {
            work.push({ path: file.path, size: file.size, mtimeMs: file.mtimeMs, previous });
            continue;
          }
          // A PDF recorded as not read by another reader version is read again.
          if (previous && sameVersion && previous.status === "unreadable" && isPdfNotReadReason(previous.reason) && previous.readerVersion !== indexReaderVersion) {
            store.putFile({ ...previous, status: "pending" });
            work.push({ path: file.path, size: file.size, mtimeMs: file.mtimeMs, previous });
            continue;
          }
          if (previous && sameVersion && previous.status === "unreadable" && previous.reason === "failed" && previous.retryAfter != null) nextRetryAt = Math.min(nextRetryAt, previous.retryAfter);
          if (previous && sameVersion && previous.status !== "pending") continue;
          if (previous && sameVersion && previous.status === "pending" && !retryDue) { nextRetryAt = Math.min(nextRetryAt, previous.retryAfter!); continue; }
          // A file waiting to be retried keeps its count of failed attempts.
          // A changed PDF keeps the reader's outcome for its old bytes, so the same bytes are not read again.
          const readerOutcome = previous && isPdfNotReadReason(previous.reason) ? { reason: previous.reason, readerVersion: previous.readerVersion ?? 0, readerTries: previous.readerTries ?? 0 } : {};
          store.putFile(sameVersion ? { ...previous!, status: "pending" } : { path: file.path, size: file.size, mtimeMs: file.mtimeMs, sha256: previous?.sha256 ?? null, status: "pending", indexedAt: previous?.indexedAt ?? null, ...readerOutcome });
          work.push({ path: file.path, size: file.size, mtimeMs: file.mtimeMs, ...(previous ? { previous } : {}) });
        }
      });
      await yieldTurn();
    }
    // Even a partial walk can establish exclusions. Keep rows when policy is unknown.
    const unseen = [...known.keys()].filter((path) => !seen.has(path));
    const gone: string[] = [];
    if (walk.complete) gone.push(...unseen);
    else {
      const policy = await indexFilePolicy(root).catch(() => null);
      for (const [position, path] of unseen.entries()) {
        if (stop()) return "reserved";
        if (policy && !await policy.allows(path).catch(() => true)) { gone.push(path); continue; }
        if (position < maxGoneChecks && await lstat(join(root, path)).then((info) => !info.isFile(), (error: NodeJS.ErrnoException) => error.code === "ENOENT")) gone.push(path);
      }
    }
    for (let start = 0; start < gone.length; start += compareSlice) {
      store.transaction(() => { for (const path of gone.slice(start, start + compareSlice)) store.deleteFile(path); });
      await yieldTurn();
    }
    store.setMeta("walk", JSON.stringify({ complete: walk.complete, stoppedBy: walk.stoppedBy, excluded: walk.excluded }));
    // Extract what changed, one bounded read at a time.
    for (const item of work) {
      if (stop()) return "reserved";
      // A read is marked in progress before it starts and settled after. One
      // still marked at a later pass never finished: the app stopped while
      // reading it (a crash, a force quit, power loss). Such a file is read at
      // most `maxStoppedTheAppReads` times in all: three, then one more on a
      // later launch, never two launches in a row, then not again until its
      // bytes change.
      const before = store.getFile(item.path);
      // A PDF is read out of the host (reader.ts), so its reading cannot stop
      // the app: the reader's outcome rules below stand in for these counts.
      const pdf = indexedContentKindForPath(item.path) === "pdf";
      const crashes = (before?.crashes ?? 0) + (before?.inProgress ? 1 : 0);
      const kept = {
        path: item.path, size: item.size, mtimeMs: item.mtimeMs, sha256: before?.sha256 ?? null, indexedAt: before?.indexedAt ?? null,
        attempts: before?.attempts ?? 0, slowRetries: before?.slowRetries ?? 0, crashes, attemptLaunch: before?.attemptLaunch ?? 0,
      };
      const stoppedTheApp = () => store.transaction(() => store.putFile({ ...kept, status: "unreadable", reason: "stopped-the-app", retryAfter: null, inProgress: false }));
      if (!pdf) {
        if (crashes >= maxStoppedTheAppReads) { stoppedTheApp(); continue; }
        if (crashes >= maxExtractionAttempts && !(context.retryDueNow && launch >= kept.attemptLaunch + 2)) { stoppedTheApp(); continue; }
        store.transaction(() => store.putFile({ ...kept, status: "pending", reason: before?.reason ?? null, retryAfter: null, inProgress: true, attemptLaunch: launch }));
      }
      // The reader's recorded outcome for these bytes and this reader version stands until either changes.
      const recorded = pdf && before?.sha256 && isPdfNotReadReason(before.reason) && before.readerVersion === indexReaderVersion
        && (before.reason === "damaged" || before.reason === "locked" || (before.readerTries ?? 0) >= 2) ? { recordedPdf: { sha256: before.sha256, reason: before.reason } }
        // Bytes awaiting their confirming try are read in a fresh reader.
        : pdf && before?.sha256 && before.readerTries === 1 && before.readerVersion === indexReaderVersion ? { confirmingPdf: before.sha256 } : {};
      // A read that was only stopped (a reservation, a quit) is put back as it was.
      // A forgotten folder's index is gone: nothing is written to it.
      const unstarted = () => {
        if (!existsSync(store.file)) return;
        try { store.transaction(() => { if (before) store.putFile({ ...before, crashes, inProgress: false }); else store.putFile({ ...kept, status: "pending", inProgress: false }); }); } catch { /* The index may be gone. */ }
      };
      let extraction: Awaited<ReturnType<typeof extractIndexableFile>>;
      try {
        extraction = await extractIndexableFile(root, item.path, item, { ...context.extract, ...recorded, signal: context.signal });
      } catch (error) {
        if ((error as Error).name === "AbortError") unstarted();
        throw error;
      }
      if (context.signal.aborted) { unstarted(); throw Object.assign(new Error("Indexing stopped."), { name: "AbortError" }); }
      if (stop()) { unstarted(); return "reserved"; }
      // The reader would not start: nothing is recorded, and the PDF stays pending.
      if (extraction.status === "unavailable") { await yieldTurn(); continue; }
      // A long text's chunks are written a few hundred at a time with yields;
      // the file is marked indexed, with its content row, only after the last.
      if (extraction.status === "indexed" && !store.hasContent(extraction.sha256)) {
        store.transaction(() => store.beginContent(extraction.sha256));
        for (let start = 0; start < extraction.chunks.length; start += contentSlice) {
          if (stop()) { unstarted(); return "reserved"; }
          const sha256 = extraction.sha256;
          const slice = extraction.chunks.slice(start, start + contentSlice);
          store.transaction(() => store.putChunks(sha256, slice));
          await yieldTurn();
        }
      }
      store.transaction(() => {
        const indexedAt = new Date().toISOString();
        if (extraction.status === "changed") { store.putFile({ ...kept, status: "pending", reason: before?.reason ?? null, retryAfter: null, inProgress: false }); return; }
        if (extraction.status === "retry") {
          // The helper, the disk, or the clock failed, not the file: try again
          // later, spaced by time; past the limit, on a slow schedule that
          // backs off each time (six hours, a day, then weekly).
          const attempts = kept.attempts + 1;
          const givenUp = attempts >= maxExtractionAttempts;
          const retryAfter = Date.now() + (givenUp ? slowRetryDelayMs(kept.slowRetries) : retryDelayMs(attempts));
          store.putFile({ ...kept, sha256: extraction.sha256, status: givenUp ? "unreadable" : "pending", reason: givenUp ? "failed" : null, indexedAt, attempts, retryAfter, inProgress: false, slowRetries: givenUp ? kept.slowRetries + 1 : kept.slowRetries });
          if (!givenUp) nextRetryAt = Math.min(nextRetryAt, retryAfter);
          return;
        }
        if (extraction.status === "not-read") {
          // A reason that could be collateral (the reader timed out or ended) is
          // recorded only when a fresh reader, on a later pass, fails the same bytes again.
          const collateral = extraction.reason === "timed-out" || extraction.reason === "reader-ended";
          const again = before?.sha256 === extraction.sha256 && before.readerVersion === indexReaderVersion && (before.readerTries ?? 0) >= 1;
          const readerTries = !collateral ? 0 : again ? 2 : 1;
          store.putFile({ path: item.path, size: item.size, mtimeMs: item.mtimeMs, sha256: extraction.sha256, status: readerTries === 1 ? "pending" : "unreadable", reason: extraction.reason, readerVersion: indexReaderVersion, readerTries, indexedAt });
          return;
        }
        if (extraction.status === "indexed") {
          if (!store.hasContent(extraction.sha256)) store.finishContent(extraction.sha256, extraction.kind, extraction.chunks.length, extraction.truncated);
          store.putFile({ path: item.path, size: item.size, mtimeMs: item.mtimeMs, sha256: extraction.sha256, status: "indexed", indexedAt });
        } else {
          store.putFile({ path: item.path, size: item.size, mtimeMs: item.mtimeMs, sha256: extraction.sha256, status: extraction.status, indexedAt });
        }
      });
      await yieldTurn();
    }
    // Chats.
    if (stop()) return "reserved";
    const chatsComplete = await syncChats(root, store, stop);
    if (chatsComplete === "reserved") return "reserved";
    store.setMeta("chatsComplete", chatsComplete ? "true" : "false");
    // In small transactions with yields: dropping a large folder's text at once would hold the event loop.
    store.transaction(() => store.dropUnfinishedChunks());
    const orphaned = store.orphanedContents();
    for (let start = 0; start < orphaned.length; start += garbageSlice) {
      if (stop()) return "reserved";
      store.dropContents(orphaned.slice(start, start + garbageSlice));
      await yieldTurn();
    }
    store.setMeta("lastSyncAt", new Date().toISOString());
    // Embeddings last: lexical search is useful as soon as text is in.
    const embedder = context.embedder;
    const acceptsWork = () => embedder.available() && embedder.acceptsBackgroundWork?.() !== false;
    // A folder whose last passes ended with text ending the worker and no
    // vector made waits before it embeds again, longer each time (a minute,
    // doubling to an hour), until a vector is made. Kept in this folder's
    // index, so it holds back nothing of another folder's and no query.
    const holdUntil = Number(store.getMeta("embedHoldUntil") ?? 0);
    const held = Date.now() < holdUntil;
    let strikesThisPass = 0;
    let vectorsThisPass = 0;
    if (!held && acceptsWork()) {
      // Passes are counted so a chunk that ended the worker waits for the next one.
      const pass = Number(store.getMeta("embedPass") ?? 0) + 1;
      store.setMeta("embedPass", String(pass));
      // After text ends the worker, the next batch comes from the other end of
      // the queue: bad text tends to sit together (one file, one export), so
      // healthy text elsewhere is embedded in the same pass. Past a few strikes
      // with no vector between them, this folder waits for its next pass.
      let fromEnd = false;
      let strikesSinceVector = 0;
      for (;;) {
        if (stop()) return "reserved";
        if (strikesSinceVector >= maxStrikesPerPass) break;
        const batch = store.chunksToEmbed(embedder.id, embedBatch, pass, Date.now(), fromEnd);
        if (!batch.length) break;
        // One vector per chunk: the model reads up to 512 tokens of it.
        const results = await embedder.embed(batch.map((chunk) => ({ text: chunk.text })), context.signal);
        if (stop()) return "reserved";
        // An answer of the wrong length is never put in place.
        if (results.length !== batch.length) break;
        // A "none" from an embedder that has just failed is not an answer about the text.
        const trustNone = embedder.available();
        let progressed = false;
        let struck = false;
        store.transaction(() => {
          batch.forEach((chunk, index) => {
            const result = results[index];
            if (isEmbedMiss(result)) {
              // Only a text that ended the worker on its own counts against it; the rest wait.
              if (result.miss === "ended-worker") { store.strikeChunk(chunk.chunkId, embedder.id, pass); progressed = true; struck = true; strikesSinceVector++; strikesThisPass++; }
              return;
            }
            const vector = embeddedVector(result);
            if (!vector && !trustNone) return;
            store.putVector(chunk.chunkId, embedder.id, vector);
            store.clearStrikes(chunk.chunkId, embedder.id);
            progressed = true;
            if (vector) { strikesSinceVector = 0; vectorsThisPass++; }
          });
        });
        if (struck) fromEnd = !fromEnd;
        await yieldTurn();
        if (!progressed || !acceptsWork()) break;
      }
      if (strikesThisPass && !vectorsThisPass) {
        const holds = Number(store.getMeta("embedHoldPasses") ?? 0) + 1;
        const until = Date.now() + Math.min(maxEmbedHoldMs, firstEmbedHoldMs * 2 ** (holds - 1));
        store.transaction(() => { store.setMeta("embedHoldPasses", String(holds)); store.setMeta("embedHoldUntil", String(until)); });
      } else if (vectorsThisPass && store.getMeta("embedHoldPasses")) {
        store.transaction(() => { store.setMeta("embedHoldPasses", "0"); store.setMeta("embedHoldUntil", "0"); });
      }
    }
    // Embedding has more to do later: after a pause, or for chunks held back by strikes.
    if (embedder.available()) {
      const until = Number(store.getMeta("embedHoldUntil") ?? 0);
      if (until > Date.now()) nextRetryAt = Math.min(nextRetryAt, until);
      const resumesAt = embedder.backgroundResumesAt?.() ?? null;
      if (resumesAt !== null) nextRetryAt = Math.min(nextRetryAt, resumesAt);
      const strikeAt = store.nextEmbedRetryAt(embedder.id);
      if (strikeAt !== null) nextRetryAt = Math.min(nextRetryAt, Math.max(strikeAt === 0 ? Date.now() + retryDelayMs(1) : strikeAt, until));
    }
    store.setMeta("lastSyncAt", new Date().toISOString());
    if (Number.isFinite(nextRetryAt)) context.onNextRetry?.(nextRetryAt);
    return "done";
  } finally {
    store.close();
  }
}

/** Indexes the folder's Chat messages; returns whether every Chat was covered. */
async function syncChats(root: string, store: ConnectedFolderIndexStore, stop: () => "reserved" | null): Promise<boolean | "reserved"> {
  const conversations = await listConversations(root).catch(() => null);
  if (!conversations) return false;
  if (stop()) return "reserved";
  const known = store.listConversationVersions();
  const listed = new Set<string>();
  let complete = conversations.length <= maxConversations;
  for (const conversation of conversations.slice(0, maxConversations)) {
    listed.add(conversation.id);
    const info = await stat(join(conversationsDir(root), `${conversation.id}.jsonl`)).catch(() => null);
    if (stop()) return "reserved";
    if (!info) { complete = false; continue; }
    const version = { size: info.size, mtimeMs: info.mtimeMs, title: conversation.title };
    const previous = known.get(conversation.id);
    if (previous && previous.size === version.size && previous.mtimeMs === version.mtimeMs && previous.title === version.title) continue;
    const messages = await readConversation(root, conversation.id).catch(() => null);
    if (stop()) return "reserved";
    if (!messages) { complete = false; continue; }
    if (messages.length > maxMessagesPerConversation) complete = false;
    store.transaction(() => {
      const rows: Array<{ messageId: string; role: string; createdAt: string; sha256: string }> = [];
      for (const message of messages.slice(0, maxMessagesPerConversation)) {
        if (chatMessageKindsLeftOut.has(message.kind ?? "") || !message.content?.trim()) continue;
        const sha256 = chatMessageDigest(message.content);
        if (!store.hasContent(sha256)) store.putContent(sha256, "chat", chunkChatMessage(message.content), false);
        rows.push({ messageId: message.id, role: message.role, createdAt: message.createdAt, sha256 });
      }
      store.replaceConversation(conversation.id, version, rows);
    });
    await yieldTurn();
  }
  for (const id of known.keys()) if (!listed.has(id)) store.transaction(() => store.deleteConversation(id));
  return complete;
}

function yieldTurn(): Promise<void> {
  return new Promise((resolve) => setImmediate(resolve));
}
