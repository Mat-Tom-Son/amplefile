/**
 * What the rest of the app asks of a Chat: a client that runs its turns on the
 * AmpleFile Engine, on whichever AI agent app the engine drives.
 */
import type { AssistantPresentation, ChatLiveTurnPresentation, ChatWorkTrailEntry } from "../../shared/chat-presentation.js";
import type { ConversationState, TurnContext } from "./chat-turn.js";
import type { AmpleFileDurableTurnUsage } from "./turn-store.js";

export interface ConversationClient {
  /** Runs one turn and resolves with the assistant's final text. */
  prompt(message: string, context?: TurnContext): Promise<string>;
  steer(message: string): Promise<void>;
  /** True when a turn was running and has been told to stop. */
  abort(): Promise<boolean>;
  stop(): Promise<void>;
  compact(customInstructions?: string): Promise<void>;
  getState(): Promise<ConversationState>;
  setModel(provider: string, modelId: string): Promise<void>;
  setThinkingLevel(level: string): Promise<{ level: string; available: string[] }>;
  generateConversationTitle(): Promise<string | null>;
  getTurnUsage(): AmpleFileDurableTurnUsage | null;
  getTurnWorkTrail(): ChatWorkTrailEntry[];
  getTurnPresentation(): AssistantPresentation | undefined;
  getTurnLivePresentation(taskId?: string): ChatLiveTurnPresentation | undefined;
  /** `event` carries each Chat stream event; `file-tool-wrote` each file the turn's own file tools placed. */
  on(event: "event" | "file-tool-wrote", listener: (payload: any) => void): unknown;
}
