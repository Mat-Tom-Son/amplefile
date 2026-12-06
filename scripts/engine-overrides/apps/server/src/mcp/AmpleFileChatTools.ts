// The engine owns delegation. Host tools are a per-request source on the same
// MCP transport, so authentication, discovery and proxy calls keep T3's scope.
import { callAmpleFileHost } from "../AmpleFileHost.ts";
import { ThreadId } from "@t3tools/contracts";
import * as Effect from "effect/Effect";
import * as Schema from "effect/Schema";
import { McpSchema, McpServer } from "effect/ai";
import * as ThreadManagement from "../orchestration-v2/ThreadManagementService.ts";
import { McpInvocationContext } from "./McpInvocationContext.ts";

export const chatTools = new Set([
  "orchestrator_capabilities", "delegate_task", "task_status", "task_cancel",
  "amplefile_engine_thread_read", "amplefile_engine_thread_send", "amplefile_engine_thread_wait",
  "amplefile_engine_pending_request", "amplefile_engine_background_wait",
  "tool_search", "tool_call",
]);

const hostRequest = Effect.fn("AmpleFile.hostTools")(function* (method: string, params: unknown) {
  const { thread } = yield* McpInvocationContext;
  if (!thread) return yield* new McpSchema.InvalidParams({ message: "No active Chat." });
  return yield* callAmpleFileHost(thread.threadId, method, params).pipe(
    Effect.mapError(() => new McpSchema.InternalError({ message: "AmpleFile could not answer the tool request." })),
  );
});

export const hostToolList = hostRequest("tools/list", {}).pipe(
  Effect.map(reply => Schema.decodeUnknownSync(Schema.Array(McpSchema.Tool))(reply.tools)),
);
export const hostTools = McpServer.toolSource({
  list: hostToolList,
  owns: name => !chatTools.has(name),
  call: (name, args) => hostRequest("tools/call", { name, arguments: args }).pipe(
    Effect.map(result => Schema.decodeUnknownSync(McpSchema.CallToolResult)(result))),
});

// Apply to the resolved tool, including a call through Antigravity's tool_call.
export const localChildren = McpServer.middleware(Effect.gen(function* () {
  const threads = yield* ThreadManagement.ThreadManagementService;
  const scopeChild: McpServer.middleware.Fn<never, McpSchema.McpErrorBase, McpInvocationContext> = Effect.fn("AmpleFile.scopeChild")(function* (effect, { method, target, payload }) {
    if (method === "tools/call" && chatTools.has(target)) {
      const { thread } = yield* McpInvocationContext;
      const args = (payload as { arguments?: Record<string, unknown> })?.arguments;
      if (!thread || args?.environmentId !== undefined) return yield* new McpSchema.InvalidParams({ message: "Choose a local child Chat." });
      if (target === "amplefile_engine_thread_send" && (!args?.threadId || args.threadId === thread.threadId))
        return yield* new McpSchema.InvalidParams({ message: "Choose a child to message." });
      if (typeof args?.threadId === "string" && args.threadId !== thread.threadId) {
        const child = yield* threads.getThreadShell(ThreadId.make(args.threadId)).pipe(Effect.orElseSucceed(() => null));
        if (child?.lineage.parentThreadId !== thread.threadId || child.lineage.relationshipToParent !== "subagent")
          return yield* new McpSchema.InvalidParams({ message: "Choose a child of this Chat." });
      }
    }
    return yield* effect;
  });
  return scopeChild;
}), { global: true });
