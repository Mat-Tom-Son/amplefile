import { parseChatChild } from "../../shared/chat-child.js";
import { createHash, randomUUID } from "node:crypto";
import { constants, existsSync, lstatSync } from "node:fs";
import { mkdir, open, readFile, readdir, rename, stat, unlink, writeFile, type FileHandle } from "node:fs/promises";
import { join } from "node:path";

import { fileChangeIdentity } from "../file-version.js";
import { connectedFolderConversationDir, connectedFolderStateDir } from "../state-paths.js";
import { maxChatToolTitleLength, maxTurnToolEditDiffBytes, type AssistantPresentation, type ChatWorkTrailEntry } from "../../shared/chat-presentation.js";
import { parseAssistantPresentation, parseChatToolEdit, parseChatToolImage } from "./turn-presentation.js";
import {
  normalizeConversationTitle,
  untitledConversationTitle,
} from "../../shared/chat-title.js";

export interface ChatMessage {
  id: string;
  role: "user" | "assistant" | "system";
  content: string;
  createdAt: string;
  kind?: "conversation_title" | "conversation_lifecycle" | "assistant_continuation" | "context_compaction";
  titleSource?: "placeholder" | "generated" | "attempted" | "manual";
  lifecycle?: ConversationLifecyclePatch;
  landing?: ChatMessageLanding;
  workTrail?: ChatMessageWorkTrailEntry[];
  assistantPresentation?: AssistantPresentation;
  interruption?: ChatMessageInterruption;
  attachments?: ChatMessageAttachmentRef[];
  /** Stable host-owned identity for one accepted turn. */
  turnId?: string;
  /** Stable caller identity used to make turn acceptance idempotent. */
  requestId?: string;
  /** A user message delivered into an already-running turn. */
  delivery?: "steer";
}

/**
 * Reference-style attachment metadata persisted with a user message. The
 * AmpleFile Agent records absolute paths and links here; a Connected Folder Chat
 * records its attached files as Connected Folder–relative paths. The content
 * itself is never copied into the transcript.
 */
export interface ChatMessageAttachmentRef {
  kind: "file" | "folder" | "url";
  target: string;
  name: string;
}

export interface ChatMessageInterruption {
  reason: "provider_error" | "setup_error" | "assistant_error" | "cancelled" | "app_interrupted";
  message: string;
  retryAttempts: number;
  provider: string | null;
  model: string | null;
  activities: ChatMessageInterruptionActivity[];
  /** The saved content is the model's own reply so far, not a placeholder AmpleFile wrote. Absent in records older builds wrote. */
  partialResponse?: true;
}

export interface ChatMessageInterruptionActivity {
  message: string;
  detail?: string;
  toolName?: string;
  toolTitle?: string;
  phase?: ChatWorkTrailEntry["phase"];
}

export type ChatMessageWorkTrailEntry = ChatWorkTrailEntry;

export interface ConversationSummary {
  id: string;
  title: string;
  createdAt: string;
  updatedAt: string;
  archivedAt: string | null;
  snoozedUntil: string | null;
}

interface ConversationLifecyclePatch {
  archived?: boolean;
  snoozedUntil?: string | null;
}

export interface ChatMessageLanding {
  summary: string;
  nextActions: string[];
  followUpPrompt: string | null;
  conversationTitle?: string;
  generatedAt: string;
  provider: string;
  model: string;
}

/**
 * How long a transcript with no person- or agent-authored message is left
 * alone before listing treats it as abandoned and removes it. It only has to
 * outlast the gap between creating a Chat and its first user message landing.
 */
const abandonedConversationGraceMs = 60_000;

export async function listConversations(connectedFolderRoot: string): Promise<ConversationSummary[]> {
  return (await listConversationSnapshots(connectedFolderRoot)).map(({ summary }) => summary);
}

/** The summary and the transcript identity observed together. A missing identity requires a fresh read. */
export async function listConversationSnapshots(connectedFolderRoot: string) {
  const files = new Set<string>();
  const dir = conversationsDir(connectedFolderRoot);
  if (existsSync(dir)) {
    for (const file of await readdir(dir)) if (file.endsWith(".jsonl")) files.add(file);
  }
  const cachedIndex = await readConversationIndex(connectedFolderRoot);
  const nextIndex = new Map<string, ConversationIndexEntry>();
  const snapshots: Array<{ summary: ConversationSummary; identity: string | null }> = [];
  let recomputed = 0;
  for (const file of files) {
    const conversationId = file.replace(/\.jsonl$/, "");
    if (!isValidConversationId(conversationId)) continue;
    // AmpleFile writes are append-only, but transcripts remain ordinary files
    // that sync tools and editors may replace. Include filesystem change
    // identity as well as size and mtime so a metadata-preserving rewrite
    // cannot leave the Chat list indefinitely stale.
    const info = await stat(conversationPath(connectedFolderRoot, conversationId), { bigint: true }).catch(() => null);
    const identity = info && fileChangeIdentity(info);
    const cached = cachedIndex.get(conversationId);
    if (cached && cached.identity === identity) {
      nextIndex.set(conversationId, cached);
      snapshots.push(cached);
      continue;
    }
    const { messages, malformedLineCount } = await readConversationFile(connectedFolderRoot, conversationId);
    if (!messages.some((message) => message.role !== "system")) {
      // A transcript carrying only system lines is either a Chat somebody
      // opened and walked away from or one that is being started right now:
      // `createConversation` writes the title line first, and the first user
      // message lands a moment later, after the turn has been reserved. Both
      // look identical here, so housekeeping waits until the transcript is old
      // enough to be certainly abandoned. Removing it on sight deletes a Chat
      // out from under the turn about to write into it — whoever happens to
      // list Chats in that window (the rail, an automation chat hop's sibling, a
      // handoff into another Connected Folder) would make that turn fail as
      // "Conversation not found." Either way the Chat is left out of the
      // listing below, so what a person sees is the same.
      if (malformedLineCount === 0 && info && Date.now() - Number(info.mtimeMs) >= abandonedConversationGraceMs) {
        await unlink(conversationPath(connectedFolderRoot, conversationId)).catch(() => undefined);
      }
      continue;
    }
    recomputed += 1;
    const summary = conversationSummary(conversationId, messages);
    if (identity) nextIndex.set(conversationId, { identity, summary });
    snapshots.push({ identity, summary });
  }
  // Rebuilding the map from scratch drops entries for transcripts that no
  // longer exist, so the cache cannot outgrow the Connected Folder it describes.
  if (recomputed || nextIndex.size !== cachedIndex.size) await writeConversationIndex(connectedFolderRoot, nextIndex);
  return snapshots.sort((left, right) => right.summary.updatedAt.localeCompare(left.summary.updatedAt));
}

export async function createConversation(
  connectedFolderRoot: string,
  title = untitledConversationTitle,
  conversationId = `chat-${randomUUID()}`,
): Promise<ConversationSummary> {
  assertValidConversationId(conversationId);
  const existing = await readConversation(connectedFolderRoot, conversationId);
  if (existing.length) return conversationSummary(conversationId, existing);
  const heading = initialConversationTitle(title);
  await appendMessage(connectedFolderRoot, conversationId, heading);
  return conversationSummary(conversationId, [heading]);
}

function initialConversationTitle(title: string): ChatMessage {
  const normalizedTitle = normalizeConversationTitle(title) || untitledConversationTitle;
  return {
    id: randomUUID(), role: "system", kind: "conversation_title",
    titleSource: normalizedTitle === untitledConversationTitle ? "placeholder" : "manual",
    content: normalizedTitle, createdAt: new Date().toISOString(),
  };
}

/** Publish a newly allocated copy only when its complete portable history can be opened. */
export async function writeCopiedConversation(root: string, id: string, title: string, carried: ChatMessage[]): Promise<ConversationSummary> {
  const messages = [initialConversationTitle(title), ...carried.map(message => {
    const { turnId: _turn, requestId: _request, delivery: _delivery, ...content } = message;
    return { ...content, id: randomUUID() };
  })];
  const path = conversationPath(root, id);
  const temporary = path + "." + randomUUID() + ".tmp";
  await mkdir(conversationsDir(root), { recursive: true });
  try {
    await writeFile(temporary, messages.map(message => JSON.stringify(message) + "\n").join(""), { flag: "wx", flush: true });
    await rename(temporary, path);
  } finally {
    await unlink(temporary).catch((error: NodeJS.ErrnoException) => { if (error.code !== "ENOENT") throw error; });
  }
  return conversationSummary(id, messages);
}

export async function renameConversation(
  connectedFolderRoot: string,
  conversationId: string,
  title: string,
): Promise<ConversationSummary> {
  const now = new Date().toISOString();
  const normalizedTitle = normalizeConversationTitle(title);
  if (!normalizedTitle) throw new Error("Conversation title is required.");
  const messages = await readConversation(connectedFolderRoot, conversationId);
  if (!messages.length) throw new Error("Conversation not found.");
  const titleMessage: ChatMessage = {
    id: randomUUID(),
    role: "system",
    kind: "conversation_title",
    titleSource: "manual",
    content: normalizedTitle,
    createdAt: now,
  };
  await appendMessage(connectedFolderRoot, conversationId, titleMessage);
  const refreshedMessages = await readConversation(connectedFolderRoot, conversationId);
  return conversationSummary(conversationId, refreshedMessages);
}

export async function setGeneratedConversationTitle(
  connectedFolderRoot: string,
  conversationId: string,
  title: string,
): Promise<ConversationSummary> {
  const messages = await readConversation(connectedFolderRoot, conversationId);
  if (!messages.length) throw new Error("Conversation not found.");
  const current = conversationSummary(conversationId, messages);
  const normalizedTitle = normalizeConversationTitle(title);
  if (!normalizedTitle || manualConversationTitle(messages) || generatedConversationTitle(messages)) return current;
  await appendMessage(connectedFolderRoot, conversationId, {
    id: randomUUID(),
    role: "system",
    kind: "conversation_title",
    titleSource: "generated",
    content: normalizedTitle,
    createdAt: new Date().toISOString(),
  }, false);
  return conversationSummary(conversationId, await readConversation(connectedFolderRoot, conversationId));
}

export async function markConversationTitleAttempted(
  connectedFolderRoot: string,
  conversationId: string,
): Promise<ConversationSummary> {
  const messages = await readConversation(connectedFolderRoot, conversationId);
  if (!messages.length) throw new Error("Conversation not found.");
  const current = conversationSummary(conversationId, messages);
  if (!conversationNeedsGeneratedTitle(messages)) return current;
  await appendMessage(connectedFolderRoot, conversationId, {
    id: randomUUID(),
    role: "system",
    kind: "conversation_title",
    titleSource: "attempted",
    content: untitledConversationTitle,
    createdAt: new Date().toISOString(),
  });
  return conversationSummary(conversationId, await readConversation(connectedFolderRoot, conversationId));
}

export function conversationNeedsGeneratedTitle(messages: ChatMessage[]): boolean {
  return !manualConversationTitle(messages)
    && !generatedConversationTitle(messages)
    && !messages.some((message) => message.kind === "conversation_title" && message.titleSource === "attempted");
}

export async function updateConversationLifecycle(
  connectedFolderRoot: string,
  conversationId: string,
  patch: ConversationLifecyclePatch,
): Promise<ConversationSummary> {
  const messages = await readConversation(connectedFolderRoot, conversationId);
  if (!messages.length) throw new Error("Conversation not found.");
  const current = conversationSummary(conversationId, messages);
  if (typeof patch.snoozedUntil === "string" && Date.parse(patch.snoozedUntil) <= Date.now()) {
    throw new Error("Choose a future snooze time.");
  }
  const lifecycle = normalizeLifecyclePatch(patch);
  if (lifecycle.snoozedUntil && current.archivedAt && lifecycle.archived !== false) {
    throw new Error("Unarchive this Chat before snoozing it.");
  }
  if (lifecycle.archived === true) lifecycle.snoozedUntil = null;
  const now = new Date().toISOString();
  await appendMessage(connectedFolderRoot, conversationId, {
    id: randomUUID(),
    role: "system",
    kind: "conversation_lifecycle",
    content: lifecycleMessage(lifecycle),
    lifecycle,
    createdAt: now,
  });
  return conversationSummary(conversationId, await readConversation(connectedFolderRoot, conversationId));
}

/** The portable history through the last saved reply, without the unfinished user turn or host metadata. */
export function settledChatMessages(messages: ChatMessage[]): ChatMessage[] {
  const last = messages.map(message => message.role).lastIndexOf("assistant");
  return messages.slice(0, last + 1).filter(message => message.role !== "system");
}

export async function readConversation(connectedFolderRoot: string, conversationId: string): Promise<ChatMessage[]> {
  return (await readConversationFile(connectedFolderRoot, conversationId)).messages;
}

/** Newest first. Each position is the exclusive byte end of a whole JSONL record. */
async function* conversationLines(file: FileHandle, end: number) {
  let position = end, lineEnd = end;
  const pieces: Buffer[] = [];
  const record = (bytes: Buffer, start: number) => {
    pieces.push(bytes);
    const message = parseChatMessage(Buffer.concat(pieces.reverse()).toString("utf8"));
    pieces.length = 0;
    return { message, start, end: lineEnd };
  };
  while (position > 0) {
    const size = Math.min(position, 64 * 1024);
    position -= size;
    const chunk = Buffer.allocUnsafe(size);
    const { bytesRead } = await file.read(chunk, 0, size, position);
    if (bytesRead !== size) return;
    let right = size;
    for (let nl = chunk.lastIndexOf(10); nl >= 0; nl = nl ? chunk.lastIndexOf(10, nl - 1) : -1) {
      yield record(chunk.subarray(nl + 1, right), position + nl + 1);
      lineEnd = position + nl;
      right = nl;
    }
    pieces.push(chunk.subarray(0, right));
  }
  yield record(Buffer.alloc(0), 0);
}

function openTranscript(root: string, id: string) {
  return open(conversationPath(root, id), constants.O_RDONLY | constants.O_NOFOLLOW).catch((error: NodeJS.ErrnoException) => {
    if (error.code === "ENOENT") return null;
    throw error;
  });
}

function editDigest(messageId: string, step: number, edit: NonNullable<ChatWorkTrailEntry["edit"]>) {
  return createHash("sha256").update(JSON.stringify([messageId, step, edit])).digest("hex");
}

/** Paging sends a reference to each saved diff. Its bytes stay in the portable Chat. */
function pageMessage(message: ChatMessage, end: number) {
  if (!message.workTrail?.some(entry => entry.edit)) return message;
  return { ...message, workTrail: message.workTrail.map(({ edit, ...entry }, index) => edit ? {
    ...entry, editDetail: { path: edit.path, firstChangedLine: edit.firstChangedLine, query: new URLSearchParams({
      edit: String(end), step: String(index), digest: editDigest(message.id, index, edit),
    }).toString() },
  } : entry) };
}

/** A later append leaves the evidence readable. A rewrite cannot substitute another edit. */
export async function readConversationEdit(root: string, id: string, end: number, step: number, digest: string) {
  const file = await openTranscript(root, id);
  if (!file) return null;
  try {
    if (end > (await file.stat()).size) return null;
    for await (const { message } of conversationLines(file, end)) {
      const edit = message?.workTrail?.[step]?.edit;
      return message && edit && editDigest(message.id, step, edit) === digest ? edit : null;
    }
    return null;
  } finally { await file.close(); }
}

export async function readConversationPage(root: string, id: string, before?: number, at?: string, known?: string | null) {
  const file = await openTranscript(root, id);
  if (!file) return before === undefined ? { messages: [], transcriptRevision: null, before: null } : { stale: true } as const;
  try {
    const info = await file.stat({ bigint: true });
    const transcriptRevision = fileChangeIdentity(info);
    if (before !== undefined && (at !== transcriptRevision || before > info.size)) return { stale: true } as const;
    if (before === undefined && known === transcriptRevision) return { unchanged: true, transcriptRevision } as const;
    const messages = [];
    let visible = 0, next: number | null = null;
    for await (const { message, start, end } of conversationLines(file, before ?? Number(info.size))) {
      if (!message) continue;
      if (message.role !== "system" || message.kind === "context_compaction") {
        if (visible === 50) { next = end; break; }
        visible++;
      }
      messages.push({ ...pageMessage(message, end), byteOffset: start });
    }
    if (fileChangeIdentity(await file.stat({ bigint: true })) !== transcriptRevision) return { stale: true } as const;
    return { messages: messages.reverse(), transcriptRevision, before: next };
  } finally { await file.close(); }
}

/**
 * The transcript's change identity, the one `listConversationSnapshots`
 * reports; null when there is no transcript. Taken before a read, it is never
 * newer than what the read returns, so a reader that sees it unchanged has
 * nothing new to read.
 */
export async function conversationTranscriptRevision(connectedFolderRoot: string, conversationId: string): Promise<string | null> {
  const info = await stat(conversationPath(connectedFolderRoot, conversationId), { bigint: true }).catch(() => null);
  return info ? fileChangeIdentity(info) : null;
}

export async function readConversationSummary(
  connectedFolderRoot: string,
  conversationId: string,
): Promise<ConversationSummary | null> {
  const messages = await readConversation(connectedFolderRoot, conversationId);
  return messages.length ? conversationSummary(conversationId, messages) : null;
}

async function readConversationFile(connectedFolderRoot: string, conversationId: string): Promise<{ messages: ChatMessage[]; malformedLineCount: number }> {
  const path = conversationPath(connectedFolderRoot, conversationId);
  if (!existsSync(path)) return { messages: [], malformedLineCount: 0 };
  const messages: ChatMessage[] = [];
  let malformedLineCount = 0;
  for (const rawLine of (await readFile(path, "utf8")).split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line) continue;
    const parsed = parseChatMessage(line);
    if (parsed) messages.push(parsed);
    else malformedLineCount += 1;
  }
  return { messages, malformedLineCount };
}

export async function appendMessage(connectedFolderRoot: string, conversationId: string, message: ChatMessage, create = true): Promise<void> {
  const path = conversationPath(connectedFolderRoot, conversationId);
  const previous = conversationAppendQueues.get(path) ?? Promise.resolve();
  const operation = previous.catch(() => undefined).then(async () => {
    if (create) await mkdir(conversationsDir(connectedFolderRoot), { recursive: true });
    const prefix = await needsLineBreakBeforeAppend(path) ? "\n" : "";
    const { workTrail: _workTrail, assistantPresentation: _presentation, ...base } = message;
    const workTrail = parseChatMessageWorkTrail(message.workTrail);
    const assistantPresentation = message.role === "assistant" ? parseAssistantPresentation(message.assistantPresentation, message.content) : undefined;
    const stored: ChatMessage = {
      ...base,
      ...(workTrail?.length ? { workTrail } : {}),
      ...(assistantPresentation ? { assistantPresentation } : {}),
    };
    const file = await open(path, constants.O_WRONLY | constants.O_APPEND | constants.O_NOFOLLOW | (create ? constants.O_CREAT : 0));
    try {
      await file.writeFile(`${prefix}${JSON.stringify(stored)}\n`);
      await file.sync();
    } finally { await file.close(); }
  });
  conversationAppendQueues.set(path, operation);
  try {
    await operation;
  } finally {
    if (conversationAppendQueues.get(path) === operation) conversationAppendQueues.delete(path);
  }
}

const conversationAppendQueues = new Map<string, Promise<void>>();

export function conversationsDir(connectedFolderRoot: string): string {
  return connectedFolderConversationDir(connectedFolderRoot);
}

interface ConversationIndexEntry {
  identity: string;
  summary: ConversationSummary;
}

// Bump whenever conversationSummary title or lifecycle semantics change so a
// structurally valid cache cannot preserve an obsolete derived result.
const conversationIndexVersion = 6;

function conversationIndexFile(connectedFolderRoot: string): string {
  return join(connectedFolderStateDir(connectedFolderRoot), "conversation-index.json");
}

/**
 * A derived summary cache for the Chat list. It lives in machine-local
 * application state rather than the Connected Folder's portable `.amplefile/` records
 * because it can always be rebuilt from the transcripts themselves, and every
 * failure path here falls back to doing exactly that.
 */
async function readConversationIndex(connectedFolderRoot: string): Promise<Map<string, ConversationIndexEntry>> {
  const entries = new Map<string, ConversationIndexEntry>();
  try {
    const parsed = JSON.parse(await readFile(conversationIndexFile(connectedFolderRoot), "utf8")) as unknown;
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return entries;
    const record = parsed as { version?: unknown; entries?: unknown };
    if (record.version !== conversationIndexVersion) return entries;
    if (!record.entries || typeof record.entries !== "object" || Array.isArray(record.entries)) return entries;
    for (const [conversationId, value] of Object.entries(record.entries as Record<string, unknown>)) {
      if (!isValidConversationId(conversationId)) continue;
      const entry = parseConversationIndexEntry(conversationId, value);
      if (entry) entries.set(conversationId, entry);
    }
  } catch {
    // A missing, unreadable, or malformed cache is not an error.
  }
  return entries;
}

/**
 * Cache records are ordinary local files, so a summary is rebuilt from the
 * transcript unless every field it claims is well formed and self-consistent.
 */
function parseConversationIndexEntry(conversationId: string, value: unknown): ConversationIndexEntry | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const record = value as {
    identity?: unknown;
    summary?: unknown;
  };
  if (typeof record.identity !== "string") return null;
  if (!record.summary || typeof record.summary !== "object" || Array.isArray(record.summary)) return null;
  const summary = record.summary as Partial<ConversationSummary>;
  if (summary.id !== conversationId) return null;
  if (typeof summary.title !== "string" || typeof summary.createdAt !== "string" || typeof summary.updatedAt !== "string") return null;
  if (summary.archivedAt !== null && typeof summary.archivedAt !== "string") return null;
  if (summary.snoozedUntil !== null && typeof summary.snoozedUntil !== "string") return null;
  return {
    identity: record.identity,
    summary: {
      id: conversationId,
      title: summary.title,
      createdAt: summary.createdAt,
      updatedAt: summary.updatedAt,
      archivedAt: summary.archivedAt,
      snoozedUntil: summary.snoozedUntil,
    },
  };
}

async function writeConversationIndex(connectedFolderRoot: string, entries: Map<string, ConversationIndexEntry>): Promise<void> {
  const path = conversationIndexFile(connectedFolderRoot);
  const temporary = `${path}.${process.pid}.${randomUUID().slice(0, 8)}.tmp`;
  try {
    await mkdir(connectedFolderStateDir(connectedFolderRoot), { recursive: true });
    const payload = { version: conversationIndexVersion, entries: Object.fromEntries(entries) };
    await writeFile(temporary, `${JSON.stringify(payload)}\n`, "utf8");
    await rename(temporary, path);
  } catch {
    // Losing the cache only costs a rebuild on the next listing.
    await unlink(temporary).catch(() => undefined);
  }
}

function conversationPath(connectedFolderRoot: string, conversationId: string): string {
  assertValidConversationId(conversationId);
  const path = join(conversationsDir(connectedFolderRoot), `${conversationId}.jsonl`);
  if (existsSync(path) && lstatSync(path).isSymbolicLink()) {
    throw new Error("Conversation logs cannot be symbolic links or junctions.");
  }
  return path;
}

export function parseChatMessage(line: string, projection?: "index"): ChatMessage | null {
  try {
    const parsed = JSON.parse(line) as Partial<ChatMessage>;
    if (!parsed || typeof parsed !== "object") return null;
    if (typeof parsed.id !== "string") return null;
    if (parsed.role !== "user" && parsed.role !== "assistant" && parsed.role !== "system") return null;
    if (typeof parsed.content !== "string") return null;
    if (typeof parsed.createdAt !== "string") return null;
    const message: ChatMessage = {
      id: parsed.id,
      role: parsed.role,
      content: parsed.content,
      createdAt: parsed.createdAt,
    };
    if (parsed.kind === "conversation_title") {
      message.kind = parsed.kind;
      if (parsed.titleSource === "placeholder" || parsed.titleSource === "generated"
        || parsed.titleSource === "attempted" || parsed.titleSource === "manual") {
        message.titleSource = parsed.titleSource;
      }
    }
    if (parsed.kind === "conversation_lifecycle") {
      if (!isConversationLifecyclePatch(parsed.lifecycle)) return null;
      message.kind = parsed.kind;
      message.lifecycle = normalizeLifecyclePatch(parsed.lifecycle);
    }
    if (parsed.kind === "assistant_continuation") message.kind = parsed.kind;
    if (parsed.kind === "context_compaction" && parsed.role === "system") message.kind = parsed.kind;
    if (isChatMessageLanding(parsed.landing)) message.landing = parsed.landing;
    if (projection === "index") return message;
    const workTrail = parseChatMessageWorkTrail(parsed.workTrail);
    if (workTrail?.length) message.workTrail = workTrail;
    const assistantPresentation = parsed.role === "assistant" ? parseAssistantPresentation(parsed.assistantPresentation, parsed.content) : undefined;
    if (assistantPresentation) message.assistantPresentation = assistantPresentation;
    // Saved reply text is claimed only by an explicit mark; any other value reads as none.
    if (isChatMessageInterruption(parsed.interruption)) {
      const { partialResponse, ...interruption } = parsed.interruption;
      message.interruption = partialResponse === true ? { ...interruption, partialResponse } : interruption;
    }
    if (Array.isArray(parsed.attachments)) {
      const attachments = parsed.attachments.filter(isChatMessageAttachmentRef).slice(0, 32);
      if (attachments.length) message.attachments = attachments;
    }
    // Logs an earlier build wrote may mark a user message `source: "app"` (a
    // request a Connected Folder app made). The marker is not carried: it
    // loads as an ordinary message.
    if (isTurnIdentity(parsed.turnId)) message.turnId = parsed.turnId;
    if (isTurnIdentity(parsed.requestId)) message.requestId = parsed.requestId;
    if (parsed.role === "user" && parsed.delivery === "steer") message.delivery = "steer";
    return message;
  } catch {
    return null;
  }
}

function isChatToolTitle(value: unknown): value is string {
  return typeof value === "string" && value.trim().length > 0 && value.length <= maxChatToolTitleLength
    && !/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(value);
}

function isTurnIdentity(value: unknown): value is string {
  return typeof value === "string" && value.length > 0 && value.length <= 160 && /^[A-Za-z0-9._:-]+$/.test(value);
}

function isChatMessageAttachmentRef(value: unknown): value is ChatMessageAttachmentRef {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const record = value as Partial<ChatMessageAttachmentRef>;
  return (record.kind === "file" || record.kind === "folder" || record.kind === "url")
    && typeof record.target === "string"
    && record.target.length > 0
    && record.target.length <= 4_096
    && typeof record.name === "string"
    && record.name.length > 0
    && record.name.length <= 512;
}

function isChatMessageInterruption(value: unknown): value is ChatMessageInterruption {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const record = value as Partial<ChatMessageInterruption>;
  return (record.reason === "provider_error" || record.reason === "setup_error" || record.reason === "assistant_error"
      || record.reason === "cancelled" || record.reason === "app_interrupted")
    && typeof record.message === "string"
    && typeof record.retryAttempts === "number"
    && Number.isInteger(record.retryAttempts)
    && record.retryAttempts >= 0
    && (record.provider === null || typeof record.provider === "string")
    && (record.model === null || typeof record.model === "string")
    && Array.isArray(record.activities)
    && record.activities.every(isChatMessageInterruptionActivity);
}

function isTrailPhase(value: unknown): boolean {
  return value === undefined || value === "queued" || value === "running" || value === "streaming"
    || value === "complete" || value === "error" || value === "interrupted";
}

function isChatMessageInterruptionActivity(value: unknown): value is ChatMessageInterruptionActivity {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const record = value as Partial<ChatMessageInterruptionActivity>;
  return typeof record.message === "string"
    && (record.detail === undefined || typeof record.detail === "string")
    && (record.toolName === undefined || typeof record.toolName === "string")
    && (record.toolTitle === undefined || typeof record.toolTitle === "string")
    && isTrailPhase(record.phase);
}

function parseChatMessageWorkTrail(value: unknown): ChatMessageWorkTrailEntry[] | undefined {
  if (!Array.isArray(value)) return undefined;
  const entries = value.slice(0, 64);
  if (!entries.every(isChatMessageWorkTrailEntry)) return undefined;
  let editDiffBytes = 0;
  return entries.map((entry) => {
    const edit = entry.kind === "tool" && entry.toolName === "edit" && entry.phase === "complete" ? parseChatToolEdit(entry.edit) : undefined;
    const image = entry.kind === "tool" && entry.toolName === "generate_image" && entry.phase === "complete" ? parseChatToolImage(entry.image) : undefined;
    const bytes = edit ? Buffer.byteLength(edit.diff, "utf8") : 0;
    const includeEdit = edit && editDiffBytes + bytes <= maxTurnToolEditDiffBytes;
    if (includeEdit) editDiffBytes += bytes;
    // Copy the known projection only. Unknown native result fields never enter
    // the portable transcript when historical metadata is read back.
    return {
      kind: entry.kind,
      text: entry.text,
      ...(entry.toolName === "subagent" ? { child: parseChatChild(entry.child) } : {}),
      ...(entry.detail === undefined ? {} : { detail: entry.detail }),
      ...(entry.toolName === undefined ? {} : { toolName: entry.toolName }),
      // A newer field: an unreadable title is dropped, never the whole trail.
      ...(isChatToolTitle(entry.toolTitle) ? { toolTitle: entry.toolTitle } : {}),
      ...(entry.phase === undefined ? {} : { phase: entry.phase }),
      ...(entry.order === undefined ? {} : { order: entry.order }),
      ...(entry.durationMs !== undefined ? { durationMs: entry.durationMs } : {}),
      ...(includeEdit ? { edit } : {}),
      ...(image ? { image } : {}),
    };
  });
}

function isChatMessageWorkTrailEntry(value: unknown): value is ChatMessageWorkTrailEntry {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const record = value as Partial<ChatMessageWorkTrailEntry>;
  const validDuration = record.durationMs === undefined
    || (typeof record.durationMs === "number" && Number.isFinite(record.durationMs) && record.durationMs >= 0 && record.durationMs <= 86_400_000);
  const timedThinking = record.kind === "thinking" && record.durationMs !== undefined;
  return (record.kind === "thinking" || record.kind === "tool")
    && typeof record.text === "string"
    && (record.text.trim().length > 0 || timedThinking)
    && record.text.length <= 32_000
    && validDuration
    && (record.order === undefined || (Number.isSafeInteger(record.order) && record.order >= 0))
    && (record.detail === undefined || (typeof record.detail === "string" && record.detail.length <= 4_096))
    && (record.toolName === undefined || (typeof record.toolName === "string" && record.toolName.length <= 256))
    && isTrailPhase(record.phase);
}

function isChatMessageLanding(value: unknown): value is ChatMessageLanding {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const record = value as Partial<ChatMessageLanding>;
  return (
    typeof record.summary === "string" &&
    Array.isArray(record.nextActions) &&
    record.nextActions.every((item) => typeof item === "string") &&
    (typeof record.followUpPrompt === "string" || record.followUpPrompt === null) &&
    (record.conversationTitle === undefined || typeof record.conversationTitle === "string") &&
    typeof record.generatedAt === "string" &&
    typeof record.provider === "string" &&
    typeof record.model === "string"
  );
}

function conversationSummary(conversationId: string, messages: ChatMessage[]): ConversationSummary {
  const lastActivity = [...messages].reverse().find((message) => message.kind !== "conversation_lifecycle");
  const lifecycle = conversationLifecycle(messages);
  return {
    id: conversationId,
    title: manualConversationTitle(messages)
      || generatedConversationTitle(messages)
      || untitledConversationTitle,
    createdAt: messages[0]?.createdAt ?? new Date().toISOString(),
    updatedAt: lastActivity?.createdAt ?? new Date().toISOString(),
    archivedAt: lifecycle.archivedAt,
    snoozedUntil: lifecycle.snoozedUntil,
  };
}

function conversationLifecycle(messages: ChatMessage[]): { archivedAt: string | null; snoozedUntil: string | null } {
  let archivedAt: string | null = null;
  let snoozedUntil: string | null = null;
  for (const message of messages) {
    if (message.kind !== "conversation_lifecycle" || !message.lifecycle) continue;
    if (message.lifecycle.archived !== undefined) {
      archivedAt = message.lifecycle.archived ? message.createdAt : null;
    }
    if (message.lifecycle.snoozedUntil !== undefined) {
      snoozedUntil = message.lifecycle.snoozedUntil;
    }
  }
  return { archivedAt, snoozedUntil };
}

export function manualConversationTitle(messages: ChatMessage[], includesFirstMessage = true): string | null {
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    const message = messages[index];
    if (message.role !== "system" || message.kind !== "conversation_title") continue;
    const title = normalizeConversationTitle(message.content);
    if (message.titleSource === "placeholder" || message.titleSource === "generated" || message.titleSource === "attempted") continue;
    // createConversation historically seeded every transcript with a manual
    // "New Chat" title. Treat only that first seed as a placeholder so an
    // Agent-generated landing title can win, while a later intentional
    // rename to "New Chat" remains authoritative.
    if (includesFirstMessage && index === 0 && title === untitledConversationTitle) continue;
    if (title) return title;
  }
  return null;
}

export function generatedConversationTitle(messages: ChatMessage[]): string | null {
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    const message = messages[index];
    if (message.role === "system" && message.kind === "conversation_title" && message.titleSource === "generated") {
      const title = normalizeConversationTitle(message.content);
      if (title) return title;
    }
    const title = message.landing?.conversationTitle?.replace(/\s+/g, " ").trim();
    if (title) return title.slice(0, 80);
  }
  return null;
}

function normalizeLifecyclePatch(patch: ConversationLifecyclePatch): ConversationLifecyclePatch {
  if (!patch || typeof patch !== "object" || Array.isArray(patch)) {
    throw new Error("Chat lifecycle update is required.");
  }
  const lifecycle: ConversationLifecyclePatch = {};
  if (patch.archived !== undefined) {
    if (typeof patch.archived !== "boolean") throw new Error("Archived state must be true or false.");
    lifecycle.archived = patch.archived;
  }
  if (patch.snoozedUntil !== undefined) {
    if (patch.snoozedUntil === null) {
      lifecycle.snoozedUntil = null;
    } else {
      const time = Date.parse(patch.snoozedUntil);
      if (!Number.isFinite(time)) throw new Error("Snooze time is invalid.");
      lifecycle.snoozedUntil = new Date(time).toISOString();
    }
  }
  if (lifecycle.archived === undefined && lifecycle.snoozedUntil === undefined) {
    throw new Error("Choose an archive or snooze change.");
  }
  return lifecycle;
}

function isConversationLifecyclePatch(value: unknown): value is ConversationLifecyclePatch {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const patch = value as ConversationLifecyclePatch;
  const keys = Object.keys(patch);
  if (!keys.length || keys.some((key) => key !== "archived" && key !== "snoozedUntil")) return false;
  return (patch.archived === undefined || typeof patch.archived === "boolean")
    && (patch.snoozedUntil === undefined || patch.snoozedUntil === null || typeof patch.snoozedUntil === "string");
}

function lifecycleMessage(patch: ConversationLifecyclePatch): string {
  if (patch.archived === true) return "Chat archived.";
  if (patch.archived === false) return "Chat restored.";
  if (patch.snoozedUntil === null) return "Chat snooze cleared.";
  return `Chat snoozed until ${patch.snoozedUntil}.`;
}

function assertValidConversationId(conversationId: string): void {
  if (!isValidConversationId(conversationId)) {
    throw new Error("Invalid conversation id.");
  }
}

export function isValidConversationId(conversationId: string): boolean {
  return /^[A-Za-z0-9][A-Za-z0-9_.-]{0,127}$/.test(conversationId);
}

async function needsLineBreakBeforeAppend(path: string): Promise<boolean> {
  let handle: Awaited<ReturnType<typeof open>> | null = null;
  try {
    handle = await open(path, "r");
    const info = await handle.stat();
    if (info.size === 0) return false;
    const lastByte = Buffer.alloc(1);
    await handle.read(lastByte, 0, 1, info.size - 1);
    return lastByte[0] !== 0x0a && lastByte[0] !== 0x0d;
  } catch (error) {
    if (isNodeError(error) && error.code === "ENOENT") return false;
    throw error;
  } finally {
    await handle?.close();
  }
}

function isNodeError(error: unknown): error is NodeJS.ErrnoException {
  return error instanceof Error && "code" in error;
}
