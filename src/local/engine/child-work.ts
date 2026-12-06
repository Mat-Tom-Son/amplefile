import { parseChatChild, type ChatChild, type ChatChildWork } from "../../shared/chat-child.js";
import type { EngineConnection } from "./engine-rpc.js";

const harnesses: Record<string, string> = { claudeAgent: "Claude Code", codex: "Codex", antigravity: "Antigravity", pi: "Pi" };
const label = (value: unknown) => typeof value === "string" ? value.trim().replace(/\s+/g, " ").slice(0, 200) : "";
const nativeLabel = (value: string) => value.toLowerCase().replaceAll("_", " ").replace(/^./, first => first.toUpperCase());
const stamp = (value: unknown) => typeof value === "string" && Number.isFinite(Date.parse(value)) ? Date.parse(value) : null;

export const harnessName = (id: string) => harnesses[id] ?? label(id);

export function engineChild(row: any, previous?: ChatChild): ChatChild | undefined {
  const driver = row.providerInstanceId ?? row.driver;
  return parseChatChild({
    id: row.subagentId ?? row.id, threadId: row.childThreadId ?? previous?.threadId ?? null,
    origin: row.origin, title: label(row.title) || previous?.title || label(row.prompt) || "Subagent",
    harness: harnessName(driver), model: label(row.executedModel || row.model || row.modelSelection?.model) || previous?.model || null,
    status: row.status, startedAt: stamp(row.startedAt) ?? previous?.startedAt ?? null,
    completedAt: stamp(row.completedAt) ?? previous?.completedAt ?? null,
  });
}

function invisible(): never {
  throw Object.assign(new Error("This child is no longer available in this Chat."), { statusCode: 404 });
}

/** Walk only engine-recorded edges starting from the local Chat. Portable step ids are display hints. */
export async function childProjection(rpc: EngineConnection, rootId: string, path: string[]) {
  if (!path.length || new Set(path).size !== path.length) invisible();
  let threadId = rootId;
  let projection: any;
  let agent: any;
  for (const id of path) {
    if (!threadId) invisible();
    projection = await rpc.call<any>("orchestration.getThreadProjection", { threadId, childTaskId: id });
    agent = projection?.subagents?.find((row: any) => row.id === id);
    if (!agent) invisible();
    threadId = agent.childThreadId;
    projection = threadId ? await rpc.call<any>("orchestration.getThreadProjection", { threadId }) : null;
    if (threadId && (projection?.thread?.lineage?.parentThreadId !== agent.threadId || projection.thread.lineage.relationshipToParent !== "subagent")) invisible();
  }
  return { agent, projection, threadId };
}

function transcriptSteps(items: any[]): ChatChildWork["steps"] {
  const steps: ChatChildWork["steps"] = [];
  for (const item of items) {
    if (["assistant_message", "user_message", "reasoning"].includes(item.type)) {
      if (item.text) steps.push({ id: item.id, title: item.type === "reasoning" ? "Thinking" : item.type === "user_message" ? "Message" : "Reply", text: item.text });
    } else {
      switch (item.type) {
        case "dynamic_tool":
          steps.push({ id: item.id, title: label(item.title || item.toolName), text: typeof item.input === "string" ? item.input : JSON.stringify(item.input) });
          break;
        case "file_change":
          steps.push({ id: item.id, title: "File Change", text: item.changes?.map((change: any) => change.path).join("\n") || item.fileName });
          break;
        case "command_execution":
          steps.push({ id: item.id, title: "Command", text: item.input });
          break;
        case "file_search":
        case "web_search":
          steps.push({ id: item.id, title: item.type === "file_search" ? "File Search" : "Web Search", text: item.pattern ?? item.patterns?.join(", ") });
          break;
      }
    }
  }
  return steps;
}

export async function earlierChildWork(rpc: EngineConnection, rootId: string, path: string[], cursor: string) {
  const { threadId } = await childProjection(rpc, rootId, path);
  if (!threadId) invisible();
  const page = await rpc.historyPage(threadId, cursor);
  const rows = page.items.filter(row => row.visibility === "local" && row.sourceThreadId === threadId);
  return { steps: transcriptSteps(rows.map(row => row.item)), earlier: page.hasMoreHistory ? page.nextCursor : null };
}

export async function readChildWork(rpc: EngineConnection, rootId: string, path: string[]): Promise<ChatChildWork> {
  const { agent, projection, threadId } = await childProjection(rpc, rootId, path);
  const child = engineChild(agent) ?? invisible();
  const items: any[] = projection?.turnItems ?? [];
  const steps = transcriptSteps(items);
  if (child.origin === "provider_native" && child.harness === "Antigravity" && threadId) {
    const { children } = await rpc.call<any>("orchestration.getNativeChildWork", { threadId });
    for (const native of children) {
      steps.push({ id: native.conversationId, title: native.role || "Subagent", text: native.prompt });
      if (native.truncated) steps.push({ id: native.conversationId + ":truncated", title: "Earlier steps are unavailable." });
      if (native.steps === null) steps.push({ id: native.conversationId + ":empty", title: "No transcript yet." });
      for (const step of native.steps ?? []) steps.push({ id: native.conversationId + ":" + step.index,
        title: [nativeLabel(step.type), step.status && step.status !== "DONE" && nativeLabel(step.status)].filter(Boolean).join(" · "),
        text: [...step.toolCalls.map((call: any) => call.name + " " + call.input), step.text].filter(Boolean).join("\n") });
    }
  }
  if (agent.result && !steps.some(step => step.text === agent.result)) steps.push({ id: "result", title: "Result", text: agent.result });
  const pending = new Set((projection?.runtimeRequests ?? []).filter((r: any) => r.kind === "user_input" && r.status === "pending").map((r: any) => r.id));
  return { child, prompt: agent.prompt, steps, earlier: projection?.historyCursor ?? null, questions: items.filter(item => item.type === "user_input_request" && pending.has(item.requestId))
    .map(item => ({ requestId: item.requestId, questions: item.questions })), children: (projection?.subagents ?? []).flatMap((row: any) => engineChild(row) ?? []) };
}

/** A session can ask for tools before its first subagent event reaches the host.
 * Resolve its exact chain of active tasks on the engine, including the owning run. */
export async function childToolOwner(rpc: EngineConnection, threadId: string) {
  const visited = new Set<string>();
  let child = await rpc.call<any>("orchestration.getThreadProjection", { threadId });
  while (child?.thread?.lineage?.relationshipToParent === "subagent" && !visited.has(child.thread.id)) {
    visited.add(child.thread.id);
    const parent = await rpc.call<any>("orchestration.getThreadProjection", { threadId: child.thread.lineage.parentThreadId });
    const task = parent.subagents.find((row: any) => row.childThreadId === child.thread.id &&
      ["pending", "running", "waiting"].includes(row.status));
    const run = task && parent.runs.find((r: any) => r.id === task.runId);
    if (!run) return;
    if (parent.thread.lineage.relationshipToParent !== "subagent") return { threadId: parent.thread.id, messageId: run.userMessageId as string };
    child = parent;
  }
}
