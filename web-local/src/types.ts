import type { AppSetupState, AppUpdate } from "../../src/shared/harness-setup";
import type { AccentIdentity, ConnectedFolderAppearanceState } from "../../src/shared/connected-folder-appearance";
export type AppTypographyFont = "default" | "stable" | "verdana" | "aptos";

import type { ConnectedFolderSummary } from "../../src/shared/connected-folder-summary";
export type { ConnectedFolderLocation, ConnectedFolderSummary } from "../../src/shared/connected-folder-summary";

export interface ConnectedFolderCustomization {
  schema?: 1 | 2;
  color?: string;
  color2?: string;
  primary?: AccentIdentity;
  secondary?: AccentIdentity;
  iconName?: string;
  bannerName?: string;
  bannerImage?: string | null;
  bannerImagePosition?: ConnectedFolderBannerImagePosition;
  bannerPreset?: import("../../src/shared/connected-folder-appearance").ConnectedFolderAppearanceBannerPresetId;
  bannerFraming?: import("../../src/shared/connected-folder-appearance").ConnectedFolderAppearanceBannerFraming;
  bannerLayout?: import("../../src/shared/connected-folder-appearance").ConnectedFolderAppearanceBannerLayout;
  bannerIconStyle?: import("../../src/shared/connected-folder-appearance").ConnectedFolderAppearanceBannerIconStyle;
  bannerTitleFill?: import("../../src/shared/connected-folder-appearance").ConnectedFolderAppearanceBannerTitleFill;
}

export type ConnectedFolderCustomizationMap = Record<string, ConnectedFolderCustomization>;
export type ConnectedFolderCustomizationPatch = ConnectedFolderCustomization;
export interface ConnectedFolderColorOption { label: string; color: string; soft: string; border: string }
export interface ConnectedFolderBannerOption { name: string; label: string }
export type ConnectedFolderBannerImagePosition = "top" | "center" | "bottom";

export interface TreeEntry {
  name: string;
  path: string;
  kind: "file" | "folder";
  sizeBytes?: number;
  updatedAt?: string;
  hasChildren?: boolean;
  ignored?: boolean;
  descendantIgnoredCount?: number;
  children?: TreeEntry[];
  /** Its own registered Connected Folder: Files shows it as a door, not a subtree. */
  nestedFolder?: true;
  /** Only in a listing asked for with `includeLinks=1`: a symbolic link, never followed; a linked folder has no children here. */
  link?: {
    /** What it points to now; `missing` covers a broken link and a loop. */
    target: "file" | "folder" | "missing";
    /** The target's absolute path, for display. */
    targetPath: string;
  };
  /** Only in a listing asked for with `includeHidden=1`: the system file manager hides this entry by default. */
  hidden?: true;
  /**
   * On a Mac: this folder, or the folder this link points to, is a package
   * Finder shows as one item, an app or a document (src/shared/mac-packages.ts).
   * Opening it opens it in its app; Show Package Contents goes inside.
   */
  package?: true;
}

export interface ConversationSummary {
  turnModel?: import("../../src/shared/model-defaults").ModelChoice;
  children?: import("../../src/shared/chat-child").ChatChildLink[];
  id: string;
  title: string;
  createdAt?: string;
  updatedAt: string;
  archivedAt?: string | null;
  snoozedUntil?: string | null;
}

export interface ChatMessageLanding {
  title?: string;
  summary: string;
  nextActions: string[];
  followUpPrompt: string | null;
  conversationTitle?: string;
  generatedAt: string;
  provider: string;
  model: string;
}

export interface ChatMessage {
  id: string;
  role: "user" | "assistant" | "system";
  content: string;
  createdAt: string;
  kind?: "conversation_title" | "conversation_lifecycle" | "assistant_continuation" | "context_compaction";
  titleSource?: "placeholder" | "generated" | "attempted" | "manual";
  lifecycle?: { archived?: boolean; snoozedUntil?: string | null };
  landing?: ChatMessageLanding;
  workTrail?: ChatMessageWorkTrailEntry[];
  assistantPresentation?: import("../../src/shared/chat-presentation").AssistantPresentation;
  interruption?: ChatMessageInterruption;
  /** Files sent with a user message, as Connected Folder–relative paths. */
  attachments?: { kind: "file" | "folder" | "url"; target: string; name: string }[];
  turnId?: string;
  requestId?: string;
  /** Sent into an already-running turn; the agent saw it after its current step. */
  delivery?: "steer";
}

export interface ChatMessageInterruption {
  reason: "provider_error" | "setup_error" | "assistant_error" | "cancelled" | "app_interrupted";
  message: string;
  retryAttempts: number;
  provider: string | null;
  model: string | null;
  activities: ChatMessageInterruptionActivity[];
  /** The saved content is the model's own reply so far, not a placeholder AmpleFile wrote. Absent in records older builds wrote. */
  partialResponse?: true;
}

export interface ChatMessageInterruptionActivity {
  message: string;
  detail?: string;
  toolName?: string;
  toolTitle?: string;
  phase?: AgentActivityPhase;
}

type ChatEditDetail = import("../../src/shared/chat-presentation").ChatEditDetail;
export type ChatMessageWorkTrailEntry = import("../../src/shared/chat-presentation").ChatWorkTrailEntry & { editDetail?: ChatEditDetail };

export type AgentActivityPhase = NonNullable<ChatMessageWorkTrailEntry["phase"]>;
export interface RuntimePreviewEntry extends Omit<import("../../src/shared/chat-presentation").ChatLiveWorkTrailEntry, "kind"> {
  kind: "thinking" | "tool" | "progress" | "command";
  /** A light Engine transcript already supplies the step label. */
  recordedTitle?: string;
}

export type ChatActivityStatus = "running" | "attention";
export type ChatLifecycleView = "active" | "snoozed" | "archived";

type ContextAttachmentMode = "full_original_text" | "full_extracted_text" | "image" | "path_only_reference";
export interface ContextAttachment {
  sourcePath: string;
  /** A folder reference ("Work on this folder" in the file manager). */
  sourceKind?: "folder";
  sourceFileName: string;
  sourceSizeBytes: number;
  mode: ContextAttachmentMode;
  includedInPrompt: boolean;
  reason: string | null;
  estimatedTokens: number;
  budgetTokens: number;
  provenance: string[];
  warnings: string[];
  userLabel: string;
  detail: string;
}
/**
 * Sends a message at once with these Connected Folder paths as references: the
 * file manager's message box hands its words and selection to
 * the Chat it opens in the panel.
 */
export interface ChatSendRequest {
  id: number;
  text: string;
  paths: readonly string[];
}
export interface ChatSendFailure {
  id: number;
  text: string;
  message: string;
}

export interface PendingChatSend {
  conversation: ConversationSummary;
  content: string;
  requestId: string;
  userMessageId: string;
  localUserMessage: ChatMessage;
  contextPaths: string[];
  transientConversation: boolean;
  draftStorageKey: string;
  /** Connected Folder Workers the message @-mentions. */
  addressedConnectedFolderIds?: string[];
}
export interface ConnectedFolderFixtureConversation extends ConversationSummary {
  runtimeQuestion?: import("../../src/shared/runtime-question").RuntimeQuestion;
  messages: ChatMessage[];
  runtimePreviews?: RuntimePreviewEntry[];
  running?: boolean;
  streamingAssistant?: string;
  contextAttachments?: ContextAttachment[];
}

export interface AgentStatus {
  ready: boolean;
  configured: boolean;
  provider: string | null;
  model: string | null;
  error: string | null;
}

export interface AgentModel {
  provider: string;
  providerName?: string;
  id: string;
  name: string;
  authConfigured: boolean;
  /** The heading the model picker lists this model under, when the server names one. */
  group?: string;
}

/** A harness on this computer that can run Chats, when Chats run on the AmpleFile Engine. */
export interface AgentHarness {
  setup?: AppSetupState;
  update?: AppUpdate;
  id: string;
  name: string;
  installed: boolean;
  ready: boolean;
  signedIn: boolean | null;
  version: string | null;
  message: string | null;
  setupUrl: string;
  installCommand: string;
  signInCommand: string;
  models: Array<{ id: string; name: string; group?: string }>;
}


export interface ComposerState {
  model?: { provider: string; id: string; name: string };
  thinkingLevel: string;
  thinkingLevels: string[];
}

export interface ConversationRuntime {
  model?: { provider: string; id: string; name: string };
  usage: {
    contextTokens: number | null;
    contextWindow: number | null;
    contextPercent: number | null;
    totalTokens: number | null;
  };
  thinkingLevel: string;
  /** Levels the current model supports, in ascending order. */
  thinkingLevels?: string[];
  isStreaming: boolean;
  isCompacting: boolean;
  canCompact: boolean;
}

export interface ConnectedFolderCheckpoint {
  checkpointId: string;
  createdAt: string;
  label?: string;
  reason: string;
  fileCount: number;
}

export interface FileVersionEntry {
  path: string;
  hashSha256: string;
  sizeBytes: number;
  modifiedAt: string;
  capturedAt: string;
  checkpointId: string;
  checkpointLabel?: string;
  source?: "checkpoint" | "edit";
}
export interface FileVersionRestoreOutcome {
  restored: boolean;
  path: string;
  hashSha256: string;
  previousHashSha256: string | null;
  safetyCheckpointId: string;
}

export interface LocalEventStream {
  onmessage: ((event: { data: string; lastEventId?: string }) => void) | null;
  onopen: (() => void) | null;
  onerror: ((error: unknown) => void) | null;
  lastEventId?: string;
  close: () => void;
}

export type ConnectedFolderFileEvent =
  | { type: "ready"; recursive: boolean }
  | { type: "file_event"; eventType: string; path: string | null }
  | { type: "error"; message: string };

export interface ChatStreamEvent {
  type: "status" | "turn_state" | "turn_snapshot" | "assistant_delta" | "assistant_message" | "assistant_thinking" | "tool" | "error" | "done" | "queued_message" | "runtime" | "context_compacted";
  conversationId: string;
  runtime?: ConversationRuntime;
  chatMessage?: ChatMessage;
  running?: boolean;
  turnId?: string | null;
  message?: string;
  text?: string;
  toolName?: string;
  /** Readable name for a tool whose registered name is not. */
  toolTitle?: string;
  toolCallId?: string;
  phase?: AgentActivityPhase;
  thinkingPhase?: "start" | "delta" | "end";
  detail?: string;
  workTrailId?: string;
  order?: number;
  startedAt?: number;
  durationMs?: number;
  edit?: import("../../src/shared/chat-presentation").ChatToolEdit;
  editDetail?: ChatEditDetail;
  image?: import("../../src/shared/chat-presentation").ChatToolImage;
  assistantPresentation?: import("../../src/shared/chat-presentation").AssistantPresentation;
  presentation?: import("../../src/shared/chat-presentation").ChatLiveTurnPresentation;
  /** The Chat's queued message, held by the app for every window. */
  queued?: { content: string; updatedAt: string; held?: boolean } | null;
  /** The app's number for this queue change; a higher one is newer. */
  revision?: number;
  /** Files that went out with a sent queued message. */
  sentContextPaths?: string[];
}

export interface BootstrapResponse { connectedFolders: ConnectedFolderSummary[]; agent: Pick<AgentStatus, "configured">; appearance?: ConnectedFolderAppearanceState }
interface ShortcutRow { keys: string[]; action: string }
export interface ShortcutGroup { title: string; rows: ShortcutRow[] }
