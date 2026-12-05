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
import { EventEmitter } from "node:events";
import { basename } from "node:path";
import type { ToolDefinition } from "@earendil-works/pi-coding-agent";
import type { ConversationClient } from "../agent/conversation-client.js";
import {
  buildTurnContextMessage, PiTurnFailure, turnImages,
  type PiChatEvent, type PiConversationClientOptions, type PiConversationState, type PiFileToolWrite, type PiTurnContext,
} from "../agent/pi-client.js";
import { prepareAttachmentContext } from "../agent/attachment-budget.js";
import { createAgentRecallTool } from "../agent/amplefile-agent-recall-tool.js";
import { createBrowserTools } from "../agent/browser-tools.js";
import type { ComputerControl, ComputerControlTools } from "../agent/computer-control.js";
import { createChecklistTool } from "../agent/checklist-tool.js";
import { createImageGenerationTool, type ImageModelSource } from "../agent/image-generation-tool.js";
import { parseChatToolImage } from "../agent/turn-presentation.js";
import { createCollaborationTools } from "../agent/collaboration-tools.js";
import { appendConnectedFolderOperationsGuide, appendConnectedFolderRole } from "../agent/connected-folder-operations-guide.js";
import { createBackgroundJobTools } from "../agent/job-tools.js";
import { appendWorkerInstructions } from "../agent/pi-runtime-config.js";
import { createRecallTool } from "../agent/recall-tool.js";
import { ampleFileRolePreamble } from "../agent/role-preamble.js";
import { appendToolFeedbackGuide } from "../agent/tool-feedback-guide.js";
import type { AmpleFileDurableTurnUsage } from "../agent/turn-store.js";
import { createWorktreeTool } from "../agent/worktree-tool.js";
import { readConnectedFolderRole } from "../connected-folder-role.js";
import { chatContextBudgetTokens } from "../conversation-context.js";
import { engineRefusal, type EngineConnection, type EngineStream } from "./engine-rpc.js";
import { EngineTurn, type EngineTurnEvent } from "./engine-turn.js";
import { reasoningOf, type EngineHarness, type HarnessChoices, type Reasoning } from "./harness-choices.js";
import type { HostToolServer } from "./host-tools.js";

export type { EngineHarness } from "./harness-choices.js";

/** What every engine-run Chat shares: the connection, the tool server, and the harness in use. */
export interface EngineChats {
  rpc: EngineConnection;
  tools: HostToolServer;
  /** The harness (`pi`, `codex`, `claudeAgent`) and model that run every Chat, when the person's choices are not consulted. */
  harness?: EngineHarness;
  /** The person's choice of harness and model, by Connected Folder. */
  choices?: HarnessChoices;
}

export interface EngineConversationClientOptions extends PiConversationClientOptions {
  /** The person's own instructions for Workers, from Settings → AI Models. */
  workerInstructions?: () => Promise<string>;
  /** The image models connected in Settings → AI Models; with them a Chat can make pictures. */
  imageModels?: () => Promise<ImageModelSource>;
  /** Computer Control, behind the tools that see the screen and use apps; absent where no helper is configured. */
  computer?: ComputerControl;
  /** The scope whose choice of harness and model runs this Chat: a Connected Folder, or the AmpleFile Agent. */
  connectedFolderId?: string;
}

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
  /** The message has gone to the engine, so there may be a run to stop. */
  sent?: boolean;
  /** The turn has settled, however it ended. */
  over?: boolean;
  /** A turn the Chat does not show: a compaction asked for by hand. */
  silent?: boolean;
  subscription?: EngineStream;
  fail: (error: Error) => void;
}

const ENDED = new Set(["completed", "interrupted", "failed", "cancelled"]);
/** How long Stop waits for the harness to stop before the Chat is let go anyway. */
const STOP_WAIT_MS = 15_000;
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

function named(name: string, message: string): Error {
  const error = new Error(message);
  error.name = name;
  return error;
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
export async function copyEngineConversation(engine: EngineChats, connectedFolderRoot: string, sourceConversationId: string, targetConversationId: string): Promise<boolean> {
  try {
    await engine.rpc.call("orchestration.dispatchCommand", {
      type: "thread.fork", commandId: randomUUID(), createdBy: "user", creationSource: "web",
      sourceThreadId: engineThreadId(connectedFolderRoot, sourceConversationId),
      targetThreadId: engineThreadId(connectedFolderRoot, targetConversationId),
      sourcePoint: { type: "latest_stable" },
    });
    return true;
  } catch {
    return false;
  }
}

export class EngineConversationClient extends EventEmitter implements ConversationClient {
  private readonly threadId: string;
  private readonly tools: ToolDefinition<any>[];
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
  /** The level the person chose here; until then the model's own. */
  private thinkingLevel: string | undefined;
  /** How full the harness last said its context is. */
  private context: { used: number; window: number } | null = null;
  private compacting = false;
  private readonly compactions = new Set<string>();
  private notices: Promise<void> = Promise.resolve();
  /** The words the engine was given to make a title from, when this client started the thread. */
  private titleSeed: string | null = null;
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
    const task = () => (this.turn && !this.turn.cancelled ? this.turn.taskId : undefined);
    this.tools = [
      ...(options.worktrees ? [createWorktreeTool(options.worktrees, task)] : []),
      ...(options.collaboration ? createCollaborationTools(options.collaboration, task) : []),
      ...(options.recall ? [createRecallTool(options.recall)] : []),
      ...(options.agentRecall ? [createAgentRecallTool(options.agentRecall)] : []),
      ...(options.imageModels ? [this.imageTool(options.imageModels)] : []),
      ...(options.checklist ? [createChecklistTool({ host: options.checklist, taskId: task })] : []),
      ...(options.backgroundJobs ? createBackgroundJobTools({ root: connectedFolderRoot, host: options.backgroundJobs, taskId: task, shell: () => ({}) }) : []),
      ...(options.browser ? createBrowserTools({ host: options.browser, ...(options.browserOwner ? { owner: options.browserOwner } : {}) }) : []),
    ];
  }

  /** generate_image, handing each picture it makes to the turn that asked for it. */
  private imageTool(models: () => Promise<ImageModelSource>): ToolDefinition<any> {
    const tool = createImageGenerationTool({
      root: this.connectedFolderRoot, models,
      ...(this.options.imageModel ? { preferredModel: this.options.imageModel } : {}),
      ...(this.options.imageStore ? { store: this.options.imageStore } : {}),
    });
    return {
      ...tool,
      execute: async (...call: Parameters<typeof tool.execute>) => {
        const turn = this.turn;
        const result: any = await tool.execute(...call);
        if (turn && !turn.cancelled && !result?.isError) {
          const image = parseChatToolImage(result?.details);
          const path = result?.details?.path;
          turn.view.keepImage({ ...(image ? { image } : {}), ...(typeof path === "string" ? { path } : {}) });
        }
        return result;
      },
    };
  }

  /** What the harness is told about this Chat: who it is here, the person's own instructions, the folder's Role, and how AmpleFile works. */
  private async instructions(): Promise<string> {
    const role = this.options.role ?? "worker";
    let parts = [ampleFileRolePreamble(role, null)];
    parts = appendWorkerInstructions(parts, await this.options.workerInstructions?.());
    if (role === "worker") parts = appendConnectedFolderRole(parts, await readConnectedFolderRole(this.connectedFolderRoot));
    parts = appendConnectedFolderOperationsGuide(parts, this.options.operationsGuide);
    return [
      "<amplefile_instructions>",
      "AmpleFile's standing instructions for this Chat. They hold for the whole Chat and are not part of the person's message.",
      ...appendToolFeedbackGuide(parts),
      "</amplefile_instructions>",
    ].join("\n\n");
  }

  private show(turn: RunningTurn, events: EngineTurnEvent[]): void {
    if (turn.cancelled || turn.silent) return;
    for (const event of events) this.emit("event", { ...event, conversationId: this.conversationId, turnId: turn.taskId ?? null } satisfies PiChatEvent);
    for (const path of turn.view.takeWrittenFiles()) this.emit("file-tool-wrote", { path, taskId: turn.taskId ?? null } as PiFileToolWrite);
  }

  /** Reads the person's choice afresh, so a change in Settings reaches the Chat's next message. */
  private async useChosenHarness(): Promise<void> {
    const next = this.pinned ?? (this.engine.choices ? await this.engine.choices.chosen(this.options.connectedFolderId) : this.engine.harness);
    if (!next) throw new Error("No harness is set up to run this Chat.");
    const taken = Boolean(this.harness.id);
    const sameModel = next.id === this.harness.id && next.model === this.harness.model;
    if (sameModel && next.thinking === this.harness.thinking) return;
    this.harness = { ...next };
    // The level saved in Settings holds until the person picks another in this Chat.
    this.thinkingLevel = next.thinking;
    if (sameModel) return;
    // Another harness takes the Chat over from here; it is told the Chat's instructions itself.
    if (taken) this.instructionsDue = true;
    this.reasoning = null;
    this.reasoningNow = null;
    this.modelName = null;
  }

  private readReasoning(): Promise<Reasoning | null> {
    const reading: Promise<Reasoning | null> = this.engine.rpc.call<any>("server.getConfig").then(config => {
      const models: any[] = (config?.providers ?? []).find((entry: any) => entry.instanceId === this.harness.id)?.models ?? [];
      this.modelName = models.find(entry => entry.slug === this.harness.model)?.name ?? null;
      return (this.reasoningNow = reasoningOf(config, this.harness));
    }, () => {
      // An engine that could not answer now is asked again next time.
      if (this.reasoning === reading) this.reasoning = null;
      return null;
    });
    return this.reasoning ??= reading;
  }

  private async modelSelection() {
    const reasoning = this.thinkingLevel ? await this.readReasoning() : null;
    return { instanceId: this.harness.id, model: this.harness.model, ...(reasoning && this.thinkingLevel ? { options: [{ id: reasoning.id, value: this.thinkingLevel }] } : {}) };
  }

  /** Hands the turn's pictures to the engine, which sends them to the harness with the message. */
  private async pictures(turn: RunningTurn, context: PiTurnContext): Promise<unknown[]> {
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

  private async send(turn: RunningTurn, text: string, attachments: unknown[], titleSeed?: string): Promise<void> {
    const { rpc } = this.engine;
    await this.useChosenHarness();
    const modelSelection = await this.modelSelection();
    try {
      await rpc.call("orchestration.dispatchCommand", { type: "message.dispatch", commandId: randomUUID(), createdBy: "user", creationSource: "web", threadId: this.threadId, messageId: turn.messageId, text, attachments, modelSelection, dispatchMode: { type: "start_immediately" } });
    } catch (error) {
      if (!/No orchestration projection exists/.test(engineRefusal(error))) throw error;
      if (titleSeed === undefined) throw new Error("This Chat has nothing to compact yet.");
      // The Chat's first turn on the engine starts its thread. The engine titles it with the Chat's own harness.
      await rpc.call("server.updateSettings", { patch: { textGenerationModelSelection: { instanceId: this.harness.id, model: this.harness.model } } }).catch(() => undefined);
      this.titleSeed = titleSeed.trim().slice(0, 2_000) || this.conversationId;
      await rpc.call("orchestration.launchThread", {
        commandId: randomUUID(), creationSource: "web", threadId: this.threadId,
        projectId: await ensureProject(rpc, this.connectedFolderRoot),
        title: this.titleSeed, generateTitle: true, modelSelection,
        runtimeMode: "full-access", interactionMode: "default", workspaceStrategy: { type: "root" },
        initialMessage: { messageId: turn.messageId, text, attachments },
      });
    }
  }

  /** Admits the turn's attachments against the room the harness has left, as the native client does. */
  private async withAttachments(turn: RunningTurn, context: PiTurnContext): Promise<PiTurnContext> {
    const budget = chatContextBudgetTokens(this.context ? Math.max(0, Math.floor((this.context.window - this.context.used) * 0.6)) : UNKNOWN_CONTEXT_ATTACHMENT_TOKENS);
    const loaded = context.loadContextAttachments ? await context.loadContextAttachments(budget) : context.contextAttachments;
    if (!loaded?.length) return context;
    const admission = await prepareAttachmentContext(loaded, budget, attachment => buildTurnContextMessage({ contextAttachments: [attachment] }),
      { cwd: this.connectedFolderRoot, conversationId: this.conversationId, ...(turn.taskId ? { taskId: turn.taskId } : {}) });
    return { ...context, contextAttachments: admission.attachments, attachmentReferenceManifest: admission.referenceManifest };
  }

  async prompt(message: string, context: PiTurnContext = {}): Promise<string> {
    const taskId = context.ampleFileAgentTaskId ?? context.connectedFolderTurn?.taskId;
    return this.exchange({ ...(taskId ? { taskId } : {}) }, async turn => {
      await this.useChosenHarness();
      const instructions = this.instructionsDue ? await this.instructions() : "";
      const admitted = await this.withAttachments(turn, context);
      return {
        text: [instructions, buildTurnContextMessage(admitted), message].filter(part => part.trim()).join("\n\n"),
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
    let turn!: RunningTurn;
    const failed = new Promise<never>((_resolve, reject) => {
      turn = { messageId: randomUUID(), view: new EngineTurn(this.connectedFolderRoot), usage: null, cancelled: false, fail: reject, ...about };
    });
    this.turn = turn;
    if (!turn.silent) this.lastTurn = turn;
    try {
      return await Promise.race([failed, compose(turn).then(message => this.run(turn, message))]);
    } finally {
      turn.over = true;
      turn.subscription?.cancel();
      if (this.turn === turn) this.turn = null;
    }
  }

  private async run(turn: RunningTurn, message: OutgoingMessage): Promise<string> {
    const { rpc } = this.engine;
    const stopped = () => named("PiTurnCancelledError", "The turn was stopped.");
    // Stopped while the message was being put together: nothing goes to the harness.
    if (turn.cancelled) throw stopped();
    await this.offerTools();
    turn.sent = true;
    await this.send(turn, message.text, message.attachments, message.titleSeed);
    // The harness has the Chat's instructions only once a message carrying them was taken.
    if (message.carriesInstructions) this.instructionsDue = false;
    const fetching: Array<Promise<void>> = [];
    let failure: string | undefined;
    const outcome = await new Promise<{ status: string; message?: string }>((resolve, reject) => {
      const onEvent = (type: string, payload: any, runId: string | undefined) => {
        if (type === "run.updated") {
          if (payload.userMessageId === turn.messageId) turn.runId = payload.id;
          // Let the run's last item updates arrive before the turn closes.
          if (payload.id === turn.runId && ENDED.has(payload.status)) setTimeout(() => resolve({ status: payload.status, message: payload.failure?.message ?? payload.error?.message }), 400);
          return;
        }
        // How full the context is comes with a step of the turn or, from some harnesses, with the session itself.
        const fullness = type === "provider-thread.updated" ? payload.contextUsage : type === "provider-turn.updated" && runId === turn.runId ? payload.tokenUsage : undefined;
        if (fullness?.maxTokens) {
          this.context = { used: fullness.usedTokens ?? 0, window: fullness.maxTokens };
          if (!turn.silent) this.emit("event", { type: "runtime", runtime: this.state(), conversationId: this.conversationId, turnId: turn.taskId ?? null } as PiChatEvent);
        }
        if (!turn.runId || runId !== turn.runId) return;
        if (type === "provider-turn.updated" && payload.turnTokenUsage) {
          turn.usage = { provider: this.harness.id, modelId: this.harness.model, inputTokens: payload.turnTokenUsage.inputTokens ?? 0, outputTokens: payload.turnTokenUsage.outputTokens ?? 0 };
        }
        if (type !== "turn-item.updated") return;
        // Why a run failed arrives as an item of its own, not always on the run.
        if (payload.type === "error" && typeof payload.failure?.message === "string") failure = payload.failure.message;
        if (payload.type === "compaction") {
          // A compacted session may have lost the Chat's instructions; the next turn carries them again.
          this.instructionsDue = true;
          if (payload.status === "completed" && !this.compactions.has(payload.id)) {
            this.compactions.add(payload.id);
            this.notices = this.notices.then(() => this.options.onContextCompacted?.()).catch(() => undefined);
          }
          return;
        }
        if (payload.type === "file_change" && payload.status === "completed" && !payload.diffStr) {
          // The stream leaves a finished change's diff out; the item itself has it.
          fetching.push(rpc.call<{ item?: unknown }>("orchestration.getTurnItem", { threadId: this.threadId, itemId: payload.id })
            .then(full => this.show(turn, turn.view.apply(full?.item ?? payload)), () => this.show(turn, turn.view.apply(payload))));
          return;
        }
        this.show(turn, turn.view.apply(payload));
      };
      turn.subscription = rpc.stream("orchestration.subscribeThread", { threadId: this.threadId, requestCompletionMarker: true }, (frame: any) => {
        if (frame.kind === "snapshot") {
          // A run that began before this subscription is in the snapshot, not the events.
          const run = (frame.projection?.runs ?? []).find((entry: any) => entry.userMessageId === turn.messageId);
          if (run) {
            turn.runId = run.id;
            if (ENDED.has(run.status)) resolve({ status: run.status, message: run.failure?.message });
          }
        } else if (frame.kind === "event" && frame.event?.payload) {
          onEvent(frame.event.type, frame.event.payload, frame.event.runId);
        }
      });
      turn.subscription.done.then(() => reject(new Error("The AmpleFile Engine stopped reporting this turn.")), reject);
    });
    await Promise.all(fetching);
    if (turn.cancelled) throw stopped();
    if (outcome.status === "completed") {
      const closing = turn.view.finish();
      if (closing) this.show(turn, [closing]);
      return turn.view.text();
    }
    if (outcome.status === "failed") {
      throw new PiTurnFailure({ message: outcome.message ?? failure ?? "The harness could not finish this turn.", partialText: turn.view.text(), retryAttempts: 0, provider: this.harness.id, model: this.harness.model, activities: [] });
    }
    throw stopped();
  }

  /**
   * Stop. The Chat shows nothing more of the turn from here, and the turn ends once the harness
   * has stopped working, so nothing that follows a stopped turn finds it still writing. A harness
   * that does not stop in time is let go of, and the turn ends anyway.
   */
  async abort(reason?: string): Promise<boolean> {
    const turn = this.turn;
    if (!turn || turn.cancelled) return false;
    turn.cancelled = true;
    void this.interrupt(turn).finally(() => turn.fail(named("PiTurnCancelledError", reason ?? "The turn was stopped.")));
    return true;
  }

  /**
   * Tells the engine to stop the turn's run and waits for the turn to end. The turn keeps
   * listening meanwhile: that is how the run is learned, and how its end is. The engine refuses
   * Stop until the harness's own turn has registered, so it is asked again until it takes it.
   */
  private async interrupt(turn: RunningTurn): Promise<void> {
    const deadline = Date.now() + STOP_WAIT_MS;
    let asked = false;
    while (!turn.over && Date.now() < deadline) {
      if (turn.runId && !asked) {
        try {
          await this.engine.rpc.call("orchestration.dispatchCommand", { type: "run.interrupt", commandId: randomUUID(), threadId: this.threadId, runId: turn.runId });
          asked = true;
        } catch (error) {
          if (!/not interruptible/.test(engineRefusal(error))) return;
        }
      }
      await new Promise(resolve => setTimeout(resolve, 200));
    }
  }

  async steer(message: string): Promise<void> {
    if (!this.turn || this.turn.cancelled) throw named("PiTurnNotRunningError", "No turn is running in this Chat; send the message normally.");
    await this.engine.rpc.call("orchestration.dispatchCommand", { type: "message.dispatch", commandId: randomUUID(), createdBy: "user", creationSource: "web", threadId: this.threadId, messageId: randomUUID(), text: message, attachments: [], dispatchMode: { type: "steer_active" } });
  }

  /** Puts the Chat's tools where its harness finds them: once, before its first message goes out. */
  private async offerTools(): Promise<void> {
    if (this.withdrawTools) return;
    // A Mac whose helper cannot load still chats; the harness is simply not offered the computer.
    this.computer = await this.options.computer?.tools({ cwd: this.connectedFolderRoot, stop: () => void this.abort("You took the computer back.") })
      .catch(error => { console.warn("Computer Control is unavailable in this Chat:", error instanceof Error ? error.message : String(error)); return undefined; });
    this.withdrawTools = this.engine.tools.offer(this.threadId, { cwd: this.connectedFolderRoot, tools: [...this.tools, ...(this.computer?.tools ?? [])] });
  }

  async stop(): Promise<void> {
    await this.abort("AmpleFile is closing");
    this.withdrawTools?.();
    this.withdrawTools = undefined;
    await this.computer?.close().catch(() => undefined);
    this.computer = undefined;
  }

  getTurnWorkTrail() { return this.lastTurn?.view.workTrail() ?? []; }
  getTurnPresentation() { return this.lastTurn?.view.presentation(true); }
  getTurnLivePresentation(taskId?: string) {
    if (!this.lastTurn || (taskId !== undefined && taskId !== this.lastTurn.taskId)) return undefined;
    return this.lastTurn.view.live();
  }
  getTurnUsage() { return this.lastTurn?.usage ?? null; }
  /** Harnesses run their own sub-agents; the engine reports their work as steps of the turn. */
  getTurnHelperRuns() { return []; }

  private state(): PiConversationState {
    const { used = null, window = null } = this.context ?? {};
    return {
      sessionId: this.threadId,
      model: { provider: this.harness.id, id: this.harness.model, name: this.modelName ?? this.harness.model },
      usage: { contextTokens: used, contextWindow: window, contextPercent: used !== null && window ? (used / window) * 100 : null, totalTokens: used ?? 0, cost: 0 },
      thinkingLevel: this.thinkingLevel ?? this.reasoningNow?.initial ?? "off",
      thinkingLevels: this.reasoningNow?.levels ?? [],
      activeTools: [...this.tools, ...(this.computer?.tools ?? [])].map(tool => tool.name),
      isStreaming: Boolean(this.turn && !this.turn.silent), isCompacting: this.compacting,
    };
  }

  async getState(): Promise<PiConversationState> {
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
    this.pinned = { id: provider, model: modelId };
    await this.useChosenHarness();
  }

  /** The level goes to the harness with the next message. */
  async setThinkingLevel(level: string): Promise<{ level: string; available: string[] }> {
    await this.useChosenHarness();
    const reasoning = await this.readReasoning();
    if (!reasoning) return { level: "off", available: [] };
    if (!reasoning.levels.includes(level)) throw new Error(`This model has no "${level}" reasoning level.`);
    this.thinkingLevel = level;
    return { level, available: reasoning.levels };
  }

  setSessionName(): void {}

  /**
   * The engine writes a title after the first message of a thread; this waits
   * for it. Null when this client did not start the thread or no title came.
   */
  async generateConversationTitle(): Promise<string | null> {
    const seed = this.titleSeed;
    if (!seed) return null;
    this.titleSeed = null;
    return new Promise<string | null>(resolve => {
      const settle = (title: unknown) => {
        if (typeof title !== "string" || !title.trim() || title.trim() === seed) return;
        clearTimeout(timer);
        stream.cancel();
        resolve(title.trim());
      };
      const stream = this.engine.rpc.stream("orchestration.subscribeThread", { threadId: this.threadId }, (frame: any) => {
        if (frame.kind === "snapshot") settle(frame.projection?.thread?.title);
        else if (frame.kind === "event" && frame.event.type === "thread.metadata-updated") settle(frame.event.payload?.title);
      });
      const timer = setTimeout(() => { stream.cancel(); resolve(null); }, TITLE_WAIT_MS);
      stream.done.then(() => resolve(null), () => resolve(null));
    });
  }

  /** Asks the harness to summarize its session now, the way its own `/compact` does. */
  async compact(customInstructions?: string, options: { quiet?: boolean } = {}): Promise<void> {
    if (this.turn) throw new Error("Wait for the current turn to finish before compacting this Chat.");
    if (!options.quiet) this.emit("event", { type: "status", message: "Compacting conversation context.", conversationId: this.conversationId, turnId: null } as PiChatEvent);
    this.compacting = true;
    try {
      await this.exchange({ silent: true }, async () => ({ text: ["/compact", customInstructions?.trim()].filter(Boolean).join(" "), attachments: [] }));
      await this.notices;
    } finally {
      this.compacting = false;
    }
  }

  backgroundCompactionDue(): boolean { return false; }
  abortCompaction(): void { if (this.turn?.silent) void this.abort("Compaction was stopped."); }
  async infer(): Promise<never> { throw new Error("Suggestions need a model connected in Settings → AI Models."); }
}
