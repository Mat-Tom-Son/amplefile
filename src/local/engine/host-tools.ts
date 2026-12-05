/**
 * AmpleFile's tools, served to whichever harness runs a Chat.
 *
 * The AmpleFile Engine forwards each Chat session's tool traffic here with the
 * session's thread id (see scripts/engine-edits.mjs), so one endpoint gives
 * Pi, Codex and Claude Code the same tools and knows which Chat is calling.
 * It speaks the tool protocol's plain request-and-answer form: one JSON
 * request in, one JSON answer out.
 */
import { randomBytes, randomUUID, timingSafeEqual } from "node:crypto";
import { createServer, type IncomingMessage, type Server } from "node:http";
import type { ToolDefinition } from "@earendil-works/pi-coding-agent";

/** What one Chat offers its harness. */
export interface HostToolSession {
  /** The Chat's folder, given to tools as their working directory. */
  cwd: string;
  tools: ToolDefinition<any>[];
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
    const result: any = await tool.execute(randomUUID(), params.arguments ?? {}, signal, undefined, { cwd: session.cwd } as any);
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

export async function startHostToolServer(): Promise<HostToolServer> {
  const token = randomBytes(32).toString("base64url");
  const sessions = new Map<string, HostToolSession>();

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
        reply(200, { jsonrpc: "2.0", id: message.id, result: await answer(sessions.get(String(thread)), message, stopped.signal) });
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
      return () => { if (sessions.get(threadId) === session) sessions.delete(threadId); };
    },
    close: () => new Promise(resolve => {
      server.close(() => resolve());
      server.closeAllConnections();
    }),
  };
}
