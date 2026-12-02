/**
 * Keeps each Connected Folder's index current (docs/index-and-recall.md).
 *
 * A sync walks the folder's metadata, compares file identity, size and timestamps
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
import { lstat, opendir, readdir } from "node:fs/promises";
import { extname, join } from "node:path";

import { conversationsDir, isValidConversationId, type ChatMessage } from "../agent/chat-store.js";
import { fileChangeIdentity } from "../file-version.js";
import { readIndexChat } from "./chat-transcript.js";
import { untitledConversationTitle } from "../../shared/chat-title.js";
import { indexFilePolicy, listIndexableFiles, type IndexWalkOptions, type IndexWalkResult } from "./content-policy.js";
import { createDefaultConnectedFolderIndexEmbedder, embeddedVector, isEmbedMiss, type ConnectedFolderIndexEmbedder } from "./embedder.js";
import { chunkChatMessage, extractIndexableFile, indexedContentKindForPath, type ExtractOptions } from "./extract.js";
import { SearchPreferences, type FolderSearchMode } from "./preferences.js";
import { canonicalConnectedFolderWatchRoot, subscribeFolderChanges } from "../connected-folder-watch.js";
import { mayAffectConnectedFolderIndex } from "./content-policy.js";
import { readConnectedFolderIgnoreState } from "../connected-folder-ignore.js";
import { readerFormat } from "./document-formats.js";
import { IndexReader } from "./reader.js";
import { indexReaderVersion, isPdfNotReadReason } from "./reader-contract.js";
import { clearRecallMemo, disabledRecall, recallConnectedFolder, readConnectedFolderIndexCoverage, type RecallCoverage, type RecallOptions, type RecallResult } from "./recall.js";
import { ampleFileAgentRoot, ampleFileAgentScopeId, ampleFileStateRoot } from "../state-paths.js";
import { chatMessageDigest, ConnectedFolderIndexStore, connectedFolderIndexDir, connectedFolderIndexFile, deleteIndexDirectory, type IndexedFileRow } from "./store.js";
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
  preferences?: SearchPreferences;
  power?: { read: () => Promise<boolean>; subscribe: (refresh: () => void) => () => void };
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
  mode?: FolderSearchMode;
  pictures?: boolean;
  pausedFor?: "person" | "battery";
  phase?: "checking" | "reading" | "chats" | "meaning";
  progress?: { done: number; total: number; secondsLeft?: number };
  watchUnavailable?: boolean;
  /**
   * A sync is due (waiting out a debounce or a retry pause) but has not
   * started; `running` covers one running or queued. A window that follows
   * the index is notified when its pass starts.
   */
  scheduled?: boolean;
  queued?: true;
  /** Set when the last sync stopped for a reservation and will try again. */
  stoppedFor?: "reserved";
  /** The last host-defined index worker diagnostic, as a phase and code. */
  embedderDetail?: string;
  /** Whether the index worker embeds on the GPU or the CPU (now, or last time it ran). */
  embedderMode?: "gpu" | "cpu";
}

export type ConnectedFolderIndexTrigger = "query" | "shown" | "changed" | "turn" | "stale" | "retry";

const maxConversations = 2_000;
/** Chunks that ended the worker, with no vector made between them, before a folder's pass leaves the rest for its next one. */
const maxConsecutiveEndings = 9;
/** Contents dropped per transaction when their files are gone. */
const garbageSlice = 100;
/** Rows compared or dropped per transaction. */
const compareSlice = 2_000;
/** Unseen rows checked against the disk after an incomplete walk, per pass. */
const maxGoneChecks = 5_000;
/** Chunks written per transaction when a file's content is stored. */
const contentSlice = 250;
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
  readonly #preferences: SearchPreferences;
  readonly #current = new Set<string>();
  readonly #folders = new Map<string, IndexedConnectedFolder>();
  readonly #watches = new Map<string, { root: string; close?: () => void; error?: boolean }>();
  #powerPaused = false;
  readonly #parked = new Map<string, IndexedConnectedFolder>();
  readonly #power?: ConnectedFolderIndexServiceOptions["power"];
  #powerTimer?: NodeJS.Timeout;
  #readingPower?: Promise<void>;
  #unsubscribePower?: () => void;
  #progress?: Pick<ConnectedFolderIndexStatus, "phase" | "progress">;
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
    this.#preferences = options.preferences ?? new SearchPreferences();
    this.#power = options.power;
    this.#unsubscribePower = this.#power?.subscribe(() => { void this.#checkPower(); });
    this.embedder = options.embedder ?? createDefaultConnectedFolderIndexEmbedder();
    this.#isReserved = options.isReserved ?? (() => false);
    this.#resolve = options.resolve ?? (async () => null);
    // PDFs are read by a reader process of the index's own unless the caller passes one (or none).
    this.#extract = { ...options.extract, pdf: options.extract?.pdf !== undefined ? options.extract.pdf : new IndexReader() };
    this.#walkBounds = options.walkBounds;
    this.#delays = { shownMs: 2_000, changedMs: 5_000, turnMs: 3_000, retryMs: 15_000, ...options.delays };
    this.#stopWaitMs = options.stopWaitMs ?? 3_000;
  }

  /** A settled folder opens one native watch without walking or loading the model. */
  async follow(folders: IndexedConnectedFolder[]): Promise<void> {
    if (!this.enabled) return;
    const current = new Set(folders.map(folder => folder.id));
    for (const id of this.#folders.keys()) if (!current.has(id)) {
      this.#watches.get(id)?.close?.(); this.#current.delete(id); this.#watches.delete(id); this.#folders.delete(id); this.#parked.delete(id);
    }
    await Promise.all(folders.map(async folder => {
      this.#folders.set(folder.id, folder);
      const pref = this.#preferences.get(folder.id);
      const old = this.#watches.get(folder.id);
      if (old?.root === folder.connectedFolderRoot && !old.error) return;
      old?.close?.();
      this.#current.delete(folder.id);
      this.#watches.delete(folder.id);
      if (pref.mode === "off") return;
      let subscription: ReturnType<typeof subscribeFolderChanges> | undefined;
      let failed = false;
      const watch = {
        root: folder.connectedFolderRoot,
        get error() { return failed || subscription?.recursive === false; },
        close: () => subscription?.close(),
      };
      this.#watches.set(folder.id, watch);
      const physical = await canonicalConnectedFolderWatchRoot(watch.root);
      if (!this.enabled || this.#watches.get(folder.id) !== watch) return;
      try {
        let rules: { until: number; read: ReturnType<typeof readConnectedFolderIgnoreState> } | undefined;
        subscription = subscribeFolderChanges(physical, folder, (_event, filename) => {
          const path = String(filename ?? "").replaceAll("\\", "/");
          if (!mayAffectConnectedFolderIndex(path) && path !== ".amplefile/ignore.json" && path !== ".gitignore") return;
          if (!rules || rules.until < Date.now()) rules = { until: Date.now() + 1000, read: readConnectedFolderIgnoreState(watch.root) };
          void rules.read.then(({patterns}) => {
            if (this.#watches.get(folder.id) === watch && (mayAffectConnectedFolderIndex(path, patterns) || path === ".amplefile/ignore.json" || path === ".gitignore")) this.schedule(folder, "changed");
          }).catch(() => { rules = undefined; });
        }, () => {
          if (this.#watches.get(folder.id) !== watch) return;
          failed = true;
          this.#current.delete(folder.id);
          this.#preferences.set(folder.id, { dirty: true });
          this.#onStart?.(folder.id);
        }, { index: true, rulesChanged: () => { rules = undefined; } });
        await subscription.ready;
      } catch { failed = true; }
      if (!this.enabled || this.#watches.get(folder.id) !== watch) return;
      if (watch.error) this.#preferences.set(folder.id, { dirty: true });
      if (pref.mode !== "on") return;
      const store = ConnectedFolderIndexStore.openReadOnly(folder.connectedFolderRoot);
      let ready = false;
      try { ready = store?.getMeta("passFinished") === this.embedder.id; } finally { store?.close(); }
      if (ready && !old && !watch.error && !this.#preferences.get(folder.id).dirty) this.#current.add(folder.id);
      else this.schedule(folder, "shown");
    }));
  }

  async configure(folder: IndexedConnectedFolder, update: { mode?: FolderSearchMode; pictures?: boolean }) {
    const before = this.#preferences.get(folder.id);
    this.#current.delete(folder.id);
    this.#preferences.set(folder.id, { ...update, dirty: true });
    const pref = this.#preferences.get(folder.id);
    const timer = this.#timers.get(folder.id);
    if (timer) clearTimeout(timer);
    this.#timers.delete(folder.id); this.#due.delete(folder.id); this.#parked.delete(folder.id);
    const watch = this.#watches.get(folder.id);
    if (pref.mode === "off") { watch?.close?.(); this.#watches.delete(folder.id); }
    await this.quiesce([folder.id]);
    this.#release(folder.id);
    if (!this.enabled || this.#preferences.get(folder.id) !== pref) return;
    if (pref.pictures !== before.pictures) {
      const store = ConnectedFolderIndexStore.open(folder.connectedFolderRoot, { create: false });
      try { store?.configurePictureReading(pref.pictures); } finally { store?.close(); }
      forgetCachedVectors(connectedFolderIndexFile(folder.connectedFolderRoot));
    }
    if (pref.mode === "on") this.schedule(folder, "query");
    if ((before.mode === "off" || watch?.error) && pref.mode !== "off") await this.follow([...this.#folders.values()]);
    this.#onStart?.(folder.id);
  }

  async issues(folder: IndexedConnectedFolder, offset: number) {
    if (!this.enabled || this.#preferences.get(folder.id).mode === "off") return { total: 0, rows: [] };
    const store = ConnectedFolderIndexStore.openReadOnly(folder.connectedFolderRoot);
    if (!store) return { total: 0, rows: [] };
    const candidates = (() => { try { return store.fileIssues(); } finally { store.close(); } })();
    if (!candidates.length) return { total: 0, rows: [] };
    const policy = await indexFilePolicy(folder.connectedFolderRoot);
    const rows = [];
    const reasons: Record<string, number> = {};
    let total = 0;
    for (const file of candidates) {
      if (!await policy.allows(file.path).catch(() => false)) continue;
      if (!await lstat(join(folder.connectedFolderRoot, file.path)).then(info => info.isFile(), () => false)) continue;
      reasons[file.reason] = (reasons[file.reason] ?? 0) + 1;
      if (total >= offset && rows.length < 50) rows.push(file);
      total++;
    }
    return { total, rows, reasons };
  }

  async #checkPower(): Promise<void> {
    if (!this.#power || !this.enabled) return;
    if (this.#readingPower) return this.#readingPower;
    this.#readingPower = this.#power.read().then(paused => {
      if (!this.enabled || this.#powerPaused === paused) return;
      this.#powerPaused = paused;
      const running = this.#running;
      if (paused && running) {
        this.#parked.set(running.folder.id, running.folder);
        running.controller.abort();
      }
      if (!paused) {
        const parked = [...this.#parked.values()];
        this.#parked.clear();
        for (const folder of parked) this.schedule(folder, "query");
      }
      for (const id of this.#folders.keys()) this.#onStart?.(id);
    }).catch(() => undefined).finally(() => { this.#readingPower = undefined; });
    return this.#readingPower;
  }

  #monitorWorkPower() {
    clearTimeout(this.#powerTimer);
    if (!this.enabled || !this.#power || (!this.#running && !this.#parked.size)) return;
    this.#powerTimer = setTimeout(() => { void this.#checkPower().then(() => this.#monitorWorkPower()); }, 20_000);
    this.#powerTimer.unref();
  }

  /** Asks for a sync after the trigger's debounce; a later request for the same folder replaces an earlier one. */
  schedule(folder: IndexedConnectedFolder, trigger: ConnectedFolderIndexTrigger, delayMs?: number): void {
    if (!this.enabled) return;
    const pref = this.#preferences.get(folder.id);
    if (pref.mode === "off" || (trigger === "shown" && this.#current.has(folder.id) && !this.#watches.get(folder.id)?.error)) return;
    const wasCurrent = this.#current.delete(folder.id);
    // An unstarted or interrupted pass is already discoverable on disk. Persist
    // the first change to a finished, watched folder before its debounce expires.
    if (wasCurrent && this.#watches.has(folder.id) && existsSync(connectedFolderIndexFile(folder.connectedFolderRoot))) {
      this.#preferences.set(folder.id, { dirty: true });
    }
    if (pref.mode === "paused") return;
    if (this.#powerPaused) { this.#parked.set(folder.id, folder); this.#monitorWorkPower(); return; }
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
    if (!this.enabled || this.#powerPaused || this.#preferences.get(folder.id).mode !== "on") return;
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
    if (!this.enabled || this.#preferences.get(folder.id).mode === "off") return disabledRecall(query, options.similarTo, this.enabled ? "Smart Search is off for this Connected Folder." : undefined);
    // A ranked request is an ordinary trigger: it asks the writer for a pass, which is
    // also what migrates an older index or rebuilds a damaged one. The read below never does.
    if (refresh === "background") {
      // An explicit first search also catches changes made while the app was closed.
      const firstSearch = this.#current.has(folder.id) && !this.#syncedThisRun.has(folder.id);
      this.schedule(folder, firstSearch ? "changed" : "shown");
    }
    else if (!this.#isReserved(folder.id)) await this.sync(folder, { waitMs });
    let stale = false;
    const result = await this.whileEnabled((lifetime) => recallConnectedFolder(folder.connectedFolderRoot, query, {
      ...recallOptions,
      signal: options.signal ? AbortSignal.any([options.signal, lifetime]) : lifetime,
      embedder: this.embedder,
      onStale: () => { stale = true; },
    })).catch((error) => {
      if (this.enabled) {
        if (stale) this.schedule(folder, "changed");
        throw error;
      }
    });
    if (!result || !this.enabled) return disabledRecall(query, options.similarTo);
    if (this.#preferences.get(folder.id).mode === "off") return disabledRecall(query, options.similarTo, "Smart Search is off for this Connected Folder.");
    // Debounced like a file change: a stale top hit seen on every keystroke asks for one walk, not one per keystroke.
    if (stale || result.coverage.indexUnreadable) this.schedule(folder, "changed");
    return { ...result, coverage: { ...result.coverage, running: this.#isRunning(folder.id), ...this.#pdfReaderCoverage() } };
  }

  status(folder: IndexedConnectedFolder): ConnectedFolderIndexStatus {
    if (!this.enabled) return { connectedFolderId: folder.id, ...disabledRecall("").coverage };
    const {mode, pictures} = this.#preferences.get(folder.id);
    if (mode === "off") return { connectedFolderId: folder.id, mode, pictures, ...disabledRecall("", undefined, "Smart Search is off for this Connected Folder.").coverage };
    const stoppedFor = this.#stoppedFor.get(folder.id);
    const detail = this.embedder.lastFailure?.() ?? null;
    const embedderMode = this.embedder.mode?.() ?? null;
    return {
      connectedFolderId: folder.id,
      ...readConnectedFolderIndexCoverage(folder.connectedFolderRoot, this.embedder, this.#isRunning(folder.id)),
      mode, pictures,
      ...(mode === "paused" ? { pausedFor: "person" as const } : this.#parked.has(folder.id) ? { pausedFor: "battery" as const } : {}),
      ...(this.#running?.folder.id === folder.id && this.#progress),
      ...(this.#watches.get(folder.id)?.error && { watchUnavailable: true }),
      scheduled: this.#timers.has(folder.id),
      ...(this.#queue.has(folder.id) && this.#running?.folder.id !== folder.id ? { queued: true } : {}),
      ...(stoppedFor ? { stoppedFor } : {}),
      ...(detail ? { embedderDetail: detail } : {}),
      ...(embedderMode ? { embedderMode } : {}),
      ...this.#pdfReaderCoverage(),
    };
  }

  /** Said while the PDF reader would not start: PDFs stay pending until the app is launched again. */
  #pdfReaderCoverage(): { pdfReader?: "unavailable" } {
    return this.#extract.pdf?.available() === false ? { pdfReader: "unavailable" } : {};
  }

  /** Stops any work on the folder and deletes its index; used when the folder is removed or disconnected. */
  async forget(folder: IndexedConnectedFolder): Promise<void> {
    this.#watches.get(folder.id)?.close?.(); this.#watches.delete(folder.id);
    this.#current.delete(folder.id); this.#parked.delete(folder.id); this.#folders.delete(folder.id);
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
    this.#unsubscribePower?.(); clearTimeout(this.#powerTimer); this.#parked.clear();
    for (const watch of this.#watches.values()) watch.close?.();
    this.#watches.clear(); this.#folders.clear();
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
    const waiting = this.#running && this.#running.folder.id !== folder.id && !this.#queue.has(folder.id);
    this.#queue.set(folder.id, folder);
    if (waiting) this.#onStart?.(folder.id);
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
    this.#progress = { phase: "checking" };
    const done = (async () => {
      try {
        if (this.#power) await this.#checkPower();
        if (this.#powerPaused) { this.#parked.set(id, folder); return; }
        const pref = this.#preferences.get(id);
        if (pref.mode !== "on" || controller.signal.aborted) return;
        const outcome = await syncConnectedFolderIndex(folder, {
          beginRun: (store) => {
            if (this.#syncedThisRun.has(id)) return;
            store.beginRun();
            this.#syncedThisRun.add(id);
          },
          signal: controller.signal,
          shouldStop: () => !this.enabled || this.#isReserved(id),
          resolve: this.#resolve,
          embedder: this.embedder,
          extract: { ...this.#extract, readPictures: pref.pictures && this.#extract.readPictures !== false },
          progress: (phase, done, total, started, initial = 0) => {
            if (this.#running?.controller !== controller) return;
            const elapsed = (Date.now() - started) / 1000;
            const estimate = done > initial && elapsed >= 2 ? Math.ceil(elapsed * (total - done) / (done - initial)) : undefined;
            this.#progress = { phase, progress: { done, total, secondsLeft: estimate } };
          },
          walkBounds: this.#walkBounds,
        });
        if (outcome === "reserved") {
          this.#stoppedFor.set(id, "reserved");
          this.schedule(folder, "retry");
        } else {
          this.#stoppedFor.delete(id);
          if (outcome === "done" && !this.#queue.has(id) && !this.#timers.has(id) && !controller.signal.aborted) {
            const watch = this.#watches.get(id);
            this.#preferences.set(id, { dirty: Boolean(watch?.error) });
            if (watch && !watch.error) this.#current.add(id);
          }
        }
      } catch (error) {
        if ((error as Error).name !== "AbortError") console.warn(`AmpleFile could not update a Connected Folder's index: ${(error as Error).message}`);
      }
    })();
    this.#openWork.add(done);
    this.#running = { folder, controller, done };
    this.#onStart?.(id);
    this.#monitorWorkPower();
    void done.finally(() => {
      this.#openWork.delete(done);
      if (this.#running?.done === done) this.#running = null;
      if (!this.#queue.has(id)) this.#release(id);
      this.#onStart?.(id);
      this.#pump();
      this.#monitorWorkPower();
    });
  }
}

interface SyncContext {
  progress?: (phase: "reading" | "chats" | "meaning", done: number, total: number, started: number, initial?: number) => void;
  signal: AbortSignal;
  shouldStop: () => boolean;
  resolve: (connectedFolderId: string) => Promise<IndexedConnectedFolder | null>;
  embedder: ConnectedFolderIndexEmbedder;
  extract: ExtractOptions;
  walkBounds?: IndexWalkOptions["bounds"];
  /** Recover this index, once per app run, after opening it. */
  beginRun?: (store: ConnectedFolderIndexStore) => void;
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
    context.beginRun?.(store);
    store.setMeta("passFinished", "");
    store.configurePictureReading(context.extract.readPictures !== false);
    // Compare metadata and queue what changed.
    const known = new Map(store.listFiles().map((row) => [row.path, row]));
    const work: IndexedFileRow[] = [];
    const seen = new Set<string>();
    // In slices of rows, each its own transaction, so a large folder's first
    // pass never holds the event loop for long.
    for (let start = 0; start < walk.files.length; start += compareSlice) {
      if (stop()) return "reserved";
      store.transaction(() => {
        for (const file of walk.files.slice(start, start + compareSlice)) {
          seen.add(file.path);
          const previous = known.get(file.path);
          if (file.notDownloaded) {
            if (previous?.status !== "not-downloaded" || previous.identity !== file.identity) {
              store.putFile({ path: file.path, size: file.size, mtimeMs: file.mtimeMs, identity: file.identity, sha256: null, status: "not-downloaded", indexedAt: null });
            }
            continue;
          }
          const sameVersion = previous?.identity === file.identity;
          const newReader = previous?.status === "unreadable" && isPdfNotReadReason(previous.reason) && previous.readerVersion !== indexReaderVersion;
          if (sameVersion && previous.status !== "pending" && previous.status !== "not-downloaded" && !newReader) continue;
          // Keep the outcome until the bytes have been identified, even if opening fails.
          const row: IndexedFileRow = { ...previous, inProgress: false, path: file.path, size: file.size, mtimeMs: file.mtimeMs, identity: file.identity, status: "pending",
            sha256: previous?.sha256 ?? null, indexedAt: previous?.indexedAt ?? null,
            unfinishedReads: sameVersion || previous?.sha256 ? previous?.unfinishedReads : 0 };
          if (previous) store.markPending(file.path);
          else store.putFile(row);
          work.push(row);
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
    const readStart = Date.now();
    const alreadyRead = walk.files.length - work.length;
    for (const [position, before] of work.entries()) {
      context.progress?.("reading", alreadyRead + position, walk.files.length, readStart, alreadyRead);
      if (stop()) return "reserved";
      const pdf = Boolean(readerFormat(extname(before.path)) && context.extract.pdf);
      // The reader's recorded outcome for these bytes and this reader version stands until either changes.
      const recorded = pdf && before.sha256 && isPdfNotReadReason(before.reason) && before.readerVersion === indexReaderVersion
        && (before.reason === "damaged" || before.reason === "locked" || (before.readerTries ?? 0) >= 2) ? { recordedPdf: { sha256: before.sha256, reason: before.reason } }
        // Bytes awaiting their confirming try are read in a fresh reader.
        : pdf && before.sha256 && before.readerTries === 1 && before.readerVersion === indexReaderVersion ? { confirmingPdf: before.sha256 } : {};
      // Clear the mark immediately even if a stopped drive never answers.
      const previous = known.get(before.path);
      const changed = previous && previous.identity !== before.identity;
      let pending = before;
      let marked = !pdf;
      const clearMark = () => {
        // Called from the stop signal too, where a throw would be an uncaught error in the host.
        try { if (marked) store.putFile(pending); } catch { /* The index may be gone or busy; the mark then counts once at the next launch. */ }
        marked = false;
      };
      if (!pdf) {
        // Before the hash is known, an interrupted open belongs to this file version.
        store.putFile(changed ? { ...before, sha256: null, unfinishedReads: 0, inProgress: true } : { ...before, inProgress: true });
        context.signal.addEventListener("abort", clearMark, { once: true });
      }
      try {
        const extraction = await extractIndexableFile(root, before.path, before, { ...context.extract, ...recorded, signal: context.signal,
          hasDocumentContent: sha256 => store.hasContent(store.fileContentKey(sha256, before.path)),
          beginExtraction: pdf ? undefined : (sha256) => {
            const unfinishedReads = !before.sha256 || before.sha256 === sha256 ? before.unfinishedReads ?? 0 : 0;
            pending = { ...before, sha256, unfinishedReads, reason: unfinishedReads ? "interrupted" : null };
            store.putFile({ ...pending, inProgress: true });
            return unfinishedReads < 2;
          },
        });
        if (stop()) return "reserved";
        // The reader would not start: nothing is recorded, and the PDF stays pending.
        if (extraction.status === "unavailable" || extraction.status === "changed") continue;
        // A long text's chunks are written a few hundred at a time with yields;
        // the file is marked indexed, with its content row, only after the last.
        const contentKey = extraction.status === "indexed" ? store.fileContentKey(extraction.sha256, before.path) : null;
        if (contentKey && extraction.status === "indexed" && !store.hasContent(contentKey)) {
          store.transaction(() => store.beginContent(contentKey));
          for (let start = 0; start < extraction.chunks.length; start += contentSlice) {
            if (stop()) return "reserved";
            const slice = extraction.chunks.slice(start, start + contentSlice);
            store.transaction(() => store.putChunks(contentKey, slice));
            await yieldTurn();
          }
        }
        if (stop()) return "reserved";
        store.transaction(() => {
          const indexedAt = previous?.status === "indexed" && previous.sha256 === extraction.sha256 && (extraction.status === "indexed" || extraction.status === "cached")
            ? previous.indexedAt : new Date().toISOString();
          if (extraction.status === "read-failed") {
            store.putFile({ ...pending, status: "read-failed", indexedAt });
            return;
          }
          if (extraction.status === "interrupted") {
            store.putFile({ ...before, sha256: extraction.sha256, status: "unreadable", reason: "interrupted", indexedAt });
            return;
          }
          if (extraction.status === "not-read") {
            // A reason that could be collateral (the reader timed out or ended) is
            // recorded only when a fresh reader, on a later pass, fails the same bytes again.
            const collateral = extraction.reason === "timed-out" || extraction.reason === "reader-ended";
            const again = before.sha256 === extraction.sha256 && before.readerVersion === indexReaderVersion && (before.readerTries ?? 0) >= 1;
            const readerTries = !collateral ? 0 : again ? 2 : 1;
            store.putFile({ path: before.path, size: before.size, mtimeMs: before.mtimeMs, identity: before.identity, sha256: extraction.sha256, status: readerTries === 1 ? "pending" : "unreadable", reason: extraction.reason, readerVersion: indexReaderVersion, readerTries, indexedAt });
            return;
          }
          if (contentKey && extraction.status === "indexed" && !store.hasContent(contentKey)) {
            store.finishContent(contentKey, extraction.kind, extraction.chunks.length, extraction.truncated);
          }
          store.putFile({ path: before.path, size: before.size, mtimeMs: before.mtimeMs, identity: before.identity, sha256: extraction.sha256, status: extraction.status === "cached" ? "indexed" : extraction.status, indexedAt });
        });
        marked = false;
      } finally {
        if (!pdf) {
          context.signal.removeEventListener("abort", clearMark);
          clearMark();
        }
      }
      await yieldTurn();
    }
    // Chats.
    if (stop()) return "reserved";
    context.progress?.("chats", 0, 0, Date.now());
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
    const total = store.countEmbeddableChunks();
    let embedded = store.countEmbedded(embedder.id);
    const prior = embedded;
    const meaningStart = Date.now();
    let cursor = 0;
    let endings = 0;
    while (embedder.available() && endings < maxConsecutiveEndings) {
      if (stop()) return "reserved";
      const batch = store.chunksToEmbed(embedder.id, maxConsecutiveEndings - endings, cursor);
      if (!batch.length) break;
      context.progress?.("meaning", embedded, total, meaningStart, prior);
      const results = await embedder.embed(batch.map(({ text }) => ({ text })), context.signal);
      if (stop()) return "reserved";
      if (results.length !== batch.length) break;
      const start = cursor;
      store.transaction(() => {
        batch.forEach(({ chunkId }, index) => {
          const result = results[index];
          if (isEmbedMiss(result)) {
            if (result.miss !== "ended-worker") return;
            store.recordHelperEnding(chunkId, embedder.id);
            endings++;
          } else {
            const vector = embeddedVector(result);
            if (!vector && !embedder.available()) return;
            store.putVector(chunkId, embedder.id, vector);
            embedded++;
            if (vector) endings = 0;
          }
          cursor = chunkId;
        });
      });
      if (cursor === start) break;
      await yieldTurn();
    }
    store.setMeta("lastSyncAt", new Date().toISOString());
    if (!store.needsAnotherLaunch() && (embedder.id === "none" || embedded >= total)) store.setMeta("passFinished", embedder.id);
    return "done";
  } finally {
    store.close();
  }
}

/** Indexes the folder's Chat messages; returns whether every Chat was covered. */
async function syncChats(root: string, store: ConnectedFolderIndexStore, stop: () => "reserved" | null): Promise<boolean | "reserved"> {
  const transcripts: Array<{ id: string; path: string }> = [];
  try {
    const dir = conversationsDir(root);
    const entries = await opendir(dir).catch((error: NodeJS.ErrnoException) => {
      if (error.code === "ENOENT") return [];
      throw error;
    });
    for await (const entry of entries) {
      if (stop()) return "reserved";
      if (!entry.isFile() || !entry.name.endsWith(".jsonl")) continue;
      const id = entry.name.slice(0, -6);
      if (isValidConversationId(id)) transcripts.push({ id, path: join(dir, entry.name) });
      if (transcripts.length > maxConversations) break;
    }
  } catch { return stop() ?? false; }
  const known = store.listConversationVersions();
  let complete = transcripts.length <= maxConversations;
  for (const { id, path } of transcripts.slice(0, maxConversations)) {
    const info = await lstat(path, { bigint: true }).catch(() => null);
    const previous = known.get(id);
    known.delete(id);
    if (stop()) return "reserved";
    if (!info?.isFile()) { complete = false; continue; }
    if (previous === fileChangeIdentity(info)) continue;

    // Until the last slice commits, recall must verify every row against the transcript.
    store.setMeta("chatsComplete", "false");
    store.setConversation(id, null, untitledConversationTitle, true);
    const unseen = store.messageDigests(id);
    const chat = await readIndexChat(path, async messages => {
      if (stop()) return false;
      const rows: Array<{ message: ChatMessage; sha: string; content?: Awaited<ReturnType<typeof chunkChatMessage>> }> = [];
      for (const message of messages) {
        if (message.kind || !message.content.trim()) continue;
        const sha = chatMessageDigest(message.content);
        const content = previous && unseen.get(message.id) === sha ? undefined : await chunkChatMessage(message.content);
        rows.push({ message, sha, content });
      }
      if (stop() || !store.hasConversation(id)) return false;
      if (rows.length) store.transaction(() => {
        for (const { message, sha, content } of rows) {
          if (content) store.putContent(sha, "chat", content.chunks, content.truncated);
          store.putMessage(id, message, sha);
          unseen.delete(message.id);
        }
      });
      return true;
    });
    if (stop()) return "reserved";
    if (!chat) { complete = false; continue; }
    if (!await removeMessages(id, (chat.authored ? unseen : store.messageDigests(id)).keys())) return "reserved";
    if (!store.hasConversation(id)) { complete = false; continue; }
    store.setConversation(id, chat.identity, chat.title, chat.truncated);
  }
  // A directory cut short cannot establish that an unlisted Chat has gone.
  if (transcripts.length <= maxConversations) {
    for (const id of known.keys()) {
      if (stop()) return "reserved";
      if (!await removeMessages(id, store.messageDigests(id).keys())) return "reserved";
      store.transaction(() => store.deleteConversation(id));
    }
  }
  return complete && !store.hasPartialChats();

  async function removeMessages(id: string, ids: Iterable<string>) {
    const removed = [...ids];
    for (let at = 0; at < removed.length; at += contentSlice) {
      store.transaction(() => removed.slice(at, at + contentSlice).forEach(message => store.removeMessage(id, message)));
      await yieldTurn();
      if (stop()) return false;
    }
    return true;
  }
}

function yieldTurn(): Promise<void> {
  return new Promise((resolve) => setImmediate(resolve));
}
