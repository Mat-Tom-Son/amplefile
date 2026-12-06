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
import { isAbsolute, relative, resolve } from "node:path";
import { boundedLiveTurnPresentation } from "../agent/turn-live-presentation.js";
import { maxChatToolEditDiffBytes } from "../../shared/chat-presentation.js";
import type { AssistantPresentation, ChatLiveTurnPresentation, ChatToolEdit, ChatToolImage, ChatWorkTrailEntry } from "../../shared/chat-presentation.js";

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
  image?: ChatToolImage;
}

interface Segment { itemId: string; order: number; text: string; final: boolean }
interface Row { id: string; entry: ChatWorkTrailEntry; startedAt: number; done: boolean }
interface ToolRow { id: string; toolName: string; toolTitle?: string; detail?: string; edit?: ChatToolEdit; writes?: string }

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
  private readonly positions = new Map<string, { ordinal: number; parts: string[] }>();
  private readonly orders = new Map<string, number>();
  private readonly segments: Segment[] = [];
  private readonly rows = new Map<string, Row>();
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
  private place(item: { id: string; ordinal?: number }, parts: string[]): void {
    const prior = this.positions.get(item.id);
    const ordinal = item.ordinal ?? prior?.ordinal ?? this.positions.size;
    if (prior && prior.ordinal === ordinal && prior.parts.length === parts.length && prior.parts.every((id, i) => id === parts[i])) return;
    for (const id of prior?.parts ?? []) {
      if (parts.includes(id)) continue;
      this.orders.delete(id);
      this.rows.delete(id);
      this.reordered = true;
    }
    this.positions.set(item.id, { ordinal, parts });
    const sorted = [...this.positions].sort(([a, left], [b, right]) => left.ordinal - right.ordinal || (a < b ? -1 : a > b ? 1 : 0));
    let order = 0;
    for (const [, position] of sorted) {
      for (const part of position.parts) {
        const previous = this.orders.get(part);
        if (previous !== undefined && previous !== order) this.reordered = true;
        this.orders.set(part, order);
        const row = this.rows.get(part);
        if (row) row.entry.order = order;
        order++;
      }
    }
    for (const segment of this.segments) segment.order = this.orders.get(segment.itemId)!;
    this.segments.sort((a, b) => a.order - b.order);
  }

  private orderedRows() {
    return [...this.rows.values()].sort((a, b) => a.entry.order! - b.entry.order!).slice(-maxWorkTrailEntries);
  }

  /** The reply so far: every piece of text the turn wrote, in order. */
  text(): string {
    return this.segments.map(segment => segment.text.trim()).filter(Boolean).join("\n\n");
  }

  /** Where each piece of the reply starts and ends, and whether it is the answer or a note along the way. */
  presentation(turnEnded = false): AssistantPresentation | undefined {
    const written = this.segments.filter(segment => segment.text.trim());
    if (!written.length) return undefined;
    const lastRowOrder = Math.max(-1, ...[...this.rows.values()].map(row => row.entry.order ?? -1));
    let offset = 0;
    const segments = written.map((segment, index) => {
      const length = segment.text.trim().length;
      const answer = index === written.length - 1 && segment.order > lastRowOrder && (segment.final || turnEnded);
      const entry = { start: offset, end: offset + length, kind: answer ? "final" as const : "progress" as const, order: segment.order };
      offset = entry.end + 2;
      return entry;
    });
    return { version: 1, segments, truncated: false };
  }

  /** The turn's thinking and tool rows as they are saved with the reply: nothing left running. */
  workTrail(): ChatWorkTrailEntry[] {
    return this.orderedRows().map(({ entry, done, startedAt }) => ({
      ...entry, phase: done ? entry.phase ?? "complete" : "interrupted",
      durationMs: entry.durationMs ?? Math.max(0, Date.now() - startedAt),
    }));
  }

  /** The turn as it stands now, for a window that starts watching midway. */
  live(): ChatLiveTurnPresentation {
    const presentation = this.presentation();
    return boundedLiveTurnPresentation({
      text: this.text(),
      ...(presentation ? { assistantPresentation: presentation } : {}),
      workTrail: this.orderedRows().map(row => ({ ...row.entry, id: row.id, ...(row.done ? {} : { startedAt: row.startedAt }) })),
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

  private message(turnEnded = false): EngineTurnEvent {
    const presentation = this.presentation(turnEnded);
    return { type: "assistant_message", text: this.text(), ...(presentation ? { assistantPresentation: presentation } : {}) };
  }

  /** The event that closes a finished turn's reply, if it wrote one. */
  finish(): EngineTurnEvent | undefined {
    return this.text() ? this.message(true) : undefined;
  }

  private toolRows(item: any): ToolRow[] {
    switch (item.type) {
      case "command_execution": return [{ id: item.id, toolName: "bash", detail: oneLine(item.input) }];
      case "file_search": return [{ id: item.id, toolName: "grep", detail: oneLine(item.pattern) }];
      case "web_search": return [{ id: item.id, toolName: "web_search", toolTitle: "Web search", detail: oneLine((item.patterns ?? []).join(", ")) }];
      case "todo_list": return [{ id: item.id, toolName: "checklist", toolTitle: "Checklist" }];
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

  /** The Chat events one engine item update becomes, in order. */
  apply(item: any, now = Date.now()): EngineTurnEvent[] {
    this.reordered = false;
    const events = this.applyItem(item, now);
    if (this.reordered) {
      const presentation = this.live();
      if (presentation.text && !events.some(event => event.type === "assistant_message")) events.push(this.message());
      events.push({ type: "turn_snapshot", running: true, text: presentation.text, presentation });
    }
    return events;
  }

  private applyItem(item: any, now: number): EngineTurnEvent[] {
    // The engine's own note that the folder is ready is not the Worker's work.
    if (item.title === "Workspace ready" || item.input === "Preparing workspace") return [];
    const startedAt = time(item.startedAt) ?? now;
    const out: EngineTurnEvent[] = [];

    if (item.type === "assistant_message") {
      this.place(item, [item.id]);
      const whole: string = item.text ?? "";
      let segment = this.segments.find(entry => entry.itemId === item.id);
      if (!segment) {
        segment = { itemId: item.id, order: this.orders.get(item.id)!, text: "", final: false };
        this.segments.push(segment);
        this.segments.sort((a, b) => a.order - b.order);
      }
      if (item.phase) segment.final = item.phase === "final_answer";
      // The engine sends the whole text so far; the Chat wants what is new.
      const added = whole.startsWith(segment.text) ? whole.slice(segment.text.length) : "";
      const lead = !segment.text && added && this.segments.some(other => other !== segment && other.text.trim()) ? "\n\n" : "";
      const rewritten = !whole.startsWith(segment.text);
      segment.text = whole;
      if (added) out.push({ type: "assistant_delta", text: `${lead}${added}`, order: segment.order });
      if ((!item.streaming || rewritten || segment !== this.segments.at(-1)) && whole.trim()) out.push(this.message());
      return out;
    }

    if (item.type === "reasoning") {
      this.place(item, [item.id]);
      let row = this.rows.get(item.id);
      const whole: string = item.text ?? "";
      if (!row) {
        row = { id: `thinking:${item.id}`, entry: { kind: "thinking", text: "", order: this.orders.get(item.id)! }, startedAt, done: false };
        this.rows.set(item.id, row);
        out.push({ type: "assistant_thinking", thinkingPhase: "start", workTrailId: row.id, order: row.entry.order, startedAt });
      }
      if (row.done) return out;
      const added = whole.startsWith(row.entry.text) ? whole.slice(row.entry.text.length) : "";
      row.entry.text = whole;
      if (added) out.push({ type: "assistant_thinking", thinkingPhase: "delta", text: added, workTrailId: row.id, order: row.entry.order, startedAt: row.startedAt });
      if (!item.streaming && ended(item.status) !== "running") {
        row.done = true;
        row.entry.phase = ended(item.status);
        row.entry.durationMs = Math.max(0, (time(item.completedAt) ?? now) - row.startedAt);
        out.push({ type: "assistant_thinking", thinkingPhase: "end", workTrailId: row.id, order: row.entry.order, startedAt: row.startedAt, durationMs: row.entry.durationMs });
      }
      return out;
    }

    const phase = ended(item.status);
    const tools = this.toolRows(item);
    if (tools.length) this.place(item, tools.map(tool => tool.id));
    for (const tool of tools) {
      let row = this.rows.get(tool.id);
      if (row?.done) continue;
      if (!row) {
        row = { id: `tool:${tool.id}`, entry: { kind: "tool", text: "", toolName: tool.toolName, order: this.orders.get(tool.id)! }, startedAt, done: false };
        this.rows.set(tool.id, row);
      }
      const label = tool.toolTitle ?? humanize(tool.toolName);
      const message = `${label} ${phase === "running" ? "running" : phase === "error" ? "failed" : phase === "interrupted" ? "interrupted" : "finished"}`;
      row.entry = {
        ...row.entry, text: message, phase,
        ...(tool.toolTitle ? { toolTitle: tool.toolTitle } : {}),
        ...(tool.detail ? { detail: tool.detail } : {}),
        ...(tool.edit ? { edit: tool.edit } : {}),
      };
      const imageKey = item.toolName === harnessImageTool ? item.id : imageCallId(item.input);
      const image = phase === "complete" && tool.toolName === "generate_image" && imageKey ? this.images.get(imageKey) : undefined;
      if (image && imageKey) this.images.delete(imageKey);
      if (image) row.entry.image = image;
      if (phase !== "running") {
        row.done = true;
        row.entry.durationMs = Math.max(0, (time(item.completedAt) ?? now) - row.startedAt);
        if (phase === "complete" && tool.writes) this.written.add(tool.writes);
      }
      out.push({
        type: "tool", toolCallId: tool.id, toolName: tool.toolName, message, phase, workTrailId: row.id, order: row.entry.order,
        ...(tool.toolTitle ? { toolTitle: tool.toolTitle } : {}),
        ...(tool.detail ? { detail: tool.detail } : {}),
        ...(row.entry.durationMs !== undefined ? { durationMs: row.entry.durationMs } : {}),
        ...(tool.edit ? { edit: tool.edit } : {}),
        ...(image ? { image } : {}),
      });
    }
    return out;
  }
}
