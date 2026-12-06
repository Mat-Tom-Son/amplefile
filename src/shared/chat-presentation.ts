/** Optional portable presentation data; the existing message content remains authoritative. */
export interface AssistantPresentation {
  version: 1;
  /** UTF-16 offsets into the unchanged ChatMessage.content string. */
  segments: AssistantPresentationSegment[];
  /** Some later segment boundaries were omitted because the metadata limit was reached. */
  truncated: boolean;
}

export interface AssistantPresentationSegment {
  start: number;
  end: number;
  kind: "progress" | "final" | "command";
  /** Turn-local chronology shared with work-trail rows; absent when the turn recorded none. */
  order?: number;
}

/** Selected native edit evidence, not a raw tool result or a currently live file preview. */
export interface ChatToolEdit {
  /** A validated Connected Folder–relative path, with portable forward slashes. */
  path: string;
  /** The harness's display diff at the time of the successful edit; never a runnable patch. */
  diff: string;
  firstChangedLine?: number;
  truncated: boolean;
}

export const maxAssistantPresentationSegments = 256;
export const maxChatFileLinkCandidates = 32;
/** A readable tool name, with room to spare. */
export const maxChatToolTitleLength = 200;
export const maxChatToolEditDiffBytes = 16 * 1024;

/**
 * A picture generate_image made, shown under the reply. The bytes
 * stay in AmpleFile's machine-local app state; the Chat log carries only this.
 */
export interface ChatToolImage {
  /** Machine-local generated-picture id: 32 lowercase hex characters. */
  id: string;
  /** The file name used when the picture is added to the folder. */
  name: string;
  mimeType: string;
  width?: number;
  height?: number;
  /** Connected Folder–relative path when the Worker saved it in the folder itself. */
  path?: string;
}
export const maxTurnToolEditDiffBytes = 64 * 1024;

export interface ChatWorkTrailEntry {
  child?: import("./chat-child.js").ChatChild;
  kind: "thinking" | "tool";
  text: string;
  detail?: string;
  toolName?: string;
  /** Readable label supplied by the harness or host. */
  toolTitle?: string;
  phase?: "queued" | "running" | "streaming" | "complete" | "error" | "interrupted";
  edit?: ChatToolEdit;
  /** generate_image's picture, on a completed step. */
  image?: ChatToolImage;
  durationMs?: number;
  /** Assigned once at the first event for this row. */
  order?: number;
}

/** A renderer can request this excerpt from its own Chat. Never stored in the portable log. */
export interface ChatEditDetail {
  path: string;
  query: string;
  firstChangedLine?: number;
}

export interface ChatLiveWorkTrailEntry extends ChatWorkTrailEntry {
  editDetail?: ChatEditDetail;
  /** Stable within one turn; never inferred from a renderer's clock. */
  id: string;
  /** Epoch milliseconds for a currently active thinking row. */
  startedAt?: number;
}

/** Transient read projection; a host restart does not resume this work. */
export interface ChatLiveTurnPresentation {
  text: string;
  assistantPresentation?: AssistantPresentation;
  workTrail: ChatLiveWorkTrailEntry[];
  truncated: boolean;
  textTruncated?: boolean;
}

/** Leaves room for the plain text field in the 512 KiB stream queue. */
export const maxLiveTurnPresentationBytes = 192 * 1024;
