/**
 * What an Automation's steps do through the local API: the hop ports for
 * chat, files, and agent steps, resolving the files a step names, and
 * measuring them.
 */

import { providerStatusLabel } from "../../shared/model-defaults.js";
import { engineChoices } from "./engine-models.js";
import { lstat, mkdtemp, readdir, rm, writeFile } from "node:fs/promises";
import { basename, join } from "node:path";
import { tmpdir } from "node:os";
import { createConversation } from "../agent/chat-store.js";
import { getConnectedFolderCheckpoint, readConnectedFolderBlob } from "../history.js";
import { resolveFolderTargets } from "../automations/folder-targets.js";
import { ampleFileAutomationPlacedFileIds } from "../automations/automation-file-observer.js";
import { ampleFileAutomationBounds } from "../automations/automation-declarations.js";
import type { AmpleFileAutomationCheckpointManifestEntry, AmpleFileAutomationHopPorts } from "../automations/automation-service.js";
import {
  assertOutsideNestedFolders,
  getConnectedFolder,
  resolveConnectedFolderPath,
  withConnectedFolderHistoryOperations,
} from "../connected-folder.js";
import { ampleFileAgentScopeForRoutes } from "./amplefile-agent-routes.js";
import { getClient } from "./conversation-clients.js";
import { httpError } from "./http.js";
import { waitForSettledRequest } from "./request-records.js";
import { copyFilesWithHistory } from "./file-changes.js";
import { reserveCapabilityMutation } from "./reservations.js";
import type { LocalApiState, TurnCheckpointEvent } from "./state.js";
import { acceptConversationTurn } from "./turn-acceptance.js";

/**
 * The automation executor's hop ports: the same in-process internals the act
 * facade uses — turn acceptance in a fresh Chat, a new thread of the
 * AmpleFile Agent, and the files-add copy with its restore point — honoring
 * aborts through each domain's own abort path,
 * and returning identifiers and counts only. The executor fills every
 * placeholder before it calls a message port, so `message` is exactly what
 * the hop sends.
 */
export function createAutomationHopPorts(state: LocalApiState): AmpleFileAutomationHopPorts {
  return {
    async chat(step, message, context) {
      const connectedFolder = await getConnectedFolder(step.connectedFolder);
      const conversation = await createConversation(connectedFolder.connectedFolderRoot);
      // A step's own model applies to this new Chat only: it is pinned to the
      // Chat without touching the Connected Folder's or anyone's defaults.
      if (step.model) await (await getClient(state, connectedFolder.id, connectedFolder.connectedFolderRoot, conversation.id)).setModel(step.model.provider, step.model.id);
      const checkpoints: { pre?: string; post?: string } = {};
      const observer = (event: TurnCheckpointEvent): void => {
        if (event.connectedFolderId !== connectedFolder.id || event.conversationId !== conversation.id) return;
        if (event.reason === "pre_turn") checkpoints.pre ??= event.checkpointId;
        else checkpoints.post = event.checkpointId;
      };
      state.turnCheckpointListeners.add(observer);
      try {
        const { taskId } = await acceptConversationTurn(state, connectedFolder, conversation.id, {
          content: message,
          contextPaths: [],
          actorKind: "system",
          automationSource: { automationId: context.automationId, title: context.title },
        });
        // Acts and file writes in this turn's request lineage are the run's own.
        context.turnAccepted(taskId);
        const settled = await waitForSettledRequest(state, taskId, context.signal);
        return {
          conversationId: conversation.id,
          turnTaskId: taskId,
          ...settled,
          ...(checkpoints.pre !== undefined ? { preCheckpointId: checkpoints.pre } : {}),
          ...(checkpoints.post !== undefined ? { postCheckpointId: checkpoints.post } : {}),
        };
      } finally {
        state.turnCheckpointListeners.delete(observer);
      }
    },
    // An agent hop always opens a *new* thread, never the person's live
    // management thread: standing behavior must not entangle a conversation
    // someone is in the middle of, and turn-conflict rejection stays exact.
    // The acceptance shape is byte-for-byte the one `agent send` uses.
    async ampleFileAgent(step, message, context) {
      if (state.ampleFileAgentInstructionsError) {
        throw new Error("The AmpleFile Agent is unavailable because AmpleFile could not prepare its instructions.");
      }
      const scope = ampleFileAgentScopeForRoutes(state);
      const conversation = await createConversation(scope.rootPath);
      if (step.model) await (await getClient(state, scope.id, scope.rootPath, conversation.id)).setModel(step.model.provider, step.model.id);
      const { taskId } = await acceptConversationTurn(state, { id: scope.id, connectedFolderRoot: scope.rootPath }, conversation.id, {
        content: message,
        contextPaths: [],
        actorKind: "system",
        ampleFileAgentAttachments: [],
        automationSource: { automationId: context.automationId, title: context.title },
      });
      // Acts and file writes in this turn's request lineage are the run's own.
      context.turnAccepted(taskId);
      const settled = await waitForSettledRequest(state, taskId, context.signal);
      return {
        conversationId: conversation.id,
        turnTaskId: taskId,
        ...settled,
      };
    },
    async modelProblem(model) {
      const choices = engineChoices(state);
      // A step's model is one of an AI agent app's.
      const provider = (await choices.list()).find((item) => item.id === model.provider);
      const known = provider?.models.find((item) => item.id === model.id);
      if (!provider || !known) return `AmpleFile does not know the model ${model.id} from ${model.provider}. Choose one Settings → AI Models lists.`;
      return providerStatusLabel(provider) === "Ready" ? null : `${known.name} needs ${provider.name} ready in Settings → AI Providers first.`;
    },
    async files(step, source, context) {
      // Both folders' History is claimed at once before either is reserved,
      // so a hop waiting for History holds no turns off in either folder.
      const claimed = await Promise.all([getConnectedFolder(step.fromConnectedFolder), getConnectedFolder(step.toConnectedFolder)]);
      return withConnectedFolderHistoryOperations(claimed.map((connectedFolder) => connectedFolder.connectedFolderRoot), async () => {
        const reserved: string[] = [];
        try {
          for (const id of [...new Set([step.fromConnectedFolder, step.toConnectedFolder])].sort()) {
            reserveCapabilityMutation(state, id, "project", id);
            reserved.push(id);
          }
          // A files hop is deliberately not interruptible mid-copy: it completes
          // with its restore point or fails as one unit, so the signal is only a
          // pre-flight refusal here.
          if (context.signal.aborted) throw new Error("The run was aborted before this hop copied anything.");
          const from = await getConnectedFolder(step.fromConnectedFolder);
          const to = await getConnectedFolder(step.toConnectedFolder);
          if (from.connectedFolderRoot !== claimed[0]!.connectedFolderRoot || to.connectedFolderRoot !== claimed[1]!.connectedFolderRoot) {
            throw httpError(409, "A Connected Folder in this hop moved while it waited. Try again in a moment.");
          }
          const sources = source.kind === "checkpoint" ? checkpointSources(from.connectedFolderRoot, source.files)
            : await resolveAutomationFilesSources(from.connectedFolderRoot, source);
          const { copied, checkpointId } = await copyFilesWithHistory(to, step.to, sources);
          const measured = await measureConnectedFolderEntries(to.connectedFolderRoot, copied);
          const placedFileIds = await ampleFileAutomationPlacedFileIds(copied.map((path) => resolveConnectedFolderPath(to.connectedFolderRoot, path))).catch(() => []);
          return {
            ...(checkpointId ? { restorePointId: checkpointId } : {}),
            copiedPaths: copied,
            fileCount: measured.fileCount,
            totalBytes: measured.totalBytes,
            ...(placedFileIds.length ? { placedFileIds } : {}),
          };
        } finally { for (const id of reserved) state.capabilityMutations.delete(id); }
      });
    },
    async checkpointManifest(connectedFolderId, checkpointId) {
      const connectedFolder = await getConnectedFolder(connectedFolderId).catch(() => null);
      if (!connectedFolder) return null;
      const checkpoint = await getConnectedFolderCheckpoint(connectedFolder.connectedFolderRoot, checkpointId);
      if (!checkpoint) return null;
      return {
        files: checkpoint.files.map((file) => ({
          path: file.path,
          hashSha256: file.hashSha256,
          sizeBytes: file.sizeBytes,
        })),
        skippedFilePaths: checkpoint.skippedFiles.map((file) => file.path),
      };
    },
  };
}

/** Yield verified History bytes under their original names, including distinct files with the same basename. */
async function* checkpointSources(root: string, files: AmpleFileAutomationCheckpointManifestEntry[]): AsyncGenerator<string> {
  const stage = await mkdtemp(join(tmpdir(), "amplefile-handoff-"));
  try {
    for (const file of files) {
      const bytes = await readConnectedFolderBlob(root, file.hashSha256);
      if (!bytes || bytes.length !== file.sizeBytes) throw new Error(`History could not recover ${file.path} for this handoff. Check the source Chat's post-turn restore point.`);
      const path = join(stage, basename(file.path));
      await writeFile(path, bytes, { flag: "wx", mode: 0o600 });
      yield path;
      await rm(path);
    }
  } finally {
    await rm(stage, { recursive: true, force: true });
  }
}

/**
 * Resolves an automation files hop's source selection inside the source Connected Folder:
 * exact paths under the ordinary Connected Folder path policy (no symbolic links, no
 * reserved segments), or the bounded tree selector through the folder target
 * resolver's discipline and the automation handoff bounds.
 */
async function resolveAutomationFilesSources(
  fromConnectedFolderRoot: string,
  source: Exclude<Parameters<AmpleFileAutomationHopPorts["files"]>[1], { kind: "checkpoint" }>,
): Promise<string[]> {
  if (source.kind === "paths") {
    if (source.paths.length === 0) throw new Error("The files hop resolved no source paths.");
    if (source.paths.length > ampleFileAutomationBounds.maxHandoffFiles) {
      throw new Error(`The files hop names ${source.paths.length} paths, more than the ${ampleFileAutomationBounds.maxHandoffFiles}-file bound.`);
    }
    const absolute: string[] = [];
    for (const raw of source.paths) {
      await assertOutsideNestedFolders(fromConnectedFolderRoot, raw);
      const path = resolveConnectedFolderPath(fromConnectedFolderRoot, raw);
      const info = await lstat(path).catch(() => null);
      if (!info) throw new Error(`Source not found in the source Connected Folder: ${raw}.`);
      if (info.isSymbolicLink()) throw new Error(`Symbolic-link sources cannot be copied: ${raw}.`);
      if (!info.isFile() && !info.isDirectory()) throw new Error(`Only files and folders can be copied: ${raw}.`);
      absolute.push(path);
    }
    return absolute;
  }
  await assertOutsideNestedFolders(fromConnectedFolderRoot, source.path);
  const resolution = await resolveFolderTargets(fromConnectedFolderRoot, [{
    kind: "tree",
    role: "primary",
    path: source.path,
    recursive: source.recursive,
    extensions: [...source.extensions],
  }], {
    limits: {
      maxFiles: ampleFileAutomationBounds.maxHandoffFiles,
      maxTotalBytes: ampleFileAutomationBounds.maxHandoffTotalBytes,
    },
  });
  return resolution.files.map((file) => file.absolutePath);
}

const maxAutomationMeasureEntries = 10_000;

/** Bounded evidence measurement of copied destinations: files and bytes. */
async function measureConnectedFolderEntries(
  connectedFolderRoot: string,
  relativePaths: string[],
): Promise<{ fileCount: number; totalBytes: number }> {
  let fileCount = 0;
  let totalBytes = 0;
  let visited = 0;
  const visit = async (path: string): Promise<void> => {
    if (visited >= maxAutomationMeasureEntries) return;
    visited += 1;
    const info = await lstat(path).catch(() => null);
    if (!info || info.isSymbolicLink()) return;
    if (info.isFile()) {
      fileCount += 1;
      totalBytes += info.size;
      return;
    }
    if (!info.isDirectory()) return;
    for (const entry of await readdir(path).catch(() => [] as string[])) {
      await visit(join(path, entry));
    }
  };
  for (const relativePath of relativePaths) {
    await visit(resolveConnectedFolderPath(connectedFolderRoot, relativePath));
  }
  return { fileCount, totalBytes };
}
