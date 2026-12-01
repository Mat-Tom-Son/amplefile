/**
 * Ranked search across several Connected Folders' indexes
 * (docs/index-and-recall.md): a Worker's `recall` with `scope: "tree"` and
 * `amplefile search --everywhere --ranked`.
 *
 * Each folder's own index answers for that folder alone; hit scores are
 * rank-based, so the hits of every folder are merged by score, the best
 * `limit` kept, and then grouped by the folder that owns them, best group
 * first. A folder whose index was never built is asked for a sync and
 * reported as not indexed yet, never as a folder with nothing in it. Managed
 * Git working copies are left out: each is another revision of its source's
 * files, so its hits would only repeat the source's.
 */

import { indexDisabledReason } from "./embedder-words.js";
import type { ConnectedFolderIndexService } from "./indexer.js";
import { orderRecallHits } from "./hit-order.js";
import { pdfNotReadReasons, type PdfNotReadReason } from "./reader-contract.js";
import type { RecallCoverage, RecallHit, RecallKind } from "./recall.js";
import { isManagedWorkingCopyRoot } from "../managed-worktrees.js";

export interface RecallAcrossFolder {
  id: string;
  name: string;
  connectedFolderRoot: string;
  /**
   * The folder's `/`-separated path relative to the caller's own Connected
   * Folder: "" for the caller's own, absent when there is no caller folder
   * (the AmpleFile Agent and the CLI's everywhere search).
   */
  path?: string;
  /** The folder's Role purpose, when it has one. */
  rolePurpose?: string;
}

export interface RecallAcrossFolderRef {
  id: string;
  name: string;
  connectedFolderRoot: string;
  path?: string;
  rolePurpose?: string;
}

export interface RecallAcrossGroup {
  connectedFolder: RecallAcrossFolderRef;
  /** This folder's hits among the merged best; paths are relative to this folder. */
  hits: RecallHit[];
  coverage: RecallCoverage;
}

export interface RecallAcrossResult {
  query: string;
  /** Folders holding at least one of the merged best hits, best first. */
  groups: RecallAcrossGroup[];
  /** Folders whose index has never been built. A sync was asked for; they are not empty. */
  notIndexed: RecallAcrossFolderRef[];
  /** Folders where the person turned Smart Search off. No sync is queued. */
  disabledFolders?: RecallAcrossFolderRef[];
  /** Folders asked: those with hits, those without, and those not indexed yet. */
  searched: number;
  /** Folders that answered with zero hits before merging the results. */
  withoutHits: number;
  /** Folders whose index could not be read this time. */
  failed: RecallAcrossFolderRef[];
  leftOut: {
    /** Managed Git working copies, never searched across folders. */
    workingCopies: number;
    /** Folders past the bound on how many one search asks. */
    beyondLimit: number;
  };
  /** What the indexes asked cover together; unknown is never counted as zero. */
  coverage: RecallAcrossCoverage;
}

export interface RecallAcrossCoverage {
  disabledReason?: string;
  /** True only when every folder asked answered with a complete index and nothing was left out by a bound. */
  complete: boolean;
  /** `wordsOnly`: in the index for words, with no embedder to rank by meaning (see `RecallCoverage.state`). */
  folders: { complete: number; wordsOnly: number; partial: number; notIndexed: number; disabled?: number; failed: number };
  /** Files by status, summed over the folders that answered. */
  files: Record<string, number>;
  /** Indexed files read only in part (cut at a per-file bound), summed over the folders that answered. */
  partlyIndexed?: number;
  chatsComplete?: boolean;
  /** Prose files ranked by meaning only in their first part, summed. */
  partlyEmbedded?: number;
  /** Files that were being read when AmpleFile stopped twice, summed. */
  stoppedTheApp?: number;
  /** PDFs the reader did not read, by reason, summed. */
  pdfsNotRead?: Partial<Record<PdfNotReadReason, number>>;
  /** Set when the PDF reader would not start. */
  pdfReader?: "unavailable";
  /** `hybrid` when every answering folder ranked by meaning too, `lexical` when none did, `mixed` otherwise. */
  ranking: "hybrid" | "lexical" | "mixed";
  lexicalOnlyReason?: RecallCoverage["lexicalOnlyReason"];
  /** The embedder whose vectors ranked, when any folder ranked by meaning. */
  embedder?: string;
  /** Prose chunks the embedder saw but gave no vector, summed: found by words only. */
  withoutVector?: number;
  /** With `lexicalOnlyReason: "embedder-unavailable"`: why. */
  embedderUnavailableReason?: RecallCoverage["embedderUnavailableReason"];
  /** With `embedderUnavailableReason: "system-too-old"`: what ranking by meaning needs. */
  embedderRequirement?: string;
  /** Hits that no longer match the disk; they were queued for indexing again. */
  staleHits: number;
  /** True while a sync of any folder asked is running or queued. */
  running: boolean;
}

export interface RecallAcrossOptions {
  exact?: boolean;
  /** Merged hits to keep; default 10, at most 50. */
  limit?: number;
  /** Which sources to search; default both. */
  kinds?: readonly RecallKind[];
  /** A path relative to the caller's own folder; only folders at or under it, or holding it, are asked. */
  path?: string;
  /**
   * Which folders' Chats are searched. `all` (the default) searches each
   * folder's Chats when the kinds ask for them; `own` only the caller's own
   * (path ""), so a parent's recall never reads its nested Workers' Chats.
   */
  chats?: "all" | "own";
  /** The caller's own folder (path "") syncs first, as a one-folder ranked search does. */
  waitMs?: number;
  /** At most this many folders are asked; default 200. */
  maxFolders?: number;
  /** Folders never searched across folders; default: managed Git working copies. */
  leaveOut?: (folder: RecallAcrossFolder) => boolean;
  signal?: AbortSignal;
}

export type RecallAcrossIndex = Pick<ConnectedFolderIndexService, "recall" | "status" | "schedule"> & { readonly enabled?: boolean };

const defaultMaxFolders = 200;
const concurrency = 4;

export async function recallAcrossConnectedFolders(
  index: RecallAcrossIndex,
  folders: readonly RecallAcrossFolder[],
  rawQuery: string,
  options: RecallAcrossOptions = {},
): Promise<RecallAcrossResult> {
  const query = rawQuery.trim();
  if (!query) throw Object.assign(new Error("Enter something to search for."), { statusCode: 400 });
  const off = (): RecallAcrossResult => ({
    query, groups: [], notIndexed: [], searched: 0, withoutHits: 0, failed: [], leftOut: { workingCopies: 0, beyondLimit: 0 },
    coverage: { disabledReason: indexDisabledReason, complete: false, files: {}, folders: { complete: 0, wordsOnly: 0, partial: 0, notIndexed: 0, failed: 0 }, ranking: "lexical", staleHits: 0, running: false },
  });
  const disabled = () => index.enabled === false;
  if (disabled()) return off();
  const limit = Math.max(1, Math.min(50, Math.trunc(options.limit ?? 10)));
  const kinds: RecallKind[] = options.kinds?.length ? [...new Set(options.kinds)] : ["files", "chats"];
  const leaveOut = options.leaveOut ?? ((folder: RecallAcrossFolder) => isManagedWorkingCopyRoot(folder.connectedFolderRoot));
  const maxFolders = Math.max(1, options.maxFolders ?? defaultMaxFolders);
  if (options.path !== undefined && options.path.replace(/\\/g, "/").split("/").includes("..")) {
    throw Object.assign(new Error("A search path must stay inside the Connected Folder."), { statusCode: 400 });
  }
  const callerPath = options.path === undefined ? undefined : slashPath(options.path);

  let workingCopies = 0;
  const asked: Array<{ folder: RecallAcrossFolder; prefix: string }> = [];
  for (const folder of folders) {
    // The caller's own folder is always asked, even when it is a working copy itself.
    if (folder.path !== "" && leaveOut(folder)) { workingCopies++; continue; }
    const prefix = callerPath === undefined ? "" : folderPrefix(folder.path ?? "", callerPath);
    if (prefix === null) continue;
    asked.push({ folder, prefix });
  }
  // The caller's own folder first, then nearer folders before deeper ones.
  asked.sort((left, right) => depth(left.folder.path) - depth(right.folder.path));
  const beyondLimit = Math.max(0, asked.length - maxFolders);
  const queued = asked.slice(0, maxFolders);

  const answers: Array<{ ref: RecallAcrossFolderRef; hits: RecallHit[]; coverage: RecallCoverage } | { ref: RecallAcrossFolderRef; state: "not-indexed" | "disabled" | "failed"; running?: boolean }> = [];
  let next = 0;
  const worker = async () => {
    while (next < queued.length) {
      const { folder, prefix } = queued[next++]!;
      throwIfAborted(options.signal);
      const ref = folderRef(folder);
      const target = { id: folder.id, connectedFolderRoot: folder.connectedFolderRoot };
      const own = folder.path === "";
      try {
        const folderKinds = kinds.filter((kind) => kind !== "chats" || options.chats !== "own" || own);
        if (!folderKinds.length) continue;
        const status = !own && index.status(target);
        if (status && status.mode === "off") { answers.push({ ref, state: "disabled" }); continue; }
        if (status && status.state === "not-indexed") {
          // Either way the writer is asked for a pass: it migrates or rebuilds an index this read could not use.
          index.schedule(target, "query");
          if (status.indexUnreadable) { answers.push({ ref, state: "failed" }); continue; }
          answers.push({ ref, state: "not-indexed", running: index.status(target).running });
          continue;
        }
        const result = await index.recall(target, query, {
          limit,
          kinds: folderKinds,
          ...(options.exact && { exact: true }),
          ...(prefix ? { path: prefix } : {}),
          ...(own ? { waitMs: options.waitMs ?? 1_500 } : { refresh: "background" as const }),
          ...(options.signal ? { signal: options.signal } : {}),
        });
        if (result.coverage.disabledReason) { answers.push({ ref, state: "disabled" }); continue; }
        if (result.coverage.state === "not-indexed") {
          answers.push({ ref, state: result.coverage.indexUnreadable ? "failed" : "not-indexed", running: result.coverage.running });
          continue;
        }
        answers.push({ ref, hits: result.hits, coverage: result.coverage });
      } catch (error) {
        if ((error as Error).name === "AbortError") throw error;
        answers.push({ ref, state: "failed" });
      }
    }
  };
  await Promise.all(Array.from({ length: Math.min(concurrency, queued.length) }, worker));

  if (disabled()) return off();

  // Merge, keep the best `limit`, then group by owning folder.
  const merged: Array<{ hit: RecallHit; folderId: string }> = [];
  for (const answer of answers) if ("hits" in answer) for (const hit of answer.hits) merged.push({ hit, folderId: answer.ref.id });
  // Strong before weak, then by score; few weak hits found by meaning alone (hit-order.ts).
  const kept = orderRecallHits(merged.map((item) => ({ ...item, score: item.hit.score, strength: item.hit.strength, reasons: item.hit.reasons })), limit);
  const groups: RecallAcrossGroup[] = [];
  for (const { hit, folderId } of kept) {
    let group = groups.find((item) => item.connectedFolder.id === folderId);
    if (!group) {
      const answer = answers.find((item) => item.ref.id === folderId && "hits" in item) as { ref: RecallAcrossFolderRef; coverage: RecallCoverage };
      group = { connectedFolder: answer.ref, hits: [], coverage: answer.coverage };
      groups.push(group);
    }
    group.hits.push(hit);
  }
  const answered = answers.filter((answer): answer is { ref: RecallAcrossFolderRef; hits: RecallHit[]; coverage: RecallCoverage } => "hits" in answer);
  const notIndexed = answers.filter((answer) => "state" in answer && answer.state === "not-indexed").map((answer) => answer.ref);
  const disabledFolders = answers.filter((answer) => "state" in answer && answer.state === "disabled").map((answer) => answer.ref);
  const failed = answers.filter((answer) => "state" in answer && answer.state === "failed").map((answer) => answer.ref);
  const files: Record<string, number> = {};
  let hybrid = 0;
  let partlyIndexed = 0;
  let partlyEmbedded = 0;
  let stoppedTheApp = 0;
  const pdfsNotRead: Partial<Record<PdfNotReadReason, number>> = {};
  let lexicalOnlyReason: RecallCoverage["lexicalOnlyReason"];
  let embedderUnavailable: RecallCoverage["embedderUnavailableReason"];
  let requirement: string | undefined;
  let rankedBy: string | undefined;
  let withoutVector = 0;
  for (const { coverage } of answered) {
    for (const [status, count] of Object.entries(coverage.files ?? {})) files[status] = (files[status] ?? 0) + count;
    partlyIndexed += coverage.partlyIndexed ?? 0;
    partlyEmbedded += coverage.partlyEmbedded ?? 0;
    stoppedTheApp += coverage.stoppedTheApp ?? 0;
    for (const reason of pdfNotReadReasons) if (coverage.pdfsNotRead?.[reason]) pdfsNotRead[reason] = (pdfsNotRead[reason] ?? 0) + coverage.pdfsNotRead[reason];
    withoutVector += coverage.chunks?.withoutVector ?? 0;
    if (coverage.ranking === "hybrid") { hybrid++; rankedBy ??= coverage.embedder; }
    else {
      lexicalOnlyReason ??= coverage.lexicalOnlyReason;
      embedderUnavailable ??= coverage.embedderUnavailableReason;
      requirement ??= coverage.embedderRequirement;
    }
  }
  const completeFolders = answered.filter(({ coverage }) => coverage.complete).length;
  const wordsOnlyFolders = answered.filter(({ coverage }) => coverage.state === "words-only").length;
  return {
    query,
    groups,
    notIndexed,
    ...(disabledFolders.length ? { disabledFolders } : {}),
    searched: answers.length,
    withoutHits: answered.filter(answer => answer.hits.length === 0).length,
    failed,
    leftOut: { workingCopies, beyondLimit },
    coverage: {
      complete: completeFolders === answers.length && beyondLimit === 0,
      folders: { complete: completeFolders, wordsOnly: wordsOnlyFolders, partial: answered.length - completeFolders - wordsOnlyFolders, notIndexed: notIndexed.length, ...(disabledFolders.length ? { disabled: disabledFolders.length } : {}), failed: failed.length },
      files,
      ...(answered.some(({ coverage }) => coverage.chatsComplete === false) ? { chatsComplete: false } : {}),
      partlyIndexed,
      partlyEmbedded,
      stoppedTheApp,
      ...(Object.keys(pdfsNotRead).length ? { pdfsNotRead } : {}),
      ...(answered.some(({ coverage }) => coverage.pdfReader === "unavailable") ? { pdfReader: "unavailable" as const } : {}),
      ranking: !answered.length || hybrid === 0 ? "lexical" : hybrid === answered.length ? "hybrid" : "mixed",
      ...(rankedBy ? { embedder: rankedBy } : {}),
      ...(withoutVector ? { withoutVector } : {}),
      ...(lexicalOnlyReason && hybrid < answered.length ? { lexicalOnlyReason } : {}),
      ...(lexicalOnlyReason === "embedder-unavailable" && embedderUnavailable && hybrid < answered.length ? { embedderUnavailableReason: embedderUnavailable, ...(requirement ? { embedderRequirement: requirement } : {}) } : {}),
      staleHits: answered.reduce((sum, { coverage }) => sum + coverage.staleHits, 0),
      running: answers.some((answer) => "coverage" in answer ? answer.coverage.running : answer.running),
    },
  };
}

/**
 * The path prefix to ask a folder for, given a caller-relative `path`: the
 * part of `path` inside that folder, "" for the whole folder, or null when
 * the folder neither holds `path` nor sits under it.
 */
export function folderPrefix(folderPath: string, callerPath: string): string | null {
  const folder = slashPath(folderPath);
  const wanted = slashPath(callerPath);
  if (!wanted) return "";
  if (!folder) return wanted;
  if (wanted === folder) return "";
  if (wanted.startsWith(`${folder}/`)) return wanted.slice(folder.length + 1);
  if (folder.startsWith(`${wanted}/`)) return "";
  return null;
}

function folderRef(folder: RecallAcrossFolder): RecallAcrossFolderRef {
  return {
    id: folder.id,
    name: folder.name,
    connectedFolderRoot: folder.connectedFolderRoot,
    ...(folder.path !== undefined ? { path: folder.path } : {}),
    ...(folder.rolePurpose ? { rolePurpose: folder.rolePurpose } : {}),
  };
}

function slashPath(value: string): string {
  return value.replace(/\\/g, "/").split("/").filter((segment) => segment && segment !== ".").join("/");
}

function depth(path: string | undefined): number {
  return path ? path.split("/").length : 0;
}

function throwIfAborted(signal?: AbortSignal): void {
  if (signal?.aborted) throw Object.assign(new Error("Search cancelled."), { name: "AbortError" });
}
