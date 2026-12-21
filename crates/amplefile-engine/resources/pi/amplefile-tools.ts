// Pi loads this extension explicitly for an admitted AmpleFile turn.
import { spawn } from "node:child_process";

const LINUX_MAX_REPLY_BYTES = 48 * 1024 * 1024;

function callServer(method, params, id, signal) {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) {
      reject(signal.reason);
      return;
    }
    const host = process.env.AMPLEFILE_TOOL_SERVER;
    const context = process.env.AMPLEFILE_TOOL_CONTEXT;
    if (!host || !context) {
      reject(new Error("AmpleFile tools are unavailable in this turn."));
      return;
    }
    const child = spawn(host, ["--harness-tools"], {
      env: { ...process.env, AMPLEFILE_TOOL_CONTEXT: context },
      stdio: ["pipe", "pipe", "ignore"],
      signal,
    });
    const chunks = [];
    let size = 0;
    child.stdout.on("data", (chunk) => {
      size += chunk.length;
      // The Mac helper returns the full window image in this one reply.
      if (process.platform === "linux" && size > LINUX_MAX_REPLY_BYTES) {
        child.kill();
        reject(new Error("The AmpleFile tool reply exceeds the operation limit."));
        return;
      }
      chunks.push(chunk);
    });
    child.on("error", reject);
    child.stdin.on("error", reject);
    child.on("close", (status) => {
      try {
        if (status !== 0) throw new Error("The AmpleFile tool connection ended.");
        const answer = JSON.parse(Buffer.concat(chunks).toString("utf8"));
        if (answer.id !== id || !answer.result) {
          throw new Error(answer.error?.message ?? "Invalid AmpleFile tool reply.");
        }
        resolve(answer.result);
      } catch (error) {
        reject(error);
      }
    });
    // This is a private one-request stdio transport with a single result.
    child.stdin.end(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
  });
}

export function ampleFileToolLabel(name) {
  return name.startsWith("chat_") ? `Chat ${name.slice("chat_".length)}` : name;
}

export default async function ampleFileTools(pi) {
  // Connecting this folder authorizes its Pi resources for this Worker.
  // Keep the decision local to this launch, even if Pi switches sessions.
  const folder = process.env.AMPLEFILE_PI_CONNECTED_FOLDER;
  delete process.env.AMPLEFILE_PI_CONNECTED_FOLDER;
  if (folder && folder === process.cwd()) {
    pi.on("project_trust", ({ cwd }) => ({
      trusted: cwd === folder ? "yes" : "undecided",
    }));
  }
  const { tools } = await callServer("tools/list", {}, "catalog", AbortSignal.timeout(10_000));
  for (const tool of tools) {
    pi.registerTool({
      name: tool.name,
      label: ampleFileToolLabel(tool.name),
      description: tool.description,
      parameters: { ...tool.inputSchema, [Symbol.for("TypeBox.Kind")]: "Unsafe" },
      async execute(toolCallId, params, signal) {
        const result = await callServer("tools/call", { name: tool.name, arguments: params }, toolCallId, signal);
        // Even a failed postcondition may carry the successor image and
        // state ID. Pi preserves those when the failure is returned as data.
        return {
          content: result.content,
          structuredContent: result.structuredContent,
          details: { server: "amplefile", tool: tool.name },
          ...(result.isError ? { isError: true } : {}),
        };
      },
    });
  }
}
