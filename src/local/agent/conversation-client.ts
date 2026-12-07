/**
 * What the rest of the app asks of a Chat: a client that runs its turns on the
 * AmpleFile Engine, on whichever AI agent app the engine drives.
 */
import type { RuntimeQuestion } from "../../shared/runtime-question.js";
import type { AssistantPresentation, ChatLiveTurnPresentation, ChatToolEdit, ChatWorkTrailEntry } from "../../shared/chat-presentation.js";
import type { ConversationState, TurnContext } from "./chat-turn.js";
import type { AmpleFileDurableTurnUsage } from "./turn-store.js";

export interface ConversationClient {
  /** Runs one turn and resolves with the assistant's final text. */
  prompt(message: string, context?: TurnContext): Promise<string>;
  steer(message: string, taskId: string, requestId: string): Promise<void>;
  /** True when a turn was running and has been told to stop. */
  abort(): Promise<boolean>;
  stop(): Promise<void>;
  compact(customInstructions?: string): Promise<void>;
  getState(): Promise<ConversationState>;
  setModel(provider: string, modelId: string): Promise<void>;
  setThinkingLevel(level: string): Promise<{ level: string; available: string[] }>;
  generateConversationTitle(): Promise<string | null>;
  completedRunId(taskId: string): string | undefined;
  getTurnUsage(taskId: string): AmpleFileDurableTurnUsage | null;
  runtimeQuestions?(taskId: string): RuntimeQuestion[];
  answerRuntimeQuestion?(taskId: string, requestId: string, answers: unknown): Promise<void>;
  readLiveEdit?(itemId: string, revision: string, step: number): Promise<ChatToolEdit | undefined>;
  getTurnWorkTrail(): ChatWorkTrailEntry[];
  getTurnPresentation(): AssistantPresentation | undefined;
  getTurnLivePresentation(taskId?: string): ChatLiveTurnPresentation | undefined;
  on(event: "event", listener: (payload: any) => void): unknown;
}
