/**
 * A Chat whose turns run in the AmpleFile Engine, on whichever harness the
 * engine drives (Pi, Codex, Claude Code).
 *
 * The engine owns the harness process, its session and the model's transcript;
 * AmpleFile owns the Chat, its saved messages, its request records and its
 * tools. A Chat is one engine thread whose id is worked out from the Chat's
 * folder and id, so nothing maps one to the other and a rebuilt client goes on
 * with the same session. The app's tools reach the harness through the Chat's
 * tool server (host-tools.ts). The Chat's instructions travel with a turn's
 * text, the one channel every harness reads the same way: on the first turn
 * this client sends, and again after the harness has compacted the session.
 */
import { createHash, randomUUID } from "node:crypto";
import { isDeepStrictEqual } from "node:util";
import { setTimeout as delay } from "node:timers/promises";
import { EventEmitter } from "node:events";
import { readFile } from "node:fs/promises";
import { basename, extname } from "node:path";
import type { ConversationClient } from "../agent/conversation-client.js";
import {
  buildTurnContextMessage, SteerRefusedError, TurnFailure,
  type ChatTurnEvent, type ConversationClientOptions, type ConversationState, type FileToolWrite, type TurnContext,
} from "../agent/chat-turn.js";
import { conversationNeedsGeneratedTitle, readConversation, settledChatMessages } from "../agent/chat-store.js";
import { prepareAttachmentContext } from "../agent/attachment-budget.js";
import { createAgentRecallTool } from "../agent/amplefile-agent-recall-tool.js";
import { createBrowserTools } from "../agent/browser-tools.js";
import { ampleFileAgentScopeId } from "../state-paths.js";
import type { ComputerControl, ComputerControlTools } from "../computer-control/index.js";
import { createChecklistTool } from "../agent/checklist-tool.js";
import { createImageGenerationTool, type CodexPictureMaker, type CodexPictureRequest } from "../agent/image-generation-tool.js";
import type { ImageProviderKeys } from "../agent/image-provider-keys.js";
import { parseChatToolImage } from "../agent/turn-presentation.js";
import { createCollaborationTools } from "../agent/collaboration-tools.js";
import { appendConnectedFolderOperationsGuide, appendConnectedFolderRole } from "../agent/connected-folder-operations-guide.js";
import { createBackgroundJobTools } from "../agent/job-tools.js";
import { appendWorkerInstructions } from "../agent/worker-instructions.js";
import { createRecallTool } from "../agent/recall-tool.js";
import { ampleFileRolePreamble } from "../agent/role-preamble.js";
import { appendToolFeedbackGuide } from "../agent/tool-feedback-guide.js";
import { currentTurnEnvironment } from "../agent/turn-environment.js";
import type { AmpleFileDurableTurnUsage } from "../agent/turn-store.js";
import { createWorktreeTool } from "../agent/worktree-tool.js";
import { readConnectedFolderRole } from "../connected-folder-role.js";
import { chatContextBudgetTokens } from "../conversation-context.js";
import { EngineStopped, EngineDisconnected, EngineTimeout, engineRefusal, followEngineThread, runHistory, type EngineConnection, type EngineTurnConnection } from "./engine-rpc.js";
import { activeChild, type ChatChild } from "../../shared/chat-child.js";
import { DelegatedTasks, type DelegationHost } from "./delegated-tasks.js";
import { unansweredRuntimeQuestion, type RuntimeQuestion } from "../../shared/runtime-question.js";
import { pendingRuntimeQuestions, questionUnavailable, respondToRuntimeQuestion } from "./runtime-questions.js";
import { engineChild } from "./child-work.js";
import { codexHarness, codexPictureModel, codexReady, makeCodexPicture } from "./codex-pictures.js";
import { EngineRun, EngineTurn, engineRunEnded, harnessImageTool, type EngineTurnEvent } from "./engine-turn.js";
import { catalogModel, harnessCatalog, type EngineHarness, type HarnessChoices, type HarnessStatus } from "./harness-choices.js";
import type { HostTool, HostToolResult, HostToolServer } from "./host-tools.js";


/** What every engine-run Chat shares: the connection, the tool server, and the harness in use. */
export interface EngineChats {
  rpc: EngineConnection;
  tools: HostToolServer;
  /** The harness and model that run every Chat, when the person's choices are not consulted. */
  harness?: EngineHarness;
  /** Reasoning chosen for a Chat and model during this app session. */
  chatReasoning?: Map<string, string>;
  /** The person's choice of harness and model, by Connected Folder. */
  choices?: HarnessChoices;
}

export interface EngineConversationClientOptions extends ConversationClientOptions {
  /** Mirrors engine child lifetimes into the active-work registry. */
  delegations?: DelegationHost;
  onChildTask?: (child: ChatChild) => () => void;
  onQuestionWaitChanged?: (taskId: string, waiting: boolean) => Promise<void>;
  onChildrenChanged?: () => void;
  onFileWrite?: (event: FileToolWrite) => Promise<void>;
  /** The person's own Worker instructions from Customize Connected Folder. */
  workerInstructions?: () => Promise<string>;
  /** The image-provider keys saved in Settings → AI Providers; with them a Chat can make pictures. */
  imageKeys?: ImageProviderKeys;
  /** Computer Control, behind the tools that see the screen and use apps; absent where no helper is configured. */
  computer?: ComputerControl;
  /** The scope whose choice of harness and model runs this Chat: a Connected Folder, or the AmpleFile Agent. */
  connectedFolderId?: string;
}

/** The kinds of picture a harness's own tool saves. */
const harnessPictureTypes: Record<string, string> = { ".png": "image/png", ".jpg": "image/jpeg", ".jpeg": "image/jpeg", ".webp": "image/webp" };

/** What one turn sends the harness. */
interface OutgoingMessage {
  text: string;
  attachments: unknown[];
  /** The person's own words, for a new Chat's title. Absent for a message that cannot start a Chat. */
  titleSeed?: string;
  /** The text begins with the Chat's standing instructions. */
  carriesInstructions?: boolean;
}

interface RunningTurn {
  taskId?: string;
  messageId: string;
  runId?: string;
  delegations?: DelegatedTasks;
  wakeMessages: Set<string>;
  questions: RuntimeQuestion[];
  answering: Set<string>;
  childTasks: Map<string, () => void>;
  /** The engine threads of the children asked to make a picture; they are offered no AmpleFile tools. */
  pictureChildren: Set<string>;
  view: EngineTurn;
  usage: AmpleFileDurableTurnUsage | null;
  cancelled: boolean;
  controller: AbortController;
  observations: AbortController;
  calls: Set<Promise<unknown>>;
  connection?: EngineTurnConnection;
  /** The turn has settled, however it ended. */
  over?: boolean;
  /** The harness finished its answer, so the reply's last words are the answer. */
  completed?: boolean;
  /** A turn the Chat does not show: a compaction asked for by hand. */
  silent?: boolean;
  runEnded?: boolean;
  providerDrained?: boolean;
  interrupting?: boolean;
}

/** How long a Chat waits for the title the engine writes after its first reply. */
const TITLE_WAIT_MS = 30_000;
/** Room for attachments when the harness has not yet said how large its context is. */
const UNKNOWN_CONTEXT_ATTACHMENT_TOKENS = 48_000;

/** An id the engine accepts, always the same for the same words. */
function engineId(...words: string[]): string {
  const hex = createHash("sha256").update(words.join("\n")).digest("hex");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-5${hex.slice(13, 16)}-8${hex.slice(17, 20)}-${hex.slice(20, 32)}`;
}

/** The engine thread that holds a Chat's session. */
export function engineThreadId(connectedFolderRoot: string, conversationId: string): string {
  return engineId("chat", connectedFolderRoot, conversationId);
}

function stopped(): Error {
  return Object.assign(new Error("The turn was stopped."), { name: "TurnCancelledError" });
}

function checkTurn(turn: RunningTurn): void {
  if (turn.cancelled) throw stopped();
}

function missingThread(error: unknown): boolean {
  return /No orchestration projection exists for thread/.test(engineRefusal(error));
}

// Turns can have different sockets to the same Engine. Share the check/create
// by the standing link, and consult the persisted project after a new launch.
const pendingProjects = new WeakMap<EngineConnection, Map<string, Promise<string>>>();

function ensureProject(engine: EngineConnection, rpc: EngineConnection, folder: string): Promise<string> {
  const projectId = engineId("folder", folder);
  const pending = pendingProjects.get(engine) ?? new Map<string, Promise<string>>();
  pendingProjects.set(engine, pending);
  const existing = pending.get(projectId);
  if (existing) return existing;
  const ready = (async () => {
    const projects = await rpc.projects();
    const project = projects.find(row => row.id === projectId) ?? projects.find(row => row.workspaceRoot === folder);
    if (project) return project.id;
    await rpc.call("projects.mutate", { type: "project.create", commandId: engineId("create-project", folder),
      projectId, title: basename(folder) || "Folder", workspaceRoot: folder });
    return projectId;
  })().finally(() => pending.delete(projectId));
  pending.set(projectId, ready);
  return ready;
}

/**
 * Gives a new Chat the source Chat's session as it stood at its last finished
 * reply. False when the source has no engine session to copy.
 */
export async function copyEngineConversation(engine: EngineChats, connectedFolderRoot: string, sourceConversationId: string, targetConversationId: string, runId: string): Promise<boolean> {
  try {
    await engine.rpc.call("orchestration.dispatchCommand", {
      type: "thread.fork", commandId: randomUUID(), createdBy: "user", creationSource: "web",
      sourceThreadId: engineThreadId(connectedFolderRoot, sourceConversationId),
      targetThreadId: engineThreadId(connectedFolderRoot, targetConversationId),
      sourcePoint: { type: "run", runId },
    });
    return true;
  } catch (error) {
    if (!missingThread(error)) throw error;
    return false;
  }
}

/** Only fixed host messages may cross into a portable Chat. */
export class EngineTurnReadError extends TurnFailure {
  constructor(message: string, partialText: string) {
    super({ message, partialText, retryAttempts: 0, provider: null, model: null, activities: [] });
  }
}

export class InterruptedRuntimeQuestion extends EngineTurnReadError {
  constructor(partialText: string) { super(unansweredRuntimeQuestion, partialText); }
}

export class EngineConversationClient extends EventEmitter implements ConversationClient {
  private readonly threadId: string;
  private withdrawTools: (() => void) | undefined;
  /** Computer Control's tools for this Chat, once its first message has gone out. */
  private computer: ComputerControlTools | undefined;
  private turn: RunningTurn | null = null;
  /** The last turn, running or ended: what the host reads after `prompt` settles. */
  private lastTurn: RunningTurn | null = null;
  /** The harness and model the next message goes to. */
  private harness: EngineHarness = { id: "", model: "" };
  /** A model named for this Chat alone, as an Automation step does. */
  private pinned: EngineHarness | undefined;
  private compaction: HarnessStatus["compaction"] = "unavailable";
  private readingCatalog?: Promise<void>;
  private catalogEntry?: HarnessStatus["models"][number];
  /** How full the harness last said its context is. */
  private context: ReturnType<EngineRun["context"]> = undefined;
  private compacting = false;
  private notices: Promise<void> = Promise.resolve();
  /** The words the engine was given to make a title from, when this client started the thread. */
  private titleSeed: string | null = null;
  private readonly closed = new AbortController();
  /** True until a turn has carried the Chat's instructions, and again once the harness compacts. */
  private instructionsDue = true;

  constructor(
    private readonly conversationId: string,
    private readonly connectedFolderRoot: string,
    private readonly engine: EngineChats,
    private readonly options: EngineConversationClientOptions = {},
  ) {
    super();
    this.threadId = engineThreadId(connectedFolderRoot, conversationId);
  }

  private toolsFor(turn: RunningTurn, taskId = turn.taskId as string | null | undefined, owner = this.options.browserOwner, marker?: () => string): HostTool[] {
    const { options, connectedFolderRoot } = this;
    return [
      ...(options.worktrees && taskId ? [createWorktreeTool(options.worktrees, taskId)] : []),
      ...(options.collaboration && taskId ? createCollaborationTools(options.collaboration, taskId) : []),
      ...(options.recall ? [createRecallTool(options.recall)] : []),
      ...(options.agentRecall ? [createAgentRecallTool(options.agentRecall)] : []),
      ...(options.imageKeys ? [this.imageTool(options.imageKeys, turn, Boolean(taskId))] : []),
      ...(options.checklist && taskId ? [createChecklistTool({ host: options.checklist, taskId })] : []),
      ...(options.backgroundJobs && taskId ? createBackgroundJobTools({ root: connectedFolderRoot, host: options.backgroundJobs, taskId }) : []),
      ...(options.browser ? createBrowserTools({ host: options.browser, ...(owner && { owner }), ...(marker && { marker }) }) : []),
    ];
  }

  /** generate_image, handing each picture it makes to the turn that asked for it. */
  private imageTool(keys: ImageProviderKeys, turn: RunningTurn, ownTurn: boolean): HostTool {
    const codex: CodexPictureMaker = {
      ready: async () => codexReady(await this.harnesses()),
      make: request => this.codexPicture(turn, ownTurn, request),
    };
    const tool = createImageGenerationTool({
      root: this.connectedFolderRoot, keys, codex,
      ...(this.options.imageModel ? { preferredModel: this.options.imageModel } : {}),
      ...(this.options.imageStore ? { store: this.options.imageStore } : {}),
    });
    return {
      ...tool,
      execute: async (...call: Parameters<HostTool["execute"]>) => {
        const result = await tool.execute(...call);
        if (!result?.isError) {
          const image = parseChatToolImage(result?.details);
          const path = result?.details?.path;
          turn.view.keepImage(call[1].callId!, { ...(image ? { image } : {}), ...(typeof path === "string" ? { path } : {}) });
          await this.recordWrites(turn);
        }
        return result;
      },
    };
  }

  private harnesses() {
    return this.engine.choices ? this.engine.choices.list() : harnessCatalog(this.engine.rpc);
  }

  /** A picture from Codex's own tool, made by a child of this turn on Codex. */
  private async codexPicture(turn: RunningTurn, ownTurn: boolean, request: CodexPictureRequest) {
    // A Chat on Codex has the same tool in its own session; a child would only repeat it.
    if (this.harness.id === codexHarness) throw new Error("This Chat runs on Codex: make the picture with your own image tool. It shows in the Chat under the step that made it.");
    if (!ownTurn || !turn.taskId || !turn.delegations) throw new Error("Only a Chat's own turn can ask Codex for a picture. Make it with a picture tool of your own, or say that the picture is still to be made.");
    const catalog = await this.harnesses();
    const model = codexPictureModel(catalog, await this.engine.choices?.saved(this.options.connectedFolderId).catch(() => undefined));
    if (!model || !codexReady(catalog)) throw new Error("Codex is not ready to make pictures. Ask the person to sign in to Codex in Settings → AI Providers.");
    return makeCodexPicture({
      rpc: () => turn.connection?.rpc ?? this.engine.rpc, threadId: this.threadId, runId: turn.runId,
      messageIds: [turn.messageId, ...turn.wakeMessages], model,
      commandId: engineId("codex-picture", this.threadId, turn.messageId, request.callId ?? randomUUID()), request,
      onChild: id => { turn.pictureChildren.add(id); },
    });
  }

  /** What the harness is told about this Chat: who it is here, the person's own instructions, the folder's Role, and how AmpleFile works. */
  private async instructions(): Promise<string> {
    const role = this.options.role ?? "worker";
    let parts = [ampleFileRolePreamble(role)];
    parts = appendWorkerInstructions(parts, await this.options.workerInstructions?.());
    if (role === "worker") parts = appendConnectedFolderRole(parts, await readConnectedFolderRole(this.connectedFolderRoot));
    parts = appendConnectedFolderOperationsGuide(parts, this.options.operationsGuide);
    if (role === "amplefile-agent" && this.options.agentInstructions) parts.push(this.options.agentInstructions);
    return [
      "<amplefile_instructions>",
      "AmpleFile's standing instructions for this Chat. They hold for the whole Chat and are not part of the person's message.",
      ...appendToolFeedbackGuide(parts),
      "</amplefile_instructions>",
    ].join("\n\n");
  }

  /**
   * Keeps a picture the harness's own tool made, for the step that made it to show. The stream
   * leaves out where the picture is; the item itself says. A picture that cannot be read is not
   * shown, and the turn goes on: the harness still has its own copy.
   */
  private async keepHarnessPicture(rpc: EngineConnection, turn: RunningTurn, itemId: string): Promise<void> {
    const store = this.options.imageStore;
    if (!store) return;
    try {
      const full = await rpc.call<{ item?: { output?: { savedPath?: unknown } } }>("orchestration.getTurnItem", { threadId: this.threadId, itemId });
      const savedPath = full?.item?.output?.savedPath;
      if (typeof savedPath !== "string") return;
      const mimeType = harnessPictureTypes[extname(savedPath).toLowerCase()];
      if (!mimeType) return;
      const kept = await store.save(await readFile(savedPath), mimeType, `Picture${extname(savedPath).toLowerCase()}`);
      if (!turn.cancelled) turn.view.keepImage(itemId, { image: { id: kept.id, name: kept.name, mimeType } });
    } catch { /* Not shown; see above. */ }
  }

  private recordWrites(turn: RunningTurn): Promise<void> | undefined {
    const paths = turn.view.takeWrittenFiles();
    const record = this.options.onFileWrite;
    if (record && paths.length) return Promise.all(paths.map(path => record({ path, taskId: turn.taskId ?? null }))).then(() => {});
  }

  private show(turn: RunningTurn, events: EngineTurnEvent[]): void {
    const writes = this.recordWrites(turn);
    if (writes) {
      turn.calls.add(writes);
      const done = () => { turn.calls.delete(writes); };
      void writes.then(done, done);
    }
    if (turn.cancelled || turn.silent) return;
    for (const event of events) this.emit("event", { ...event, conversationId: this.conversationId, turnId: turn.taskId ?? null } satisfies ChatTurnEvent);
  }

  /** Reads the person's choice afresh, so a change in Settings reaches the Chat's next message. */
  private async useChosenHarness(): Promise<void> {
    const next = this.engine.choices
      ? await this.engine.choices.chosen(this.options.connectedFolderId, this.chatModelKey)
      : this.pinned ?? this.engine.harness;
    if (!next) throw new Error("No harness is set up to run this Chat.");
    const taken = Boolean(this.harness.id);
    const sameModel = next.id === this.harness.id && next.model === this.harness.model;
    if (sameModel && next.thinking === this.harness.thinking) return;
    this.harness = { ...next };
    if (sameModel) return;
    // Another harness takes the Chat over from here; it is told the Chat's instructions itself.
    if (taken) this.instructionsDue = true;
    this.readingCatalog = undefined;
    this.catalogEntry = undefined;
    this.compaction = "unavailable";
    this.context = undefined;
  }

  private get chatModelKey(): string {
    return engineId("model", this.options.connectedFolderId ?? this.connectedFolderRoot, this.conversationId);
  }

  private get chatReasoningKey(): string {
    return JSON.stringify([this.chatModelKey, this.harness.id, this.harness.model]);
  }

  private get thinkingLevel(): string | undefined {
    return this.engine.chatReasoning?.get(this.chatReasoningKey) ?? this.harness.thinking;
  }

  private readCapabilities(): Promise<void> {
    if (this.readingCatalog) return this.readingCatalog;
    const { id, model } = this.harness;
    const reading = harnessCatalog(this.engine.rpc).then(catalog => {
      if (id !== this.harness.id || model !== this.harness.model) return;
      this.compaction = catalog.find(provider => provider.id === id)?.compaction ?? "unavailable";
      this.catalogEntry = catalogModel(catalog, this.harness);
    }).finally(() => {
      if (this.readingCatalog === reading) this.readingCatalog = undefined;
    });
    return this.readingCatalog = reading;
  }

  private async modelSelection() {
    const level = this.thinkingLevel;
    if (level) await this.readCapabilities().catch(() => undefined);
    const reasoning = this.catalogEntry?.reasoning;
    return { instanceId: this.harness.id, model: this.harness.model,
      ...(level && reasoning?.levels.includes(level) ? { options: [{ id: reasoning.id, value: level }] } : {}) };
  }

  /** Hands the turn's pictures to the engine, which sends them to the harness with the message. */
  private async pictures(turn: RunningTurn, context: TurnContext): Promise<unknown[]> {
    const rpc = turn.connection?.rpc ?? this.engine.rpc;
    const pictures = [];
    for (const attachment of context.contextAttachments ?? []) {
      if (attachment.includedInPrompt && attachment.image) {
        checkTurn(turn);
        pictures.push(await rpc.uploadPicture(attachment.sourceFileName, attachment.image.mimeType,
          attachment.image.bytes, turn.controller.signal));
      }
    }
    return pictures;
  }

  /** A lost acknowledgement can replay the same command twice. After that, or after Stop or a deadline,
   * the Engine's dispatch lock answers whether the message was accepted and fences any late original. */
  private async dispatchTurnCommand(turn: RunningTurn, tag: string, command: { commandId: string; [key: string]: unknown }): Promise<void> {
    checkTurn(turn);
    let rpc = turn.connection?.rpc ?? this.engine.rpc;
    for (let tries = 0; ; tries++) {
      try {
        await rpc.call(tag, command);
        return;
      } catch (error) {
        // The thread read above found a persisted thread. A projection still
        // loading is a retry of this command, never a reason to launch another.
        if (tries < 2 && (missingThread(error) || /Failed to load orchestration projection for thread/.test(engineRefusal(error)))) {
          await delay(250, undefined, { signal: turn.controller.signal });
          checkTurn(turn);
          continue;
        }
        if (!(error instanceof EngineDisconnected || error instanceof EngineTimeout) || !turn.connection) throw error;
        if (error instanceof EngineDisconnected) rpc = turn.connection.rpc = await turn.connection.reconnect();
        if (tries < 2 && error instanceof EngineDisconnected && !turn.cancelled && !turn.runEnded && !turn.over) continue;
        const probe = { type: "message.dispatch", commandId: command.commandId, threadId: this.threadId,
          messageId: command.messageId ?? turn.messageId, createdBy: "user", creationSource: "web",
          dispatchMode: command.dispatchMode ?? { type: "start_immediately" }, text: "", attachments: [], receiptOnly: true };
        for (;;) {
          try { await rpc.call("orchestration.dispatchCommand", probe); break; }
          catch (receiptError) {
            if (/before the engine accepted/i.test(engineRefusal(receiptError))) {
              checkTurn(turn);
              throw new EngineTurnReadError("The Engine did not start this message. Send it again.", "");
            }
            if (!(receiptError instanceof EngineDisconnected || receiptError instanceof EngineTimeout)) throw receiptError;
            rpc = turn.connection.rpc = await turn.connection.reconnect();
          }
        }
        // An accepted launch can still need to schedule preparation. Its receipt pins the original run.
        if (tag === "orchestration.launchThread") {
          try { await rpc.call(tag, command); }
          catch (launchError) {
            if (!(launchError instanceof EngineDisconnected || launchError instanceof EngineTimeout)) throw launchError;
            if (launchError instanceof EngineDisconnected) turn.connection.rpc = await turn.connection.reconnect();
          }
        }
        return;
      }
    }
  }

  /** A Chat can already have a thread after a relaunch or a fork. Look it
   * up before sending anything. A lost project acknowledgement is resolved
   * by the same lookup on a connection to the same process. */
  private async projectForNewThread(turn: RunningTurn, compact: boolean): Promise<string | null> {
    for (let tries = 0; ; tries++) {
      checkTurn(turn);
      const rpc = turn.connection?.rpc ?? this.engine.rpc;
      try {
        const titles = await rpc.call<Record<string, string>>("orchestration.getThreadTitles", { threadIds: [this.threadId] });
        if (Object.hasOwn(titles, this.threadId)) return null;
        if (compact) throw new Error("This Chat has nothing to compact yet.");
        checkTurn(turn);
        return await ensureProject(this.engine.rpc, rpc, this.connectedFolderRoot);
      } catch (error) {
        if (tries >= 2 || !turn.connection || !(error instanceof EngineDisconnected || error instanceof EngineTimeout)) throw error;
        if (error instanceof EngineDisconnected) turn.connection.rpc = await turn.connection.reconnect();
      }
    }
  }

  private async send(turn: RunningTurn, text: string, attachments: unknown[], titleSeed?: string): Promise<void> {
    const modelSelection = await this.modelSelection();
    const projectId = await this.projectForNewThread(turn, titleSeed === undefined);
    if (projectId === null) {
      await this.dispatchTurnCommand(turn, "orchestration.dispatchCommand", { type: "message.dispatch", commandId: randomUUID(), createdBy: "user", creationSource: "web", threadId: this.threadId, messageId: turn.messageId, text, attachments, modelSelection, dispatchMode: { type: "start_immediately" } });
      return;
    }
    const transcript = await readConversation(this.connectedFolderRoot, this.conversationId);
    const history = settledChatMessages(transcript);
    const generateTitle = history.length === 0 && conversationNeedsGeneratedTitle(transcript);
    const seed = titleSeed?.trim().slice(0, 2_000) || this.conversationId;
    if (history.length) {
      const previous = history.map(({ role, content, attachments, interruption }) => ({ role, content, attachments, interruption: interruption?.message }));
      text = `Earlier messages from this Chat, in order:\n${JSON.stringify(previous)}\n\n${text}`;
    }
    await this.dispatchTurnCommand(turn, "orchestration.launchThread", {
      commandId: randomUUID(), creationSource: "web", threadId: this.threadId,
      projectId,
      title: seed, generateTitle, modelSelection,
      runtimeMode: "full-access", interactionMode: "default", workspaceStrategy: { type: "root" },
      initialMessage: { messageId: turn.messageId, text, attachments },
    });
    if (generateTitle) this.titleSeed = seed;
  }

  /** Admits the turn's attachments against the room the harness has left. */
  private async withAttachments(turn: RunningTurn, context: TurnContext): Promise<TurnContext> {
    const budget = chatContextBudgetTokens(this.context?.window && this.context.used != null ? Math.max(0, Math.floor((this.context.window - this.context.used) * 0.6)) : UNKNOWN_CONTEXT_ATTACHMENT_TOKENS);
    const loaded = context.loadContextAttachments ? await context.loadContextAttachments(budget) : context.contextAttachments;
    if (!loaded?.length) return context;
    const admission = await prepareAttachmentContext(loaded, budget, attachment => buildTurnContextMessage({ contextAttachments: [attachment] }),
      { cwd: this.connectedFolderRoot, conversationId: this.conversationId, ...(turn.taskId ? { taskId: turn.taskId } : {}) });
    return { ...context, contextAttachments: admission.attachments, attachmentReferenceManifest: admission.referenceManifest };
  }

  async prompt(message: string, context: TurnContext = {}): Promise<string> {
    const taskId = context.ampleFileAgentTaskId ?? context.connectedFolderTurn?.taskId;
    return this.exchange({ ...(taskId ? { taskId } : {}) }, async turn => {
      await this.useChosenHarness();
      const instructions = this.instructionsDue ? await this.instructions() : "";
      const admitted = await this.withAttachments(turn, context);
      return {
        text: [instructions, `Start amplefileCall at "${turn.messageId.slice(0, -6)}000001" this turn. Increment the final six digits for each new AmpleFile tool call. Retry with the same UUID. For collaboration actions it is also the receipt ID.`, buildTurnContextMessage({ ...admitted, environment: admitted.environment ?? currentTurnEnvironment() }), message].filter(part => part.trim()).join("\n\n"),
        attachments: await this.pictures(turn, admitted),
        titleSeed: message,
        carriesInstructions: Boolean(instructions),
      };
    });
  }

  /** One message to the harness and its whole answer. */
  private async exchange(
    about: Pick<RunningTurn, "taskId" | "silent">,
    compose: (turn: RunningTurn) => Promise<OutgoingMessage>,
  ): Promise<string> {
    if (this.turn) throw new Error("This Chat is already running a turn.");
    const turn: RunningTurn = {
      messageId: randomUUID(), questions: [], answering: new Set(), childTasks: new Map(), pictureChildren: new Set(), wakeMessages: new Set(), view: new EngineTurn(this.connectedFolderRoot), usage: null,
      cancelled: false, controller: new AbortController(), observations: new AbortController(), calls: new Set(), ...about,
    };
    if (turn.taskId && this.options.delegations) {
      turn.delegations = new DelegatedTasks(() => turn.connection?.rpc ?? this.engine.rpc, this.options.delegations,
        this.connectedFolderRoot, async path => { await this.options.onFileWrite?.({ path, taskId: turn.taskId! }); },
        () => this.options.onChildrenChanged?.());
    }
    this.turn = turn;
    if (!turn.silent) this.lastTurn = turn;
    try {
      turn.connection = await this.engine.rpc.bindTurn?.();
      const message = await compose(turn);
      return await this.run(turn, message);
    } catch (error) {
      if (!turn.providerDrained) turn.controller.abort();
      // Quit may close the Engine connection while the harness is acknowledging Stop.
      checkTurn(turn);
      if (turn.questions.length && error instanceof EngineStopped) throw new InterruptedRuntimeQuestion(turn.view.message().text);
      throw error;
    } finally {
      turn.over = true;
      turn.observations.abort();
      await Promise.allSettled(turn.calls);
      if (turn.taskId) await this.options.computer?.sharing?.releaseTurn(turn.taskId, turn.cancelled).catch(error => console.warn("Could not end desktop sharing:", error));
      try { await turn.delegations?.close(); } finally {
        for (const finish of turn.childTasks.values()) finish();
      }
      turn.childTasks.clear();
      this.withdrawTools?.();
      this.withdrawTools = undefined;
      turn.controller.abort();
      if (this.turn === turn) this.turn = null;
      if (this.closed.signal.aborted) await this.closeComputer();
    }
  }

  private async run(turn: RunningTurn, message: OutgoingMessage): Promise<string> {
    checkTurn(turn);
    if (!turn.silent) await this.offerTools(turn);
    checkTurn(turn);
    await this.send(turn, message.text, message.attachments, message.titleSeed);
    if (message.carriesInstructions) this.instructionsDue = false;
    const connection = turn.connection ?? { rpc: this.engine.rpc, reconnect: async () => { throw new EngineDisconnected(); } };
    let records = new EngineRun(turn.messageId);
    const questionItems = new Map<string, any>();
    const handled = new Set<string>();
    const compactions = new Set<string>();
    const enriched = new Set<string>();
    let inputFailure: string | undefined;
    let historyComplete = false;
    const childRows = new Map<string, ChatChild>();
    const capturedChildren = new Set<string>();
    // Engine-initiated completion and question messages can run after the original reply.
    // Only these causal links belong to the host's accepted turn.
    const runs = new Map<string, EngineRun>();
    const messages = new Map<string, any>();
    const runRows = new Map<string, any>();
    const wakeMessages = turn.wakeMessages;
    const linkRuns = () => {
      let added: boolean;
      do {
        added = false;
        for (const run of runRows.values()) {
          if (runs.has(run.id)) {
            if (run.delegatedCompletion?.disposition === "open" && run.delegatedCompletion.delivery) wakeMessages.add(run.delegatedCompletion.delivery.messageId);
            continue;
          }
          const message = messages.get(run.userMessageId);
          const source = message?.notification?.source;
          if (run.userMessageId !== turn.messageId && !wakeMessages.has(run.userMessageId) &&
            !runs.has(message?.delegatedCompletion?.parentRunId) &&
            !(source?.kind === "delegated_task" && source.taskIds?.some((id: string) => childRows.has(id)))) continue;
          const owner = run.userMessageId === turn.messageId ? records : new EngineRun(run.userMessageId);
          owner.update("run.updated", run);
          runs.set(run.id, owner);
          wakeMessages.add(run.userMessageId);
          if (run.delegatedCompletion?.disposition === "open" && run.delegatedCompletion.delivery) wakeMessages.add(run.delegatedCompletion.delivery.messageId);
          added = true;
        }
      } while (added);
    };
    const childUpdated = async (rpc: EngineConnection, row: any) => {
      const previous = childRows.get(row.id);
      const child = engineChild(row, previous);
      if (!child) return;
      childRows.set(child.id, child);
      linkRuns();
      this.show(turn, turn.view.childUpdated(row));
      if (activeChild(child.status)) {
        if (child.origin === "provider_native" && !turn.childTasks.has(child.id) && this.options.onChildTask) {
          turn.childTasks.set(child.id, this.options.onChildTask(child));
        }
      } else {
        turn.childTasks.get(child.id)?.();
        turn.childTasks.delete(child.id);
        // History brackets this whole exchange. Report the child's own file-tool paths
        // to Automation attribution under the same owning request as the parent.
        if (child.origin === "provider_native" && child.threadId && this.options.onFileWrite && !capturedChildren.has(child.id)) {
          const projection = await rpc.call<any>("orchestration.getThreadProjection", { threadId: child.threadId });
          const edits = new EngineTurn(this.connectedFolderRoot);
          for (const item of projection.turnItems) if (item.type === "file_change") edits.apply(item);
          for (const path of edits.takeWrittenFiles()) await this.options.onFileWrite({ path, taskId: turn.taskId ?? null });
          capturedChildren.add(child.id);
        }
      }
      if (!isDeepStrictEqual(previous, child)) this.options.onChildrenChanged?.();
    };

    const itemUpdated = async (rpc: EngineConnection, item: any) => {
      if (item.type === "user_input_request") questionItems.set(item.requestId, item);
      if (item.type === "compaction" && item.status === "completed" && !compactions.has(item.id)) {
        compactions.add(item.id);
        this.instructionsDue = true;
        this.notices = this.notices.then(() => this.options.onContextCompacted?.()).catch(() => undefined);
      }
      if (item.status === "completed" && !enriched.has(item.id)) {
        if (turn.view.needsImageInput(item)) {
          const full = await rpc.call<{ item: unknown }>("orchestration.getTurnItem", { threadId: this.threadId, itemId: item.id }).catch(() => null);
          item = full?.item ?? item;
          enriched.add(item.id);
        } else if (item.type === "dynamic_tool" && item.toolName === harnessImageTool) {
          await this.keepHarnessPicture(rpc, turn, item.id);
          enriched.add(item.id);
        }
      }
      this.show(turn, turn.view.apply(item, Date.now(), async () => {
        const result = await connection.rpc.call<{ item: unknown }>("orchestration.getTurnItem", { threadId: this.threadId, itemId: item.id, revision: item.updatedAt });
        return result.item;
      }));
    };
    const apply = async (rpc: EngineConnection, type: string, row: any, runId?: string) => {
      if (type === "run.updated" || type === "run.created") {
        runRows.set(row.id, row);
        linkRuns();
      } else if (type === "message.updated") {
        messages.set(row.id, row);
        linkRuns();
      }
      let owned = false;
      for (const run of runs.values()) owned = run.update(type, row, runId) || owned;
      if (owned && type === "subagent.updated") await childUpdated(rpc, row);
      if (owned && type === "turn-item.updated") await itemUpdated(rpc, row);
      const latest = [...runs.values()].at(-1);
      if (latest) {
        turn.runId = latest.run.id;
        turn.runEnded = latest.ended;
      }
    };
    await followEngineThread(connection, this.threadId, async (rpc, frame, synchronized) => {
      if (frame.kind === "snapshot") {
        const projection = frame.projection;
        const run = projection.runs.find((entry: any) => entry.userMessageId === turn.messageId);
        if (!run) return false;
        questionItems.clear();
        records = new EngineRun(turn.messageId);
        runs.clear();
        runRows.clear();
        for (const message of projection.messages ?? []) messages.set(message.id, message);
        for (const row of projection.runs) {
          runRows.set(row.id, row);
        }
        linkRuns();
        for (const [type, rows] of [
          ["subagent.updated", projection.subagents], ["node.updated", projection.nodes], ["provider-thread.updated", projection.providerThreads],
          ["provider-session.updated", projection.providerSessions], ["provider-turn.updated", projection.providerTurns],
          ["runtime-request.updated", projection.runtimeRequests],
        ] as const) for (const row of rows ?? []) await apply(rpc, type, row);
        linkRuns();

        for (const item of projection.turnItems) {
          if (item.type === "compaction" && item.runId !== run.id) records.update("turn-item.updated", item);
        }
        historyComplete = true;
        for (const owned of runs.values()) {
          const history = await runHistory(rpc, this.threadId, frame, owned.run.id, owned.messageId);
          if (!history.complete) historyComplete = false;
          for (const item of history.items) await apply(rpc, "turn-item.updated", item);
        }
      } else if (frame.kind === "event" && frame.event?.payload) {
        const { type, payload, runId } = frame.event;
        await apply(rpc, type, payload, runId);
        if (type === "turn-item.updated" && payload.type === "user_message" && payload.messageId === turn.messageId) historyComplete = true;
      }
      // Replay can contain both the question and its resolution.
      if (!synchronized) return false;
      const pending = [...runs.values()].flatMap(run => run.pendingRequests());
      if (!turn.silent && !turn.cancelled) {
        const questions = pendingRuntimeQuestions(pending, questionItems.values());
        const waitingChanged = Boolean(questions.length) !== Boolean(turn.questions.length);
        if (waitingChanged && turn.taskId) await this.options.onQuestionWaitChanged?.(turn.taskId, Boolean(questions.length));
        turn.questions = questions;
      }
      for (const request of pending) {
        if (!turn.silent && request.kind === "user_input" && request.responseCapability.type !== "message") continue;
        if (handled.has(request.id) || turn.cancelled) continue;
        handled.add(request.id);
        try {
          if (request.responseCapability.type === "not_resumable") throw new Error("Cannot answer this request.");
          const question = request.kind === "user_input";
          await rpc.call("orchestration.dispatchCommand", { type: "runtime-request.respond",
            commandId: engineId("decline", this.threadId, request.id), threadId: this.threadId, requestId: request.id,
            decision: question ? "cancel" : "decline",
            ...(question && request.responseCapability.type === "live" ? { answers: {} } : {}),
            ...(!question && request.responseCapability.supportsFeedback ? { feedback: "Ask the person through AmpleFile’s chat ask verb." } : {}),
          });
        } catch (error) {
          if (/is (resolved|cancelled|expired)/.test(engineRefusal(error))) continue;
          if (error instanceof EngineDisconnected || error instanceof EngineTimeout) {
            handled.delete(request.id);
            throw error;
          }
          inputFailure = "The harness requested input outside this Chat. Continue the Chat and ask the Worker to use chat ask.";
          void this.interrupt(turn);
        }
      }
      const event = frame.event;
      const meterChanged = !event || event.type === "provider-turn.updated" || event.type === "provider-thread.updated"
        || event.type === "run.updated" || event.type === "run.created" || event.payload?.type === "compaction";
      const context = meterChanged ? records.context() : undefined;
      if (context !== undefined && !isDeepStrictEqual(context, this.context)) {
        this.context = context;
        if (!turn.silent) this.emit("event", { type: "runtime", runtime: this.state(), conversationId: this.conversationId, turnId: turn.taskId ?? null } as ChatTurnEvent);
      }
      return runs.size > 0 && [...runs.values()].every(run => run.ended && !run.draining) &&
        [...wakeMessages].every(id => [...runs.values()].some(run => run.messageId === id) ||
          turn.cancelled || ![...runs.values()].some(run => run.run.delegatedCompletion?.disposition === "open" && run.run.delegatedCompletion.delivery?.messageId === id));

    });
    await turn.delegations?.drain();
    records = [...runs.values()].at(-1) ?? records;
    turn.providerDrained = true;
    turn.observations.abort();
    await Promise.allSettled(turn.calls);
    if (!turn.silent) await turn.view.captureEdits();
    const usages = [...runs.values()].map(run => run.usage());
    const last = usages.at(-1);
    // A wake is another provider turn on the same model. Only combine complete counters from the same provider and model.
    turn.usage = last && usages.every(usage => usage?.provider === last.provider && usage?.modelId === last.modelId)
      ? { provider: last.provider, modelId: last.modelId,
        ...(usages.every(usage => usage?.amountUsd !== undefined) ? { amountUsd: usages.reduce((sum, usage) => sum + usage!.amountUsd!, 0) } : {}),
        inputTokens: usages.reduce((sum, usage) => sum + usage!.inputTokens, 0),
        outputTokens: usages.reduce((sum, usage) => sum + usage!.outputTokens, 0) } : null;
    checkTurn(turn);
    if (inputFailure) throw new EngineTurnReadError(inputFailure, turn.view.message().text);
    if (!historyComplete && records.run.status === "completed") {
      throw new EngineTurnReadError("The Engine could not recover this turn’s full history. Check the Chat before continuing.", turn.view.message().text);
    }
    if (records.run.status === "completed") {
      if (turn.silent && !compactions.size) throw new Error("The harness did not confirm that it compacted this Chat.");
      turn.completed = true;
      const closing = turn.view.message(true);
      if (closing.text) this.show(turn, [closing]);
      return closing.text;
    }
    const failure = records.failure;
    throw new TurnFailure({ kind: records.run.status === "failed" ? "provider" : "interrupted",
      providerFailure: failure.class ? { class: failure.class, code: failure.code } : undefined,
      message: failure.message ?? "The harness could not finish this turn.", partialText: turn.view.message().text,
      retryAttempts: 0, provider: records.run.providerInstanceId, model: records.run.modelSelection?.model, activities: [] });
  }

  runtimeQuestions(taskId: string): RuntimeQuestion[] {
    const turn = this.turn;
    return turn && turn.taskId === taskId && !turn.cancelled && !turn.over ? turn.questions : [];
  }

  async answerRuntimeQuestion(taskId: string, id: string, answers: unknown): Promise<void> {
    const turn = this.turn;
    const question = this.runtimeQuestions(taskId).find(q => q.requestId === id);
    if (!turn || !question || turn.answering.has(id)) throw questionUnavailable();
    turn.answering.add(id);
    try {
      await respondToRuntimeQuestion(turn.connection?.rpc ?? this.engine.rpc, this.threadId, question, answers);
    } finally { turn.answering.delete(id); }
  }

  async abort(): Promise<boolean> {
    const turn = this.turn;
    if (!turn || turn.cancelled || turn.over) return false;
    turn.cancelled = true;
    turn.controller.abort();
    void this.interrupt(turn);
    if (turn.taskId) await this.options.computer?.sharing?.releaseTurn(turn.taskId, true);
    return true;
  }

  private async interrupt(turn: RunningTurn): Promise<void> {
    if (turn.interrupting) return;
    turn.interrupting = true;
    let command: { type: string; id: string; accepted: boolean } | undefined;
    while (!turn.over && !turn.providerDrained) {
      if (turn.runId) {
        try {
          // T3's thread.stop walks the delegated subtree and disposes its completion deliveries.
          const type = turn.runEnded || turn.delegations?.hasChildren ? "thread.stop" : "run.interrupt";
          if (command?.type !== type) command = { type, id: randomUUID(), accepted: false };
          if (!command.accepted) {
            await (turn.connection?.rpc ?? this.engine.rpc).call("orchestration.dispatchCommand", { type, commandId: command.id,
              threadId: this.threadId, ...(type === "run.interrupt" ? { runId: turn.runId, holdQueue: true } : {}) });
            command.accepted = true;
          }
        } catch (error) {
          // A definite refusal can be retried once the native run is ready. A lost reply reuses its receipt.
          if (!(error instanceof EngineDisconnected || error instanceof EngineTimeout)) command = undefined;
        }
      }
      await new Promise(resolve => setTimeout(resolve, 200));
    }
  }

  async steer(message: string, taskId: string, requestId: string): Promise<void> {
    const turn = this.turn;
    if (!turn || turn.over || turn.taskId !== taskId || turn.runEnded || turn.controller.signal.aborted) throw new SteerRefusedError("turn_settled");
    if (!turn.runId) throw new SteerRefusedError("steer_unavailable", "The harness is starting this turn. Try again in a moment.");
    const command = {
      type: "message.dispatch", commandId: engineId("steer", this.threadId, taskId, requestId),
      createdBy: "user", creationSource: "web", threadId: this.threadId,
      messageId: engineId("steer-message", this.threadId, taskId, requestId), text: message, attachments: [],
      dispatchMode: { type: "steer_active", targetRunId: turn.runId },
    };
    try {
      await this.dispatchTurnCommand(turn, "orchestration.dispatchCommand", command);
    } catch {
      // The refusal and its run-end event travel independently. Read the target at a
      // synchronization boundary before telling the composer it can still be steered.
      if (!turn.runEnded && !turn.cancelled) {
        const connection = turn.connection ?? { rpc: this.engine.rpc, reconnect: async () => { throw new EngineDisconnected(); } };
        await followEngineThread(connection, this.threadId, (_rpc, frame) => {
          if (frame.kind === "snapshot") {
            const run = frame.projection.runs.find((row: any) => row.id === turn.runId);
            if (run) turn.runEnded = engineRunEnded(run.status);
          }
          return true;
        }).catch(() => undefined);
      }
      throw new SteerRefusedError(turn.runEnded || turn.cancelled || turn.over ? "turn_settled" : "steer_unavailable");
    }
  }

  private async offerTools(turn: RunningTurn): Promise<void> {
    const folderId = this.options.connectedFolderId;
    const sharedScreens = !this.computer && folderId ? this.options.computer?.sharing?.forSession({
      conversationId: this.conversationId, connectedFolderRoot: this.connectedFolderRoot,
      ...(folderId === ampleFileAgentScopeId ? { scope: "management" } : { scope: "connected-folder", connectedFolderId: folderId }),
    }, () => {
      const active = this.turn;
      return active?.taskId && !active.over && !active.providerDrained ? active as RunningTurn & { taskId: string } : undefined;
    }) : undefined;
    this.computer ??= await this.options.computer?.tools({ cwd: this.connectedFolderRoot, sharedScreens, stop: () => void this.abort() })
      .catch(error => { console.warn("Computer Control is unavailable in this Chat:", error instanceof Error ? error.message : String(error)); return undefined; });
    checkTurn(turn);
    const childSessions = new Map<string, HostTool[]>();
    const childMarkers = new Map<string, string>();
    const scopeTools = (prefix: string, taskId: string | null | undefined, owner = this.options.browserOwner, marker?: () => string) => {
      const calls = new Map<string, { name: string; args: unknown; result: Promise<HostToolResult> }>();
      return [...this.toolsFor(turn, taskId, owner, marker), ...(this.computer?.tools ?? [])].map((tool): HostTool => ({
        ...tool,
        parameters: {
          ...tool.parameters,
          properties: { ...(tool.parameters.properties as object), amplefileCall: { type: "string", description: `Use ${prefix}000001 for the first call, then increment the final six digits. Retry with the same identifier.` } },
          required: [...(tool.parameters.required as string[] ?? []), "amplefileCall"],
        },
        execute: async ({ amplefileCall, ...args }, context) => {
          if (turn.over || turn.providerDrained || turn.controller.signal.aborted || typeof amplefileCall !== "string" ||
            !amplefileCall.startsWith(prefix) || !/^\d{6}$/.test(amplefileCall.slice(prefix.length))) {
            throw new Error("This call does not belong to the running turn. Use the call identifier in the current message.");
          }
          const prior = calls.get(amplefileCall);
          if (prior) {
            if (prior.name !== tool.name || !isDeepStrictEqual(prior.args, args)) {
              throw new Error("That call identifier belongs to a different tool or arguments. Use a new call number.");
            }
            return prior.result;
          }
          const signals = [context.signal, turn.controller.signal];
          if (["browser_tabs", "browser_read", "browser_wait", "browser_downloads", "browser_screenshot", "browser_evaluate"].includes(tool.name)) signals.push(turn.observations.signal);
          const result = Promise.resolve().then(() => tool.execute(args, { ...context,
            signal: AbortSignal.any(signals), callId: amplefileCall }));
          calls.set(amplefileCall, { name: tool.name, args: structuredClone(args), result });
          turn.calls.add(result);
          try { return await result; } finally { turn.calls.delete(result); }
        },
      }));
    };
    this.withdrawTools = this.engine.tools.offer(this.threadId, {
      cwd: this.connectedFolderRoot, tools: scopeTools(turn.messageId.slice(0, -6), turn.taskId),
      ownsDelegation: (id, tasks, wake) => !turn.cancelled && !turn.over && Boolean(turn.delegations?.owns(id, tasks, wake)),
      reserveChild: async child => {
        if (!turn.taskId || !turn.delegations || turn.cancelled || turn.over || turn.providerDrained) throw stopped();
        const ownerId = child.parentThreadId === this.threadId
          ? (child.parentMessageId === turn.messageId || turn.wakeMessages.has(child.parentMessageId) ? turn.taskId : undefined)
          : turn.delegations.parentTaskId(child.parentThreadId, child.parentTaskId);
        if (!ownerId) throw new Error("This delegation belongs to a different turn.");
        const admission = turn.delegations.reserve(ownerId, child);
        turn.calls.add(admission);
        try { await admission; } finally { turn.calls.delete(admission); }
        if (turn.cancelled || turn.over) throw stopped();
      },
      forChild: (id, messageId, childPath) => {
        if (turn.cancelled || turn.over || turn.providerDrained || (messageId !== turn.messageId && !turn.wakeMessages.has(messageId))) return;
        if (turn.pictureChildren.has(id)) return { tools: [], cwd: this.connectedFolderRoot };
        const root = this.options.browserOwner;
        if (root && childPath) childMarkers.set(id, [root, ...childPath].join("/"));
        let tools = childSessions.get(id);
        if (!tools) {
          tools = scopeTools(engineId("child-tools", turn.messageId, id).slice(0, -6), null,
            root && `${root}/thread/${id}`, root ? () => childMarkers.get(id) ?? root : undefined);
          childSessions.set(id, tools);
        }
        return { tools, cwd: this.connectedFolderRoot };
      },
    });
  }

  async stop(): Promise<void> {
    this.closed.abort();
    await this.abort();
    if (!this.turn) await this.closeComputer();
  }

  private async closeComputer(): Promise<void> {
    await this.computer?.close().catch(() => undefined);
    this.computer = undefined;
  }

  async readLiveEdit(id: string, revision: string, step: number) { return this.lastTurn?.view.readEdit(id, revision, step); }
  getTurnWorkTrail() { return this.lastTurn?.view.workTrail() ?? []; }
  /** A turn that was stopped or failed left no answer: what it wrote stays a note along the way. */
  getTurnPresentation() { return this.lastTurn?.view.message(this.lastTurn.completed === true).assistantPresentation; }
  getTurnLivePresentation(taskId?: string) {
    if (!this.lastTurn || (taskId !== undefined && taskId !== this.lastTurn.taskId)) return undefined;
    return this.lastTurn.view.live();
  }
  getTurnUsage(taskId: string) { return this.lastTurn?.taskId === taskId ? this.lastTurn.usage : null; }
  completedRunId(taskId: string) {
    return this.lastTurn?.taskId === taskId && this.lastTurn.completed ? this.lastTurn.runId : undefined;
  }

  private state(): ConversationState {
    const { used = null, window = null, total = null } = this.context ?? {};
    return {
      model: { provider: this.harness.id, id: this.harness.model, name: this.catalogEntry?.name ?? this.harness.model },
      usage: { contextTokens: used, contextWindow: window, contextPercent: used !== null && window ? Math.min(100, (used / window) * 100) : null, totalTokens: total },
      thinkingLevel: this.thinkingLevel ?? this.catalogEntry?.reasoning?.initial ?? "off",
      thinkingLevels: this.catalogEntry?.reasoning?.levels ?? [],
      canCompact: this.compaction !== "unavailable",
      isStreaming: Boolean(this.turn && !this.turn.silent), isCompacting: this.compacting,
    };
  }

  async getState(): Promise<ConversationState> {
    // A turn under way keeps the harness it started on; a change in Settings is for the next message.
    if (!this.turn) await this.useChosenHarness();
    await this.readCapabilities().catch(() => undefined);
    return this.state();
  }

  /** Names a harness and model for this Chat alone, whatever Settings says. */
  async setModel(provider: string, modelId: string): Promise<void> {
    const offered = (await this.engine.choices?.list())?.find(harness => harness.id === provider);
    if (this.engine.choices && !offered?.models.some(model => model.id === modelId)) {
      throw new Error(offered ? `${offered.name} has no model named ${modelId}.` : `"${provider}" is not a harness AmpleFile can run a Chat on. Name one of Claude Code (claudeAgent), Codex (codex), Antigravity (antigravity), GitHub Copilot (copilot) or Pi (pi), and one of its models.`);
    }
    const choice = { id: provider, model: modelId };
    if (this.engine.choices) await this.engine.choices.pinChat(this.chatModelKey, choice);
    else this.pinned = choice;
    await this.useChosenHarness();
  }

  /** The level goes to the harness with the next message. */
  async setThinkingLevel(level: string): Promise<{ level: string; available: string[] }> {
    await this.useChosenHarness();
    await this.readCapabilities();
    const reasoning = this.catalogEntry?.reasoning;
    // A model with no levels has reasoning off, and that is all it can be asked for.
    if (!reasoning && level === "off") return { level: "off", available: [] };
    if (!reasoning?.levels.includes(level)) throw new Error(`This model has no "${level}" reasoning level.`);
    (this.engine.chatReasoning ??= new Map()).set(this.chatReasoningKey, level);
    return { level, available: reasoning.levels };
  }

  /**
   * The engine writes a title after the first message of a thread; this waits
   * for it. Null when this client did not start the thread or no title came.
   */
  async generateConversationTitle(): Promise<string | null> {
    const seed = this.titleSeed;
    if (!seed) return null;
    this.titleSeed = null;
    const signal = AbortSignal.any([this.closed.signal, AbortSignal.timeout(TITLE_WAIT_MS)]);
    while (!signal.aborted) {
      const titles = await this.engine.rpc.call<Record<string, string>>("orchestration.getThreadTitles", { threadIds: [this.threadId] }, 3_000).catch(() => ({} as Record<string, string>));
      const title = titles[this.threadId]?.trim();
      if (title && title !== seed && !signal.aborted) return title;
      await delay(500, undefined, { signal, ref: false }).catch(() => undefined);
    }
    return null;
  }

  /** Asks the harness to summarize its session now, the way its own `/compact` does. */
  async compact(customInstructions?: string): Promise<void> {
    if (this.turn) throw new Error("Wait for the current turn to finish before compacting this Chat.");
    const instructions = customInstructions?.trim();
    this.emit("event", { type: "status", message: "Compacting conversation context.", conversationId: this.conversationId, turnId: null } as ChatTurnEvent);
    this.compacting = true;
    try {
      await this.exchange({ silent: true }, async () => {
        await this.useChosenHarness();
        await this.readCapabilities();
        if (this.compaction === "unavailable") throw Object.assign(new Error("This harness does not offer compaction. Choose another model in Settings → AI Models."), { statusCode: 400 });
        if (instructions && this.compaction !== "instructions") throw Object.assign(new Error("This harness takes no compaction instructions. Compact the Chat without instructions."), { statusCode: 400 });
        return { text: instructions ? `/compact ${instructions}` : "/compact", attachments: [] };
      });
      await this.notices;
    } finally {
      this.compacting = false;
    }
  }

}
