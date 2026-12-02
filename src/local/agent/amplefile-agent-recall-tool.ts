/**
 * The AmpleFile Agent's `recall` (docs/index-and-recall.md). The Agent has no
 * folder of its own and no "tree": by default it asks every Connected Folder's
 * index, grouped by folder with each Role purpose, to find which Worker knows
 * something. It can narrow to one Connected Folder, or search its own earlier
 * Chats, which are indexed on this computer beside its transcripts.
 *
 * The Worker's tool (recall-tool.ts) is unchanged; this one shares its pointer
 * shape, its bounds, and its coverage wording.
 */
import type { ToolDefinition } from "@earendil-works/pi-coding-agent";

import type { RecallAcrossFolderRef, RecallAcrossResult } from "../index/recall-across.js";
import { partialChatCoverageWords } from "../index/embedder-words.js";
import type { RecallCoverage, RecallHit, RecallKind } from "../index/recall.js";
import {
  countHits, coverageTail, maxNamedFolders, maxQueryCharacters, parseRecallToolInput, pointer, rankingSentence, weakHitsSentence,
  recallToolDefaultLimit, recallToolMaxLimit, recallToolName, type RecallPointer,
} from "./recall-tool.js";

export type AgentRecallScope = "everywhere" | "connected-folder" | "my-chats";

export interface AgentRecallToolInput {
  query: string;
  limit: number;
  scope: AgentRecallScope;
  /** A Connected Folder's id or name; with scope connected-folder. */
  connectedFolder?: string;
  kinds?: RecallKind[];
  /** my-chats: also search the Chat in progress (but never the request in progress). */
  includeThisChat?: true;
}

export interface AgentRecallToolResult {
  /** everywhere and connected-folder: the folders' answers. */
  across?: RecallAcrossResult;
  /** my-chats: the Agent's own Chats' answer. */
  chats?: {
    hits: RecallHit[];
    coverage: RecallCoverage;
    /** A sync of the Agent's Chat index is running, queued or due: "up to date" is not yet true. */
    catchingUp?: boolean;
    /** The Chat in progress was left out of the hits. */
    currentChatLeftOut?: boolean;
    /** The Chat in progress was searched, but not the request in progress. */
    currentRequestLeftOut?: boolean;
  };
}

export interface AgentRecallToolHost {
  recall(input: AgentRecallToolInput, signal?: AbortSignal): Promise<AgentRecallToolResult>;
}

export const agentRecallToolDescription = [
  "Find which Worker knows about something, or what was said in your own earlier Chats, by words and by meaning, from the indexes AmpleFile keeps on this computer.",
  "scope \"everywhere\" (default) asks every Connected Folder's index at once and groups hits by Connected Folder with its id, name, root and Role purpose; managed working copies are left out. scope \"connected-folder\" with connectedFolder (an id or a name) asks one. scope \"my-chats\" searches your own earlier Chats (not the one you are in), never a Worker's; with includeThisChat true it also searches this Chat, never the request you are answering now: use it to find something from earlier in this Chat that is no longer in view (for example after the conversation was compacted).",
  "Indexing runs on this computer. Recall gives the calling model file paths or Chat references, short excerpts from the source text, and Role purposes when results are grouped by Connected Folder. Each hit gives its location, match reason, age and freshness.",
  "Read the original, or ask that Worker, before relying on or quoting anything. Hand the work to the Worker that holds it.",
  "A hit whose matched ends in \"possibly related\" is weak evidence. Hits come strongest first, but that is a ranking aid, not a verdict: an unmarked hit can still be unrelated, and a marked one can be the answer.",
  "A hit with fresh:false changed since it was indexed: read it again. notIndexed names folders never indexed, which is not the same as empty. A missing hit is not proof of absence: coverage says what is not indexed yet.",
].join(" ");

export const agentRecallToolParameters = {
  type: "object",
  properties: {
    query: { type: "string", minLength: 1, maxLength: maxQueryCharacters, description: "What to look for, in words or as a description of the meaning." },
    scope: { type: "string", enum: ["everywhere", "connected-folder", "my-chats"], description: "everywhere (default): every Connected Folder, grouped by folder. connected-folder: one folder, named by connectedFolder. my-chats: your own earlier Chats." },
    connectedFolder: { type: "string", description: "A Connected Folder's id or name, for scope connected-folder." },
    kinds: { type: "array", items: { type: "string", enum: ["files", "chats"] }, uniqueItems: true, description: "For everywhere and connected-folder: search files, a folder's Chats, or both (default). Not used with my-chats." },
    includeThisChat: { type: "boolean", description: "For my-chats: also search this Chat (not the request in progress); default false." },
    limit: { type: "integer", minimum: 1, maximum: recallToolMaxLimit, description: `How many hits; default ${recallToolDefaultLimit}, at most ${recallToolMaxLimit}.` },
  },
  required: ["query"],
  additionalProperties: false,
} as const;

/** Validates the model's arguments into a bounded input; throws a plain message for the model to correct. */
export function parseAgentRecallToolInput(params: unknown): AgentRecallToolInput {
  const value = (params && typeof params === "object" ? params : {}) as Record<string, unknown>;
  const shared = parseRecallToolInput({ query: value.query, limit: value.limit, kinds: value.kinds }, ["folder"]);
  const connectedFolder = typeof value.connectedFolder === "string" && value.connectedFolder.trim() ? value.connectedFolder.trim() : undefined;
  const scope = value.scope === undefined || value.scope === null ? (connectedFolder ? "connected-folder" : "everywhere") : value.scope;
  if (scope !== "everywhere" && scope !== "connected-folder" && scope !== "my-chats") throw new Error("scope must be everywhere, connected-folder or my-chats.");
  if (scope === "connected-folder" && !connectedFolder) throw new Error("scope connected-folder needs connectedFolder: a Connected Folder's id or name.");
  if (scope !== "connected-folder" && connectedFolder) throw new Error("connectedFolder goes with scope connected-folder.");
  if (scope === "my-chats" && shared.kinds) throw new Error("kinds does not apply to my-chats.");
  if (value.includeThisChat !== undefined && value.includeThisChat !== null && typeof value.includeThisChat !== "boolean") throw new Error("includeThisChat must be true or false.");
  if (value.includeThisChat === true && scope !== "my-chats") throw new Error("includeThisChat goes with scope my-chats.");
  return { query: shared.query, limit: shared.limit, scope, ...(value.includeThisChat === true ? { includeThisChat: true as const } : {}), ...(connectedFolder ? { connectedFolder } : {}), ...(shared.kinds ? { kinds: shared.kinds } : {}) };
}

function agentFolderFields(folder: RecallAcrossFolderRef) {
  return { connectedFolder: folder.id, name: folder.name, root: folder.connectedFolderRoot, ...(folder.rolePurpose ? { role: folder.rolePurpose } : {}) };
}

export interface AgentRecallPresentation {
  query: string;
  scope: AgentRecallScope;
  /** Connected Folder scopes: hits grouped by owner; paths are relative to each folder's `root`. */
  folders?: Array<{ connectedFolder: string; name: string; root: string; role?: string; hits: RecallPointer[] }>;
  notIndexed?: Array<ReturnType<typeof agentFolderFields>>;
  disabledFolders?: Array<ReturnType<typeof agentFolderFields>>;
  /** my-chats: the Chats' hits. */
  hits?: RecallPointer[];
  coverage: string;
}

/** The bounded, model-facing shape of the Agent's recall result. */
export function presentAgentRecallResult(input: Pick<AgentRecallToolInput, "scope" | "query" | "connectedFolder" | "includeThisChat" | "kinds">, result: AgentRecallToolResult, now = Date.now()): AgentRecallPresentation {
  if (input.scope === "my-chats") {
    const hits = result.chats?.hits ?? [];
    return { query: input.query, scope: "my-chats", hits: hits.map((hit) => pointer(hit, "", now)), coverage: chatsCoverageLine(hits.length, result.chats?.coverage, { includeThisChat: input.includeThisChat, catchingUp: result.chats?.catchingUp === true, currentChatLeftOut: result.chats?.currentChatLeftOut === true, currentRequestLeftOut: result.chats?.currentRequestLeftOut === true }, hits) };
  }
  const across = result.across;
  if (!across) throw new Error("Recall returned nothing for this scope.");
  const named = across.notIndexed.slice(0, maxNamedFolders).map(agentFolderFields);
  return {
    query: across.query,
    scope: input.scope,
    folders: across.groups.map((group) => ({ ...agentFolderFields(group.connectedFolder), hits: group.hits.map((hit) => pointer(hit, "", now)) })),
    ...(named.length ? { notIndexed: named } : {}),
    ...(across.disabledFolders?.length ? { disabledFolders: across.disabledFolders.slice(0, maxNamedFolders).map(agentFolderFields) } : {}),
    coverage: agentCoverageLine(input.scope, across, input.connectedFolder, input.kinds),
  };
}

/**
 * One line on what a Connected Folder search can be trusted to cover, in the
 * Agent's own words (the Worker's wording is about "this" folder and grep).
 */
export function agentCoverageLine(scope: "everywhere" | "connected-folder", result: RecallAcrossResult, requested?: string, kinds?: RecallKind[]): string {
  const sources = kinds?.length === 1 ? (kinds[0] === "files" ? "files only" : "Worker Chats only") : "files and Worker Chats";
  const sentences: string[] = [];
  const count = (value: number, noun: string) => `${value} ${noun}${value === 1 ? "" : "s"}`;
  const noHits = "No hits: that does not prove no Worker knows it. Try other words, ask the Workers, or search a folder directly with `amplefile search`.";
  if (scope === "everywhere") {
    sentences.push(`Asked the indexes of ${count(result.searched, "Connected Folder")} for ${sources}.`);
    if (result.notIndexed.length) {
      const names = result.notIndexed.slice(0, 5).map((folder) => folder.name).join(", ");
      sentences.push(`${count(result.notIndexed.length, "folder")} not indexed yet (${names}${result.notIndexed.length > 5 ? ", …" : ""}): this is not the same as empty, so search again shortly or ask that Worker.`);
    }
    return coverageTail(result, sentences, { workingCopies: true, noHits });
  }
  const asked = result.groups[0]?.connectedFolder ?? result.notIndexed[0] ?? result.disabledFolders?.[0] ?? result.failed[0];
  const name = asked?.name ?? requested ?? "that Connected Folder";
  if (result.leftOut.workingCopies) {
    sentences.push(`${name} is a managed working copy, which is never searched: search its source Connected Folder instead.`);
  } else if (result.notIndexed.length) {
    sentences.push(`${name} has not been indexed yet; nothing here means unknown, not absent. Search again shortly, or ask its Worker.`);
  } else {
    sentences.push(`Asked the index of ${name} for ${sources}.`);
  }
  return coverageTail(result, sentences, { workingCopies: false, noHits });
}

/** One line on what a search of the Agent's own Chats can be trusted to cover. */
export function chatsCoverageLine(hitCount: number, coverage?: RecallCoverage, flags: { includeThisChat?: boolean; catchingUp?: boolean; currentChatLeftOut?: boolean; currentRequestLeftOut?: boolean } = {}, hits: ReadonlyArray<{ strength?: string }> = []): string {
  const sentences: string[] = [];
  const count = (value: number, noun: string) => `${value} ${noun}${value === 1 ? "" : "s"}`;
  if (coverage?.disabledReason) return coverage.disabledReason;
  if (!coverage || coverage.state === "not-indexed") {
    if (coverage?.indexUnreadable) sentences.push("The index of your earlier Chats could not be read. Its coverage is unknown.");
    else sentences.push("Your own earlier Chats have not been indexed yet; nothing here means unknown, not absent. Search again shortly.");
    if (coverage?.lexicalOnlyReason === "embedder-unavailable") sentences.push(rankingSentence(coverage));
  } else {
    const messages = coverage.chatMessages ?? 0;
    const catchingUp = flags.catchingUp === true || coverage.running;
    // "Up to date" is said only when nothing is running, queued or due.
    sentences.push(coverage.wordsComplete && !catchingUp
      ? `Searched your own earlier Chats on this computer: ${count(messages, "message")} indexed, up to date.`
      : coverage.wordsComplete
        ? `Searched your own earlier Chats on this computer: ${count(messages, "message")} indexed; the index is catching up now, so a very recent change may be missing.`
        : `Searched your own earlier Chats on this computer: ${count(messages, "message")} indexed so far; the index is partial${catchingUp ? " and catching up now" : ""}.`);
    if (coverage.chatsComplete === false) sentences.push(partialChatCoverageWords);
    if (flags.currentChatLeftOut) sentences.push(flags.includeThisChat ? "The Chat you are in is left out because the start of the current request is unknown." : "The Chat you are in is left out (includeThisChat true searches it).");
    if (flags.currentRequestLeftOut) sentences.push("This Chat is searched, except the request you are answering now.");
    sentences.push(rankingSentence(coverage));
    sentences.push("Deleted Chats are not searched.");
    if (coverage.staleHits) sentences.push(`${count(coverage.staleHits, "hit")} no longer matches its Chat (fresh:false).`);
  }
  const weak = weakHitsSentence(hits);
  if (weak) sentences.push(weak);
  if (!hitCount) sentences.push("No hits: that does not prove it was never said. Try other words.");
  return sentences.join(" ");
}

export function createAgentRecallTool(host: AgentRecallToolHost): ToolDefinition<any> {
  return {
    name: recallToolName,
    label: "Recall",
    description: agentRecallToolDescription,
    promptSnippet: "Find which Worker knows something, or what was said in your own earlier Chats, by words and meaning",
    promptGuidelines: [
      "Use recall first to find which Worker (Connected Folder) knows about something, then hand the work there or read the original; use scope my-chats to find what was said or decided in your own earlier Chats.",
      "A recall hit is a pointer: read the original, or ask that Worker, before relying on or quoting it. notIndexed and coverage gaps are unknown, not empty.",
    ],
    parameters: agentRecallToolParameters as any,
    executionMode: "parallel",
    async execute(_toolCallId: string, params: unknown, signal?: AbortSignal) {
      const input = parseAgentRecallToolInput(params);
      const result = await host.recall(input, signal);
      const presented = presentAgentRecallResult(input, result);
      const hits = result.across ? countHits(result.across) : result.chats?.hits.length ?? 0;
      return { content: [{ type: "text" as const, text: JSON.stringify(presented, null, 1) }], details: { scope: input.scope, hits, folders: result.across?.searched ?? 0 } };
    },
  } as ToolDefinition<any>;
}
