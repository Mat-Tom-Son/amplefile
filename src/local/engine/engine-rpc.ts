/**
 * The app's connection to the AmpleFile Engine: one JSON object per WebSocket
 * frame. A request gets one answer, or a stream of values each of which the
 * engine expects acknowledged before it sends more.
 */
import WebSocket from "ws";

interface Pending {
  resolve: (value: unknown) => void;
  reject: (error: Error) => void;
  onValue?: (value: unknown) => void;
}

export interface EngineStream {
  /** Settles when the engine ends the stream. */
  done: Promise<unknown>;
  /** Tells the engine to stop sending. */
  cancel: () => void;
}

/** What a caller needs of the engine: a request with one answer, and one whose values arrive over time. */
export interface EngineConnection {
  call<Result = unknown>(tag: string, payload?: unknown): Promise<Result>;
  /** A connection to the process that will take the message. A dropped socket can be reopened until that process exits. */
  bindTurn?(): Promise<EngineTurnConnection>;
  stream(tag: string, payload: unknown, onValue: (value: unknown) => void): EngineStream;
}

export interface EngineTurnConnection {
  rpc: EngineConnection;
  reconnect(): Promise<EngineConnection>;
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

  private constructor(private readonly socket: WebSocket) {
    socket.on("message", data => this.receive(String(data)));
    // A socket error is followed by its close; the listener keeps it from being thrown.
    socket.on("error", () => undefined);
    socket.on("close", () => {
      this.open = false;
      for (const waiter of this.pending.values()) waiter.reject(new EngineDisconnected());
      this.pending.clear();
    });
  }

  static connect(origin: string, token: string): Promise<EngineRpc> {
    return new Promise((resolve, reject) => {
      const socket = new WebSocket(`${origin.replace(/^http/, "ws")}/ws?orchestrationProtocol=2`, { handshakeTimeout: 30_000, headers: { Authorization: `Bearer ${token}` } });
      socket.once("open", () => resolve(new EngineRpc(socket)));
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

  private receive(text: string): void {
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
        for (const value of frame.values ?? []) waiter.onValue?.(value);
      } catch (error) {
        // One request's value that its reader cannot take ends that request, not the connection.
        this.pending.delete(id);
        this.write({ _tag: "Interrupt", requestId: frame.requestId });
        waiter.reject(error instanceof Error ? error : new Error(String(error)));
        return;
      }
      this.write({ _tag: "Ack", requestId: frame.requestId });
    } else if (frame._tag === "Exit") {
      this.pending.delete(id);
      if (frame.exit?._tag === "Success") waiter.resolve(frame.exit.value);
      else waiter.reject(new EngineCallError(JSON.stringify(frame.exit?.cause ?? frame.exit) ?? "The AmpleFile Engine refused the request."));
    }
  }

  /** A request with one answer. */
  async call<Result = unknown>(tag: string, payload: unknown = {}, timeoutMs?: number): Promise<Result> {
    const request = this.stream(tag, payload, () => {});
    if (timeoutMs === undefined) return request.done as Promise<Result>;
    let timer: NodeJS.Timeout | undefined;
    try {
      return await Promise.race([
        request.done as Promise<Result>,
        new Promise<never>((_, reject) => {
          timer = setTimeout(() => {
            request.cancel();
            reject(new Error("The AmpleFile Engine did not answer in time. Try again."));
          }, timeoutMs);
        }),
      ]);
    } finally { clearTimeout(timer); }
  }

  /** A request whose values arrive over time, until it ends or is cancelled. */
  stream(tag: string, payload: unknown, onValue: (value: unknown) => void): EngineStream {
    if (!this.open) return { done: Promise.reject(new EngineDisconnected()), cancel: () => undefined };
    const id = String(this.nextId++);
    const done = new Promise<unknown>((resolve, reject) => this.pending.set(id, { resolve, reject, onValue }));
    this.write({ _tag: "Request", id, tag, payload, headers: [] });
    return {
      done,
      cancel: () => {
        if (!this.pending.delete(id)) return;
        this.write({ _tag: "Interrupt", requestId: id });
      },
    };
  }

  close(): void {
    this.socket.close();
  }
}
