import { realpathSync } from "node:fs";
import { isAbsolute, resolve } from "node:path";
import {
  AmpleFileCliError,
  type AmpleFileCliActor,
  type AmpleFileCliContextSnapshot,
  type AmpleFileCliKernel,
  type AmpleFileCliConnectedFolderSummary,
  type AmpleFileCliTasksSnapshot,
} from "./cli/protocol.js";
import {
  type AmpleFileActor,
  type AmpleFileConnectedFolderSnapshot,
  AmpleFileKernel,
} from "./amplefile-kernel.js";

interface AmpleFileCliOptions {
  connectedFolder?: string;
}

/**
 * Thin CLI projection over the shared AmpleFileKernel. The adapter owns CLI
 * selection rules and deliberately emits only compact summaries without file contents.
 */
export class AmpleFileCliKernelAdapter implements AmpleFileCliKernel {
  constructor(readonly kernel: AmpleFileKernel) {}

  async getContext(
    actor: AmpleFileCliActor,
    options: AmpleFileCliOptions,
  ): Promise<AmpleFileCliContextSnapshot> {
    const selected = await this.#selectConnectedFolder(actor, options.connectedFolder);
    const context = selected
      ? await this.kernel.getContext(scopedActor(actor, selected.id))
      : await this.kernel.getContext(actor);

    return {
      cwd: actor.cwd,
      connectedFolder: context.connectedFolder ? summarizeConnectedFolder(context.connectedFolder, true) : null,
      // Always null, kept in the v1 shape (docs/amplefile-agent-and-cli.md, "The read lane").
      selectedPath: null,
      activeSurface: null,
    };
  }

  async listConnectedFolders(
    actor: AmpleFileCliActor,
    options: AmpleFileCliOptions,
  ): Promise<AmpleFileCliConnectedFolderSummary[]> {
    const snapshot = await this.kernel.getConnectedFolders(actor, { includeRolePurpose: true });
    const selected = resolveAmpleFileCliConnectedFolderSelector(snapshot.connectedFolders, options.connectedFolder);
    const activeId = selected?.id ?? (await this.kernel.getContext(actor)).connectedFolder?.id;
    const connectedFolders = selected ? [selected] : snapshot.connectedFolders;
    return connectedFolders.map((connectedFolder) => summarizeConnectedFolder(connectedFolder, connectedFolder.id === activeId));
  }

  async listTasks(
    actor: AmpleFileCliActor,
    options: AmpleFileCliOptions,
  ): Promise<AmpleFileCliTasksSnapshot> {
    const selected = await this.#selectConnectedFolder(actor, options.connectedFolder);
    const snapshot = await this.kernel.getTasks(selected ? scopedActor(actor, selected.id) : actor);
    return {
      connectedFolderId: snapshot.connectedFolderId,
      tasks: snapshot.tasks.map((task) => ({
        id: task.id,
        label: task.kind === "assistant_turn" ? "Worker turn" : "Chat compaction",
        status: task.status,
        connectedFolderId: task.connectedFolderId,
        updatedAt: task.startedAt,
      })),
    };
  }

  async #selectConnectedFolder(actor: AmpleFileCliActor, selector: string | undefined): Promise<AmpleFileConnectedFolderSnapshot | undefined> {
    if (selector === undefined) return undefined;
    return resolveAmpleFileCliConnectedFolderSelector((await this.kernel.getConnectedFolders(actor)).connectedFolders, selector);
  }
}


/** A folder path as the disk names it, so /tmp/x and /private/tmp/x are one folder. A path that is not there is compared as written. */
function folderOnDisk(path: string): string {
  try {
    return realpathSync(path);
  } catch {
    return resolve(path);
  }
}

/**
 * Shared "--connected-folder <id, exact name, or folder path>" selection: an id
 * match wins, then a unique case-folded name match (duplicates are rejected as
 * ambiguous), then the Connected Folder whose own folder an absolute path
 * names. The act facade reuses this so both CLI lanes and the collaboration
 * tools select identically.
 */
export function resolveAmpleFileCliConnectedFolderSelector<T extends { id: string; name: string; connectedFolderRoot?: string }>(
  connectedFolders: T[],
  selector: string | undefined,
): T | undefined {
  if (selector === undefined) return undefined;
  const normalized = selector.trim();
  const idMatch = connectedFolders.find((connectedFolder) => connectedFolder.id === normalized);
  if (idMatch) return idMatch;

  const folded = normalized.toLocaleLowerCase("en-US");
  const nameMatches = connectedFolders.filter((connectedFolder) => connectedFolder.name.toLocaleLowerCase("en-US") === folded);
  if (nameMatches.length === 1) return nameMatches[0];
  if (nameMatches.length > 1) {
    throw new AmpleFileCliError(
      "conflict",
      `Connected Folder name is ambiguous: ${normalized || "(empty)"}. Use an exact Connected Folder id.`,
    );
  }
  if (isAbsolute(normalized)) {
    const wanted = folderOnDisk(normalized);
    const pathMatch = connectedFolders.find((connectedFolder) => connectedFolder.connectedFolderRoot && folderOnDisk(connectedFolder.connectedFolderRoot) === wanted);
    if (pathMatch) return pathMatch;
    throw new AmpleFileCliError("notFound", `No Connected Folder is connected at ${normalized}. Name one by its id, its exact name, or its own folder's path.`);
  }
  throw new AmpleFileCliError("notFound", `Connected Folder not found: ${normalized || "(empty)"}. Use 'amplefile connected-folders list' to find its name or id.`);
}

function scopedActor(actor: AmpleFileCliActor, connectedFolderId: string): AmpleFileActor {
  return { ...actor, connectedFolderId };
}

function summarizeConnectedFolder(connectedFolder: AmpleFileConnectedFolderSnapshot, active: boolean): AmpleFileCliConnectedFolderSummary {
  return {
    id: connectedFolder.id,
    name: connectedFolder.name,
    connectedFolderRoot: connectedFolder.connectedFolderRoot,
    active,
    ...(connectedFolder.parentConnectedFolderId ? { parentConnectedFolderId: connectedFolder.parentConnectedFolderId } : {}),
    ...(connectedFolder.rolePurpose ? { rolePurpose: connectedFolder.rolePurpose } : {}),
  };
}
