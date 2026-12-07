/**
 * AmpleFile's tools, served to whichever harness runs a Chat.
 *
 * The AmpleFile Engine forwards calls to its host tool source here with the
 * session's thread id (see scripts/engine-edits.mjs), so one endpoint gives
 * Pi, Codex and Claude Code the same tools and knows which Chat is calling.
 * It speaks the tool protocol's plain request-and-answer form: one JSON
 * request in, one JSON answer out.
 */
import type { ChildAdmission } from "./delegated-tasks.js";
import { randomBytes, timingSafeEqual } from "node:crypto";
import { createServer, type IncomingMessage, type Server } from "node:http";

/** What a tool's call carries besides its arguments. */
export interface HostToolContext {
  signal: AbortSignal;
  /** The stable invocation identity sent by the harness, when executing a Chat tool. */
  callId?: string;
  /** The Chat's folder. */
  cwd: string;
}

export type HostToolContent =
  | { type: "text"; text: string }
  | { type: "image"; data: string; mimeType: string };

export interface HostToolResult {
  content: HostToolContent[];
  /** For AmpleFile's own use (the Chat's view of the step); never sent to the harness. */
  details?: any;
  isError?: boolean;
}

/** One of AmpleFile's tools: its name, what the model is told, a JSON Schema for its arguments, and the call. */
export interface HostTool {
  name: string;
  description: string;
  parameters: Record<string, unknown>;
  execute(params: any, context: HostToolContext): Promise<HostToolResult>;
}

/** What one Chat offers its harness. */
interface HostToolSession {
  /** The Chat's folder, given to tools as their working directory. */
  cwd: string;
  tools: HostTool[];
  ownsDelegation?: (threadId: string, ids: string[], wake: boolean) => boolean;
  reserveChild?: (child: ChildAdmission) => Promise<void>;
  forChild?: (threadId: string, ownerMessageId: string, childPath?: string[]) => HostToolSession | undefined;
}

export interface HostToolServer {
  url: string;
  /** The engine presents this on every forwarded request. */
  token: string;
  /** Offers a Chat's tools to the engine thread that runs it, until the returned function is called. */
  offer(threadId: string, session: HostToolSession): () => void;
  close(): Promise<void>;
}

const PROTOCOL = "2025-06-18";
const MAX_REQUEST_BYTES = 8 * 1024 * 1024;

interface RpcRequest { jsonrpc?: string; id?: string | number | null; method?: string; params?: any }

async function readBody(request: IncomingMessage): Promise<string> {
  const chunks: Buffer[] = [];
  let size = 0;
  for await (const chunk of request) {
    size += chunk.length;
    if (size > MAX_REQUEST_BYTES) throw new Error("The request is too large.");
    chunks.push(chunk);
  }
  return Buffer.concat(chunks).toString("utf8");
}

function sameToken(given: string | undefined, expected: string): boolean {
  const a = Buffer.from(given ?? "");
  const b = Buffer.from(`Bearer ${expected}`);
  return a.length === b.length && timingSafeEqual(a, b);
}

async function callTool(session: HostToolSession, params: any, signal: AbortSignal) {
  const tool = session.tools.find(candidate => candidate.name === params?.name);
  if (!tool) return { content: [{ type: "text", text: `There is no tool named ${String(params?.name)}.` }], isError: true };
  try {
    const result = await tool.execute(params.arguments ?? {}, { signal, cwd: session.cwd });
    return { content: result?.content ?? [], ...(result?.isError ? { isError: true } : {}) };
  } catch (error) {
    // A tool's refusal is the model's to read and act on, not a protocol failure.
    return { content: [{ type: "text", text: error instanceof Error ? error.message : String(error) }], isError: true };
  }
}

async function answer(session: HostToolSession | undefined, message: RpcRequest, signal: AbortSignal): Promise<unknown> {
  switch (message.method) {
    case "initialize":
      return {
        protocolVersion: typeof message.params?.protocolVersion === "string" ? message.params.protocolVersion : PROTOCOL,
        capabilities: { tools: {} },
        serverInfo: { name: "AmpleFile", version: "1" },
      };
    case "ping": return {};
    case "tools/list":
      return { tools: (session?.tools ?? []).map(tool => ({ name: tool.name, description: tool.description, inputSchema: tool.parameters })) };
    case "tools/call":
      if (!session) return { content: [{ type: "text", text: "This Chat is no longer open in AmpleFile." }], isError: true };
      return callTool(session, message.params, signal);
    default:
      throw Object.assign(new Error(`Method not found: ${String(message.method)}`), { code: -32601 });
  }
}

export async function startHostToolServer(childOwner?: (id: string) => Promise<{ threadId: string; messageId: string; childPath?: string[] } | undefined>): Promise<HostToolServer> {
  const token = randomBytes(32).toString("base64url");
  const sessions = new Map<string, HostToolSession>();

  const delegatedSessions = new Map<string, HostToolSession>();

  const server: Server = createServer((request, response) => {
    const reply = (status: number, body?: unknown) => {
      response.writeHead(status, { "content-type": "application/json", "cache-control": "no-store" });
      response.end(body === undefined ? "" : JSON.stringify(body));
    };
    void (async () => {
      if (!sameToken(request.headers.authorization, token)) return reply(401);
      // No stream to open and no session to end: every answer is whole.
      if (request.method !== "POST") return reply(request.method === "DELETE" ? 200 : 405);
      let message: RpcRequest;
      try {
        message = JSON.parse(await readBody(request));
      } catch {
        return reply(400, { jsonrpc: "2.0", id: null, error: { code: -32700, message: "The request is not JSON." } });
      }
      if (message.id === undefined || message.id === null) return reply(202);
      const stopped = new AbortController();
      response.once("close", () => { if (!response.writableEnded) stopped.abort(); });
      const thread = request.headers["x-amplefile-thread"];
      try {
        let session = sessions.get(String(thread));
        if (message.method === "delegation/active") {
          const owner = session ?? delegatedSessions.get(String(thread));
          const { taskIds, wake } = message.params;
          const recorded = Array.isArray(taskIds) && taskIds.length > 0 && owner?.ownsDelegation?.(String(thread), taskIds, wake === true);
          return reply(200, { jsonrpc: "2.0", id: message.id, result: { recorded: Boolean(recorded) } });
        }
        if (message.method === "delegation/reserve") {
          const owner = session ?? delegatedSessions.get(String(thread));
          const child: ChildAdmission = message.params;
          if (!owner?.reserveChild || child?.parentThreadId !== thread) throw new Error("The parent Chat is unavailable.");
          await owner.reserveChild(child);
          delegatedSessions.set(child.threadId, owner);
          return reply(200, { jsonrpc: "2.0", id: message.id, result: { recorded: true } });
        }
        if (!session && childOwner && thread && sessions.size && (message.method === "tools/list" || message.method === "tools/call")) {
          const owner = await childOwner(String(thread)).catch(() => undefined);
          if (owner) session = sessions.get(owner.threadId)?.forChild?.(String(thread), owner.messageId, owner.childPath);
        }
        reply(200, { jsonrpc: "2.0", id: message.id, result: await answer(session, message, stopped.signal) });
      } catch (error) {
        reply(200, { jsonrpc: "2.0", id: message.id, error: { code: (error as { code?: number }).code ?? -32603, message: error instanceof Error ? error.message : String(error) } });
      }
    })();
  });
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const { port } = server.address() as { port: number };

  return {
    url: `http://127.0.0.1:${port}/`,
    token,
    offer(threadId, session) {
      sessions.set(threadId, session);
      return () => {
        if (sessions.get(threadId) === session) sessions.delete(threadId);
        for (const [id, owner] of delegatedSessions) if (owner === session) delegatedSessions.delete(id);
      };
    },
    close: () => new Promise(resolve => {
      server.close(() => resolve());
      server.closeAllConnections();
    }),
  };
}
