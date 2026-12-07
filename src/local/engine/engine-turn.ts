/**
 * One turn as the AmpleFile Engine reports it, turned into what a Chat shows.
 *
 * The engine sends each item of a turn (a piece of reply text, a thought, a
 * command, a file change, a tool call) whole and again whenever it changes.
 * This is the one place those become the Chat's stream events, its saved work
 * trail and the reply's segments, whichever harness ran the turn. It keeps the
 * rules the Chat already relies on:
 *  - engine item order shared by thinking rows, tool rows and text segments;
 *  - `assistant_delta` text joins up to the turn text, so a later segment's
 *    first delta starts with a blank line;
 *  - `assistant_message` carries the whole turn text so far and its segments;
 *  - tool rows use the names the Chat has words for (read, write, edit, bash,
 *    grep, and AmpleFile's own tool names).
 */
import { engineChild } from "./child-work.js";
import { activeChild, childStatusLabels, type ChatChild } from "../../shared/chat-child.js";
import { isAbsolute, relative, resolve } from "node:path";
import { boundedLiveTurnPresentation } from "../agent/turn-live-presentation.js";
import { assertOutsideNestedFolders, resolveConnectedFolderPath } from "../connected-folder.js";
import { parseChatToolEdit, isPortableEditPath } from "../agent/turn-presentation.js";
import { maxChatToolEditDiffBytes, maxTurnToolEditDiffBytes } from "../../shared/chat-presentation.js";
import type { AssistantPresentation, ChatEditDetail, ChatLiveTurnPresentation, ChatToolEdit, ChatToolImage, ChatWorkTrailEntry } from "../../shared/chat-presentation.js";

/** A Chat stream event without the Chat and turn it belongs to. */
export interface EngineTurnEvent {
  type: "assistant_delta" | "assistant_message" | "assistant_thinking" | "tool" | "turn_snapshot";
  running?: boolean;
  presentation?: ChatLiveTurnPresentation;
  text?: string;
  thinkingPhase?: "start" | "delta" | "end";
  workTrailId?: string;
  order?: number;
  startedAt?: number;
  durationMs?: number;
  assistantPresentation?: AssistantPresentation;
  toolCallId?: string;
  toolName?: string;
  toolTitle?: string;
  phase?: ChatWorkTrailEntry["phase"];
  message?: string;
  detail?: string;
  edit?: ChatToolEdit;
  editDetail?: ChatEditDetail;
  image?: ChatToolImage;
}

interface TurnItem {
  id: string;
  ordinal: number;
  /** The first display order this item occupies. A multi-file edit occupies one per file. */
  order: number;
  width: number;
  rows: Row[];
  edits?: { revision: string; load: () => Promise<void> };
  segment?: { text: string; final: boolean };
}

interface Row { editDetail?: ChatEditDetail; loadEdit?: () => Promise<void>; id: string; entry: ChatWorkTrailEntry; startedAt: number; done: boolean }
interface ToolRow { id: string; toolName: string; toolTitle?: string; detail?: string; edit?: ChatToolEdit; writes?: string }

function compareItems(a: TurnItem, b: TurnItem): number {
  return a.ordinal - b.ordinal || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
}

const maxWorkTrailEntries = 64;
// The names a harness gives a tool from the Chat's tool server: mcp__amplefile-engine__recall,
// amplefile-engine.recall, "Run mcp_amplefile-engine_recall", …
const hostToolPrefix = /^(?:Run )?(?:mcp_{1,2})?amplefile[-_]engine(?:[-_]direct)?(?:__|_|[./])/;

/** The tool a harness makes pictures with itself, under its own sign-in (Codex's). */
export const harnessImageTool = "image_gen.imagegen";

const harnessToolNames: Record<string, string> = { read: "read", write: "write", edit: "edit", bash: "bash", grep: "grep", glob: "find", find: "find", ls: "ls", [harnessImageTool]: "generate_image" };

function humanize(name: string): string {
  const words = name.replace(/[_-]+/g, " ").trim();
  return words ? words[0]!.toUpperCase() + words.slice(1) : "Tool";
}

function oneLine(value: unknown): string | undefined {
  const text = typeof value === "string" ? value.replace(/\s+/g, " ").trim() : "";
  return text ? text.slice(0, 160) : undefined;
}

function firstString(input: unknown): string | undefined {
  if (typeof input === "string") return input;
  if (!input || typeof input !== "object") return undefined;
  const fields = input as Record<string, unknown>;
  for (const key of ["path", "file", "command", "pattern", "query", "url", "message", "summary", "question", "prompt"]) {
    if (typeof fields[key] === "string" && fields[key]) return fields[key] as string;
  }
  for (const [key, value] of Object.entries(fields)) {
    if (key !== "amplefileCall" && typeof value === "string" && value.length > 0) return value;
  }
  return undefined;
}

function imageCallId(input: unknown): string | undefined {
  if (typeof input === "string") {
    try { input = JSON.parse(input); } catch { return undefined; }
  }
  if (input && typeof input === "object" && "amplefileCall" in input && typeof input.amplefileCall === "string") return input.amplefileCall;
  return undefined;
}

function time(value: unknown): number | undefined {
  const parsed = typeof value === "string" ? Date.parse(value) : NaN;
  return Number.isNaN(parsed) ? undefined : parsed;
}

function ended(status: unknown) {
  if (status === "completed") return "complete";
  if (status === "failed") return "error";
  if (status === "cancelled" || status === "interrupted") return "interrupted";
  return "running";
}

export class EngineTurn {
  private reordered = false;
  private readonly byId = new Map<string, TurnItem>();
  private readonly items: TurnItem[] = [];
  private lastTextItem?: TurnItem;
  private nonblankSegments = 0;
  private readonly written = new Set<string>();
  private readonly images = new Map<string, ChatToolImage>();

  /** `cwd` is the Chat's folder; paths inside it are shown relative to it. */
  constructor(private readonly cwd: string) {}

  private folderPath(path: string): string {
    if (!isAbsolute(path)) return path;
    const inside = relative(this.cwd, path);
    return inside.startsWith("..") ? path : inside;
  }

  /** Engine ordinals may change. Equal ordinals sort by item id, with one place per file. */
  private place(item: { id: string; ordinal?: number }, width = 1): TurnItem {
    const prior = this.byId.get(item.id);
    const ordinal = item.ordinal ?? prior?.ordinal ?? this.items.length;
    if (prior && prior.ordinal === ordinal && prior.width === width) return prior;

    const last = this.items.at(-1);
    const position = prior ?? { id: item.id, ordinal, order: last ? last.order + last.width : 0, width, rows: [] };
    if (!prior) {
      this.byId.set(item.id, position);
      this.items.push(position);
      if (!last || compareItems(last, position) < 0) return position;
    }
    if (width < position.rows.length) {
      position.rows.length = width;
      this.reordered = true;
    }
    position.ordinal = ordinal;
    position.width = width;
    this.items.sort(compareItems);
    let order = 0;
    for (const placed of this.items) {
      if (placed.order !== order) this.reordered = true;
      placed.order = order;
      if (placed.segment) this.lastTextItem = placed;
      order += placed.width;
    }
    return position;
  }

  private recentRows<T>(project: (row: Row, order: number) => T, limit = maxWorkTrailEntries): T[] {
    const rows: T[] = [];
    for (let i = this.items.length - 1; i >= 0 && rows.length < limit; i--) {
      const item = this.items[i]!;
      for (let j = item.rows.length - 1; j >= 0 && rows.length < limit; j--) {
        rows.push(project(item.rows[j]!, item.order + j));
      }
    }
    return rows.reverse();
  }

  /** The whole reply and its segment offsets are built together, in engine order. */
  message(turnEnded = false) {
    const pieces: string[] = [];
    const segments: AssistantPresentation["segments"] = [];
    let offset = 0;
    let final = false;
    for (const item of this.items) {
      const text = item.segment?.text.trim();
      if (text) {
        pieces.push(text);
        segments.push({ start: offset, end: offset + text.length, kind: "progress", order: item.order });
        offset += text.length + 2;
        final = turnEnded || item.segment!.final;
      }
      if (item.rows.length) final = false;
    }
    if (final) segments[segments.length - 1]!.kind = "final";
    const assistantPresentation: AssistantPresentation | undefined = segments.length ? { version: 1, segments, truncated: false } : undefined;
    return { type: "assistant_message" as const, text: pieces.join("\n\n"), ...(assistantPresentation ? { assistantPresentation } : {}) };
  }

  /** The turn's thinking and tool rows as they are saved with the reply: nothing left running. */
  workTrail(): ChatWorkTrailEntry[] {
    return this.recentRows(({ entry, done, startedAt }, order) => ({
      ...entry, order, phase: done ? entry.phase ?? "complete" : "interrupted",
      durationMs: entry.durationMs ?? Math.max(0, Date.now() - startedAt),
    }));
  }

  /** The turn as it stands now, for a window that starts watching midway. */
  live({ text, assistantPresentation } = this.message()): ChatLiveTurnPresentation {
    return boundedLiveTurnPresentation({
      text,
      ...(assistantPresentation ? { assistantPresentation } : {}),
      workTrail: this.recentRows((row, order) => ({
        ...row.entry, ...(row.editDetail ? { edit: undefined, editDetail: row.editDetail } : {}),
        order, id: row.id, ...(row.done ? {} : { startedAt: row.startedAt }),
      }), maxWorkTrailEntries + 1),
      truncated: false,
    });
  }

  /**
   * A picture just made, by AmpleFile's generate_image or by the harness's own
   * tool. The engine carries a tool's words, not what it made, so the Chat's
   * client binds it to the originating call or native item.
   */
  keepImage(callId: string, made: { image?: ChatToolImage; path?: string }): void {
    if (made.image) this.images.set(callId, made.image);
    if (made.path) this.written.add(resolve(this.cwd, made.path));
  }

  /** The streamed input can be shortened. Recover the original before attaching a stored picture. */
  needsImageInput(item: any): boolean {
    return this.images.size > 0 && item.type === "dynamic_tool" && item.status === "completed"
      && item.toolName?.replace(hostToolPrefix, "") === "generate_image" && !imageCallId(item.input);
  }

  /** Files this turn's own file tools wrote, each reported once, as absolute paths. */
  takeWrittenFiles(): string[] {
    const paths = [...this.written];
    this.written.clear();
    return paths;
  }

  private toolRows(item: any): ToolRow[] {
    switch (item.type) {
      case "command_execution": return [{ id: item.id, toolName: "bash", detail: oneLine(item.input) }];
      case "file_search": return [{ id: item.id, toolName: "grep", detail: oneLine(item.pattern) }];
      case "web_search": return [{ id: item.id, toolName: "web_search", toolTitle: "Web search", detail: oneLine((item.patterns ?? []).join(", ")) }];
      case "todo_list": {
        const steps: Array<{ text: string; status: string }> = item.steps ?? [];
        const lines = steps.map(step => `${step.status === "completed" ? "✓" : step.status === "running" ? "◉" : "○"} ${step.text.replace(/\s+/g, " ").trim()}`);
        const detail = lines.join("\n");
        return [{ id: item.id, toolName: "todo_list", toolTitle: "Checklist", detail: detail.length > 4096 ? detail.slice(0, 4095) + "…" : detail }];
      }
      case "file_change": {
        const changes: Array<{ path: string; operation?: string }> = item.changes?.length ? item.changes : item.fileName ? [{ path: item.fileName }] : [];
        const patch: string = typeof item.diffStr === "string" ? item.diffStr : "";
        // Codex builds one Git section per change in the same order as changes.
        const sections = patch.split(/^(?=diff --git )/m);
        return changes.map((change, index) => {
          const path = this.folderPath(change.path);
          const toolName = /add|create|write/i.test(change.operation ?? "") ? "write" : "edit";
          const section = changes.length === 1 ? patch : sections.length === changes.length ? sections[index]! : "";
          // File headers precede the first hunk. Its +/- lines can themselves start with --- or +++.
          const lines = section.split("\n");
          const start = lines.findIndex(line => line.startsWith("@@") || !/^(diff --git |index |--- |\+\+\+ |Index: |===|new file mode |deleted file mode |similarity index |rename (?:from|to) )/.test(line));
          const diff = start < 0 ? "" : lines.slice(start).join("\n");
          const bytes = Buffer.from(diff);
          const truncated = bytes.length > maxChatToolEditDiffBytes;
          const shown = truncated ? new TextDecoder().decode(bytes.subarray(0, maxChatToolEditDiffBytes), { stream: true }) : diff;
          return {
            id: index === 0 ? item.id : `${item.id}:${index}`,
            toolName,
            detail: path,
            writes: isAbsolute(change.path) ? change.path : `${this.cwd}/${change.path}`,
            ...(toolName === "edit" && diff && item.status === "completed" ? { edit: { path, diff: shown, truncated } } : {}),
          };
        });
      }
      case "dynamic_tool": {
        const given: string = item.toolName ?? item.title ?? "tool";
        const own = hostToolPrefix.test(given);
        // A harness's own file and shell tools go by the names the Chat already has words for.
        const known = own ? undefined : harnessToolNames[given.toLowerCase()];
        const name = known ?? given.replace(hostToolPrefix, "");
        return [{ id: item.id, toolName: name, ...(own || known ? {} : { toolTitle: humanize(name) }), detail: oneLine(firstString(item.input)) }];
      }
      default: return [];
    }
  }

  async readEdit(id: string, revision: string, index: number) {
    const item = this.byId.get(id);
    const source = item?.edits;
    if (!source || source.revision !== revision || !item?.rows[index]?.editDetail) return;
    await source.load();
    return item.edits === source ? item.rows[index]?.entry.edit : undefined;
  }

  /** The portable record needs only its retained rows, within its existing evidence budget. */
  async captureEdits() {
    let bytes = 0;
    const attempted = new Set<() => Promise<void>>();
    for (const row of this.recentRows(row => row)) {
      if (bytes >= maxTurnToolEditDiffBytes) break;
      if (!row.entry.edit && row.loadEdit && !attempted.has(row.loadEdit)) {
        attempted.add(row.loadEdit);
        await row.loadEdit();
      }
      if (row.entry.edit) bytes += Buffer.byteLength(row.entry.edit.diff);
    }
  }

  private fileEdits(position: TurnItem, item: any, read: () => Promise<any>) {
    if (position.edits && position.edits.revision === item.updatedAt) return position.edits;
    let fetch: Promise<void> | undefined;
    const load = async () => {
      const full = await read();
      if (full?.type !== "file_change" || full.id !== item.id || full.updatedAt !== item.updatedAt || full.status !== "completed") return;
      for (const [index, tool] of this.toolRows(full).entries()) {
        const row = position.rows[index];
        const edit = parseChatToolEdit(tool.edit);
        if (!row || !edit || row.entry.detail !== edit.path) continue;
        try {
          resolveConnectedFolderPath(this.cwd, edit.path);
          await assertOutsideNestedFolders(this.cwd, edit.path);
        } catch { continue; }
        if (position.edits === source) row.entry.edit = edit;
      }
    };
    const source = { revision: item.updatedAt as string, load: () => fetch ??= load().catch(() => { fetch = undefined; }) };
    return source;
  }

  private readonly children = new Map<string, ChatChild>();

  childUpdated(row: any, ordinal?: number): EngineTurnEvent[] {
    const id = row.subagentId ?? row.id;
    const prior = this.children.get(id);
    // The turn item supplies chronology. The subagent projection owns its live state.
    const child = row.type === "subagent" && prior ? prior : engineChild(row, prior);
    if (!child) return [];
    this.children.set(id, child);
    const key = `subagent:${id}`;
    const position = this.place({ id: key, ordinal });
    const phase = ended(child.status);
    position.rows = [{ id: key, startedAt: child.startedAt ?? Date.now(), done: !activeChild(child.status),
      entry: { kind: "tool", toolName: "subagent", text: childStatusLabels[child.status], child, phase,
        ...(child.startedAt !== null && child.completedAt !== null ? { durationMs: Math.max(0, child.completedAt - child.startedAt) } : {}) } }];
    const presentation = this.live();
    return [{ type: "turn_snapshot", running: true, presentation, text: presentation.text }];
  }

  /** The Chat events one engine item update becomes, in order. */
  apply(item: any, now = Date.now(), readDetail?: () => Promise<any>): EngineTurnEvent[] {
    this.reordered = false;
    if (item.type === "subagent") return this.childUpdated(item, item.ordinal);
    const events = this.applyItem(item, now, readDetail);
    if (this.reordered) {
      const message = this.message();
      const presentation = this.live(message);
      events.push(message);
      events.push({ type: "turn_snapshot", running: true, text: presentation.text, presentation });
    }
    return events;
  }

  private applyItem(item: any, now: number, readDetail?: () => Promise<any>): EngineTurnEvent[] {
    // The engine's own note that the folder is ready is not the Worker's work.
    if (item.title === "Workspace ready" || item.input === "Preparing workspace") return [];
    const startedAt = time(item.startedAt) ?? now;
    const out: EngineTurnEvent[] = [];

    if (item.type === "assistant_message") {
      const position = this.place(item);
      const segment = position.segment ??= { text: "", final: false };
      const whole: string = item.text ?? "";
      segment.final = item.phase === "final_answer";
      const rewritten = !whole.startsWith(segment.text);
      const added = rewritten ? "" : whole.slice(segment.text.length);
      if (added) {
        const lead = !segment.text && this.nonblankSegments ? "\n\n" : "";
        out.push({ type: "assistant_delta", text: lead + added, order: position.order });
      }
      const hasText = /\S/.test(whole);
      if (hasText !== /\S/.test(segment.text)) this.nonblankSegments += hasText ? 1 : -1;
      segment.text = whole;
      if (!this.lastTextItem || position.order > this.lastTextItem.order) this.lastTextItem = position;
      if (!this.reordered && (rewritten || !item.streaming || position !== this.lastTextItem)) out.push(this.message());
      return out;
    }

    if (item.type === "reasoning") {
      const position = this.place(item);
      let row = position.rows[0];
      const whole: string = item.text ?? "";
      const phase = item.streaming ? "streaming" : ended(item.status);
      const done = phase !== "streaming" && phase !== "running";
      // A rewritten thought starts again at its original place and time, even after completion.
      const restart = !row || !whole.startsWith(row.entry.text) || (row.done && !done);
      if (!row) {
        row = { id: `thinking:${item.id}`, entry: { kind: "thinking", text: "" }, startedAt, done };
        position.rows.push(row);
      }
      const base = { type: "assistant_thinking" as const, workTrailId: row.id, order: position.order, startedAt: row.startedAt };
      if (restart) out.push({ ...base, thinkingPhase: "start" });
      const added = restart ? whole : whole.slice(row.entry.text.length);
      if (added) out.push({ ...base, thinkingPhase: "delta", text: added });
      row.done = done;
      row.entry = { kind: "thinking", text: whole, phase };
      if (done) {
        row.entry.durationMs = Math.max(0, (time(item.completedAt) ?? now) - row.startedAt);
        out.push({ ...base, thinkingPhase: "end", phase, durationMs: row.entry.durationMs });
      }
      return out;
    }

    // The process can finish normally and still report that its command failed.
    const commandFailed = item.type === "command_execution" && item.status === "completed"
      && (typeof item.exitCode === "number" ? item.exitCode !== 0 : item.outputIndicatesFailure === true);
    const phase = commandFailed ? "error" : ended(item.status);
    const tools = this.toolRows(item);
    if (!tools.length) {
      if (this.byId.get(item.id)?.rows.length) this.place(item, 0);
      return out;
    }
    const position = this.place(item, tools.length);
    const previousEdits = position.edits;
    position.edits = readDetail && item.type === "file_change" && phase === "complete" && !item.diffStr && typeof item.updatedAt === "string"
      ? this.fileEdits(position, item, readDetail) : undefined;
    for (const [index, tool] of tools.entries()) {
      let row = position.rows[index];
      if (!row) {
        row = { id: `tool:${tool.id}`, entry: { kind: "tool", text: "", toolName: tool.toolName }, startedAt, done: false };
        position.rows[index] = row;
      }
      row.editDetail = undefined;
      row.loadEdit = undefined;
      if (position.edits && tool.toolName === "edit" && isPortableEditPath(tool.detail)) {
        row.editDetail = { path: tool.detail, query: new URLSearchParams({ liveEdit: item.id, revision: position.edits.revision, step: String(index) }).toString() };
        row.loadEdit = position.edits.load;
        if (previousEdits === position.edits && row.entry.detail === tool.detail) tool.edit = row.entry.edit;
      }
      const label = tool.toolTitle ?? humanize(tool.toolName);
      const message = `${label} ${phase === "running" ? "running" : phase === "error" ? "failed" : phase === "interrupted" ? "interrupted" : "finished"}`;
      const alreadyWritten = row.done && row.entry.phase === "complete" && row.entry.detail === tool.detail;
      const image = tool.toolName === "generate_image" && phase === "complete" ? row.entry.image : undefined;
      row.done = phase !== "running";
      row.entry = {
        kind: "tool", toolName: tool.toolName, text: message, phase,
        ...(image ? { image } : {}),
        ...(tool.toolTitle ? { toolTitle: tool.toolTitle } : {}),
        ...(tool.detail ? { detail: tool.detail } : {}),
        ...(tool.edit ? { edit: tool.edit } : {}),
      };
      if (phase === "complete" && tool.toolName === "generate_image" && this.images.size) {
        const key = item.toolName === harnessImageTool ? item.id : imageCallId(item.input);
        const image = key && this.images.get(key);
        if (image) {
          row.entry.image = image;
          this.images.delete(key);
        }
      }
      if (phase !== "running") {
        row.entry.durationMs = Math.max(0, (time(item.completedAt) ?? now) - row.startedAt);
        if (!alreadyWritten && phase === "complete" && tool.writes) this.written.add(tool.writes);
      }
      out.push({
        type: "tool", toolCallId: tool.id, toolName: tool.toolName, message, phase, workTrailId: row.id, order: position.order + index,
        ...(tool.toolTitle ? { toolTitle: tool.toolTitle } : {}),
        ...(tool.detail ? { detail: tool.detail } : {}),
        ...(row.entry.durationMs !== undefined ? { durationMs: row.entry.durationMs } : {}),
        ...(tool.edit && !row.editDetail ? { edit: tool.edit } : {}),
        ...(row.entry.image ? { image: row.entry.image } : {}),
        ...(row.editDetail ? { editDetail: row.editDetail } : {}),
      });
    }
    return out;
  }
}

export function engineRunEnded(status: string | undefined): boolean {
  return status !== undefined && ["completed", "interrupted", "failed", "cancelled", "rolled_back"].includes(status);
}

/** Control records for the dispatched message. Run ids are optional on event envelopes. */
export class EngineRun {
  run: any;
  private nodes = new Set<string>();
  private turns = new Map<string, any>();
  private providerThreads = new Map<string, any>();
  private sessions = new Map<string, any>();
  private failures = new Map<string, any>();
  private background = new Set<string>();
  private subagents = new Set<string>();
  private compaction: any;
  private requests = new Map<string, any>();

  private get providerThread() { return this.providerThreads.get(this.run?.providerThreadId); }

  pendingRequests() {
    return [...this.requests.values()].filter(row => this.nodes.has(row.nodeId) && !(this.ended && row.kind === "user_input" && row.responseCapability.type === "live"));
  }

  constructor(readonly messageId: string) {}

  get ended(): boolean {
    return engineRunEnded(this.run?.status);
  }

  get draining(): boolean {
    const pending = this.providerThread?.pendingBackgroundTasks ?? [];
    return this.subagents.size > 0 || this.background.size > 0 ||
      pending.some((task: any) => task.awaited || task.kind === "subagent" || task.kind === "background_task") ||
      [...this.turns.values()].some(turn => this.nodes.has(turn.nodeId) && (turn.status === "pending" || turn.status === "running"));
  }

  get failure() {
    const root = [...this.failures.values()].filter(item => item.nodeId === this.run?.rootNodeId)
      .sort((a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt) || b.ordinal - a.ordinal || b.id.localeCompare(a.id))[0];
    return root?.failure ?? { message: this.sessions.get(this.providerThread?.providerSessionId)?.lastError };
  }

  private rootTurns() {
    return [...this.turns.values()].filter(turn => turn.nodeId === this.run?.rootNodeId && !turn.promptDropped)
      .sort((a, b) => b.ordinal - a.ordinal);
  }

  usage() {
    const root = this.rootTurns();
    const metered = root.filter(turn => !turn.turnTokenUsage?.localCommand);
    if (!metered.length || metered.some(turn => turn.turnTokenUsage?.usageStatus !== "complete")) return null;
    return {
      provider: this.run.providerInstanceId, modelId: metered[0].model ?? metered[0].turnTokenUsage.models?.[0] ?? this.run.modelSelection.model,
      ...(metered.every(turn => Number.isFinite(turn.turnTokenUsage.amountUsd) && turn.turnTokenUsage.amountUsd >= 0)
        ? { amountUsd: metered.reduce((sum, turn) => sum + turn.turnTokenUsage.amountUsd, 0) } : {}),
      inputTokens: metered.reduce((n, turn) => n + turn.turnTokenUsage.inputTokens, 0),
      outputTokens: metered.reduce((n, turn) => n + turn.turnTokenUsage.outputTokens, 0),
    };
  }

  context() {
    const thread = this.providerThread;
    let live;
    for (const turn of this.turns.values()) {
      if (turn.providerThreadId !== this.run?.providerThreadId || !turn.tokenUsage) continue;
      if (!live || Date.parse(turn.tokenUsage.updatedAt) >= Date.parse(live.updatedAt)) live = turn.tokenUsage;
    }
    const usage = live ?? thread?.contextUsage;
    const compacted = this.compaction;
    const newer = compacted && (!usage || Date.parse(compacted.completedAt ?? compacted.updatedAt) > Date.parse(live?.updatedAt ?? thread?.updatedAt));
    if (!newer && !usage) return undefined;
    return { used: newer ? compacted.afterTokenCount ?? null : usage.usedTokens,
      window: live?.maxTokens ?? thread?.contextUsage?.maxTokens ?? null, total: thread?.contextUsage?.totalProcessedTokens ?? null };
  }

  update(type: string, row: any, runId?: string): boolean {
    if ((type === "run.updated" || type === "run.created") && (row.userMessageId === this.messageId || row.id === this.run?.id)) {
      this.run = row;
      if (row.rootNodeId) this.nodes.add(row.rootNodeId);
      return true;
    }
    const owns = this.run && (row.runId ?? runId) === this.run.id;
    const active = ["pending", "running", "waiting"].includes(row.status);
    switch (type) {
      case "node.updated":
        if (owns) this.nodes.add(row.id);
        return Boolean(owns);
      case "provider-thread.updated":
        this.providerThreads.set(row.id, row);
        return false;
      case "provider-session.attached":
      case "provider-session.updated":
        this.sessions.set(row.id, row);
        return false;
      case "provider-session.detached":
        this.sessions.delete(row.providerSessionId);
        return false;
      case "provider-turn.updated":
        this.turns.set(row.id, row);
        return false;
      case "runtime-request.updated":
        if (row.status === "pending") this.requests.set(row.id, row);
        else this.requests.delete(row.id);
        return false;
      case "subagent.updated":
        if (!owns) return false;
        if (active || (row.origin === "app_owned" && ["pending", "claimed"].includes(row.completionDelivery?.state))) this.subagents.add(row.id);
        else this.subagents.delete(row.id);
        return true;
      case "turn-item.updated":
        if (row.type === "compaction" && row.status === "completed" && (row.providerThreadId ? row.providerThreadId === this.run?.providerThreadId : owns)
          && (!this.compaction || row.ordinal >= this.compaction.ordinal)) this.compaction = row;
        if (!owns) return false;
        if (row.type === "error") {
          if (row.status === "failed") this.failures.set(row.id, row);
          else this.failures.delete(row.id);
        }
        if (row.type === "subagent" || (row.type === "dynamic_tool" && row.input?.persistent !== true)) {
          if (active) this.background.add(row.id);
          else this.background.delete(row.id);
        }
        return true;
      default: return false;
    }
  }
}
