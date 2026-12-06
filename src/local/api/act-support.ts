/**
 * What the act facade shares with the routes: the operation wrapper that maps
 * errors to the CLI's typed vocabulary, action records under an AmpleFile
 * Agent parent, bounded file reads, and the refs the act lane returns.
 */

import { createHash } from "node:crypto";
import { readFile, stat } from "node:fs/promises";
import { resolve } from "node:path";
import type { ConversationSummary } from "../agent/chat-store.js";
import { classifyAmpleFileAgentAttachments, type AmpleFileAgentAttachmentRef } from "../amplefile-agent-attachments.js";
import type { AmpleFileRequestActionCommand } from "../requests/request-records.js";
import { AmpleFileRequestStore } from "../requests/request-store.js";
import type { ConnectedFolderCheckpoint, ConnectedFolderFileVersion } from "../history.js";
import {
  parseConnectedFolderAppearanceProposal,
  type ConnectedFolderAppearanceCustomization,
  type ConnectedFolderAppearanceProposal,
} from "../../shared/connected-folder-appearance.js";
import { ampleFileAgentRoot } from "../state-paths.js";
import { AmpleFileCliError } from "../cli/protocol.js";
import type {
  AmpleFileActChatLifecycleState,
  AmpleFileActCheckpointSummary,
  AmpleFileActConversationRef,
  AmpleFileActFileVersionRef,
  AmpleFileActConnectedFolderRef,
} from "../cli/act-facade.js";
import type { ConnectedFolderSummary } from "../connected-folder.js";
import { normalizeConnectedFolderRelativePath } from "./file-changes.js";
import { automationErrorStatus, errorMessage } from "./http.js";
import { plainSystemCallError } from "./plain-file-error.js";
import type { LocalApiState } from "./state.js";

export async function classifyActAmpleFileAgentAttachments(raw: string[], cwd: string | undefined): Promise<AmpleFileAgentAttachmentRef[]> {
  if (!raw.length) return [];
  try {
    return await classifyAmpleFileAgentAttachments(raw, cwd ?? ampleFileAgentRoot());
  } catch (error) {
    throw new AmpleFileCliError("usage", errorMessage(error), { cause: error });
  }
}

/**
 * Records an act whose effect has already landed. Attribution is the
 * receipt's story, not the act: if writing it fails, the act still succeeded,
 * and reporting an error would invite a retry that repeats the effect (a
 * second copy, a second turn). The failure is logged instead.
 */
export async function recordLandedAction(
  state: LocalApiState,
  parentTaskId: string | undefined,
  action: Parameters<AmpleFileRequestStore["recordAction"]>[1],
): Promise<void> {
  try {
    await state.requests.recordAction(parentTaskId, action);
  } catch (error) {
    console.warn(`AmpleFile could not record ${action.command} on its request; the act itself completed: ${errorMessage(error)}`);
  }
}

/**
 * Attributes one applied facade mutation to its explicitly named management
 * request, so the request's recorded story stays complete across every landed
 * verb. Connected Folder–free acts (Everywhere-scope tools) record
 * no Connected Folder fields. `chat.send` keeps its own inline recording because it also
 * threads child-task bookkeeping and post-acceptance cancellation.
 */
export async function recordFacadeAction(
  state: LocalApiState,
  parentTaskId: string | undefined,
  input: {
    command: AmpleFileRequestActionCommand;
    connectedFolder?: Pick<ConnectedFolderSummary, "id" | "name" | "connectedFolderRoot">;
    conversationId?: string;
    checkpointId?: string | null;
    taskId?: string;
    copied?: string[];
  },
): Promise<void> {
  if (!parentTaskId) return;
  await recordLandedAction(state, parentTaskId, {
    command: input.command,
    at: new Date().toISOString(),
    ...(input.connectedFolder ? { connectedFolderId: input.connectedFolder.id, connectedFolderName: input.connectedFolder.name } : {}),
    ...(input.conversationId ? { conversationId: input.conversationId } : {}),
    ...(input.checkpointId !== undefined ? { checkpointId: input.checkpointId } : {}),
    ...(input.taskId ? { taskId: input.taskId } : {}),
    ...(input.copied ? { copied: input.copied } : {}),
  });
}

/**
 * Splits one Connected Folder–relative act path into the parent and name the
 * window's New Folder and New File send, so `files mkdir`/`files create` call
 * the same owners in `file-changes.ts` with the same inputs.
 */
export function splitActEntryPath(rawPath: string, missingMessage: string): { parentPath: string; name: string } {
  const target = normalizeConnectedFolderRelativePath(rawPath);
  if (!target.trim()) throw new AmpleFileCliError("usage", missingMessage);
  const lastSlash = target.lastIndexOf("/");
  return {
    parentPath: lastSlash === -1 ? "" : target.slice(0, lastSlash),
    name: lastSlash === -1 ? target : target.slice(lastSlash + 1),
  };
}

/** Banner-image data URLs dominate a proposal's size; anything past this bound is not a typed proposal. */
const maxActAppearanceProposalBytes = 1_048_576;

/**
 * Reads and validates one typed `connected-folder-appearance` proposal file, resolved
 * host-side against the caller's working directory — the same file-borne
 * input pattern as `automations enable --proposal`. Nothing but the typed proposal
 * is accepted: no free-form argv colors, no other JSON shapes.
 */
export async function readConnectedFolderAppearanceProposalFile(rawPath: string, cwd: string): Promise<ConnectedFolderAppearanceProposal> {
  const parsed = await readBoundedActJsonFile(rawPath, cwd, maxActAppearanceProposalBytes, "appearance proposal");
  try {
    return parseConnectedFolderAppearanceProposal(parsed);
  } catch (error) {
    throw new AmpleFileCliError("usage", errorMessage(error), { cause: error });
  }
}

async function readBoundedActJsonFile(
  rawPath: string,
  cwd: string,
  maximumBytes: number,
  label: string,
): Promise<unknown> {
  if (!rawPath.trim()) throw new AmpleFileCliError("usage", `A ${label} file path is required.`);
  const path = resolve(cwd, rawPath);
  const info = await stat(path).catch(() => null);
  if (!info || !info.isFile()) throw new AmpleFileCliError("notFound", `The ${label} file was not found: ${rawPath}.`);
  if (info.size > maximumBytes) {
    throw new AmpleFileCliError("usage", `The ${label} file is larger than ${maximumBytes} bytes and cannot be a typed AmpleFile file.`);
  }
  try {
    return JSON.parse(await readFile(path, "utf8")) as unknown;
  } catch (error) {
    throw new AmpleFileCliError("usage", `The ${label} file is not valid JSON.`, { cause: error });
  }
}

/**
 * Short content digest used as a receipt-safe reference: receipts and act
 * output carry identifiers and digests, never customization or presentation
 * payloads. Store-normalized values serialize deterministically, so equal
 * content yields equal refs.
 */
function shortContentRef(value: unknown): string {
  return `sha256:${createHash("sha256").update(JSON.stringify(value)).digest("hex").slice(0, 16)}`;
}

export function appearanceCustomizationRef(customization: ConnectedFolderAppearanceCustomization | null): string | null {
  return customization === null ? null : shortContentRef(customization);
}

export function appearanceCustomizationsEqual(
  left: ConnectedFolderAppearanceCustomization | null,
  right: ConnectedFolderAppearanceCustomization | null,
): boolean {
  return JSON.stringify(left ?? null) === JSON.stringify(right ?? null);
}

export async function runActOperation<T>(operation: () => Promise<T>): Promise<T> {
  try {
    return await operation();
  } catch (thrown) {
    if (thrown instanceof AmpleFileCliError) throw thrown;
    // A failed system call never shows a full path: a file refusal (EACCES,
    // EEXIST, …) reads as the window says it, with the status its cause
    // deserves, and any other failed call is a plain failure. Errors that
    // are not system calls, such as a package manager's "E404", pass through.
    const error = plainSystemCallError(thrown);
    // Exactly the HTTP boundary's status translation (sendError), so a
    // route error means the same thing on both surfaces.
    const statusCode = typeof (error as { statusCode?: unknown })?.statusCode === "number"
      ? (error as { statusCode: number }).statusCode
      : automationErrorStatus(error);
    const message = error instanceof Error ? error.message : String(error ?? "Connected Folder act command failed.");
    if (statusCode === 400) throw new AmpleFileCliError("usage", message, { cause: error });
    if (statusCode === 403) throw new AmpleFileCliError("permissionDenied", message, { cause: error });
    if (statusCode === 404) throw new AmpleFileCliError("notFound", message, { cause: error });
    if (statusCode === 503) throw new AmpleFileCliError("unavailable", message, { cause: error });
    if (statusCode === 409) throw new AmpleFileCliError("conflict", message, { cause: error });
    throw new AmpleFileCliError("failure", message, { cause: error });
  }
}

export function toActConnectedFolderRef(connectedFolder: Pick<ConnectedFolderSummary, "id" | "name" | "connectedFolderRoot">): AmpleFileActConnectedFolderRef {
  return { id: connectedFolder.id, name: connectedFolder.name, connectedFolderRoot: connectedFolder.connectedFolderRoot };
}

export function toActConversationRef(conversation: ConversationSummary): AmpleFileActConversationRef {
  return {
    id: conversation.id,
    title: conversation.title,
    createdAt: conversation.createdAt,
    updatedAt: conversation.updatedAt,
    archivedAt: conversation.archivedAt ?? null,
    snoozedUntil: conversation.snoozedUntil ?? null,
  };
}

export function toActChatLifecycleState(conversation: ConversationSummary): AmpleFileActChatLifecycleState {
  return {
    archivedAt: conversation.archivedAt ?? null,
    snoozedUntil: conversation.snoozedUntil ?? null,
  };
}

/** Manifest-summary projection: counts and identifiers, never per-file listings. */
export function toActCheckpointSummary(checkpoint: ConnectedFolderCheckpoint): AmpleFileActCheckpointSummary {
  return {
    checkpointId: checkpoint.checkpointId,
    createdAt: checkpoint.createdAt,
    ...(checkpoint.label ? { label: checkpoint.label } : {}),
    reason: checkpoint.reason,
    scope: checkpoint.scope,
    fileCount: checkpoint.fileCount,
    totalBytes: checkpoint.totalBytes,
    skippedFileCount: checkpoint.skippedFiles.length,
  };
}

export function toActFileVersionRef(version: ConnectedFolderFileVersion): AmpleFileActFileVersionRef {
  return {
    path: version.path,
    hashSha256: version.hashSha256,
    sizeBytes: version.sizeBytes,
    modifiedAt: version.modifiedAt,
    capturedAt: version.capturedAt,
    checkpointId: version.checkpointId,
    ...(version.checkpointLabel ? { checkpointLabel: version.checkpointLabel } : {}),
  };
}

