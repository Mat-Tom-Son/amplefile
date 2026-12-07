// Engine threads are machine-local. Always resolve the portable Chat first,
// then follow only its recorded subagent edges when reading or answering.
import { pendingRuntimeQuestions, questionUnavailable, respondToRuntimeQuestion } from "../engine/runtime-questions.js";
import type { ModelChoice } from "../../shared/model-defaults.js";
import { childStatusLabels, type ChatChildLink } from "../../shared/chat-child.js";
import { conversationTranscriptRevision, type ConversationSummary } from "../agent/chat-store.js";
import { getConnectedFolder } from "../connected-folder.js";
import { childProjection, earlierChildWork, harnessName, readChildWork } from "../engine/child-work.js";
import { engineThreadId } from "../engine/engine-conversation-client.js";
import { ampleFileAgentScopeId, ampleFileAgentRoot } from "../state-paths.js";
import { badRequest, match, notFound, readJsonBody, sendJson } from "./http.js";
import { clientKey, type LocalApiRequest, type LocalApiState } from "./state.js";
import { engineNotRunning } from "./engine-models.js";

interface ChatThreadSummary {
  children: ChatChildLink[];
  turnModel?: ModelChoice;
}

export async function chatThreadSummary(state: LocalApiState, root: string, chat: ConversationSummary, connectedFolderId?: string): Promise<ChatThreadSummary> {
  const threadId = engineThreadId(root, chat.id);
  const family = await state.engine?.rpc.call<{ threads: any[] }>("orchestration.getThreadFamily", { threadId }).catch(() => undefined);
  const byParent = new Map<string, any[]>();
  for (const shell of family?.threads ?? []) {
    if (shell.lineage.relationshipToParent !== "subagent" || shell.forkedFrom?.type !== "node") continue;
    const parent = shell.lineage.parentThreadId;
    if (!byParent.has(parent)) byParent.set(parent, []);
    byParent.get(parent)!.push(shell);
  }
  const links: ChatChildLink[] = [];
  const visit = (parent: string, ancestors: string[]) => {
    for (const shell of byParent.get(parent) ?? []) {
      // A later assignment can reuse the same T3 child thread. Its sidebar row opens that assignment.
      const latest = state.requests.latestForEngineThread(shell.id, parent, connectedFolderId);
      const task = latest?.engineChild;
      const path = [...ancestors, task?.taskId ?? shell.forkedFrom.nodeId];
      const labels: Record<string, string> = { queued: "Starting", preparing: "Starting", starting: "Starting",
        running: "Working", waiting: "Waiting", completed: "Done", failed: "Failed", interrupted: "Interrupted", cancelled: "Stopped" };
      const status = task && latest?.turns[0]?.settledAt ? childStatusLabels[task.status] :
        shell.pendingRuntimeRequest?.kind === "user_input" ? "Question" :
        labels[shell.activityRunStatus ?? shell.status] ?? (shell.latestRunCompletedAt ? "Done" : "Idle");
      links.push({ path, title: shell.title, status, harness: harnessName(shell.providerInstanceId), model: task?.model ?? shell.modelSelection?.model ?? null });
      visit(shell.id, path);
    }
  };
  visit(threadId, []);
  // AmpleFile changes the thread selection when dispatching a turn. A change
  // in Settings alone only changes what the composer offers for the next one.
  const thread = family?.threads?.find(shell => shell.id === threadId);
  if (thread?.latestRunId && thread.modelSelection) {
    return { children: links, turnModel: { provider: thread.providerInstanceId, model: thread.modelSelection.model } };
  }
  // A moved folder or an unavailable Engine can still have a metered turn on this Mac.
  const turn = state.requests.latestForConversation(chat.id, { connectedFolderId })?.turns.at(-1);
  const usage = turn && state.turnStore.get(turn.taskId)?.usage;
  return { children: links, turnModel: usage && { provider: usage.provider, model: usage.modelId } };
}

export async function handleChildRoutes({ state, url, req, res, method }: LocalApiRequest): Promise<boolean> {
  const route = match(url.pathname, /^\/api\/(?:connected-folders\/([^/]+)|amplefile-agent)\/conversations\/([^/]+)\/(children|runtime-questions)$/);
  if (!route || (method !== "GET" && method !== "POST")) return false;
  const root = route[1] ? (await getConnectedFolder(route[1])).connectedFolderRoot : ampleFileAgentRoot();
  if (!await conversationTranscriptRevision(root, route[2]!)) throw notFound("Chat not found.");
  if (!state.engine) throw engineNotRunning();
  if (route[3] === "runtime-questions") {
    if (method !== "POST") return false;
    const { taskId, requestId, answers } = await readJsonBody<Record<string, unknown>>(state, req);
    const client = state.clients.get(clientKey(route[1] || ampleFileAgentScopeId, route[2]!));
    if (!client?.answerRuntimeQuestion || typeof taskId !== "string" || typeof requestId !== "string" ||
      state.cancelledTurnTasks.has(taskId)) throw questionUnavailable();
    const record = state.requests.byTaskId(taskId);
    if (!record || record.owner.conversationId !== route[2] || record.owner.connectedFolderId !== (route[1] || undefined)) throw questionUnavailable();
    state.requests.assertCanContinue(record.requestId);
    await client.answerRuntimeQuestion(taskId, requestId, answers);
    sendJson(res, { answered: true });
    return true;
  }
  const path = url.searchParams.getAll("child");
  const rpc = state.engine.rpc;
  const rootThread = engineThreadId(root, route[2]!);
  if (method === "GET") {
    const before = url.searchParams.get("before");
    if (before) sendJson(res, await earlierChildWork(rpc, rootThread, path, before));
    else {
      const work = await readChildWork(rpc, rootThread, path);
      const saved = state.requests.byEngineTaskId(work.child.id);
      const task = saved?.engineChild;
      if (task && task.threadId === work.child.threadId && saved?.turns[0]?.settledAt) {
        work.child.status = task.status;
        work.child.model = task.model;
        work.questions = [];
        if (task.summary && !work.steps.some(step => step.text === task.summary)) {
          work.steps.push({ id: "request-result", title: "Result", text: task.summary });
        }
      }
      sendJson(res, work);
    }
  } else {
    const { requestId, answers } = await readJsonBody<{ requestId?: string; answers?: Record<string, unknown> }>(state, req);
    const { projection, threadId } = await childProjection(rpc, rootThread, path);
    const saved = state.requests.byEngineTaskId(path.at(-1)!);
    if (saved?.engineChild?.threadId === threadId && saved?.turns[0]?.settledAt) throw badRequest("This child has finished.");
    const question = pendingRuntimeQuestions(projection?.runtimeRequests ?? [], projection?.turnItems ?? [], true).find(q => q.requestId === requestId);
    if (!question) throw questionUnavailable();
    await respondToRuntimeQuestion(rpc, threadId, question, answers);
    sendJson(res, { answered: true });
  }
  return true;
}
