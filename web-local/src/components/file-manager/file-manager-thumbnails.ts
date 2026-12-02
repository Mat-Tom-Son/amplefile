import { useCallback, useSyncExternalStore } from "react";

import { apiUrl } from "../../lib/api";
import type { TreeEntry } from "../../types";
import { placeApiBase, type FileManagerPlace } from "./file-manager-places";

/**
 * Picture and PDF thumbnails in the file manager window (docs/product-model.md,
 * "The file manager window"). The host draws them (`GET …/thumbnail`); the
 * window asks only for the items it draws, so in a large folder that is the
 * tiles near the view, and a tile scrolled away withdraws its request. A few
 * requests are out at once, the newest first, because the newest are the
 * tiles in view; the rest wait. Anything the host cannot draw keeps its icon.
 */

/** The kinds the host draws, by name; it is never asked about anything else. */
const thumbnailKinds = /\.(?:png|jpe?g|jpe|jfif|gif|webp|bmp|avif|pdf)$/i;

export type ThumbnailSize = 64 | 128 | 256;

/** Whether the host could draw a thumbnail for this item: a file (never a link) of a kind it draws. */
export function canThumbnail(entry: Pick<TreeEntry, "kind" | "name" | "link">): boolean {
  return entry.kind === "file" && !entry.link && thumbnailKinds.test(entry.name);
}

/** The size asked for: the icon tile's 128 at 1x and 256 on a sharper screen; Info always asks for 256. */
export function thumbnailSize(use: "tile" | "info", pixelRatio = typeof window === "undefined" ? 1 : window.devicePixelRatio || 1): ThumbnailSize {
  if (use === "info") return 256;
  return pixelRatio > 1 ? 256 : 128;
}

/**
 * The file's version as the host spells it (size in bytes and modification
 * time in whole milliseconds): with it in the address, a thumbnail already
 * drawn comes from the cache with no request at all, and a changed file has a
 * new address.
 */
export function thumbnailVersion(entry: Pick<TreeEntry, "sizeBytes" | "updatedAt">): string | null {
  if (typeof entry.sizeBytes !== "number" || !entry.updatedAt) return null;
  const time = Date.parse(entry.updatedAt);
  return Number.isNaN(time) ? null : `${entry.sizeBytes}-${time}`;
}

export function thumbnailPath(place: FileManagerPlace | string, entry: Pick<TreeEntry, "path" | "sizeBytes" | "updatedAt">, size: ThumbnailSize): string {
  const base = typeof place === "string" ? place : placeApiBase(place);
  const query = new URLSearchParams({ path: entry.path, size: String(size) });
  const version = thumbnailVersion(entry);
  if (version) query.set("v", version);
  return `${base}/thumbnail?${query.toString()}`;
}

/** What one fetch ends in: a picture, a refusal to remember (show the icon), or a refusal worth asking again later. */
export type ThumbnailOutcome = { kind: "image"; blob: Blob } | { kind: "refused" } | { kind: "retry" };
export type ThumbnailFetcher = (path: string, signal: AbortSignal) => Promise<ThumbnailOutcome>;

interface QueueEntry { path: string; controller: AbortController; resolve: (outcome: ThumbnailOutcome) => void; started: boolean }

/**
 * At most `concurrency` thumbnail requests out at once. A request waiting
 * leaves the queue when withdrawn and is never sent; one out is aborted.
 * The newest request goes first.
 */
export class ThumbnailQueue {
  private readonly waiting: QueueEntry[] = [];
  private running = 0;

  constructor(private readonly fetcher: ThumbnailFetcher, private readonly concurrency = 3) {}

  /** Asks for one thumbnail; the returned function withdraws it. */
  request(path: string): { promise: Promise<ThumbnailOutcome>; cancel: () => void } {
    let entry!: QueueEntry;
    const promise = new Promise<ThumbnailOutcome>((resolve) => {
      entry = { path, controller: new AbortController(), resolve, started: false };
    });
    this.waiting.push(entry);
    this.pump();
    return {
      promise,
      cancel: () => {
        if (entry.controller.signal.aborted) return;
        entry.controller.abort();
        const index = this.waiting.indexOf(entry);
        if (index >= 0) this.waiting.splice(index, 1);
        entry.resolve({ kind: "retry" });
      },
    };
  }

  /** Requests waiting, for tests and diagnostics. */
  get pending(): number { return this.waiting.length; }
  get active(): number { return this.running; }

  private pump(): void {
    while (this.running < this.concurrency && this.waiting.length) {
      const entry = this.waiting.pop()!;
      entry.started = true;
      this.running += 1;
      void this.fetcher(entry.path, entry.controller.signal)
        .catch((): ThumbnailOutcome => ({ kind: "retry" }))
        .then((outcome) => entry.resolve(entry.controller.signal.aborted ? { kind: "retry" } : outcome))
        .finally(() => { this.running -= 1; this.pump(); });
    }
  }
}

interface CachedThumbnail { url: string | null | undefined; users: Set<() => void> }

/**
 * Thumbnails drawn so far, as `blob:` URLs, by address. One in use by a
 * tile on screen is never revoked; the least recently used of the rest go
 * once there are more than `limit`.
 */
export class ThumbnailCache {
  private readonly entries = new Map<string, CachedThumbnail>();

  constructor(private readonly limit = 400, private readonly revoke: (url: string) => void = (url) => URL.revokeObjectURL(url)) {}

  /** The picture (a URL) or a remembered refusal (null); undefined when not known. */
  peek(path: string): string | null | undefined {
    return this.entries.get(path)?.url;
  }

  private entry(path: string): CachedThumbnail {
    const existing = this.entries.get(path);
    if (existing) return existing;
    const entry: CachedThumbnail = { url: undefined, users: new Set() };
    this.entries.set(path, entry);
    return entry;
  }

  /** Reserves an address while it loads or is shown. Release returns true when the last view leaves. */
  use(path: string, changed: () => void = () => {}): () => boolean {
    const entry = this.entry(path);
    entry.users.add(changed);
    // Most recently used last.
    this.entries.delete(path);
    this.entries.set(path, entry);
    return () => {
      if (!entry.users.delete(changed) || entry.users.size) return false;
      if (entry.url === undefined) this.entries.delete(path);
      this.trim();
      return true;
    };
  }

  store(path: string, url: string | null): void {
    const entry = this.entry(path);
    if (entry.url !== undefined) {
      if (url && url !== entry.url) this.revoke(url);
      return;
    }
    entry.url = url;
    this.trim();
    for (const changed of entry.users) changed();
  }

  get size(): number { return this.entries.size; }

  private trim(): void {
    if (this.entries.size <= this.limit) return;
    for (const [path, entry] of this.entries) {
      if (this.entries.size <= this.limit) break;
      if (entry.users.size) continue;
      this.entries.delete(path);
      if (entry.url) this.revoke(entry.url);
    }
  }
}

async function fetchThumbnail(path: string, signal: AbortSignal): Promise<ThumbnailOutcome> {
  const headers = await window.ampleFileDesktop?.api.getSessionHeaders?.();
  const response = await fetch(apiUrl(path), { headers: headers ?? {}, signal });
  if (response.ok) return { kind: "image", blob: await response.blob() };
  // Busy, timed out, or a file that changed while it was drawn: worth asking again another time.
  return response.status === 503 || response.status === 409 ? { kind: "retry" } : { kind: "refused" };
}

let sharedQueue: ThumbnailQueue | null = null;
let sharedCache: ThumbnailCache | null = null;
const inFlight = new Map<string, ReturnType<ThumbnailQueue["request"]>>();

function queue(): ThumbnailQueue { return sharedQueue ??= new ThumbnailQueue(fetchThumbnail, 3); }
function cache(): ThumbnailCache { return sharedCache ??= new ThumbnailCache(); }

/** Holds one address for as long as this tile or Info is showing it. */
function subscribeThumbnail(path: string, changed: () => void): () => void {
  const pictures = cache();
  const release = pictures.use(path, changed);
  if (pictures.peek(path) === undefined && !inFlight.has(path)) {
    const request = queue().request(path);
    inFlight.set(path, request);
    void request.promise.then(outcome => {
      if (inFlight.get(path) !== request) return;
      inFlight.delete(path);
      if (outcome.kind === "image") pictures.store(path, URL.createObjectURL(outcome.blob));
      else if (outcome.kind === "refused") pictures.store(path, null);
    });
  }
  return () => {
    if (!release()) return;
    inFlight.get(path)?.cancel();
    inFlight.delete(path);
  };
}

/**
 * A thumbnail for one item while it is drawn, or null (show the icon).
 * Disabled, or for a kind the host does not draw, nothing is asked.
 */
export function useThumbnail(place: FileManagerPlace | string, entry: Pick<TreeEntry, "path" | "name" | "kind" | "link" | "sizeBytes" | "updatedAt">, size: ThumbnailSize, enabled: boolean): string | null {
  const path = enabled && canThumbnail(entry) ? thumbnailPath(place, entry, size) : null;
  const subscribe = useCallback((changed: () => void) => path ? subscribeThumbnail(path, changed) : () => {}, [path]);
  return useSyncExternalStore(subscribe, () => path ? cache().peek(path) ?? null : null, () => null);
}
