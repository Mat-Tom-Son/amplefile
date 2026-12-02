import { useCallback, useEffect, useRef, useState } from "react";

import { api } from "../../lib/api";
import type { TreeEntry, ConnectedFolderSummary } from "../../types";
import { orderRecallHits } from "../../../../src/local/index/hit-order";
import type { RecallCoverage, RecallResult } from "../../../../src/local/index/recall";
import type { BestMatch } from "./ConnectedFolderIndex";
import { placeKey, type FileManagerPlace } from "./file-manager-places";
import { isMacPackageName } from "../../../../src/shared/mac-packages";
import { isMacOS } from "../../lib/platform";
import { searchResultsPerRun, type SearchPause } from "./file-manager-search-progress";

/** The wait before asking again for a ranked half that came back by words because ranking by meaning was not ready. */
const notReadyRetryMs = 1_500;

export type FileManagerSearchScope = "here" | "all";

/** One search result row: a name match first, then a line of text that matched. */
export interface FileManagerSearchResult {
  key: string;
  /** The Connected Folder it is in; empty for a result in a Standard Folder or the computer place, which names `place`. */
  connectedFolderId: string;
  /** Set for a Standard Folder or computer place result. */
  place?: FileManagerPlace;
  path: string;
  name: string;
  kind: "file" | "folder";
  sizeBytes?: number;
  updatedAt?: string;
  link?: TreeEntry["link"];
  package?: true;
  match: { kind: "name" } | { kind: "content"; pre: string; hit: string; post: string };
}

const debounceMs = 250;
/** Best Matches shown at most, across every Connected Folder searched. */
const bestMatchLimit = 8;
interface SearchPage {
  names: TreeEntry[];
  files: Array<{ path: string; line: number; preview: string; sizeBytes?: number; updatedAt?: string }>;
  /** Set until the search reaches its end: the next page goes on from it. */
  nextCursor?: string | null;
  /** `complete` is false when something could not be read, or changed while being read. */
  coverage?: { complete?: boolean };
  /** The index's ranked hits, on the first page only, when the Connected Folder could answer. */
  ranked?: RecallResult;
  /** The ranked half missed the first page's deadline; ask for it alone with `rankedOnly=1`. */
  rankedPending?: boolean;
}

/**
 * Ranked hits for the search, merged by score across folders, with the
 * coverage of each folder that answered; `pending` while a folder's ranked
 * half is still on its way.
 */
export interface BestMatches { matches: BestMatch[]; coverages: RecallCoverage[]; pending: boolean }

/** What one Connected Folder's search has found so far, and where its next page starts. */
export interface ConnectedFolderSearchPages {
  connectedFolderId: string;
  path: string;
  names: FileManagerSearchResult[];
  texts: FileManagerSearchResult[];
  /** Where the next page starts; null once this Connected Folder's search reached its end. */
  cursor: string | null;
  /** Something in it could not be searched. */
  incomplete: boolean;
}

/** Folds one page into a Connected Folder's results: name matches, then text matches for files not already listed. A page that could not be read ends that search, incomplete. */
export function mergeConnectedFolderSearchPage(pages: ConnectedFolderSearchPages, page: SearchPage | null, needle: string): ConnectedFolderSearchPages {
  const rows = page ? mergeFolderSearchPage({ kind: "connected-folder", id: pages.connectedFolderId }, pages, page, needle) : pages;
  const cursor = page?.nextCursor ?? null;
  return { ...pages, names: rows.names, texts: rows.texts, cursor, incomplete: pages.incomplete || !page || (cursor === null && page.coverage?.complete === false) };
}

type SearchRows = Pick<ConnectedFolderSearchPages, "names" | "texts">;

/** Keep one row per path. The name walk can discover a file after the text walk has already shown it. */
export function mergeFolderSearchPage(place: FileManagerPlace, previous: SearchRows, page: Pick<SearchPage, "names" | "files">, needle: string): SearchRows {
  const incomingNames = page.names ?? [];
  const incomingFiles = page.files ?? [];
  if (!incomingNames.length && !incomingFiles.length) return previous;
  const names = new Map<string, FileManagerSearchResult>();
  const texts = new Map<string, FileManagerSearchResult>();
  for (const row of previous.names) names.set(row.path, row);
  for (const row of previous.texts) texts.set(row.path, row);
  const mac = isMacOS();
  for (const entry of incomingNames) {
    if (names.has(entry.path)) continue;
    texts.delete(entry.path);
    names.set(entry.path, resultFor(place, entry, { kind: "name" }, mac));
  }
  for (const match of incomingFiles) {
    if (names.has(match.path) || texts.has(match.path)) continue;
    const entry: TreeEntry = {
      name: match.path.slice(match.path.lastIndexOf("/") + 1),
      path: match.path,
      kind: "file",
      ...(match.sizeBytes !== undefined ? { sizeBytes: match.sizeBytes } : {}),
      ...(match.updatedAt ? { updatedAt: match.updatedAt } : {}),
    };
    texts.set(match.path, resultFor(place, entry, { kind: "content", ...snippet(match.preview, needle) }, mac));
  }
  if (names.size === previous.names.length && texts.size === previous.texts.length) return previous;
  return { names: [...names.values()], texts: [...texts.values()] };
}

export interface FileManagerSearchState {
  results: FileManagerSearchResult[];
  status: "idle" | "searching" | "done";
  /** Set when the search stopped short of its end: Keep Searching goes on from there. */
  paused: SearchPause | null;
  /** Something could not be searched: unreadable, or changed while being read. */
  incomplete: boolean;
  /** Stops a running search where it is; the results so far stay. */
  stop: () => void;
  /** Goes on from where the search stopped; only while `paused`. */
  continueSearch: () => void;
  /**
   * The index's ranked hits for the query. They belong to the query, not to a
   * page: asked for once with each Connected Folder's first page, kept while
   * later pages arrive, after Stop, and through Keep Searching, and cleared
   * when the query or the folders searched change.
   */
  best: BestMatches | null;
}

/**
 * Search names and contents, as the design does: in the folder shown, or in
 * every Connected Folder. The host supplies both kinds of match through the
 * same search the CLI uses, a bounded page at a time, and the window asks
 * each Connected Folder for its next page itself until every search reaches
 * its end, so it finds everything, unless the person presses Stop or a run
 * gathers `searchResultsPerRun` results (file-manager-search-progress.ts).
 */
export function useFileManagerSearch(input: {
  indexEnabled?: boolean;
  query: string;
  scope: FileManagerSearchScope;
  here: { connectedFolder: ConnectedFolderSummary; path: string } | null;
  connectedFolders: readonly ConnectedFolderSummary[];
  enabled: boolean;
  /** The browser preview's sample trees and file text, searched in place of the host. */
  fixture?: { trees: Record<string, TreeEntry[]>; fileContents: Record<string, Record<string, string>>; recall?: { rankedFor: (id: string, needle: string) => RecallResult } } | null;
}): FileManagerSearchState {
  const { query, scope, here, connectedFolders, enabled, fixture, indexEnabled = true } = input;
  const idle: Omit<FileManagerSearchState, "stop" | "continueSearch" | "best"> = { results: [], status: "idle", paused: null, incomplete: false };
  const [state, setState] = useState(idle);
  const needle = query.trim();
  const targets = scope === "here" && here ? [here] : connectedFolders.map((connectedFolder) => ({ connectedFolder, path: "" }));
  const targetKey = targets.map((target) => `${target.connectedFolder.id}\0${target.path}`).join("|");
  const searchKey = `${needle}\0${targetKey}\0${indexEnabled}`;
  const keyRef = useRef(searchKey);
  keyRef.current = searchKey;
  /** Each Connected Folder's results and next page; null before the first pages arrive. */
  const pagesRef = useRef<ConnectedFolderSearchPages[] | null>(null);
  const controllerRef = useRef<AbortController | null>(null);
  /** The first page waits for typing to pause; Stop in that moment cancels it. */
  const startTimerRef = useRef<number | null>(null);
  const fixtureRef = useRef(fixture);
  fixtureRef.current = fixture;
  const [best, setBest] = useState<BestMatches | null>(null);
  /** The query's ranked follow-ups; apart from the page runs, so Keep Searching never cancels them, and Stop does. */
  const rankedControllerRef = useRef<AbortController | null>(null);
  // This window's chain of searches: its new query stops only its own older ranked work on the host.
  const searchSession = useRef(`w${Math.random().toString(36).slice(2, 12)}`).current;

  /**
   * Best Matches from the first pages: the folders that answered now, and,
   * for each whose ranked half missed the deadline, one `rankedOnly` request
   * (asked again while the host still says pending, a few times at most).
   */
  /**
   * The query's ranked halves: those answered, and those still owed (a
   * `rankedOnly` follow-up on its way, or one Stop cancelled, which Keep
   * Searching asks for again).
   */
  const rankedRef = useRef<{ key: string; answered: Array<{ connectedFolderId: string; ranked: RecallResult }>; owed: Map<string, string> } | null>(null);

  const showBest = useCallback((key: string, pending: boolean) => {
    const ranked = rankedRef.current;
    if (keyRef.current !== key || ranked?.key !== key) return;
    const { answered } = ranked;
    setBest(answered.length || pending ? {
      // Strong before weak, then by score, which means the same in every folder (hit-order.ts).
      matches: orderRecallHits(answered.flatMap(({ connectedFolderId, ranked: result }) => result.hits.map((hit) => ({ connectedFolderId, hit, score: hit.score, strength: hit.strength, reasons: hit.reasons }))), bestMatchLimit)
        .map(({ connectedFolderId, hit }) => ({ connectedFolderId, hit })),
      coverages: answered.map(({ ranked: result }) => result.coverage),
      pending,
    } : null);
  }, []);

  /** Asks for each owed ranked half alone (asked again while the host still says pending, a few times at most). */
  const followRanked = useCallback((key: string) => {
    const ranked = rankedRef.current;
    if (!ranked || ranked.key !== key) return;
    rankedControllerRef.current?.abort();
    const controller = new AbortController();
    rankedControllerRef.current = controller;
    showBest(key, ranked.owed.size > 0);
    const follow = async (url: string, tries: number): Promise<RecallResult | null> => {
      const answer = await api<{ ranked?: RecallResult; rankedPending?: boolean }>(url, { signal: controller.signal });
      // Ranked by words only because ranking by meaning was not ready in time
      // (the search model still starting): keep "Ranking…" and ask again a
      // moment later, a few times at most; a new query or Stop ends it.
      if (answer.ranked?.coverage.lexicalOnlyReason === "embedder-not-ready" && tries > 1 && !controller.signal.aborted) {
        await new Promise<void>((resolve) => {
          // Each wait removes its own abort listener when it ends, so retries do not pile them up.
          const stop = () => { window.clearTimeout(timer); resolve(); };
          const timer = window.setTimeout(() => { controller.signal.removeEventListener("abort", stop); resolve(); }, notReadyRetryMs);
          controller.signal.addEventListener("abort", stop, { once: true });
        });
        if (controller.signal.aborted) return null;
        return follow(url, tries - 1);
      }
      if (answer.ranked) return answer.ranked;
      return answer.rankedPending && tries > 1 && !controller.signal.aborted ? follow(url, tries - 1) : null;
    };
    for (const [connectedFolderId, url] of ranked.owed) {
      void follow(url, 4).then(
        (result) => { if (result) ranked.answered.push({ connectedFolderId, ranked: result }); },
        () => undefined,
      ).finally(() => {
        // Stopped: it stays owed, for Keep Searching.
        if (controller.signal.aborted) return;
        ranked.owed.delete(connectedFolderId);
        showBest(key, ranked.owed.size > 0);
      });
    }
  }, [showBest]);

  /** Best Matches from the first pages: the folders that answered now, and a follow-up for each whose ranked half missed the deadline. */
  const showRanked = useCallback((key: string, firstPages: ReadonlyArray<{ connectedFolderId: string; url: string | null; page: SearchPage | null }>) => {
    rankedRef.current = {
      key,
      answered: firstPages.flatMap(({ connectedFolderId, page }) => page?.ranked ? [{ connectedFolderId, ranked: page.ranked }] : []),
      owed: new Map(firstPages.flatMap(({ connectedFolderId, url, page }) => page?.rankedPending && url ? [[connectedFolderId, `${url}&rankedOnly=1`] as const] : [])),
    };
    followRanked(key);
  }, [followRanked]);

  /** Asks every Connected Folder whose search has more for its next page, round after round, until all end, the person stops, or a run's worth is gathered. */
  const run = useCallback(async (key: string, start: ConnectedFolderSearchPages[]) => {
    controllerRef.current?.abort();
    const controller = new AbortController();
    controllerRef.current = controller;
    const count = (pages: readonly ConnectedFolderSearchPages[]) => pages.reduce((sum, item) => sum + item.names.length + item.texts.length, 0);
    const until = (pagesRef.current ? count(pagesRef.current) : 0) + searchResultsPerRun;
    let pages = pagesRef.current ?? start;
    let first = pagesRef.current === null;
    setState((current) => ({ ...current, status: "searching", paused: null }));
    for (;;) {
      const asked = pages;
      // The ranked half rides on each Connected Folder's first page only: never a cursor page or Keep Searching.
      const rankedRound = first && indexEnabled;
      const firstPages: Array<{ connectedFolderId: string; url: string | null; page: SearchPage | null }> = [];
      pages = await Promise.all(asked.map(async (item) => {
        if (!first && item.cursor === null) return item;
        const sample = fixtureRef.current;
        if (sample) {
          if (rankedRound && sample.recall) firstPages.push({ connectedFolderId: item.connectedFolderId, url: null, page: { names: [], files: [], ranked: sample.recall.rankedFor(item.connectedFolderId, needle) } });
          return mergeConnectedFolderSearchPage(item, searchFixture(sample, item.connectedFolderId, item.path, needle), needle);
        }
        const params = new URLSearchParams({ q: needle, scope: "files" });
        if (item.path) params.set("path", item.path);
        if (item.cursor) params.set("cursor", item.cursor);
        else if (rankedRound) {
          // The ranked part also covers Chats at a folder's top (Chats are not under a path, so inside a subfolder it asks for files alone).
          for (const [name, value] of Object.entries({ ranked: "1", rankedScope: item.path ? "files" : "all", rankedLimit: String(bestMatchLimit), searchSession })) params.set(name, value);
        }
        const url = `/api/connected-folders/${encodeURIComponent(item.connectedFolderId)}/search?${params}`;
        const page = await api<SearchPage>(url, { signal: controller.signal }).catch(() => null);
        if (rankedRound && !item.cursor) firstPages.push({ connectedFolderId: item.connectedFolderId, url, page });
        return mergeConnectedFolderSearchPage(item, page, needle);
      }));
      if (controller.signal.aborted || keyRef.current !== key) return;
      if (rankedRound) showRanked(key, firstPages);
      first = false;
      pagesRef.current = pages;
      const more = pages.some((item) => item.cursor !== null);
      const limited = more && count(pages) >= until;
      // Every name match first, then every text match, as the design lists them.
      const changed = pages.some((page, i) => page.names !== asked[i]!.names || page.texts !== asked[i]!.texts);
      const results = changed ? [...pages.flatMap(item => item.names), ...pages.flatMap(item => item.texts)] : null;
      const incomplete = pages.some(item => item.incomplete);
      setState(current => ({
        results: results ?? current.results,
        status: more && !limited ? "searching" : "done",
        paused: limited ? "limit" : null,
        incomplete,
      }));
      if (!more || limited) return;
    }
  }, [needle, indexEnabled]);

  useEffect(() => {
    controllerRef.current?.abort();
    // Best Matches belong to the query: a new query or new folders clear them and stop their follow-ups.
    rankedControllerRef.current?.abort();
    rankedRef.current = null;
    setBest(null);
    pagesRef.current = null;
    if (!enabled || !needle) { setState(idle); return; }
    // A new search shows only its own results: a Stop before its first page must not leave another query's behind.
    setState({ ...idle, status: "searching" });
    const key = searchKey;
    const start = targets.map(({ connectedFolder, path }) => ({ connectedFolderId: connectedFolder.id, path, names: [], texts: [], cursor: null, incomplete: false }));
    const timer = startTimerRef.current = window.setTimeout(() => void run(key, start), debounceMs);
    return () => { window.clearTimeout(timer); controllerRef.current?.abort(); rankedControllerRef.current?.abort(); };
  }, [enabled, searchKey]); // eslint-disable-line react-hooks/exhaustive-deps

  const stop = useCallback(() => {
    if (startTimerRef.current !== null) window.clearTimeout(startTimerRef.current);
    startTimerRef.current = null;
    controllerRef.current?.abort();
    // Stop also stops a ranked follow-up still on its way; the Best Matches already shown stay.
    rankedControllerRef.current?.abort();
    setBest((current) => current?.pending ? (current.matches.length || current.coverages.length ? { ...current, pending: false } : null) : current);
    setState((current) => current.status === "searching" ? { ...current, status: "done", paused: "stopped" } : current);
  }, []);

  const continueSearch = useCallback(() => {
    if (!enabled) return;
    const pages = pagesRef.current;
    if (pages && !pages.some((item) => item.cursor !== null)) return;
    const start = targets.map(({ connectedFolder, path }) => ({ connectedFolderId: connectedFolder.id, path, names: [], texts: [], cursor: null, incomplete: false }));
    // Ranked halves Stop cancelled are asked for again, alone; the pages go on from where they stopped.
    if (rankedRef.current?.key === keyRef.current && rankedRef.current.owed.size) followRanked(keyRef.current);
    void run(keyRef.current, start);
  }, [enabled, run, followRanked, targetKey]); // eslint-disable-line react-hooks/exhaustive-deps

  return { ...state, best, stop, continueSearch };
}

function resultFor(place: FileManagerPlace, entry: TreeEntry, match: FileManagerSearchResult["match"], mac: boolean): FileManagerSearchResult {
  const connected = place.kind === "connected-folder";
  const packageName = entry.link ? entry.link.targetPath.slice(entry.link.targetPath.lastIndexOf("/") + 1) : entry.name;
  const asPackage = entry.package || (mac && entry.kind === "folder" && isMacPackageName(packageName));
  return {
    key: `${connected ? place.id : placeKey(place)}\0${entry.path}`,
    connectedFolderId: connected ? place.id : "",
    ...(!connected ? { place } : {}),
    path: entry.path,
    name: entry.name,
    kind: entry.kind,
    ...(typeof entry.sizeBytes === "number" ? { sizeBytes: entry.sizeBytes } : {}),
    ...(entry.updatedAt ? { updatedAt: entry.updatedAt } : {}),
    ...(entry.link ? { link: entry.link } : {}),
    ...(asPackage ? { package: true } : {}),
    match,
  };
}

function searchFixture(fixture: { trees: Record<string, TreeEntry[]>; fileContents: Record<string, Record<string, string>> }, id: string, path: string, needle: string): SearchPage {
  const lower = needle.toLocaleLowerCase();
  const entries = flattenTree(fixture.trees[id] ?? []).filter((entry) =>
    !entry.nestedFolder && (!path || entry.path.startsWith(`${path}/`)));
  const names = entries.filter((entry) => entry.name.toLocaleLowerCase().includes(lower));
  const files = entries.flatMap((entry) => {
    const lines = fixture.fileContents[id]?.[entry.path]?.split("\n") ?? [];
    const index = lines.findIndex((line) => line.toLocaleLowerCase().includes(lower));
    return index < 0 ? [] : [{ path: entry.path, line: index + 1, preview: lines[index]! }];
  });
  return { names, files };
}

function flattenTree(entries: readonly TreeEntry[]): TreeEntry[] {
  const out: TreeEntry[] = [];
  const walk = (items: readonly TreeEntry[]) => {
    for (const item of items) {
      out.push(item);
      if (item.children && !item.nestedFolder) walk(item.children);
    }
  };
  walk(entries);
  return out;
}

/**
 * A matched line as a person reads it: Markdown's list marks, heading marks,
 * emphasis, code ticks, and link targets left out ("- **Fixed-price quote:**"
 * reads "Fixed-price quote:").
 */
export function readableLine(text: string): string {
  return text
    .replace(/^\s*(?:[-*+]\s+\[[ xX]\]\s+|[-*+>]\s+|\d+[.)]\s+|#{1,6}\s+)/, "")
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/(\*\*|__|`)/g, "")
    .replace(/(^|[\s(])[*_]([^*_\s][^*_]*?)[*_](?=[\s).,;:!?]|$)/g, "$1$2")
    .replace(/\s+/g, " ")
    .trim();
}

/** The words around a match, trimmed to whole words, as the design shows them. */
export function snippet(text: string, needle: string): { pre: string; hit: string; post: string } {
  const line = readableLine(text);
  const index = line.toLocaleLowerCase().indexOf(needle.toLocaleLowerCase());
  if (index < 0) return { pre: line.slice(0, 80), hit: "", post: line.length > 80 ? "…" : "" };
  let start = Math.max(0, index - 34);
  if (start > 0) {
    const space = line.indexOf(" ", start);
    if (space > 0 && space < index) start = space + 1;
  }
  const end = Math.min(line.length, index + needle.length + 46);
  return {
    pre: `${start > 0 ? "…" : ""}${line.slice(start, index)}`,
    hit: line.slice(index, index + needle.length),
    post: `${line.slice(index + needle.length, end)}${end < line.length ? "…" : ""}`,
  };
}
