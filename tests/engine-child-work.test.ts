import assert from "node:assert/strict";
import test from "node:test";
import { earlierChildWork, readChildWork } from "../src/local/engine/child-work.js";
import { chatThreadSummary } from "../src/local/api/chat-children.js";
import type { LocalApiState } from "../src/local/api/state.js";
import { engineThreadId } from "../src/local/engine/engine-conversation-client.js";
import type { EngineConnection } from "../src/local/engine/engine-rpc.js";

test("a native child opens its role and transcript, and earlier pages contain only that child's work", async () => {
  const agent = { id: "node", threadId: "root", childThreadId: "sub", origin: "provider_native", title: "Inspect",
    providerInstanceId: "antigravity", model: "requested", executedModel: "actual", status: "completed" };
  const rpc = {
    async call(tag: string, input: { threadId: string; childTaskId?: string }) {
      if (tag === "orchestration.getNativeChildWork") {
        assert.equal(input.threadId, "sub");
        return { children: [{ conversationId: "nested", role: "Reviewer", prompt: "Read the notes.", truncated: true,
          steps: [{ index: 4, type: "TOOL_CALL", status: "DONE", toolCalls: [{ name: "read", input: "notes.txt" }], text: null }] }] };
      }
      assert.equal(tag, "orchestration.getThreadProjection");
      if (input.threadId === "root") return { subagents: [agent] };
      assert.equal(input.threadId, "sub");
      return { thread: { lineage: { parentThreadId: "root", relationshipToParent: "subagent" } },
        historyCursor: "older", turnItems: [], runtimeRequests: [], subagents: [] };
    },
    async historyPage(threadId: string, cursor: string) {
      assert.deepEqual([threadId, cursor], ["sub", "older"]);
      return { hasMoreHistory: false, nextCursor: null, items: ["sub", "sibling"].map(sourceThreadId => ({
        sourceThreadId, visibility: "local", item: { id: sourceThreadId, type: "assistant_message", text: sourceThreadId },
      })) };
    },
  } as EngineConnection;
  const work = await readChildWork(rpc, "root", ["node"]);
  assert.equal(work.child.model, "actual");
  assert.equal(work.earlier, "older");
  assert.deepEqual(work.steps.map(step => [step.title, step.text]), [
    ["Reviewer", "Read the notes."], ["Earlier steps are unavailable.", undefined], ["Tool call", "read notes.txt"],
  ]);
  assert.deepEqual(await earlierChildWork(rpc, "root", ["node"], "older"), {
    steps: [{ id: "sub", title: "Reply", text: "sub" }], earlier: null,
  });
  await assert.rejects(readChildWork(rpc, "root", ["node", "sibling"]), { statusCode: 404 });
});

test("the Chat summary uses its own Engine thread and recovers its last metered turn when the Engine is offline", async () => {
  const root = "/tmp/worker";
  const chat = { id: "chat", title: "Plan", createdAt: "", updatedAt: "", archivedAt: null, snoozedUntil: null };
  const threadId = engineThreadId(root, chat.id);
  const shell = { id: threadId, lineage: {}, latestRunId: "run", providerInstanceId: "codex", modelSelection: { model: "gpt-6.2-astra" } };
  const state = {
    engine: { rpc: { async call(tag: string, input: unknown) {
      assert.equal(tag, "orchestration.getThreadFamily");
      assert.deepEqual(input, { threadId });
      return { threads: [{ ...shell, id: "another-thread", providerInstanceId: "pi" }, shell] };
    } } },
    requests: { latestForConversation(id: string, owner: unknown) {
      assert.deepEqual([id, owner], ["chat", { connectedFolderId: "folder" }]);
      return { turns: [{ taskId: "last-turn" }] };
    } },
    turnStore: { get(id: string) {
      assert.equal(id, "last-turn");
      return { usage: { provider: "copilot", modelId: "gpt-5.5" } };
    } },
  };
  const read = (engine: typeof state.engine | null = state.engine) =>
    chatThreadSummary({ ...state, engine } as unknown as LocalApiState, root, chat, "folder");
  assert.deepEqual((await read()).turnModel, { provider: "codex", model: "gpt-6.2-astra" });
  assert.deepEqual((await read(null)).turnModel, { provider: "copilot", model: "gpt-5.5" });
});
