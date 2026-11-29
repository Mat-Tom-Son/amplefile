/**
 * Keeps each Connected Folder's index current (docs/index-and-recall.md).
 *
 * A sync walks the folder's metadata, compares size and modification time
 * with what the index holds, hashes, extracts, and embeds what changed, and
 * drops what is gone. Then it does the same for the folder's Chats. Pictures
 * and PDF pages without a text layer are recognized last, after everything
 * else is read and embedded, a bounded slice of time per pass.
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

import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { lstat, stat } from "node:fs/promises";
import { join } from "node:path";

import { conversationsDir, listConversations, readConversation } from "../agent/chat-store.js";
import { listIndexableFiles, type IndexWalkOptions, type IndexWalkResult } from "./content-policy.js";
import { createDefaultConnectedFolderIndexEmbedder, embeddedVector, isEmbedMiss, type ConnectedFolderIndexEmbedder } from "./embedder.js";
import { chunkChatMessage, extractIndexableFile, indexedContentKindForPath, maxPdfBytesByMessage, recognizeIndexedPdfPages, type ExtractOptions } from "./extract.js";
import { readConnectedFolderIndexSettings, readIndexSettings, readsPicturesAndScans, removeConnectedFolderIndexSettings, writeConnectedFolderIndexSettings, writeIndexSettings } from "./index-settings.js";
import { removeOwnReaderCopies, sweepReaderCopies, type ReaderCopyProblem } from "./reader-copies.js";
import { indexReaderBounds, recognizedImageExtensions } from "./reader-bounds.js";
import { createDefaultIndexReader, type IndexDocumentReader } from "./reader.js";
import { recallConnectedFolder, readConnectedFolderIndexCoverage, type RecallCoverage, type RecallOptions, type RecallResult } from "./recall.js";
import { ampleFileAgentScopeId } from "../state-paths.js";
import { ConnectedFolderIndexStore, connectedFolderIndexFile, deleteConnectedFolderIndex, type ContentRecognition, type IndexedChunk, type IndexedFileRow, type RecognitionQueueItem } from "./store.js";
import { forgetCachedVectors } from "./vector-cache.js";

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
  /** Reads PDFs and recognizes pictures and scanned pages, out of process (reader.ts). */
  reader?: IndexDocumentReader;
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
  /** Recognition's time in one pass over a folder (a test's seam; default a minute). */
  recognitionSliceMs?: number;
}

export interface ConnectedFolderIndexStatus extends RecallCoverage {
  connectedFolderId: string;
  /**
   * A sync is due (waiting out a debounce or a retry pause) but has not
   * started; `running` covers one running or queued. A window that follows
   * the index keeps reading while either is true.
   */
  scheduled?: boolean;
  /** Set when the last sync stopped for a reservation and will try again. */
  stoppedFor?: "reserved";
  /** The last failure the index worker reported (bounded, no file content), for diagnosing words-only ranking. */
  embedderDetail?: string;
  /** Whether the index worker embeds on the GPU or the CPU (now, or last time it ran). */
  embedderMode?: "gpu" | "cpu";
  /** This folder's own setting (its Info Details). */
  readPicturesAndScans?: boolean;
  /** This computer's setting (Settings → Search): off overrides the folder's. */
  readPicturesAndScansEverywhere?: boolean;
  /** The index reader's last failure (bounded, no file content), for diagnosing reading of PDFs and pictures. */
  readerDetail?: string;
  /** Why reading pictures and scans is not working at all, while it is paused for that (the app's fault, not the files'). */
  recognitionNotWorking?: string;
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
 * Recognition's share of one pass over a folder: past it, the folder's next
 * pass is asked for a second later, behind any other folder waiting, so a
 * folder of thousands of scans never holds up another folder's indexing.
 */
const recognitionSliceMs = 60_000;
/** Files whose reading ended the reader in one pass before recognition waits for the next. */
const maxReaderEndsPerPass = 3;
/** A folder whose pass ended the reader that often waits before it recognizes again: a minute, doubling with each such pass, at most an hour. */
const firstReaderHoldMs = 60_000;
const maxReaderHoldMs = 60 * 60_000;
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
  readonly reader: IndexDocumentReader;
  readonly #isReserved: (connectedFolderId: string) => boolean;
  readonly #resolve: (connectedFolderId: string) => Promise<IndexedConnectedFolder | null>;
  readonly #extract: ExtractOptions;
  readonly #walkBounds: IndexWalkOptions["bounds"];
  readonly #delays: { shownMs: number; changedMs: number; turnMs: number; retryMs: number };
  readonly #stopWaitMs: number;
  readonly #recognitionSliceMs: number;
  readonly #queue = new Map<string, IndexedConnectedFolder>();
  readonly #timers = new Map<string, NodeJS.Timeout>();
  readonly #due = new Map<string, number>();
  readonly #waiters = new Map<string, Array<() => void>>();
  readonly #stoppedFor = new Map<string, "reserved">();
  readonly #syncedThisRun = new Set<string>();
  #running: { folder: IndexedConnectedFolder; controller: AbortController; done: Promise<void> } | null = null;
  #closed = false;

  constructor(options: ConnectedFolderIndexServiceOptions = {}) {
    this.embedder = options.embedder ?? createDefaultConnectedFolderIndexEmbedder();
    this.reader = options.reader ?? createDefaultIndexReader();
    this.#isReserved = options.isReserved ?? (() => false);
    this.#resolve = options.resolve ?? (async () => null);
    this.#extract = options.extract ?? {};
    this.#walkBounds = options.walkBounds;
    this.#delays = { shownMs: 2_000, changedMs: 5_000, turnMs: 3_000, retryMs: 15_000, ...options.delays };
    this.#stopWaitMs = options.stopWaitMs ?? 3_000;
    this.#recognitionSliceMs = options.recognitionSliceMs ?? recognitionSliceMs;
    // Copies a crashed process left behind (never a live process's).
    sweepReaderCopies();
  }

  /** Asks for a sync after the trigger's debounce; a later request for the same folder replaces an earlier one. */
  schedule(folder: IndexedConnectedFolder, trigger: ConnectedFolderIndexTrigger, delayMs?: number): void {
    if (this.#closed) return;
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
    if (this.#closed) return;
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
    const result = await recallConnectedFolder(folder.connectedFolderRoot, query, {
      ...recallOptions,
      embedder: this.embedder,
      recognizes: this.#recognizes(folder),
      running: this.#isRunning(folder.id),
      onStale: () => { stale = true; },
    });
    // Debounced like a file change: a stale top hit seen on every keystroke asks for one walk, not one per keystroke.
    if (stale) this.schedule(folder, "changed");
    return result;
  }

  status(folder: IndexedConnectedFolder): ConnectedFolderIndexStatus {
    const stoppedFor = this.#stoppedFor.get(folder.id);
    const detail = this.embedder.lastFailure?.() ?? null;
    const mode = this.embedder.mode?.() ?? null;
    return {
      connectedFolderId: folder.id,
      ...readConnectedFolderIndexCoverage(folder.connectedFolderRoot, this.embedder, this.#isRunning(folder.id), { recognizes: this.#recognizes(folder) }),
      scheduled: this.#timers.has(folder.id),
      ...(stoppedFor ? { stoppedFor } : {}),
      ...(detail ? { embedderDetail: detail } : {}),
      ...(mode ? { embedderMode: mode } : {}),
      readPicturesAndScans: readConnectedFolderIndexSettings(folder.id).readPicturesAndScans,
      readPicturesAndScansEverywhere: readIndexSettings().readPicturesAndScans,
      ...this.#readerStatus(folder),
    };
  }

  /**
   * Turns reading of this folder's pictures and scans on or off. It takes
   * effect at once: a pass running on the folder is stopped and a new one
   * started, which reads no picture or scanned page when it is off (text
   * already read from them stays until the file changes).
   */
  async setReadPicturesAndScans(folder: IndexedConnectedFolder, on: boolean): Promise<void> {
    writeConnectedFolderIndexSettings(folder.id, { readPicturesAndScans: on });
    const running = this.#running;
    if (running?.folder.id === folder.id) await this.#stopRunning(running);
    this.schedule(folder, "query");
  }

  /**
   * Turns reading of pictures and scans on or off on this whole computer
   * (Settings → Search); off overrides every folder's own setting. It takes
   * effect at once: a pass running is stopped, and every folder given is
   * asked for a new one.
   */
  async setReadPicturesAndScansEverywhere(on: boolean, folders: readonly IndexedConnectedFolder[]): Promise<void> {
    writeIndexSettings({ readPicturesAndScans: on });
    const running = this.#running;
    if (running) await this.#stopRunning(running);
    for (const folder of folders) this.schedule(folder, "query");
    if (running && !folders.some((folder) => folder.id === running.folder.id)) this.schedule(running.folder, "query");
  }

  /**
   * The reader's last failure and recognition's fault, for this folder: a fault
   * of recognition is not shown where reading pictures and scans is turned off.
   */
  #readerStatus(folder: IndexedConnectedFolder): { readerDetail?: string; recognitionNotWorking?: string } {
    const fault = this.reader.recognitionFault?.() ?? null;
    const detail = this.reader.lastFailure?.() ?? null;
    const shownFault = fault !== null && this.#recognizes(folder) ? fault : null;
    const shownDetail = detail !== null && !(detail === fault && shownFault === null) ? detail : null;
    return { ...(shownDetail ? { readerDetail: shownDetail } : {}), ...(shownFault ? { recognitionNotWorking: shownFault } : {}) };
  }

  #recognizes(folder: IndexedConnectedFolder): boolean {
    return this.reader.recognizes() && readsPicturesAndScans(folder.id);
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
    // Its own setting goes with it. A managed folder restored from Recently Deleted starts with the default (on) again.
    removeConnectedFolderIndexSettings(folder.id);
    forgetCachedVectors(connectedFolderIndexFile(folder.connectedFolderRoot));
    await deleteConnectedFolderIndex(folder.connectedFolderRoot);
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
    this.#closed = true;
    for (const timer of this.#timers.values()) clearTimeout(timer);
    this.#timers.clear();
    this.#queue.clear();
    const running = this.#running;
    running?.controller.abort();
    await running?.done.catch(() => undefined);
    for (const id of [...this.#waiters.keys()]) this.#release(id);
    await Promise.all([this.embedder.close(), this.reader.close()]);
    removeOwnReaderCopies();
  }

  #isRunning(connectedFolderId: string): boolean {
    return this.#running?.folder.id === connectedFolderId || this.#queue.has(connectedFolderId);
  }

  #enqueue(folder: IndexedConnectedFolder): void {
    if (this.#closed) return;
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
    if (this.#running || this.#closed) return;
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
          shouldStop: () => this.#closed || this.#isReserved(id),
          resolve: this.#resolve,
          embedder: this.embedder,
          reader: this.reader,
          recognitionSliceMs: this.#recognitionSliceMs,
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
    this.#running = { folder, controller, done };
    void done.finally(() => {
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
  /** The reader of PDFs and pictures; `extract.reader` takes its place when given. */
  reader?: IndexDocumentReader;
  recognitionSliceMs?: number;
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
/** `AMPLEFILE_INDEX_DEBUG=1`: each pass's steps in the app's log (names of steps and counts only, no file content). */
const indexDebug = process.env.AMPLEFILE_INDEX_DEBUG === "1";
function passStep(folder: IndexedConnectedFolder, step: string): void {
  if (indexDebug) console.info(`AmpleFile index ${folder.id}: ${step}`);
}

export async function syncConnectedFolderIndex(folder: IndexedConnectedFolder, context: SyncContext): Promise<"done" | "reserved" | "gone"> {
  passStep(folder, "pass begins");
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
    // Pictures recorded while recognition was off are read once it is on again.
    const readsPictures = (context.extract.reader !== undefined ? context.extract.reader : context.reader)?.recognizes() === true && readsPicturesAndScans(folder.id);
    if (store.getMeta("readsPictures") !== String(readsPictures)) {
      if (readsPictures && store.getMeta("readsPictures") === "false") {
        store.transaction(() => store.reopenPictures(recognizedImageExtensions));
        store.reopenSkippedPdfs();
      }
      store.transaction(() => store.setMeta("readsPictures", String(readsPictures)));
    }
    const known = new Map(store.listFiles().map((row) => [row.path, row]));
    const work: Array<{ path: string; size: number; mtimeMs: number; previous?: IndexedFileRow }> = [];
    const seen = new Set<string>();
    const now = Date.now();
    let nextRetryAt = Number.POSITIVE_INFINITY;
    // Launches are counted per index: the first pass of each app run is a new launch.
    const launch = context.retryDueNow ? Number(store.getMeta("launch") ?? 0) + 1 : Number(store.getMeta("launch") ?? 0);
    if (context.retryDueNow) store.setMeta("launch", String(launch));
    // This folder's setting, read at each pass: turning it off takes effect at the next one (the service starts it at once).
    const extract: ExtractOptions = {
      ...context.extract, reader: context.extract.reader !== undefined ? context.extract.reader : context.reader ?? null,
      recognition: readsPicturesAndScans(folder.id),
    };
    const recognizes = extract.reader?.recognizes() === true && extract.recognition !== false;
    /** What the walk saw of each file this pass: recognition reads only a file still at that version. */
    const walked = new Map<string, { size: number; mtimeMs: number }>();
    // In slices of rows, each its own transaction, so a large folder's first
    // pass never holds the event loop for long.
    for (let start = 0; start < walk.files.length; start += compareSlice) {
      if (stop()) return "reserved";
      store.transaction(() => {
        for (const file of walk.files.slice(start, start + compareSlice)) {
          seen.add(file.path);
          if (!file.notDownloaded) walked.set(file.path, { size: file.size, mtimeMs: file.mtimeMs });
          const previous = known.get(file.path);
          if (file.notDownloaded) {
            if (previous?.status !== "not-downloaded" || previous.size !== file.size || previous.mtimeMs !== file.mtimeMs) {
              store.putFile({ path: file.path, size: file.size, mtimeMs: file.mtimeMs, sha256: null, status: "not-downloaded", indexedAt: null });
            }
            continue;
          }
          const sameVersion = Boolean(previous && previous.size === file.size && previous.mtimeMs === file.mtimeMs);
          // A file waiting for recognition is read in the recognition step, after
          // everything else. With recognition turned off since, it is read again
          // without it below.
          if (previous && sameVersion && previous.status === "pending" && (previous.recognizePages ?? 0) > 0 && recognizes) continue;
          // A retry waits for its time: a pending file not due yet, or a file
          // given up on whose slow retry is not due, is left as it is.
          const retryDue = previous?.retryAfter == null || previous.retryAfter <= now || context.retryDueNow === true;
          // A slow retry keeps its own schedule, launches included; a file
          // whose reading stopped the app, with tries left, waits for a later launch.
          const slowDue = previous?.retryAfter != null && previous.retryAfter <= now;
          const crashTryLeft = previous?.reason === "stopped-the-app" && (previous.crashes ?? 0) < maxStoppedTheAppReads && context.retryDueNow === true;
          const slowRetried = previous?.reason === "failed" || previous?.reason === "stopped-the-reader";
          if (previous && sameVersion && previous.status === "unreadable" && ((slowRetried && slowDue) || crashTryLeft)) {
            work.push({ path: file.path, size: file.size, mtimeMs: file.mtimeMs, previous });
            continue;
          }
          if (previous && sameVersion && previous.status === "unreadable" && slowRetried && previous.retryAfter != null) nextRetryAt = Math.min(nextRetryAt, previous.retryAfter);
          if (previous && sameVersion && previous.status !== "pending") continue;
          if (previous && sameVersion && previous.status === "pending" && !retryDue) { nextRetryAt = Math.min(nextRetryAt, previous.retryAfter!); continue; }
          // A file waiting to be retried keeps its count of failed attempts.
          store.putFile(sameVersion ? { ...previous!, status: "pending" } : { path: file.path, size: file.size, mtimeMs: file.mtimeMs, sha256: previous?.sha256 ?? null, status: "pending", indexedAt: previous?.indexedAt ?? null });
          work.push({ path: file.path, size: file.size, mtimeMs: file.mtimeMs, ...(previous ? { previous } : {}) });
        }
      });
      await yieldTurn();
    }
    // A complete walk drops every row it did not see. An incomplete one (a
    // bound, an unreadable directory) proves nothing about what it did not
    // see, so each of those rows is dropped only once its path is gone.
    const unseen = [...known.keys()].filter((path) => !seen.has(path));
    const gone: string[] = [];
    if (walk.complete) gone.push(...unseen);
    else {
      for (const path of unseen.slice(0, maxGoneChecks)) {
        if (stop()) return "reserved";
        const missing = await lstat(join(root, path)).then(() => false, (error: NodeJS.ErrnoException) => error.code === "ENOENT");
        if (missing) gone.push(path);
      }
    }
    for (let start = 0; start < gone.length; start += compareSlice) {
      store.transaction(() => { for (const path of gone.slice(start, start + compareSlice)) store.deleteFile(path); });
      await yieldTurn();
    }
    store.setMeta("walk", JSON.stringify({ complete: walk.complete, stoppedBy: walk.stoppedBy, excluded: walk.excluded }));
    // Extract what changed, one bounded read at a time. `recognize`: the
    // recognition step, which reads pictures and scanned pages.
    let deferredUntil: number | null = null;
    // Large PDFs (read from a copy) wait while this folder's copies could not be written, longer each pass
    // that fails (a minute, doubling to an hour); pictures and smaller PDFs never wait for it.
    const copyHoldUntil = Number(store.getMeta("copyHoldUntil") ?? 0);
    const largeWaits = (size: number, path: string) => Date.now() < copyHoldUntil && size > (context.extract.pdfBytesByMessage ?? maxPdfBytesByMessage) && indexedContentKindForPath(path) === "pdf";
    if (Date.now() < copyHoldUntil) nextRetryAt = Math.min(nextRetryAt, copyHoldUntil);
    let copyProblem: ReaderCopyProblem | null = null;
    let largeRead = false;
    const readOne = async (item: { path: string; size: number; mtimeMs: number }, mode: "text" | "recognize"): Promise<"reserved" | "ended-reader" | "deferred" | null> => {
      // A read is marked in progress before it starts and settled after. One
      // still marked at a later pass never finished: the app stopped while
      // reading it (a crash, a force quit, power loss). Such a file is read at
      // most `maxStoppedTheAppReads` times in all: three, then one more on a
      // later launch, never two launches in a row, then not again until its
      // bytes change.
      const before = store.getFile(item.path);
      const crashes = (before?.crashes ?? 0) + (before?.inProgress ? 1 : 0);
      const kept = {
        path: item.path, size: item.size, mtimeMs: item.mtimeMs, sha256: before?.sha256 ?? null, indexedAt: before?.indexedAt ?? null,
        attempts: before?.attempts ?? 0, slowRetries: before?.slowRetries ?? 0, crashes, attemptLaunch: before?.attemptLaunch ?? 0,
        recognizePages: before?.recognizePages ?? 0,
      };
      const stoppedTheApp = () => store.transaction(() => store.putFile({ ...kept, status: "unreadable", reason: "stopped-the-app", retryAfter: null, inProgress: false }));
      if (crashes >= maxStoppedTheAppReads) { stoppedTheApp(); return null; }
      if (crashes >= maxExtractionAttempts && !(context.retryDueNow && launch >= kept.attemptLaunch + 2)) { stoppedTheApp(); return null; }
      store.transaction(() => store.putFile({ ...kept, status: "pending", reason: before?.reason ?? null, retryAfter: null, inProgress: true, attemptLaunch: launch }));
      // A read that was only stopped (a reservation, a quit) is put back as it was.
      // A forgotten folder's index is gone: nothing is written to it.
      const unstarted = () => {
        if (!existsSync(store.file)) return;
        try { store.transaction(() => { if (before) store.putFile({ ...before, crashes, inProgress: false }); else store.putFile({ ...kept, status: "pending", inProgress: false }); }); } catch { /* The index may be gone. */ }
      };
      let extraction: Awaited<ReturnType<typeof extractIndexableFile>>;
      try {
        extraction = await extractIndexableFile(root, item.path, item, { ...extract, recognize: mode === "recognize", signal: context.signal });
      } catch (error) {
        if ((error as Error).name === "AbortError") unstarted();
        throw error;
      }
      if (context.signal.aborted) { unstarted(); throw Object.assign(new Error("Indexing stopped."), { name: "AbortError" }); }
      if (stop()) { unstarted(); return "reserved"; }
      // The reader is paused after failed starts: nothing was tried, so nothing counts against the file.
      if (extraction.status === "deferred") {
        unstarted();
        // A large PDF's copy could not be written: this one waits; nothing else does.
        if (extraction.copyProblem) { copyProblem = extraction.copyProblem; return null; }
        deferredUntil = Math.min(deferredUntil ?? Number.POSITIVE_INFINITY, extraction.resumesAt);
        return "deferred";
      }
      if (item.size > (context.extract.pdfBytesByMessage ?? maxPdfBytesByMessage) && indexedContentKindForPath(item.path) === "pdf") largeRead = true;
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
        // A changed file is read from the start on the next pass.
        if (extraction.status === "changed") { store.putFile({ ...kept, status: "pending", reason: before?.reason ?? null, retryAfter: null, inProgress: false, recognizePages: 0 }); return; }
        if (extraction.status === "retry") {
          // The reader, the disk, or the clock failed, not the file: try again
          // later, spaced by time; past the limit, on a slow schedule that
          // backs off each time (six hours, a day, then weekly). A file whose
          // reading ended the reader process (or that it stopped answering
          // on) costs a restart of that process each time, never the app; given
          // up on, it is recorded as having stopped the reader.
          const attempts = kept.attempts + 1;
          const givenUp = attempts >= maxExtractionAttempts;
          const retryAfter = Date.now() + (givenUp ? slowRetryDelayMs(kept.slowRetries) : retryDelayMs(attempts));
          store.putFile({ ...kept, sha256: extraction.sha256, status: givenUp ? "unreadable" : "pending", reason: givenUp ? (extraction.endedReader ? "stopped-the-reader" : "failed") : null, indexedAt, attempts, retryAfter, inProgress: false, slowRetries: givenUp ? kept.slowRetries + 1 : kept.slowRetries });
          if (!givenUp) nextRetryAt = Math.min(nextRetryAt, retryAfter);
          return;
        }
        if (extraction.status === "awaiting-recognition") {
          // The same bytes already read (a copy elsewhere in the folder) cost nothing more.
          if (store.hasContent(extraction.sha256)) { store.putFile({ path: item.path, size: item.size, mtimeMs: item.mtimeMs, sha256: extraction.sha256, status: "indexed", indexedAt }); return; }
          // A picture back from a slow retry keeps its count: one more failure gives it up again.
          const givenUpBefore = before?.reason === "failed" || before?.reason === "stopped-the-reader";
          store.putFile({ ...kept, sha256: extraction.sha256, status: "pending", reason: null, retryAfter: null, inProgress: false, attempts: givenUpBefore ? Math.max(kept.attempts, maxExtractionAttempts - 1) : 0, recognizePages: extraction.pages });
          return;
        }
        if (extraction.status === "indexed") {
          // A PDF's pages with little or no text layer wait on its content for recognition, which only adds.
          if (!store.hasContent(extraction.sha256)) store.finishContent(extraction.sha256, extraction.kind, extraction.chunks.length, extraction.truncated, extraction.recognition, extraction.recognitionPending ?? []);
          store.putFile({ path: item.path, size: item.size, mtimeMs: item.mtimeMs, sha256: extraction.sha256, status: "indexed", indexedAt });
        } else {
          store.putFile({ path: item.path, size: item.size, mtimeMs: item.mtimeMs, sha256: extraction.sha256, status: extraction.status, indexedAt });
        }
      });
      await yieldTurn();
      return extraction.status === "retry" && extraction.endedReader ? "ended-reader" : null;
    };
    /**
     * Recognizes an indexed PDF's waiting pages and adds what it reads. The
     * file stays indexed (its text layer searchable) throughout; its read is
     * marked in progress, and its attempts and slow retries are counted on its
     * row, as for any other read.
     */
    /** When this pass's recognition slice ends (set when recognition starts). */
    let sliceEndsAt = Number.POSITIVE_INFINITY;
    const recognizePdf = async (item: RecognitionQueueItem): Promise<"reserved" | "ended-reader" | "deferred" | null> => {
      const row = item.file;
      const sha256 = row.sha256!;
      const crashes = (row.crashes ?? 0) + (row.inProgress ? 1 : 0);
      const fields = { attempts: row.attempts ?? 0, retryAfter: row.retryAfter ?? null, reason: row.reason ?? null, slowRetries: row.slowRetries ?? 0, inProgress: false, crashes, attemptLaunch: row.attemptLaunch ?? 0 };
      const settle = (skipped: number) => store.transaction(() => {
        store.addRecognized(sha256, [], { recognized: 0, withoutText: 0, skipped }, false);
        store.markRecognitionAttempt(row.path, { ...fields, attempts: 0, retryAfter: null, reason: null, crashes: 0 });
      });
      // Reading its pages stopped the app before: as for any file, at most five reads, never two launches in a row after the third.
      if (crashes >= maxStoppedTheAppReads || (crashes >= maxExtractionAttempts && !(context.retryDueNow && launch >= fields.attemptLaunch + 2))) {
        store.transaction(() => store.markRecognitionAttempt(row.path, { ...fields, reason: "stopped-the-app", retryAfter: null }));
        return null;
      }
      store.transaction(() => store.markRecognitionAttempt(row.path, { ...fields, inProgress: true, attemptLaunch: launch }));
      const restore = () => {
        if (!existsSync(store.file)) return;
        try { store.transaction(() => store.markRecognitionAttempt(row.path, fields)); } catch { /* The index may be gone. */ }
      };
      let outcome: Awaited<ReturnType<typeof recognizeIndexedPdfPages>>;
      // Within the folder's slice, but always a page's own time: a page cut short waits for the next pass.
      const timeMs = Number.isFinite(sliceEndsAt) ? Math.max(indexReaderBounds.pageMs, sliceEndsAt - performance.now()) : undefined;
      try {
        outcome = await recognizeIndexedPdfPages(root, row.path, row, sha256, item.pages, 0, { ...extract, signal: context.signal, ...(timeMs !== undefined ? { timeMs } : {}) });
      } catch (error) {
        if ((error as Error).name === "AbortError") {
          // Stopped: what was read is kept, the rest waits, and nothing counts against the file.
          const read = (error as { recognized?: { chunks: IndexedChunk[]; recognition: ContentRecognition; truncated: boolean; unread: number[] } }).recognized;
          if (read && existsSync(store.file)) {
            try { store.transaction(() => store.addRecognized(sha256, read.chunks, read.recognition, read.truncated, read.unread)); } catch { /* The index may be gone. */ }
          }
          restore();
        }
        throw error;
      }
      // Stopped after the reader answered: what it read is kept all the same.
      const keepRead = () => {
        if (outcome.status === "recognized") store.transaction(() => store.addRecognized(sha256, outcome.chunks, outcome.recognition, outcome.truncated, outcome.unread));
      };
      if (context.signal.aborted) { keepRead(); restore(); throw Object.assign(new Error("Indexing stopped."), { name: "AbortError" }); }
      if (stop()) { keepRead(); restore(); return "reserved"; }
      if (row.size > (context.extract.pdfBytesByMessage ?? maxPdfBytesByMessage) && !(outcome.status === "deferred" && outcome.copyProblem)) largeRead = true;
      switch (outcome.status) {
        case "recognized":
          // Pages its time did not reach wait for the next pass; it is settled once every page has been tried.
          store.transaction(() => {
            store.addRecognized(sha256, outcome.chunks, outcome.recognition, outcome.truncated, outcome.unread);
            store.markRecognitionAttempt(row.path, { ...fields, attempts: 0, retryAfter: null, reason: null, crashes: 0 });
          });
          if (outcome.unread.length) nextRetryAt = Math.min(nextRetryAt, Date.now() + 1_000);
          break;
        // A fact about the bytes (pictures or streams past the memory bound, PDF.js cannot read them): settled, the pages counted as not read.
        case "too-large":
        case "unreadable":
          settle(item.pages.length);
          break;
        // Changed since the walk: the next pass reads it again from the start.
        // Changed since its text was read (by its bytes, even at the same size and time): read again from the start.
        case "changed":
          store.transaction(() => { store.markRecognitionAttempt(row.path, { ...fields, crashes: 0 }); store.markPending(row.path); });
          nextRetryAt = Math.min(nextRetryAt, Date.now() + 1_000);
          break;
        case "deferred": {
          // Recognition paused partway: what was read is kept; the pages not tried wait; nothing counts against the file.
          const partial = outcome.partial;
          if (partial) store.transaction(() => store.addRecognized(sha256, partial.chunks, partial.recognition, partial.truncated, partial.unread));
          restore();
          if (outcome.copyProblem) { copyProblem = outcome.copyProblem; return null; }
          deferredUntil = Math.min(deferredUntil ?? Number.POSITIVE_INFINITY, outcome.resumesAt);
          return "deferred";
        }
        case "retry": {
          const attempts = fields.attempts + 1;
          const givenUp = attempts >= maxExtractionAttempts;
          const retryAfter = Date.now() + (givenUp ? slowRetryDelayMs(fields.slowRetries) : retryDelayMs(attempts));
          const partial = outcome.partial;
          store.transaction(() => {
            // What was read before the reader ended is kept; the pages not tried wait.
            if (partial) store.addRecognized(sha256, partial.chunks, partial.recognition, partial.truncated, partial.unread);
            store.markRecognitionAttempt(row.path, {
              ...fields, attempts, retryAfter, crashes: 0, slowRetries: givenUp ? fields.slowRetries + 1 : fields.slowRetries,
              reason: givenUp ? (outcome.endedReader ? "stopped-the-reader" : "failed") : null,
            });
          });
          nextRetryAt = Math.min(nextRetryAt, retryAfter);
          await yieldTurn();
          return outcome.endedReader ? "ended-reader" : null;
        }
      }
      await yieldTurn();
      return null;
    };
    for (const item of work) {
      if (stop()) return "reserved";
      if (largeWaits(item.size, item.path)) continue;
      const outcome = await readOne(item, "text");
      if (outcome === "reserved") return "reserved";
      // The reader is paused: the PDFs and pictures left wait for it, the rest go on.
      if (outcome === "deferred") continue;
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
    if (held) nextRetryAt = Math.min(nextRetryAt, holdUntil);
    let strikesThisPass = 0;
    let vectorsThisPass = 0;
    // Passes are counted so a chunk that ended the worker waits for the next one.
    let pass = 0;
    // After text ends the worker, the next batch comes from the other end of
    // the queue: bad text tends to sit together (one file, one export), so
    // healthy text elsewhere is embedded in the same pass. Past a few strikes
    // with no vector between them, this folder waits for its next pass.
    let fromEnd = false;
    let strikesSinceVector = 0;
    /** Embeds what is waiting; run after the text is read and again after recognition. */
    const embedPending = async (): Promise<"reserved" | null> => {
      if (held || !acceptsWork()) return null;
      if (!pass) {
        pass = Number(store.getMeta("embedPass") ?? 0) + 1;
        store.setMeta("embedPass", String(pass));
      }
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
      return null;
    };
    passStep(folder, "text read; embedding");
    if (await embedPending() === "reserved") { passStep(folder, "stopped while embedding"); return "reserved"; }
    passStep(folder, `embedded; recognition ${!recognizes ? "off" : deferredUntil !== null ? "deferred (the reader is paused)" : Date.now() < Number(store.getMeta("readerHoldUntil") ?? 0) ? "held" : "begins"}`);
    // Recognition last of all: pictures and pages without a text layer, the
    // slowest reading there is, once the folder's other files are searchable
    // by words and by meaning. A slice of time per pass; the rest waits for
    // the folder's next pass, which then comes behind any other folder waiting.
    // A folder whose files kept ending the reader waits, longer each time.
    const readerHoldUntil = Number(store.getMeta("readerHoldUntil") ?? 0);
    if (recognizes && Date.now() < readerHoldUntil) nextRetryAt = Math.min(nextRetryAt, readerHoldUntil);
    if (recognizes && Date.now() >= readerHoldUntil && deferredUntil === null) {
      const sliceEnds = performance.now() + (context.recognitionSliceMs ?? recognitionSliceMs);
      sliceEndsAt = sliceEnds;
      let readerEnds = 0;
      let recognized = false;
      for (const item of store.recognitionQueue()) {
        if (stop()) return "reserved";
        const row = item.file;
        const version = walked.get(row.path);
        // Changed or unseen since: the walk's comparison has already dealt with it.
        if (!version || version.size !== row.size || version.mtimeMs !== row.mtimeMs) continue;
        // A PDF given up on for now keeps its slow schedule, launches included.
        const slow = item.kind === "pdf" && (row.reason === "failed" || row.reason === "stopped-the-reader");
        if (item.kind === "pdf" && row.reason === "stopped-the-app") continue;
        if (largeWaits(row.size, row.path)) continue;
        if (row.retryAfter != null && row.retryAfter > now && (slow || context.retryDueNow !== true)) { nextRetryAt = Math.min(nextRetryAt, row.retryAfter); continue; }
        if (performance.now() > sliceEnds) { nextRetryAt = Math.min(nextRetryAt, Date.now() + 1_000); break; }
        // Recognition paused (its engine would not start): nothing more is opened until it may be tried again.
        const pausedUntil = extract.reader?.recognitionResumesAt?.() ?? null;
        if (pausedUntil !== null) { deferredUntil = Math.min(deferredUntil ?? Number.POSITIVE_INFINITY, pausedUntil); break; }
        if (readerEnds >= maxReaderEndsPerPass) break;
        const outcome = item.kind === "pdf" ? await recognizePdf(item) : await readOne({ path: row.path, size: row.size, mtimeMs: row.mtimeMs }, "recognize");
        if (outcome === "reserved") return "reserved";
        if (outcome === "deferred") break;
        if (outcome === "ended-reader") readerEnds++;
        else recognized = true;
      }
      if (readerEnds >= maxReaderEndsPerPass) {
        const holds = Number(store.getMeta("readerHoldPasses") ?? 0) + 1;
        const until = Date.now() + Math.min(maxReaderHoldMs, firstReaderHoldMs * 2 ** (holds - 1));
        store.transaction(() => { store.setMeta("readerHoldPasses", String(holds)); store.setMeta("readerHoldUntil", String(until)); });
        nextRetryAt = Math.min(nextRetryAt, until);
      } else if (recognized && !readerEnds && store.getMeta("readerHoldPasses")) {
        store.transaction(() => { store.setMeta("readerHoldPasses", "0"); store.setMeta("readerHoldUntil", "0"); });
      }
      if (recognized) {
        store.transaction(() => store.dropUnfinishedChunks());
        if (await embedPending() === "reserved") return "reserved";
      }
    }
    if (deferredUntil !== null && Number.isFinite(deferredUntil)) nextRetryAt = Math.min(nextRetryAt, deferredUntil);
    // Counted once a pass, for this folder only.
    if (copyProblem) {
      const holds = Number(store.getMeta("copyHoldPasses") ?? 0) + 1;
      const until = Date.now() + Math.min(60 * 60_000, 60_000 * 2 ** (holds - 1));
      const problem = copyProblem;
      store.transaction(() => { store.setMeta("copyHoldPasses", String(holds)); store.setMeta("copyHoldUntil", String(until)); store.setMeta("copyProblem", problem); });
      nextRetryAt = Math.min(nextRetryAt, until);
    } else if (largeRead && store.getMeta("copyProblem")) {
      store.transaction(() => { store.setMeta("copyHoldPasses", "0"); store.setMeta("copyHoldUntil", "0"); store.setMeta("copyProblem", ""); });
    }
    if (pass) {
      if (strikesThisPass && !vectorsThisPass) {
        const holds = Number(store.getMeta("embedHoldPasses") ?? 0) + 1;
        const until = Date.now() + Math.min(maxEmbedHoldMs, firstEmbedHoldMs * 2 ** (holds - 1));
        store.transaction(() => { store.setMeta("embedHoldPasses", String(holds)); store.setMeta("embedHoldUntil", String(until)); });
        nextRetryAt = Math.min(nextRetryAt, until);
      } else if (vectorsThisPass && store.getMeta("embedHoldPasses")) {
        store.transaction(() => { store.setMeta("embedHoldPasses", "0"); store.setMeta("embedHoldUntil", "0"); });
      }
    }
    // Embedding has more to do later: after a pause, or for chunks held back by strikes.
    const resumesAt = embedder.backgroundResumesAt?.() ?? null;
    if (resumesAt !== null) nextRetryAt = Math.min(nextRetryAt, resumesAt);
    const strikeAt = store.nextEmbedRetryAt(embedder.id);
    if (strikeAt !== null) nextRetryAt = Math.min(nextRetryAt, Math.max(strikeAt === 0 ? Date.now() + retryDelayMs(1) : strikeAt, Number(store.getMeta("embedHoldUntil") ?? 0)));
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
        const sha256 = createHash("sha256").update(`chat\0${message.content}`).digest("hex");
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
