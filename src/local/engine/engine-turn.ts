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

interface TurnItem {
  id: string;
  ordinal: number;
  /** The first display order this item occupies. A multi-file edit occupies one per file. */
  order: number;
  width: number;
  rows: Row[];
  segment?: { text: string; final: boolean };
}

interface Row { id: string; entry: ChatWorkTrailEntry; startedAt: number; done: boolean }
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

  private recentRows<T>(project: (row: Row, order: number) => T): T[] {
    const rows: T[] = [];
    for (let i = this.items.length - 1; i >= 0 && rows.length < maxWorkTrailEntries; i--) {
      const item = this.items[i]!;
      for (let j = item.rows.length - 1; j >= 0 && rows.length < maxWorkTrailEntries; j--) {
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
      workTrail: this.recentRows((row, order) => ({ ...row.entry, order, id: row.id, ...(row.done ? {} : { startedAt: row.startedAt }) })),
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
      const message = this.message();
      const presentation = this.live(message);
      if (message.text) events.push(message);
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
      const position = this.place(item);
      const segment = position.segment ??= { text: "", final: false };
      const whole: string = item.text ?? "";
      if (item.phase) segment.final = item.phase === "final_answer";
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
      if (!this.reordered && (!item.streaming || rewritten || position !== this.lastTextItem) && hasText) out.push(this.message());
      return out;
    }

    if (item.type === "reasoning") {
      const position = this.place(item);
      let row = position.rows[0];
      const whole: string = item.text ?? "";
      if (!row) {
        row = { id: `thinking:${item.id}`, entry: { kind: "thinking", text: "" }, startedAt, done: false };
        position.rows.push(row);
        out.push({ type: "assistant_thinking", thinkingPhase: "start", workTrailId: row.id, order: position.order, startedAt });
      }
      if (row.done) return out;
      const added = whole.startsWith(row.entry.text) ? whole.slice(row.entry.text.length) : "";
      row.entry.text = whole;
      if (added) out.push({ type: "assistant_thinking", thinkingPhase: "delta", text: added, workTrailId: row.id, order: position.order, startedAt: row.startedAt });
      if (!item.streaming && ended(item.status) !== "running") {
        row.done = true;
        row.entry.phase = ended(item.status);
        row.entry.durationMs = Math.max(0, (time(item.completedAt) ?? now) - row.startedAt);
        out.push({ type: "assistant_thinking", thinkingPhase: "end", workTrailId: row.id, order: position.order, startedAt: row.startedAt, durationMs: row.entry.durationMs });
      }
      return out;
    }

    const phase = ended(item.status);
    const tools = this.toolRows(item);
    if (!tools.length) return out;
    const position = this.place(item, tools.length);
    for (const [index, tool] of tools.entries()) {
      let row = position.rows[index];
      if (row?.done) continue;
      if (!row) {
        row = { id: `tool:${tool.id}`, entry: { kind: "tool", text: "", toolName: tool.toolName }, startedAt, done: false };
        position.rows[index] = row;
      }
      const label = tool.toolTitle ?? humanize(tool.toolName);
      const message = `${label} ${phase === "running" ? "running" : phase === "error" ? "failed" : phase === "interrupted" ? "interrupted" : "finished"}`;
      row.entry = {
        ...row.entry, text: message, phase,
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
        row.done = true;
        row.entry.durationMs = Math.max(0, (time(item.completedAt) ?? now) - row.startedAt);
        if (phase === "complete" && tool.writes) this.written.add(tool.writes);
      }
      out.push({
        type: "tool", toolCallId: tool.id, toolName: tool.toolName, message, phase, workTrailId: row.id, order: position.order + index,
        ...(tool.toolTitle ? { toolTitle: tool.toolTitle } : {}),
        ...(tool.detail ? { detail: tool.detail } : {}),
        ...(row.entry.durationMs !== undefined ? { durationMs: row.entry.durationMs } : {}),
        ...(tool.edit ? { edit: tool.edit } : {}),
        ...(row.entry.image ? { image: row.entry.image } : {}),
      });
    }
    return out;
  }
}
