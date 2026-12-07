/**
 * The app's connection to the AmpleFile Engine: one JSON object per WebSocket
 * frame. A request gets one answer, or a stream of values each of which the
 * engine expects acknowledged before it sends more.
 */
import { setTimeout as delay } from "node:timers/promises";
import WebSocket from "ws";

interface Pending {
  resolve: (value: unknown) => void;
  reject: (error: Error) => void;
  onValue?: (value: unknown) => void | Promise<void>;
}

export interface EngineStream {
  /** Settles when the engine ends the stream. */
  done: Promise<unknown>;
  /** Tells the engine to stop sending. */
  cancel: () => void;
}

/** What a caller needs of the engine: a request with one answer, and one whose values arrive over time. */
export interface HistoryPage {
  items: Array<{ visibility: string; sourceThreadId: string; item: any }>;
  nextCursor: string | null;
  hasMoreHistory: boolean;
}

export interface EngineConnection {
  call<Result = unknown>(tag: string, payload?: unknown, timeoutMs?: number): Promise<Result>;
  projects(): Promise<Array<{ id: string; workspaceRoot: string }>>;
  historyPage(threadId: string, cursor: string): Promise<HistoryPage>;
  uploadPicture(name: string, mimeType: string, bytes: Buffer, signal: AbortSignal): Promise<unknown>;
  /** A connection to the process that will take the message. A dropped socket can be reopened until that process exits. */
  bindTurn?(): Promise<EngineTurnConnection>;
  stream(tag: string, payload: unknown, onValue: (value: unknown) => void | Promise<void>): EngineStream;
}

export interface EngineTurnConnection {
  rpc: EngineConnection;
  reconnect(): Promise<EngineConnection>;
}

/** The local rows of one run, from its first message through the snapshot cursor.
 * Bounded snapshots can retain request cards from outside their contiguous history window. */
export async function runHistory(rpc: EngineConnection, threadId: string, frame: any, runId: string, messageId: string) {
  const items = new Map<string, any>();
  let foundStart = false;
  const include = (item: any) => {
    if (item.runId !== runId) return;
    if (!items.has(item.id)) items.set(item.id, item);
    if (item.type === "user_message" && item.messageId === messageId) foundStart = true;
  };
  for (const item of frame.projection.turnItems) include(item);
  const visited = new Set<string>();
  let cursor = frame.hasMoreHistory ? frame.historyCursor : null;
  while (cursor && !foundStart && !visited.has(cursor)) {
    visited.add(cursor);
    try {
      const page = await rpc.historyPage(threadId, cursor);
      for (const row of page.items) if (row.visibility === "local" && row.sourceThreadId === threadId) include(row.item);
      cursor = page.hasMoreHistory ? page.nextCursor : null;
    } catch { break; }
  }
  return { complete: foundStart, items: [...items.values()].sort((a, b) => a.ordinal - b.ordinal) };
}

/** Apply each frame before advancing its replay cursor. Verify a live ending at the Engine's high-water mark. */
export async function followEngineThread(connection: EngineTurnConnection, threadId: string,
  apply: (rpc: EngineConnection, frame: any, synchronized: boolean) => boolean | Promise<boolean>) {
  let sequence: number | undefined;
  for (;;) {
    const rpc = connection.rpc;
    let resolve!: (result: "verify" | "done") => void;
    let reject!: (error: unknown) => void;
    const boundary = new Promise<"verify" | "done">((yes, no) => { resolve = yes; reject = no; });
    let synchronized = false;
    let finished = false;
    let applying = Promise.resolve();
    let applyError: unknown;
    const stream = rpc.stream("orchestration.subscribeThread", { threadId, acceptBoundedSnapshot: true, requestCompletionMarker: true,
      ...(sequence === undefined ? {} : { afterSequence: sequence }) }, (frame: any) => {
      applying = applying.then(async () => {
        if (finished || (frame.kind === "event" && sequence !== undefined && frame.sequence <= sequence)) return;
        if (frame.kind === "synchronized") synchronized = true;
        const settled = await apply(rpc, frame, synchronized);
        if (frame.kind === "snapshot") sequence = frame.snapshotSequence;
        if (frame.kind === "event") sequence = frame.sequence;
        if (settled && synchronized) {
          finished = true;
          resolve(frame.kind === "synchronized" ? "done" : "verify");
        }
      }).catch(error => { finished = true; applyError = error; reject(error); });
      return applying;
    });
    try {
      const lost = stream.done.then(() => { throw new EngineDisconnected(); });
      const result = await Promise.race([boundary, lost]);
      if (result === "done") return;
    } catch (error) {
      await applying;
      if (applyError && !(applyError instanceof EngineDisconnected || applyError instanceof EngineTimeout)) throw applyError;
      if (!(error instanceof EngineDisconnected || error instanceof EngineTimeout || error instanceof EngineCallError)) throw error;
      if (error instanceof EngineCallError || applyError instanceof EngineTimeout) {
        sequence = undefined;
        await delay(250);
      }
      connection.rpc = await connection.reconnect();
    } finally {
      finished = true;
      stream.cancel();
    }
  }
}

export class EngineTimeout extends Error {
  constructor() { super("The AmpleFile Engine did not answer in time. Try again."); }
}

/** Reconnecting a bound turn found that its original Engine process has ended. */
export class EngineStopped extends Error {
  constructor() { super("The AmpleFile Engine stopped during this turn."); }
}

export class EngineDisconnected extends Error {
  constructor() { super("The AmpleFile Engine closed the connection."); }
}

/**
 * A request the engine refused. The message is short enough to show a person;
 * `detail` is everything the engine said, for code that must tell refusals apart.
 */
export class EngineCallError extends Error {
  constructor(readonly detail: string) {
    super(readable(detail));
    this.name = "EngineCallError";
  }
}

/** The engine's own words for a refusal, without the structure around them. */
function readable(detail: string): string {
  const said = /"message":"((?:[^"\\]|\\.)+)"/.exec(detail)?.[1];
  let text = detail;
  if (said) {
    try { text = JSON.parse(`"${said}"`); } catch { text = said; }
  }
  return text.length > 600 ? `${text.slice(0, 600)}…` : text;
}

/** Everything the engine said about a failed request. */
export function engineRefusal(error: unknown): string {
  return error instanceof EngineCallError ? error.detail : String(error);
}

export class EngineRpc implements EngineConnection {
  private nextId = 1;
  private readonly pending = new Map<string, Pending>();
  private open = true;

  private constructor(private readonly socket: WebSocket, private readonly origin: string, private readonly token: string) {
    let awaitingReply = false;
    const ping = setInterval(() => {
      if (awaitingReply) return socket.terminate();
      awaitingReply = true;
      this.write({ _tag: "Ping" });
    }, 15_000).unref();
    socket.on("message", data => {
      awaitingReply = false;
      this.receive(String(data));
    });
    // A socket error is followed by its close; the listener keeps it from being thrown.
    socket.on("error", () => undefined);
    socket.on("close", () => {
      clearInterval(ping);
      this.open = false;
      for (const waiter of this.pending.values()) waiter.reject(new EngineDisconnected());
      this.pending.clear();
    });
  }

  static connect(origin: string, token: string): Promise<EngineRpc> {
    return new Promise((resolve, reject) => {
      const socket = new WebSocket(`${origin.replace(/^http/, "ws")}/ws?orchestrationProtocol=2`, { handshakeTimeout: 30_000, headers: { Authorization: `Bearer ${token}` } });
      socket.once("open", () => resolve(new EngineRpc(socket, origin, token)));
      socket.once("error", reject);
      socket.once("unexpected-response", (request, response) => {
        request.destroy();
        reject(new Error(`The AmpleFile Engine refused the connection (HTTP ${response.statusCode}).`));
      });
    });
  }

  /** False once the socket has closed: every request then fails at once. */
  get connected(): boolean {
    return this.open;
  }

  private write(frame: unknown): void {
    if (this.open) this.socket.send(JSON.stringify(frame));
  }

  private async receive(text: string): Promise<void> {
    let frame: { _tag?: string; requestId?: string | number; values?: unknown[]; exit?: { _tag?: string; value?: unknown; cause?: unknown } };
    try {
      frame = JSON.parse(text);
    } catch {
      return;
    }
    const id = frame.requestId === undefined ? undefined : String(frame.requestId);
    const waiter = id === undefined ? undefined : this.pending.get(id);
    if (!id || !waiter) return;
    if (frame._tag === "Chunk") {
      try {
        for (const value of frame.values ?? []) {
          const applied = waiter.onValue?.(value);
          if (applied) await applied;
        }
      } catch (error) {
        // One request's value that its reader cannot take ends that request, not the connection.
        this.pending.delete(id);
        this.write({ _tag: "Interrupt", requestId: frame.requestId });
        waiter.reject(error instanceof Error ? error : new Error(String(error)));
        return;
      }
      if (this.pending.has(id)) this.write({ _tag: "Ack", requestId: frame.requestId });
    } else if (frame._tag === "Exit") {
      this.pending.delete(id);
      if (frame.exit?._tag === "Success") waiter.resolve(frame.exit.value);
      else waiter.reject(new EngineCallError(JSON.stringify(frame.exit?.cause ?? frame.exit) ?? "The AmpleFile Engine refused the request."));
    }
  }

  async projects(): Promise<Array<{ id: string; workspaceRoot: string }>> {
    const response = await fetch(new URL("/api/projects", this.origin), {
      headers: { Authorization: `Bearer ${this.token}`, "x-amplefile-engine-orchestration-protocol": "2" },
      signal: AbortSignal.timeout(60_000), redirect: "error",
    });
    if (!response.ok) throw new Error(`The Engine could not read its projects (HTTP ${response.status}).`);
    return (await response.json()).projects;
  }

  async historyPage(threadId: string, cursor: string): Promise<HistoryPage> {
    const url = new URL(`/api/orchestration/threads/${encodeURIComponent(threadId)}/history`, this.origin);
    url.searchParams.set("cursor", cursor);
    const response = await fetch(url, { headers: { Authorization: `Bearer ${this.token}`, "x-amplefile-engine-orchestration-protocol": "2" },
      signal: AbortSignal.timeout(60_000), redirect: "error" });
    if (!response.ok) throw new Error(`The Engine could not read this Chat’s history (HTTP ${response.status}).`);
    return await response.json() as HistoryPage;
  }

  async uploadPicture(name: string, mimeType: string, bytes: Buffer, signal: AbortSignal) {
    const attachment = { type: "image", name, mimeType, sizeBytes: bytes.length };
    const { attachmentId, relativeUrl } = await this.call<{ attachmentId: string; relativeUrl: string }>("attachments.createUploadUrl", attachment);
    try {
      if (!/^\/api\/attachments\/upload\/(?!\.{1,2}$)[\w.-]+$/.test(relativeUrl)) throw new Error("The Engine returned an invalid picture upload address.");
      const response = await fetch(new URL(relativeUrl, this.origin), { method: "POST", body: new Uint8Array(bytes), headers: { "Content-Type": mimeType },
        signal: AbortSignal.any([signal, AbortSignal.timeout(60_000)]), redirect: "error" });
      if (!response.ok) throw new Error(`The Engine could not attach ${name} (HTTP ${response.status}).`);
      return { ...attachment, id: attachmentId };
    } catch (error) {
      await this.call("attachments.delete", { attachmentId }).catch(() => undefined);
      throw error;
    }
  }

  /** A request with one answer. */
  async call<Result = unknown>(tag: string, payload: unknown = {}, timeoutMs = 60_000): Promise<Result> {
    const request = this.stream(tag, payload, () => {});
    let timer: NodeJS.Timeout | undefined;
    try {
      return await Promise.race([
        request.done as Promise<Result>,
        new Promise<never>((_, reject) => {
          timer = setTimeout(() => {
            reject(new EngineTimeout());
            request.cancel();
          }, timeoutMs);
        }),
      ]);
    } finally { clearTimeout(timer); }
  }

  /** A request whose values arrive over time, until it ends or is cancelled. */
  stream(tag: string, payload: unknown, onValue: (value: unknown) => void | Promise<void>): EngineStream {
    if (!this.open) return { done: Promise.reject(new EngineDisconnected()), cancel: () => undefined };
    const id = String(this.nextId++);
    const done = new Promise<unknown>((resolve, reject) => this.pending.set(id, { resolve, reject, onValue }));
    this.write({ _tag: "Request", id, tag, payload, headers: [] });
    return {
      done,
      cancel: () => {
        const waiter = this.pending.get(id);
        if (!waiter) return;
        this.pending.delete(id);
        waiter.resolve(undefined);
        this.write({ _tag: "Interrupt", requestId: id });
      },
    };
  }

  close(): void {
    this.socket.close();
  }
}
