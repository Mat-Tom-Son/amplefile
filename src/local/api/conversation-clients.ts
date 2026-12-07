import { stopComputerSharingForScope } from "./computer-sharing.js";
import { ampleFileAgentRoot } from "../state-paths.js";
/**
 * A Chat's client: building one with its tool hosts (managed worktrees,
 * collaboration, background jobs, the built-in browser), reusing it from
 * `state.clients`, and stopping clients when a Connected Folder's
 * configuration changes under them.
 */

import { randomUUID } from "node:crypto";
import { join, resolve } from "node:path";
import type { ChatTurnEvent, ConversationClientOptions } from "../agent/chat-turn.js";
import { engineNotRunning } from "./engine-models.js";
import type { ConversationClient } from "../agent/conversation-client.js";
import { EngineConversationClient } from "../engine/engine-conversation-client.js";
import { noteFileToolWrite } from "./automation-attribution.js";
import { appendMessage, type ChatMessage } from "../agent/chat-store.js";
import { AmpleFileRequestLimitError, AmpleFileRequestLineageError } from "../requests/request-records.js";
import { connectedFolderOperationsGuideForScope } from "../agent/connected-folder-operations-guide.js";
import { workerGuidesNote } from "../agent/worker-guides.js";
import { ampleFileAgentScopeId, ampleFileStateRoot } from "../state-paths.js";
import { ManagedWorktrees, managedWorkingCopiesRoot } from "../managed-worktrees.js";
import { resolveAmpleFileCliConnectedFolderSelector } from "../amplefile-cli-adapter.js";
import { getConnectedFolder, listConnectedFolders } from "../connected-folder.js";
import { runJournaledAct } from "./prepared-act-adapters.js";
import { createAmpleFileActFacade } from "./act-lane.js";
import { ampleFileAgentInstructions } from "../amplefile-agent-instructions.js";
import { assertAmpleFileAgentInstructionsReady } from "./amplefile-agent-routes.js";
import { createBackgroundJobToolHost } from "./background-jobs.js";
import { createAmpleFileAgentRecallToolHost, createRecallToolHost } from "./recall.js";
import { broadcast, publishControlHint } from "./event-streams.js";
import { assertCallerHandedWorkTo, assertOwnTask } from "./request-records.js";
import { clientKey, type LocalApiState, streamKey } from "./state.js";
import { assistantFailurePublicDetail, isModelSetupError } from "./turn-run.js";

const managedWorktreeServices = new WeakMap<LocalApiState, ManagedWorktrees>();
export function createWorktreeToolHost(state: LocalApiState, connectedFolderId: string): import("../agent/worktree-tool.js").WorktreeToolHost {
  let service = managedWorktreeServices.get(state);
  if (!service) { service = new ManagedWorktrees(join(ampleFileStateRoot(), "worktrees"), managedWorkingCopiesRoot()); managedWorktreeServices.set(state, service); }
  const facade = createAmpleFileActFacade(state);
  return { async invoke(taskId, input) {
    assertOwnTask(state, connectedFolderId, taskId);
    const ports = {
      register: async (path: string) => (await facade.registerConnectedFolder({ connectedFolderRoot: path })).connectedFolder.id,
      unregister: async (id: string, path: string) => {
        if (resolve((await getConnectedFolder(id)).connectedFolderRoot) !== resolve(path)) throw new Error("The managed Connected Folder registration changed.");
        await facade.connectedFoldersUnregister({ connectedFolder: id });
      },
    };
    if (input.action === "list") return service!.list(connectedFolderId);
    await state.requests.recordAction(taskId, { command: `worktrees.${input.action}`, at: new Date().toISOString(), connectedFolderId, taskId });
    if (input.action === "create") return service!.create(connectedFolderId, (await getConnectedFolder(connectedFolderId)).connectedFolderRoot, input.ref ?? "HEAD", ports.register);
    if (!input.id) throw new Error("id is required for archive and restore.");
    return service!.change(connectedFolderId, input.id, input.action, ports);
  } };
}

function createCollaborationToolHost(state: LocalApiState, connectedFolderId: string, conversationId: string): import("../agent/collaboration-tools.js").CollaborationToolHost {
  const facade = createAmpleFileActFacade(state);
  return { async invoke(operation, taskId, input, signal, requestId) {
    const target = typeof input.connectedFolder === "string" ? input.connectedFolder : connectedFolderId;
    const required = (name: string): string => {
      const value = input[name];
      if (typeof value !== "string" || !value.trim()) throw new Error(`${name} is required.`);
      return value;
    };
    const files = Array.isArray(input.files) ? input.files as string[] : [];
    const execute = async () => {
      signal.throwIfAborted();
      assertOwnTask(state, connectedFolderId, taskId);
      switch (operation) {
        case "children": return facade.chatChildren({ connectedFolder: connectedFolderId, taskId });
        case "handoff": return facade.chatHandoff({ requestId, connectedFolder: connectedFolderId, taskId, toConnectedFolder: target, message: required("message"), files, ...(typeof input.conversation === "string" ? { toConversationId: input.conversation } : {}) });
        case "steer": return facade.chatSteer({ requestId, connectedFolder: target, taskId, targetTaskId: required("task"), message: required("message") });
        case "copy": return facade.chatCopy({ requestId, connectedFolder: target, taskId, conversationId: typeof input.conversation === "string" ? input.conversation : conversationId, ...(typeof input.message === "string" ? { message: input.message } : {}), ...(typeof input.title === "string" ? { title: input.title } : {}) });
        case "stop": {
          const destination = resolveAmpleFileCliConnectedFolderSelector(await listConnectedFolders(), target)!;
          assertCallerHandedWorkTo(state, taskId, { connectedFolderId: destination.id, conversationId: required("conversation") });
          return facade.abortTurn({ connectedFolder: destination.id, conversationId: required("conversation") });
        }
        case "report": return facade.chatReport({ requestId, connectedFolder: connectedFolderId, taskId, summary: required("summary"), files, outcome: input.outcome as "succeeded" | "partial" | "failed", ...(input.data !== undefined ? { data: input.data } : {}) });
        case "ask": return facade.chatAsk({ requestId, connectedFolder: connectedFolderId, taskId, question: required("question"), respondent: input.to === "parent" ? "parent" : "person", ...(Array.isArray(input.options) ? { options: input.options as string[] } : {}), ...(input.asynchronous === true ? { asynchronous: true } : {}) });
        case "answer": return facade.chatAnswer({ requestId, connectedFolder: target, questionId: required("question"), answer: required("answer") });
        case "wait": {
          const followed = state.requests.byTaskId(required("task"));
          if (!followed?.owner.connectedFolderId) throw new Error("That delegated task is not on record.");
          assertCallerHandedWorkTo(state, taskId, { connectedFolderId: followed.owner.connectedFolderId, conversationId: followed.owner.conversationId });
          const seconds = input.seconds === undefined ? 30 : Number(input.seconds);
          if (!Number.isFinite(seconds) || seconds < 0 || seconds > 120) throw new Error("seconds must be between 0 and 120.");
          const deadline = Date.now() + seconds * 1000;
          for (;;) {
            signal.throwIfAborted();
            const read = { connectedFolder: followed.owner.connectedFolderId, taskId: required("task"), parentTaskId: taskId };
            const status = await facade.turnStatus(read);
            if (status.waitState === "settled" && status.task.state === "succeeded") return facade.turnResult(read);
            if (status.waitState !== "running" || Date.now() >= deadline) return status;
            await new Promise(done => setTimeout(done, 100));
          }
        }
      }
    };
    if (operation === "children" || operation === "wait") return execute();
    const command = operation === "stop" ? "chat.abort" : `chat.${operation}`;
    return runJournaledAct(state, { command, requestId, connectedFolderId, taskId }, async () => ({ value: { ...await execute(), receiptId: requestId } }));
  } };
}

export async function getClient(
  state: LocalApiState,
  connectedFolderId: string,
  connectedFolderRoot: string,
  conversationId: string,
): Promise<ConversationClient> {
  if (connectedFolderId === ampleFileAgentScopeId) assertAmpleFileAgentInstructionsReady(state);
  const key = clientKey(connectedFolderId, conversationId);
  const existing = state.clients.get(key);
  if (existing) return existing;
  if (!state.engine) throw engineNotRunning();
  // Connected Folder scopes carry the compact operations guide after their own Connected Folder
  // instructions; the AmpleFile Agent scope has its own taught text.
  const operations = connectedFolderOperationsGuideForScope(connectedFolderId);
  const operationsGuide = operations ? `${operations}\n\n${workerGuidesNote(ampleFileStateRoot())}` : operations;
  const options: ConversationClientOptions = {
    role: connectedFolderId === ampleFileAgentScopeId ? "amplefile-agent" : "worker",
    async onContextCompacted() {
      const chatMessage: ChatMessage = {
        id: randomUUID(), role: "system", kind: "context_compaction",
        content: "Conversation context compacted. Earlier messages were summarized to make room; your chat history is still available.",
        createdAt: new Date().toISOString(),
      };
      await appendMessage(connectedFolderRoot, conversationId, chatMessage);
      broadcast(state, streamKey(connectedFolderId, conversationId), { type: "context_compacted", conversationId, chatMessage });
    },
    ...(operationsGuide ? { operationsGuide } : {}),
    ...(connectedFolderId === ampleFileAgentScopeId ? { agentInstructions: ampleFileAgentInstructions() } : {}),
    imageModel: () => state.imageModelPreference.get(),
    // A Worker Chat shows its pictures inline; the AmpleFile Agent's panel does not yet.
    ...(connectedFolderId === ampleFileAgentScopeId ? {} : { imageStore: state.generatedImages }),
    backgroundJobs: createBackgroundJobToolHost(state, connectedFolderId, conversationId),
    ...(state.browser ? { browser: state.browser, browserOwner: `${connectedFolderId}/${conversationId}` } : {}),
    ...(connectedFolderId === ampleFileAgentScopeId ? {} : { collaboration: createCollaborationToolHost(state, connectedFolderId, conversationId) }),
    // A Worker recalls from its own folder (and nested ones); the AmpleFile Agent from every
    // Connected Folder and from its own earlier Chats (the same search `search --everywhere --ranked` runs).
    ...(!state.connectedFolderIndex ? {}
      : connectedFolderId === ampleFileAgentScopeId ? { agentRecall: createAmpleFileAgentRecallToolHost(state, conversationId) }
      : { recall: createRecallToolHost(state, connectedFolderId) }),
    ...(connectedFolderId === ampleFileAgentScopeId ? {} : { worktrees: createWorktreeToolHost(state, connectedFolderId) }),
    checklist: {
      async set({ taskId, items }) {
        try {
          const saved = await state.requests.setChecklist(taskId, items);
          // The Chat's work view re-reads the request and shows the new list.
          publishControlHint(state, "connected-folders");
          return saved;
        } catch (error) {
          if (error instanceof AmpleFileRequestLimitError || error instanceof AmpleFileRequestLineageError) throw new Error(error.message);
          throw error;
        }
      },
    },
  };
  const delegatedTaskIds = new Map<string, string>();
  const client: ConversationClient = new EngineConversationClient(conversationId, connectedFolderRoot, state.engine, {
    ...options,
    delegations: {
      canRun(taskId, wake) {
        const child = state.requests.byEngineTaskId(taskId);
        const requestId = wake ? child?.parentRequestId : child?.requestId;
        if (!requestId) return false;
        try { state.requests.assertCanContinue(requestId); return true; }
        catch { return false; }
      },
      async reserve(parentTaskId, child) {
        const parent = state.requests.byTaskId(parentTaskId);
        if (!parent) throw new Error("The parent request is unavailable.");
        const { taskId, parentThreadId, threadId, title, harness, model } = child;
        const saved = await state.requests.beginChild({ parentTaskId, taskId: `task-${randomUUID()}`, surface: parent.surface,
          kind: connectedFolderId === ampleFileAgentScopeId ? "agent" : "connected-folder",
          owner: parent.owner, content: child.assignment,
          engineChild: { taskId, parentThreadId, threadId, title, harness, model, status: "pending", summary: "" },
        });
        const localTaskId = saved.turns[0]!.taskId;
        if (!delegatedTaskIds.has(taskId)) {
          delegatedTaskIds.set(taskId, localTaskId);
          state.kernel.startTask({ id: localTaskId, kind: "assistant_turn", connectedFolderId, conversationId,
            actor: { kind: "assistant", connectedFolderId, conversationId, cwd: connectedFolderRoot } });
        }
        publishControlHint(state, "connected-folders", connectedFolderId);
        return localTaskId;
      },
      async observe(taskId, status, model, result, usage) {
        const terminal = ["completed", "cancelled", "interrupted", "failed"].includes(status);
        await state.requests.observeEngineChild(taskId, status, model, result, usage);
        const localTaskId = delegatedTaskIds.get(taskId);
        if (terminal && localTaskId) {
          state.kernel.finishTask(localTaskId);
          delegatedTaskIds.delete(taskId);
        }
      },
    },
    onChildTask: () => {
      const task = state.kernel.startTask({ kind: "assistant_turn", connectedFolderId, conversationId,
        actor: { kind: "assistant", connectedFolderId, conversationId, cwd: connectedFolderRoot } });
      return () => { state.kernel.finishTask(task.id); };
    },
    async onQuestionWaitChanged(taskId, waiting) {
      await state.turnStore.setRuntimeQuestionWait(taskId, waiting);
      publishControlHint(state, "activity", connectedFolderId);
    },
    onChildrenChanged: () => publishControlHint(state, "connected-folders", connectedFolderId),
    onFileWrite: event => noteFileToolWrite(state, event),
    connectedFolderId,
    ...(state.computerControl ? { computer: state.computerControl } : {}),
    ...(connectedFolderId === ampleFileAgentScopeId ? {} : { workerInstructions: async () => await state.workerInstructions?.getInstructions(connectedFolderRoot) ?? "" }),
    // Pictures come from the image providers connected in Settings → AI Providers, or from Codex, whichever AI agent app runs the Chat.
    imageKeys: state.imageKeys,
  });
  client.on("event", (event: ChatTurnEvent) => {
    broadcast(state, streamKey(connectedFolderId, conversationId), assistantEventForRenderer(event));
  });
  state.clients.set(key, client);
  return client;
}

function assistantEventForRenderer(event: ChatTurnEvent): ChatTurnEvent {
  if (!event.message) return event;
  if (event.type === "error") {
    return { ...event, message: assistantFailurePublicDetail(new Error(event.message)) };
  }
  if (event.type === "status" && isModelSetupError(event.message)) {
    return { ...event, message: "agent setup is needed. Open Settings → AI Providers." };
  }
  return event;
}

/** Detach the selected instance before its asynchronous disposal can race another lookup. */
export function detachCachedClient(state: LocalApiState, key: string, expected = state.clients.get(key)): ConversationClient | undefined {
  if (expected && state.clients.get(key) === expected) {
    state.clients.delete(key);
    return expected;
  }
  return undefined;
}

export async function invalidateAmpleFileClients(state: LocalApiState, connectedFolderId: string): Promise<void> {
  const folder = await getConnectedFolder(connectedFolderId).catch(() => null);
  if (folder) await stopComputerSharingForScope(state, folder.connectedFolderRoot, connectedFolderId);
  for (const [key, client] of [...state.clients]) {
    if (!key.startsWith(`${connectedFolderId}:`)) continue;
    await detachCachedClient(state, key, client)?.stop().catch(() => undefined);
  }
}

export async function invalidateAllClients(state: LocalApiState): Promise<void> {
  await stopComputerSharingForScope(state, ampleFileAgentRoot());
  for (const [key, client] of [...state.clients]) {
    await detachCachedClient(state, key, client)?.stop().catch(() => undefined);
  }
}

/** Rebuilds a Chat's client that was marked while it was busy. */
export async function refreshClientIfMarked(state: LocalApiState, key: string): Promise<void> {
  if (!state.clientsToRefresh.delete(key)) return;
  await detachCachedClient(state, key)?.stop().catch(() => undefined);
}
