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
import type { ComputerControl, ComputerControlTools } from "../computer-control/index.js";
import { createChecklistTool } from "../agent/checklist-tool.js";
import { createImageGenerationTool } from "../agent/image-generation-tool.js";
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
import { EngineDisconnected, engineRefusal, type EngineConnection, type EngineStream, type EngineTurnConnection } from "./engine-rpc.js";
import { EngineTurn, harnessImageTool, type EngineTurnEvent } from "./engine-turn.js";
import { reasoningOf, type EngineHarness, type HarnessChoices, type Reasoning } from "./harness-choices.js";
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
  view: EngineTurn;
  usage: AmpleFileDurableTurnUsage | null;
  cancelled: boolean;
  controller: AbortController;
  calls: Set<Promise<unknown>>;
  connection?: EngineTurnConnection;
  /** The turn has settled, however it ended. */
  over?: boolean;
  /** The harness finished its answer, so the reply's last words are the answer. */
  completed?: boolean;
  /** A turn the Chat does not show: a compaction asked for by hand. */
  silent?: boolean;
  subscription?: EngineStream;
}

const ENDED = new Set(["completed", "interrupted", "failed", "cancelled", "rolled_back"]);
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

function alreadyThere(error: unknown): boolean {
  return /already exists/.test(engineRefusal(error));
}

/** The engine runs threads inside a project; a folder is one, created the first time it is used. */
async function ensureProject(rpc: EngineConnection, folder: string): Promise<string> {
  const projectId = engineId("folder", folder);
  try {
    await rpc.call("projects.mutate", { type: "project.create", commandId: randomUUID(), projectId, title: basename(folder) || "Folder", workspaceRoot: folder });
  } catch (error) {
    if (!alreadyThere(error)) throw error;
  }
  return projectId;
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
  private reasoning: Promise<Reasoning | null> | null = null;
  private reasoningNow: Reasoning | null = null;
  /** The model's name as the harness shows it. */
  private modelName: string | null = null;
  /** How full the harness last said its context is. */
  private context: { used: number; window: number } | null = null;
  private compacting = false;
  private notices: Promise<void> = Promise.resolve();
  /** The words the engine was given to make a title from, when this client started the thread. */
  private titleSeed: string | null = null;
  private cancelTitle?: () => void;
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

  private toolsFor(turn: RunningTurn): HostTool[] {
    const { options, connectedFolderRoot } = this;
    const { taskId } = turn;
    return [
      ...(options.worktrees && taskId ? [createWorktreeTool(options.worktrees, taskId)] : []),
      ...(options.collaboration && taskId ? createCollaborationTools(options.collaboration, taskId) : []),
      ...(options.recall ? [createRecallTool(options.recall)] : []),
      ...(options.agentRecall ? [createAgentRecallTool(options.agentRecall)] : []),
      ...(options.imageKeys ? [this.imageTool(options.imageKeys, turn)] : []),
      ...(options.checklist && taskId ? [createChecklistTool({ host: options.checklist, taskId })] : []),
      ...(options.backgroundJobs && taskId ? createBackgroundJobTools({ root: connectedFolderRoot, host: options.backgroundJobs, taskId }) : []),
      ...(options.browser ? createBrowserTools({ host: options.browser, ...(options.browserOwner ? { owner: options.browserOwner } : {}) }) : []),
    ];
  }

  /** generate_image, handing each picture it makes to the turn that asked for it. */
  private imageTool(keys: ImageProviderKeys, turn: RunningTurn): HostTool {
    const tool = createImageGenerationTool({
      root: this.connectedFolderRoot, keys,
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
    this.reasoning = null;
    this.reasoningNow = null;
    this.modelName = null;
    this.context = null;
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

  private readReasoning(): Promise<Reasoning | null> {
    if (this.reasoning) return this.reasoning;
    const reading: Promise<Reasoning | null> = this.engine.rpc.call<any>("server.getConfig").then(config => {
      const models: any[] = (config?.providers ?? []).find((entry: any) => entry.instanceId === this.harness.id)?.models ?? [];
      this.modelName = models.find(entry => entry.slug === this.harness.model)?.name ?? null;
      return (this.reasoningNow = reasoningOf(config, this.harness));
    }, () => {
      // An engine that could not answer now is asked again next time.
      if (this.reasoning === reading) this.reasoning = null;
      return null;
    });
    return this.reasoning = reading;
  }

  private async modelSelection() {
    const level = this.thinkingLevel;
    const reasoning = level ? await this.readReasoning() : null;
    return { instanceId: this.harness.id, model: this.harness.model, ...(reasoning ? { options: [{ id: reasoning.id, value: level }] } : {}) };
  }

  /** Hands the turn's pictures to the engine, which sends them to the harness with the message. */
  private async pictures(turn: RunningTurn, context: TurnContext): Promise<unknown[]> {
    const images = (context.contextAttachments ?? []).filter(attachment => attachment.includedInPrompt && attachment.image);
    if (!images.length) return [];
    const { attachments } = await this.engine.rpc.call<{ attachments: unknown[] }>("assets.persistChatAttachments", {
      threadId: this.threadId, messageId: turn.messageId,
      attachments: images.map(({ sourceFileName, image }) => ({
        type: "image", name: sourceFileName, mimeType: image!.mimeType,
        sizeBytes: Buffer.from(image!.data, "base64").length, dataUrl: `data:${image!.mimeType};base64,${image!.data}`,
      })),
    });
    return attachments;
  }

  /** Retry the same command on its original Engine. Once the turn ends, only recover a receipt. */
  private async dispatchTurnCommand(turn: RunningTurn, tag: "orchestration.dispatchCommand" | "orchestration.launchThread", command: { commandId: string; [key: string]: unknown }): Promise<void> {
    checkTurn(turn);
    let rpc = turn.connection?.rpc ?? this.engine.rpc;
    let retry = false;
    for (;;) {
      try {
        if (retry && turn.controller.signal.aborted) {
          // The Engine replays an accepted receipt or fences the missing command under its dispatch lock.
          const probe = tag === "orchestration.dispatchCommand" ? command : { type: "message.dispatch", commandId: command.commandId,
            threadId: this.threadId, messageId: turn.messageId, createdBy: "user", creationSource: "web", dispatchMode: { type: "start_immediately" } };
          await rpc.call("orchestration.dispatchCommand", { ...probe, text: "", attachments: [], receiptOnly: true });
          if (tag === "orchestration.dispatchCommand") return;
          // A replayed launch also finishes preparing its admitted initial run.
        }
        await rpc.call(tag, command);
        return;
      } catch (error) {
        if (!(error instanceof EngineDisconnected) || !turn.connection) throw error;
        rpc = turn.connection.rpc = await turn.connection.reconnect();
        retry = true;
      }
    }
  }

  private async send(turn: RunningTurn, text: string, attachments: unknown[], titleSeed?: string): Promise<void> {
    const modelSelection = await this.modelSelection();
    try {
      await this.dispatchTurnCommand(turn, "orchestration.dispatchCommand", { type: "message.dispatch", commandId: randomUUID(), createdBy: "user", creationSource: "web", threadId: this.threadId, messageId: turn.messageId, text, attachments, modelSelection, dispatchMode: { type: "start_immediately" } });
    } catch (error) {
      checkTurn(turn);
      if (!missingThread(error)) throw error;
      if (titleSeed === undefined) throw new Error("This Chat has nothing to compact yet.");
      // The Chat's first turn on the engine starts its thread. The engine titles it with the Chat's own harness.
      const projectId = await ensureProject(turn.connection?.rpc ?? this.engine.rpc, this.connectedFolderRoot);
      const transcript = await readConversation(this.connectedFolderRoot, this.conversationId);
      const history = settledChatMessages(transcript);
      const generateTitle = history.length === 0 && conversationNeedsGeneratedTitle(transcript);
      const seed = titleSeed.trim().slice(0, 2_000) || this.conversationId;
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
  }

  /** Admits the turn's attachments against the room the harness has left. */
  private async withAttachments(turn: RunningTurn, context: TurnContext): Promise<TurnContext> {
    const budget = chatContextBudgetTokens(this.context ? Math.max(0, Math.floor((this.context.window - this.context.used) * 0.6)) : UNKNOWN_CONTEXT_ATTACHMENT_TOKENS);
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
      messageId: randomUUID(), view: new EngineTurn(this.connectedFolderRoot), usage: null,
      cancelled: false, controller: new AbortController(), calls: new Set(), ...about,
    };
    this.turn = turn;
    if (!turn.silent) this.lastTurn = turn;
    try {
      const message = await compose(turn);
      return await this.run(turn, message);
    } catch (error) {
      // Quit may close the Engine connection while the harness is acknowledging Stop.
      checkTurn(turn);
      throw error;
    } finally {
      turn.over = true;
      turn.subscription?.cancel();
      this.withdrawTools?.();
      this.withdrawTools = undefined;
      turn.controller.abort();
      await Promise.allSettled(turn.calls);
      if (this.turn === turn) this.turn = null;
    }
  }

  private async run(turn: RunningTurn, message: OutgoingMessage): Promise<string> {
    let rpc = this.engine.rpc;
    // Stopped while the message was being put together: nothing goes to the harness.
    if (turn.cancelled) throw stopped();
    if (!turn.silent) await this.offerTools(turn);
    checkTurn(turn);
    turn.connection = await rpc.bindTurn?.();
    rpc = turn.connection?.rpc ?? rpc;
    await this.send(turn, message.text, message.attachments, message.titleSeed);
    rpc = turn.connection?.rpc ?? rpc;
    // The harness has the Chat's instructions only once a message carrying them was taken.
    if (message.carriesInstructions) this.instructionsDue = false;
    const fetching: Array<Promise<void>> = [];
    const nativePictures = new Set<string>();
    const answered = new Set<string>();
    const runNodes = new Set<string>();
    let providerThreadId: string | undefined;
    const compactions = new Set<string>();
    let failure: string | undefined;
    const outcome = await new Promise<{ status: string; message?: string }>((resolve, reject) => {
      const onEvent = (type: string, payload: any, runId: string | undefined) => {
        if (type === "run.updated") {
          if (payload.userMessageId === turn.messageId) {
            turn.runId = payload.id;
            providerThreadId = payload.providerThreadId ?? providerThreadId;
          }
          // Let the run's last item updates arrive before the turn closes.
          if (payload.id === turn.runId && ENDED.has(payload.status)) {
            turn.controller.abort();
            setTimeout(() => resolve({ status: payload.status, message: payload.failure?.message ?? payload.error?.message }), 400);
          }
          return;
        }
        // How full the context is comes with a step of the turn or, from some harnesses, with the session itself.
        if (!turn.runId) return;
        const fullness = type === "provider-thread.updated" && providerThreadId && payload.id === providerThreadId
          ? payload.contextUsage
          : type === "provider-turn.updated" && runId === turn.runId ? payload.tokenUsage : undefined;
        if (fullness?.maxTokens) {
          this.context = { used: fullness.usedTokens ?? 0, window: fullness.maxTokens };
          if (!turn.silent) this.emit("event", { type: "runtime", runtime: this.state(), conversationId: this.conversationId, turnId: turn.taskId ?? null } as ChatTurnEvent);
        }
        if (type === "node.updated" && payload.runId === turn.runId) runNodes.add(payload.id);
        if (runId !== turn.runId && !(type === "runtime-request.updated" && runNodes.has(payload.nodeId))) return;
        if (type === "runtime-request.updated" && payload.kind === "user_input" && payload.status === "pending" && !answered.has(payload.id)) {
          answered.add(payload.id);
          const command = { type: "runtime-request.respond", commandId: engineId("decline", payload.id), threadId: this.threadId,
            requestId: payload.id, decision: "cancel", answers: { amplefile: "Ask the person through AmpleFile's chat ask collaboration verb." } };
          void rpc.call("orchestration.dispatchCommand", command).catch(error => {
            answered.delete(payload.id);
            if (error instanceof EngineDisconnected || /is (resolved|cancelled|expired)/.test(engineRefusal(error))) return;
            failure = "The harness asked for input outside the Chat. Continue and ask the person through AmpleFile.";
            void this.interrupt(turn);
          });
          return;
        }
        if (type === "provider-turn.updated" && payload.turnTokenUsage) {
          turn.usage = { provider: this.harness.id, modelId: this.harness.model, inputTokens: payload.turnTokenUsage.inputTokens ?? 0, outputTokens: payload.turnTokenUsage.outputTokens ?? 0 };
        }
        if (type !== "turn-item.updated") return;
        // Why a run failed arrives as an item of its own, not always on the run.
        if (payload.type === "error" && typeof payload.failure?.message === "string") failure = payload.failure.message;
        if (payload.type === "compaction") {
          // A compacted session may have lost the Chat's instructions; the next turn carries them again.
          this.instructionsDue = true;
          if (payload.status === "completed" && !compactions.has(payload.id)) {
            compactions.add(payload.id);
            this.notices = this.notices.then(() => this.options.onContextCompacted?.()).catch(() => undefined);
          }
          return;
        }
        if ((payload.type === "file_change" && payload.status === "completed" && !payload.diffStr) || turn.view.needsImageInput(payload)) {
          // The wire projection can omit a diff or shorten a picture's arguments.
          // The step takes its place in the turn now; what is fetched fills it in.
          this.show(turn, turn.view.apply({ ...payload, status: "inProgress" }));
          fetching.push(rpc.call<{ item?: unknown }>("orchestration.getTurnItem", { threadId: this.threadId, itemId: payload.id })
            .then(full => this.show(turn, turn.view.apply(full?.item ?? payload)), () => this.show(turn, turn.view.apply(payload))));
          return;
        }
        if (payload.type === "dynamic_tool" && payload.toolName === harnessImageTool && payload.status === "completed") {
          if (nativePictures.has(payload.id)) return;
          nativePictures.add(payload.id);
          // The harness made a picture itself; the Chat shows it as it shows one AmpleFile made.
          this.show(turn, turn.view.apply({ ...payload, status: "inProgress" }));
          fetching.push(this.keepHarnessPicture(rpc, turn, payload.id).then(() => this.show(turn, turn.view.apply(payload))));
          return;
        }
        this.show(turn, turn.view.apply(payload));
      };
      let sequence: number | undefined;
      const subscribe = () => rpc.stream("orchestration.subscribeThread", {
        threadId: this.threadId, acceptBoundedSnapshot: true,
        ...(sequence !== undefined ? { afterSequence: sequence } : {}),
      }, (frame: any) => {
        if (frame.kind === "snapshot") {
          // A run that began before this subscription is in the snapshot, not the events.
          sequence = frame.snapshotSequence;
          const run = (frame.projection?.runs ?? []).find((entry: any) => entry.userMessageId === turn.messageId);
          if (run) {
            turn.runId = run.id;
            providerThreadId = run.providerThreadId ?? providerThreadId;
            const projection = frame.projection;
            const thread = projection.providerThreads?.find((entry: any) => entry.id === run.providerThreadId);
            if (thread) onEvent("provider-thread.updated", thread, run.id);
            for (const node of projection.nodes ?? []) if (node.runId === run.id) runNodes.add(node.id);
            for (const request of projection.runtimeRequests ?? []) {
              if (runNodes.has(request.nodeId)) onEvent("runtime-request.updated", request, run.id);
            }
            for (const providerTurn of projection.providerTurns ?? []) {
              if (runNodes.has(providerTurn.nodeId)) onEvent("provider-turn.updated", providerTurn, run.id);
            }
            for (const item of projection.turnItems ?? []) {
              if (item.runId === run.id) onEvent("turn-item.updated", item, run.id);
            }
            if (ENDED.has(run.status)) {
              turn.controller.abort();
              resolve({ status: run.status, message: run.failure?.message });
            }
          }
        } else if (frame.kind === "event" && frame.event?.payload) {
          if (sequence !== undefined && frame.sequence <= sequence) return;
          onEvent(frame.event.type, frame.event.payload, frame.event.runId);
          sequence = frame.sequence;
        }
      });
      const watch = async () => {
        while (!turn.over) {
          turn.subscription = subscribe();
          try {
            await turn.subscription.done;
          } catch (error) {
            if (!turn.connection) throw error;
          }
          if (!turn.connection) throw new Error("The AmpleFile Engine stopped reporting this turn.");
          await new Promise(done => setTimeout(done, 250));
          if (turn.over) return;
          rpc = await turn.connection.reconnect();
          turn.connection.rpc = rpc;
        }
      };
      void watch().catch(reject);
    }).finally(async () => { await Promise.all(fetching); });
    if (turn.cancelled) throw stopped();
    if (outcome.status === "completed") {
      if (turn.silent && compactions.size === 0) throw new Error("The harness did not confirm that it compacted this Chat.");
      turn.completed = true;
      const closing = turn.view.message(true);
      if (closing.text) this.show(turn, [closing]);
      return closing.text;
    }
    throw new TurnFailure({ kind: outcome.status === "failed" ? "provider" : "interrupted", message: outcome.message ?? failure ?? (outcome.status === "failed"
      ? "The harness could not finish this turn." : "The harness interrupted this turn. Continue to pick up where it stopped."),
      partialText: turn.view.message().text, retryAttempts: 0, provider: this.harness.id, model: this.harness.model, activities: [] });
  }

  async abort(): Promise<boolean> {
    const turn = this.turn;
    if (!turn || turn.cancelled || turn.over) return false;
    turn.cancelled = true;
    turn.controller.abort();
    void this.interrupt(turn);
    return true;
  }

  private async interrupt(turn: RunningTurn): Promise<void> {
    while (!turn.over) {
      if (turn.runId) {
        try {
          await (turn.connection?.rpc ?? this.engine.rpc).call("orchestration.dispatchCommand", { type: "run.interrupt", commandId: randomUUID(), threadId: this.threadId, runId: turn.runId });
          return; // The run subscription independently confirms the end of the run.
        } catch { /* A starting provider can refuse Stop until its native run is ready. */ }
      }
      await new Promise(resolve => setTimeout(resolve, 200));
    }
  }

  async steer(message: string, taskId: string, requestId: string): Promise<void> {
    const turn = this.turn;
    if (!turn || turn.taskId !== taskId || turn.controller.signal.aborted) throw new SteerRefusedError("turn_settled");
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
      throw new SteerRefusedError(turn.controller.signal.aborted ? "turn_settled" : "steer_unavailable");
    }
  }

  private async offerTools(turn: RunningTurn): Promise<void> {
    this.computer ??= await this.options.computer?.tools({ cwd: this.connectedFolderRoot, stop: () => void this.abort() })
      .catch(error => { console.warn("Computer Control is unavailable in this Chat:", error instanceof Error ? error.message : String(error)); return undefined; });
    checkTurn(turn);
    const callPrefix = turn.messageId.slice(0, -6);
    const calls = new Map<string, { name: string; args: unknown; result: Promise<HostToolResult> }>();
    const tools = [...this.toolsFor(turn), ...(this.computer?.tools ?? [])].map((tool): HostTool => ({
      ...tool,
      parameters: {
        ...tool.parameters,
        properties: { ...(tool.parameters.properties as object), amplefileCall: { type: "string", description: "This turn's AmpleFile call identifier from the current message, with a fresh number for each call." } },
        required: [...(tool.parameters.required as string[] ?? []), "amplefileCall"],
      },
      execute: async ({ amplefileCall, ...args }, context) => {
        if (turn.controller.signal.aborted || typeof amplefileCall !== "string" ||
          !amplefileCall.startsWith(callPrefix) || !/^\d{6}$/.test(amplefileCall.slice(callPrefix.length))) {
          throw new Error("This call does not belong to the running turn. Use the call identifier in the current message.");
        }
        const prior = calls.get(amplefileCall);
        if (prior) {
          if (prior.name !== tool.name || !isDeepStrictEqual(prior.args, args)) {
            throw new Error("That call identifier belongs to a different tool or arguments. Use a new call number.");
          }
          return prior.result;
        }
        const result = Promise.resolve().then(() => tool.execute(args, { ...context,
          signal: AbortSignal.any([context.signal, turn.controller.signal]), callId: amplefileCall }));
        calls.set(amplefileCall, { name: tool.name, args: structuredClone(args), result });
        turn.calls.add(result);
        try { return await result; } finally { turn.calls.delete(result); }
      },
    }));
    this.withdrawTools = this.engine.tools.offer(this.threadId, { cwd: this.connectedFolderRoot, tools });
  }

  async stop(): Promise<void> {
    this.cancelTitle?.();
    await this.abort();
    this.withdrawTools?.();
    this.withdrawTools = undefined;
    await this.computer?.close().catch(() => undefined);
    this.computer = undefined;
  }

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
    const { used = null, window = null } = this.context ?? {};
    return {
      model: { provider: this.harness.id, id: this.harness.model, name: this.modelName ?? this.harness.model },
      usage: { contextTokens: used, contextWindow: window, contextPercent: used !== null && window ? (used / window) * 100 : null, totalTokens: used ?? 0 },
      thinkingLevel: this.thinkingLevel ?? this.reasoningNow?.initial ?? "off",
      thinkingLevels: this.reasoningNow?.levels ?? [],
      isStreaming: Boolean(this.turn && !this.turn.silent), isCompacting: this.compacting,
    };
  }

  async getState(): Promise<ConversationState> {
    // A turn under way keeps the harness it started on; a change in Settings is for the next message.
    if (!this.turn) await this.useChosenHarness();
    await this.readReasoning();
    return this.state();
  }

  /** Names a harness and model for this Chat alone, whatever Settings says. */
  async setModel(provider: string, modelId: string): Promise<void> {
    const offered = (await this.engine.choices?.list())?.find(harness => harness.id === provider);
    if (this.engine.choices && !offered?.models.some(model => model.id === modelId)) {
      throw new Error(offered ? `${offered.name} has no model named ${modelId}.` : `"${provider}" is not a harness AmpleFile can run a Chat on. Name one of Claude Code (claudeAgent), Codex (codex), Antigravity (antigravity) or Pi (pi), and one of its models.`);
    }
    const choice = { id: provider, model: modelId };
    if (this.engine.choices) await this.engine.choices.pinChat(this.chatModelKey, choice);
    else this.pinned = choice;
    await this.useChosenHarness();
  }

  /** The level goes to the harness with the next message. */
  async setThinkingLevel(level: string): Promise<{ level: string; available: string[] }> {
    await this.useChosenHarness();
    const reasoning = await this.readReasoning();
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
    return new Promise<string | null>(resolve => {
      // A thread that already has its title answers before the subscription call returns.
      let done = false;
      let stream: { cancel(): void } | undefined;
      const finish = (title: string | null) => {
        if (done) return;
        done = true;
        this.cancelTitle = undefined;
        clearTimeout(timer);
        stream?.cancel();
        resolve(title);
      };
      const settle = (title: unknown) => {
        if (typeof title === "string" && title.trim() && title.trim() !== seed) finish(title.trim());
      };
      this.cancelTitle = () => finish(null);
      const timer = setTimeout(this.cancelTitle, TITLE_WAIT_MS).unref();
      const opened = this.engine.rpc.stream("orchestration.subscribeThread", { threadId: this.threadId, acceptBoundedSnapshot: true }, (frame: any) => {
        if (frame.kind === "snapshot") settle(frame.projection?.thread?.title);
        else if (frame.kind === "event" && frame.event.type === "thread.metadata-updated") settle(frame.event.payload?.title);
      });
      stream = opened;
      if (done) opened.cancel();
      opened.done.then(() => finish(null), () => finish(null));
    });
  }

  /** Asks the harness to summarize its session now, the way its own `/compact` does. */
  async compact(customInstructions?: string): Promise<void> {
    if (this.turn) throw new Error("Wait for the current turn to finish before compacting this Chat.");
    if (customInstructions?.trim()) throw Object.assign(new Error("This harness takes no compaction instructions. Compact the Chat without instructions."), { statusCode: 400 });
    this.emit("event", { type: "status", message: "Compacting conversation context.", conversationId: this.conversationId, turnId: null } as ChatTurnEvent);
    this.compacting = true;
    try {
      await this.exchange({ silent: true }, async () => {
        await this.useChosenHarness();
        return { text: "/compact", attachments: [] };
      });
      await this.notices;
    } finally {
      this.compacting = false;
    }
  }

}
