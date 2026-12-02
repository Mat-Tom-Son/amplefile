/**
 * `recall`: a Worker's ranked search over its Connected Folder's index
 * (docs/index-and-recall.md). Each hit gives the model a short excerpt,
 * a source location, match reasons, age and freshness. A coverage line
 * describes what the index could search.
 *
 * `scope: "tree"` also asks the indexes of the Connected Folders nested
 * inside this one, at any depth, and groups hits by the folder that owns
 * them with its id, name, path, and Role purpose. Nested Workers' Chats are
 * never searched; their files are, because they sit inside this folder.
 * Changing a nested folder's files still goes through a handoff.
 *
 * The result is bounded: at most 20 hits, each excerpt at most 240
 * characters, and at most 20 not-yet-indexed folders named.
 */
import type { ToolDefinition } from "@earendil-works/pi-coding-agent";

import { partialChatCoverageWords, lexicalOnlyWords } from "../index/embedder-words.js";
import { isWeakHit } from "../index/hit-order.js";
import type { RecallAcrossFolderRef, RecallAcrossResult } from "../index/recall-across.js";
import { pdfNotReadReasons, pdfNotReadText, pdfReaderUnavailableText } from "../index/reader-contract.js";
import type { RecallHit, RecallKind } from "../index/recall.js";
import type { ChunkLocation } from "../index/store.js";

export type RecallToolScope = "folder" | "tree";

export interface RecallToolInput {
  exact?: boolean;
  query: string;
  path?: string;
  kinds?: RecallKind[];
  limit: number;
  scope: RecallToolScope;
}

export interface RecallToolHost {
  /** Ranked search over this Connected Folder (and, for `tree`, its nested ones); the caller's own folder has path "". */
  recall(input: RecallToolInput, signal?: AbortSignal): Promise<RecallAcrossResult>;
}

export const recallToolName = "recall";
export const recallToolMaxLimit = 20;
export const recallToolDefaultLimit = 8;
export const maxQueryCharacters = 1_000;
const maxExcerptCharacters = 240;
export const maxNamedFolders = 20;

export const recallToolDescription = [
  "Use Smart Search to find words or ideas in this Connected Folder’s files, including pictures and scans, and its Chats.",
  "Indexing runs on this computer. Recall gives the calling model file paths or Chat references, short excerpts from the source text, and Role purposes when results are grouped by Connected Folder. Each hit gives its location, match reason, age and freshness.",
  "For “which of my files mention X?”, use query X, exact true and kinds [\"files\"]. Cite hits with a path and the requested words in their excerpt. A hit with a chat field is a conversation. Pictures and scanned pages can have readable text too.",
  "Read the original before relying on or quoting anything.",
  "A hit whose matched ends in \"possibly related\" is weak evidence. Hits come strongest first, but that is a ranking aid, not a verdict: an unmarked hit can still be unrelated, and a marked one can be the answer.",
  "A hit with fresh:false changed since it was indexed: read it again. A missing hit is not proof of absence: coverage says what is not indexed yet (waiting to be indexed, not downloaded, a kind the index does not read), so look again with grep or search when it matters.",
  "scope \"tree\" also searches the files of the Connected Folders nested inside this one, at any depth, and groups hits by the nested folder that owns them with its id, name, path and Role purpose: use it to find which nested Worker holds something. You may read a nested folder's file a hit names; changing it goes to that folder's Worker with chat_handoff. Nested Workers' Chats are never searched.",
].join(" ");

export const recallToolParameters = {
  type: "object",
  properties: {
    exact: { type: "boolean", description: "Find this literal word or phrase in the source text. Use for questions about files that mention particular words." },
    query: { type: "string", minLength: 1, maxLength: maxQueryCharacters, description: "What to look for, in words or as a description of the meaning." },
    path: { type: "string", description: "Only files at or under this path, relative to this Connected Folder." },
    kinds: { type: "array", items: { type: "string", enum: ["files", "chats"] }, uniqueItems: true, description: "Use [\"files\"] for questions about files. Include \"chats\" only when the person asks about conversations or both sources. The default includes both." },
    limit: { type: "integer", minimum: 1, maximum: recallToolMaxLimit, description: `How many hits; default ${recallToolDefaultLimit}, at most ${recallToolMaxLimit}.` },
    scope: { type: "string", enum: ["folder", "tree"], description: "folder (default): this Connected Folder. tree: also the Connected Folders nested inside it, grouped by owner." },
  },
  required: ["query"],
  additionalProperties: false,
} as const;

/** Validates the model's arguments into a bounded input; throws a plain message for the model to correct. */
export function parseRecallToolInput(params: unknown, allowed: readonly RecallToolScope[] = ["folder", "tree"]): RecallToolInput {
  const value = (params && typeof params === "object" ? params : {}) as Record<string, unknown>;
  const query = typeof value.query === "string" ? value.query.trim() : "";
  if (!query) throw new Error("recall needs a query.");
  if (query.length > maxQueryCharacters) throw new Error(`Keep the query under ${maxQueryCharacters} characters.`);
  const scope = value.scope === undefined || value.scope === null ? "folder" : value.scope;
  if (scope !== "folder" && scope !== "tree") throw new Error("scope must be folder or tree.");
  if (!allowed.includes(scope)) throw new Error(`scope ${scope} is not available here.`);
  let limit = recallToolDefaultLimit;
  if (value.limit !== undefined && value.limit !== null) {
    if (typeof value.limit !== "number" || !Number.isInteger(value.limit) || value.limit < 1) throw new Error(`limit must be a whole number from 1 to ${recallToolMaxLimit}.`);
    limit = Math.min(recallToolMaxLimit, value.limit);
  }
  let kinds: RecallKind[] | undefined;
  if (value.kinds !== undefined && value.kinds !== null) {
    if (!Array.isArray(value.kinds) || value.kinds.some((kind) => kind !== "files" && kind !== "chats")) throw new Error("kinds may hold files and chats.");
    kinds = [...new Set(value.kinds as RecallKind[])];
  }
  const path = typeof value.path === "string" && value.path.trim() ? value.path.trim() : undefined;
  if (value.exact !== undefined && typeof value.exact !== "boolean") throw new Error("exact must be true or false.");
  return { query, limit, scope, ...(value.exact === true && { exact: true }), ...(path ? { path } : {}), ...(kinds?.length ? { kinds } : {}) };
}

export function createRecallTool(host: RecallToolHost): ToolDefinition<any> {
  return {
    name: recallToolName,
    label: "Recall",
    description: recallToolDescription,
    promptSnippet: "Find where something is in this Connected Folder (and nested ones) by words and meaning",
    promptGuidelines: [
      'For questions about files that mention a word, call recall with exact: true and kinds: ["files"]. Answers about files cite hits that have a path.',
      "Use recall to find where to look before reading: it points at files and Chats, then read the original before relying on or quoting it. A stale hit means read it again; coverage says what the index has not read.",
      "Use recall with scope tree to find which nested Connected Folder's Worker holds something; hand changes to that Worker with chat_handoff.",
    ],
    parameters: recallToolParameters as any,
    executionMode: "parallel",
    async execute(_toolCallId: string, params: unknown, signal?: AbortSignal) {
      const input = parseRecallToolInput(params);
      const result = await host.recall(input, signal);
      const presented = presentRecallResult(input, result);
      return { content: [{ type: "text" as const, text: JSON.stringify(presented, null, 1) }], details: { scope: input.scope, hits: countHits(result), folders: result.searched } };
    },
  } as ToolDefinition<any>;
}

/** The pointer a model reads for one hit; paths are relative to the caller's own folder. */
export interface RecallPointer {
  path?: string;
  chat?: string;
  conversationId?: string;
  messageId?: string;
  role?: string;
  at?: string;
  matched: string;
  modified?: string;
  written?: string;
  fresh: boolean;
  excerpt: string;
  sameBytesAlsoAt?: string[];
}

export interface RecallPresentation {
  query: string;
  scope?: "tree";
  hits?: RecallPointer[];
  folders?: Array<{ connectedFolder: string; name: string; path: string; role?: string; hits: RecallPointer[] }>;
  notIndexed?: Array<ReturnType<typeof folderFields>>;
  disabledFolders?: Array<ReturnType<typeof folderFields>>;
  coverage: string;
}

/** The bounded, model-facing shape of a recall result. */
export function presentRecallResult(input: Pick<RecallToolInput, "scope">, result: RecallAcrossResult, now = Date.now()): RecallPresentation {
  if (input.scope === "folder") {
    const hits = result.groups.flatMap((group) => group.hits.map((hit) => pointer(hit, group.connectedFolder.path ?? "", now)));
    return { query: result.query, hits, coverage: coverageLine(input.scope, result) };
  }
  const named = result.notIndexed.slice(0, maxNamedFolders).map((folder) => ({ ...folderFields(folder) }));
  return {
    query: result.query,
    scope: "tree",
    folders: result.groups.map((group) => ({
      ...folderFields(group.connectedFolder),
      hits: group.hits.map((hit) => pointer(hit, group.connectedFolder.path ?? "", now)),
    })),
    ...(named.length ? { notIndexed: named } : {}),
    ...(result.disabledFolders?.length ? { disabledFolders: result.disabledFolders.slice(0, maxNamedFolders).map(folderFields) } : {}),
    coverage: coverageLine(input.scope, result),
  };
}

function folderFields(folder: RecallAcrossFolderRef): { connectedFolder: string; name: string; path: string; role?: string } {
  return { connectedFolder: folder.id, name: folder.name, path: folder.path ? folder.path : ".", ...(folder.rolePurpose ? { role: folder.rolePurpose } : {}) };
}

export function pointer(hit: RecallHit, folderPath: string, now: number): RecallPointer {
  const at = describeLocation(hit.location);
  // A weak hit, by words or meaning, is only possibly related (hit-order.ts).
  const how = hit.reasons.length === 2 ? "words and meaning" : hit.reasons[0] === "semantic" ? "meaning" : "words";
  const matched = isWeakHit(hit) ? `${how}, possibly related` : how;
  const excerpt = bounded(hit.excerpt, maxExcerptCharacters);
  if (hit.source === "chat") {
    return {
      chat: bounded(hit.title || "Untitled Chat", 120), conversationId: hit.conversationId, messageId: hit.messageId, role: hit.role,
      ...(at ? { at } : {}), matched, written: age(hit.createdAt, now), fresh: hit.fresh, excerpt,
    };
  }
  const join = (path: string) => (folderPath ? `${folderPath}/${path}` : path);
  return {
    path: join(hit.path),
    ...(at ? { at } : {}),
    matched,
    ...(hit.modifiedAt ? { modified: age(hit.modifiedAt, now) } : hit.indexedAt ? { modified: `indexed ${age(hit.indexedAt, now)}` } : {}),
    fresh: hit.fresh,
    excerpt,
    ...(hit.duplicates?.length ? { sameBytesAlsoAt: hit.duplicates.slice(0, 3).map(join) } : {}),
  };
}

export function describeLocation(location: ChunkLocation): string {
  const range = (name: string, value: { start: number; end: number }) => value.start === value.end ? `${name} ${value.start}` : `${name}s ${value.start}–${value.end}`;
  const parts: string[] = [];
  if (location.lines) parts.push(range("line", location.lines));
  if (location.paragraphs) parts.push(range("paragraph", location.paragraphs));
  if (location.page !== undefined) parts.push(`page ${location.page}`);
  if (location.slide !== undefined) parts.push(`slide ${location.slide}`);
  if (location.sheet !== undefined) parts.push(`sheet ${bounded(location.sheet, 60)}`);
  if (location.rows) parts.push(range("row", location.rows));
  if (location.part !== undefined) parts.push(`part ${location.part}`);
  if (location.headings?.length) parts.push(`under ${bounded(location.headings.join(" › "), 120)}`);
  return parts.join(", ");
}

/** "2026-11-20, 7 days ago". */
export function age(iso: string, now: number): string {
  const time = Date.parse(iso);
  if (!Number.isFinite(time)) return "unknown";
  const date = new Date(time).toISOString().slice(0, 10);
  const minutes = Math.max(0, Math.round((now - time) / 60_000));
  const plural = (count: number, unit: string) => `${count} ${unit}${count === 1 ? "" : "s"} ago`;
  const relative = minutes < 60 ? (minutes <= 1 ? "just now" : plural(minutes, "minute"))
    : minutes < 48 * 60 ? plural(Math.round(minutes / 60), "hour")
    : minutes < 60 * 24 * 60 ? plural(Math.round(minutes / (24 * 60)), "day")
    : minutes < 2 * 365 * 24 * 60 ? plural(Math.round(minutes / (30 * 24 * 60)), "month")
    : plural(Math.round(minutes / (365 * 24 * 60)), "year");
  return `${date}, ${relative}`;
}

/** One line on what the hits can and cannot be trusted to cover. */
export function coverageLine(scope: RecallToolScope, result: RecallAcrossResult): string {
  const sentences: string[] = [];
  const count = (value: number, noun: string) => `${value} ${noun}${value === 1 ? "" : "s"}`;
  if (scope === "tree") {
    const nested = Math.max(0, result.searched - 1);
    const action = result.disabledFolders?.length ? "Checked Smart Search for" : "Searched";
    sentences.push(`${action} this Connected Folder and ${count(nested, "nested Connected Folder")}; nested Workers' Chats are not searched.`);
    if (result.notIndexed.length) {
      const names = result.notIndexed.slice(0, 5).map((folder) => folder.name).join(", ");
      sentences.push(`${count(result.notIndexed.length, "folder")} not indexed yet (${names}${result.notIndexed.length > 5 ? ", …" : ""}): this is not the same as empty, so search again shortly or grep there.`);
    }
  } else if (result.notIndexed.length) {
    sentences.push("This Connected Folder has not been indexed yet; nothing here means unknown, not absent. Use grep or search now.");
  }
  return coverageTail(result, sentences, { workingCopies: true, noHits: "No hits: that does not prove it is not here. Try other words, a wider path, or grep." });
}

/**
 * The part of a coverage line every scope shares: indexes that failed, what
 * was left out, how much is indexed and how it was ranked, stale hits, and
 * what to do with no hits. The Worker's and the AmpleFile Agent's scopes add
 * their own opening sentences.
 */
export function coverageTail(result: RecallAcrossResult, sentences: string[], options: { workingCopies: boolean; noHits: string }): string {
  const { coverage } = result;
  if (coverage.disabledReason) return coverage.disabledReason;
  const count = (value: number, noun: string) => `${value} ${noun}${value === 1 ? "" : "s"}`;
  const disabled = result.disabledFolders ?? [];
  if (disabled.length) {
    const names = disabled.slice(0, 5).map(folder => folder.name).join(", ");
    sentences.push(`Smart Search is off for ${names}${disabled.length > 5 ? ` and ${disabled.length - 5} more` : ""}.`);
    if (disabled.length === result.searched && !result.leftOut.beyondLimit && !result.leftOut.workingCopies) return sentences.join(" ");
  }
  if (result.failed.length) sentences.push(`${count(result.failed.length, "index")} could not be read this time (${result.failed.slice(0, 5).map((folder) => folder.name).join(", ")}).`);
  if (options.workingCopies && result.leftOut.workingCopies) sentences.push(`${count(result.leftOut.workingCopies, "managed working copy")} left out.`);
  if (result.leftOut.beyondLimit) sentences.push(`${count(result.leftOut.beyondLimit, "folder")} left out by the bound on folders per search.`);
  const files = coverage.files;
  // A folder indexed for words with no embedder (words-only) has read everything it can.
  const answered = coverage.folders.complete + (coverage.folders.wordsOnly ?? 0) + coverage.folders.partial;
  if (answered) {
    const leftOut: string[] = [];
    if (files["not-downloaded"]) leftOut.push(`${files["not-downloaded"]} not downloaded from a sync service (never read)`);
    const unread = (files.unsupported ?? 0) + (files.binary ?? 0);
    if (unread) leftOut.push(`${unread} of a kind the index does not read`);
    if (files["too-large"]) leftOut.push(`${files["too-large"]} too large`);
    const stopped = coverage.stoppedTheApp ?? 0;
    const pdfs = pdfNotReadReasons.filter((reason) => coverage.pdfsNotRead?.[reason]);
    const otherUnreadable = (files.unreadable ?? 0) - stopped - pdfs.reduce((sum, reason) => sum + coverage.pdfsNotRead![reason]!, 0);
    if (otherUnreadable > 0) leftOut.push(`${otherUnreadable} unreadable`);
    if (stopped) leftOut.push(`${stopped} ${stopped === 1 ? "file was" : "files were"} being read when AmpleFile stopped`);
    for (const reason of pdfs) leftOut.push(pdfNotReadText(reason, coverage.pdfsNotRead![reason]!));
    if (coverage.pdfReader === "unavailable") leftOut.push(pdfReaderUnavailableText);
    // A file cut at a bound is indexed only in part: hits past the cut cannot be found here.
    const partlyParts = [
      ...(coverage.partlyIndexed ? [`${coverage.partlyIndexed} of them only in part: too long, or with pages that could not be read, so grep them for what is missing`] : []),
      ...(coverage.partlyEmbedded && coverage.ranking !== "lexical" ? [`${coverage.partlyEmbedded} ranked by meaning only in their first part`] : []),
    ];
    const partly = partlyParts.length ? ` (${partlyParts.join("; ")})` : "";
    if (coverage.folders.partial === 0 && !files.pending) {
      sentences.push(`Index up to date: ${count(files.indexed ?? 0, "file")} indexed${partly}${leftOut.length ? `; left out: ${leftOut.join(", ")}` : ""}.`);
    } else {
      // Being read only while a sync runs; otherwise they wait for the folder's next pass (or, for PDFs, a reader that starts).
      const gaps = [...(files.pending ? [`${files.pending} ${coverage.running ? "still being read" : "waiting to be indexed"}`] : []), ...leftOut];
      sentences.push(`Index partial: ${count(files.indexed ?? 0, "file")} indexed${partly}${gaps.length ? `; ${gaps.join(", ")}` : ""}${coverage.running ? "; catching up now" : ""}.`);
    }
    if (coverage.chatsComplete === false) sentences.push(partialChatCoverageWords);
    sentences.push(rankingSentence(coverage));
  }
  if (coverage.staleHits) sentences.push(`${count(coverage.staleHits, "hit")} changed since indexed (fresh:false): read ${coverage.staleHits === 1 ? "it" : "them"} again.`);
  const weak = weakHitsSentence(result.groups.flatMap((group) => group.hits));
  if (weak) sentences.push(weak);
  if (!countHits(result)) sentences.push(options.noHits);
  return sentences.join(" ");
}

/**
 * How the hits were ranked, in one sentence: which model ranked by meaning
 * and how many passages it could not rank, or why ranking was by words only.
 * The Worker's and the AmpleFile Agent's tools say it the same way.
 */
export function rankingSentence(coverage: { ranking?: unknown; embedder?: unknown; withoutVector?: unknown; chunks?: { withoutVector?: unknown } | null; lexicalOnlyReason?: unknown; embedderUnavailableReason?: unknown; embedderRequirement?: unknown }): string {

  const withoutVector = Number(coverage.withoutVector ?? coverage.chunks?.withoutVector ?? 0) || 0;
  const ranking = coverage.ranking === "hybrid" ? "Smart Search matched words and meaning."
    : coverage.ranking === "mixed" ? "Ranked by words and meaning where meaning is ready, by words elsewhere."
    : lexicalOnlyWords(coverage);
  return withoutVector ? `${ranking} Some text can only be found by its exact words.` : ranking;
}

/**
 * Said when no hit is strong: nothing clearly matches, and what came back is
 * only possibly related. Null when a hit is strong, or there are none.
 */
export function weakHitsSentence(hits: ReadonlyArray<{ strength?: string }>): string | null {
  if (!hits.length || hits.some((hit) => hit.strength !== "weak")) return null;
  return "Nothing clearly matches; the hits are possibly related only: read before relying on any.";
}

export function countHits(result: RecallAcrossResult): number {
  return result.groups.reduce((sum, group) => sum + group.hits.length, 0);
}

function bounded(text: string, max: number): string {
  const flat = text.replace(/\s+/gu, " ").trim();
  return flat.length <= max ? flat : `${flat.slice(0, max - 1).trimEnd()}…`;
}
