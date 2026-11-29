/**
 * Recall across Connected Folders (docs/index-and-recall.md): the host side
 * of a Worker's `recall` tool, and the everywhere search the AmpleFile Agent
 * and the CLI use to find which Worker knows about something.
 *
 * Both read each folder's own index through `recallAcrossConnectedFolders`;
 * neither reads a Connected Folder's Chats for another Worker, and both leave
 * managed Git working copies out.
 */
import type { AgentRecallToolHost } from "../agent/amplefile-agent-recall-tool.js";
import type { RecallToolHost } from "../agent/recall-tool.js";
import { resolveAmpleFileCliConnectedFolderSelector } from "../amplefile-cli-adapter.js";
import { getConnectedFolder, listConnectedFolders } from "../connected-folder.js";
import type { IndexedConnectedFolder } from "../index/indexer.js";
import { ampleFileAgentRoot, ampleFileAgentScopeId } from "../state-paths.js";
import { readConnectedFolderRolePurpose } from "../connected-folder-role.js";
import { recallAcrossConnectedFolders, type RecallAcrossFolder, type RecallAcrossResult } from "../index/recall-across.js";
import type { RecallKind } from "../index/recall.js";
import { descendantFolders } from "../../shared/folder-nesting.js";
import type { LocalApiState } from "./state.js";

function requireIndex(state: LocalApiState) {
  const index = state.connectedFolderIndex;
  if (!index) throw new Error("Recall is not available: AmpleFile's index is not running.");
  return index;
}

async function rolePurpose(connectedFolderRoot: string): Promise<string | undefined> {
  return (await readConnectedFolderRolePurpose(connectedFolderRoot).catch(() => "")) || undefined;
}

/** A folder's root relative to another's, `/`-separated, with its real case. */
function relativeFolderPath(parentRoot: string, childRoot: string): string {
  const slash = (value: string) => value.replace(/\\/g, "/").replace(/\/+$/, "");
  return slash(childRoot).slice(slash(parentRoot).length + 1);
}

/**
 * The `recall` tool's host for one Connected Folder's Worker. Folder scope
 * asks this folder's index; tree scope also asks every Connected Folder
 * registered anywhere inside it, files only.
 */
export function createRecallToolHost(state: LocalApiState, connectedFolderId: string): RecallToolHost {
  return {
    async recall(input, signal) {
      const index = requireIndex(state);
      const own = await getConnectedFolder(connectedFolderId);
      const folders: RecallAcrossFolder[] = [{
        id: own.id, name: own.name, connectedFolderRoot: own.connectedFolderRoot, path: "",
        ...await rolePurpose(own.connectedFolderRoot).then((purpose) => (purpose ? { rolePurpose: purpose } : {})),
      }];
      if (input.scope === "tree") {
        const nested = descendantFolders(own, await listConnectedFolders());
        folders.push(...await Promise.all(nested.map(async (child): Promise<RecallAcrossFolder> => {
          const purpose = await rolePurpose(child.connectedFolderRoot);
          return {
            id: child.id, name: child.name, connectedFolderRoot: child.connectedFolderRoot,
            path: relativeFolderPath(own.connectedFolderRoot, child.connectedFolderRoot),
            ...(purpose ? { rolePurpose: purpose } : {}),
          };
        })));
      }
      return recallAcrossConnectedFolders(index, folders, input.query, {
        limit: input.limit,
        ...(input.kinds ? { kinds: input.kinds } : {}),
        ...(input.path ? { path: input.path } : {}),
        // A parent reads its nested folders' files, never their Workers' Chats.
        chats: "own",
        ...(signal ? { signal } : {}),
      });
    },
  };
}

/**
 * The AmpleFile Agent's own Chats as an index scope: its machine-local
 * transcripts under `ampleFileAgentRoot()`, with Chats and no files to walk.
 * The index sits in machine-local state beside the transcript cache, never in
 * a Connected Folder.
 */
export function ampleFileAgentIndexScope(): IndexedConnectedFolder {
  return { id: ampleFileAgentScopeId, connectedFolderRoot: ampleFileAgentRoot(), chatsOnly: true };
}

/**
 * Asks for a sync of the Agent's Chat index after a Chat is deleted or
 * restored. An index never built is left alone: the Agent's first `recall`
 * of its own Chats builds it from the Chats that exist then.
 */
export function scheduleAmpleFileAgentChatIndex(state: LocalApiState): void {
  const index = state.connectedFolderIndex;
  const scope = ampleFileAgentIndexScope();
  if (index && index.status(scope).state !== "not-indexed") index.schedule(scope, "changed");
}

/**
 * The AmpleFile Agent's `recall` host. Everywhere (the default) asks every
 * Connected Folder's index, one folder narrows it, and `my-chats` asks the
 * Agent's own Chat index, synced first like a Worker's own folder.
 */
export function createAmpleFileAgentRecallToolHost(state: LocalApiState): AgentRecallToolHost {
  return {
    async recall(input, signal) {
      const index = requireIndex(state);
      if (input.scope === "my-chats") {
        const result = await index.recall(ampleFileAgentIndexScope(), input.query, { limit: input.limit, kinds: ["chats"], waitMs: 1_500, ...(signal ? { signal } : {}) });
        return { chats: { hits: result.hits, coverage: result.coverage } };
      }
      if (input.scope === "connected-folder") {
        const folder = resolveAmpleFileCliConnectedFolderSelector(await listConnectedFolders(), input.connectedFolder);
        if (!folder) throw new Error("scope connected-folder needs connectedFolder: a Connected Folder's id or name.");
        const purpose = await rolePurpose(folder.connectedFolderRoot);
        const across = await recallAcrossConnectedFolders(index, [{ id: folder.id, name: folder.name, connectedFolderRoot: folder.connectedFolderRoot, ...(purpose ? { rolePurpose: purpose } : {}) }], input.query, {
          limit: input.limit, ...(input.kinds ? { kinds: input.kinds } : {}), ...(signal ? { signal } : {}),
        });
        return { across };
      }
      return { across: await recallEverywhere(state, input.query, { limit: input.limit, ...(input.kinds ? { kinds: input.kinds } : {}), ...(signal ? { signal } : {}) }) };
    },
  };
}

/**
 * Ranked search over every registered Connected Folder's index, grouped by
 * owner with each folder's Role purpose. For the AmpleFile Agent and the CLI
 * (`amplefile search --everywhere --ranked`); its transcript travels with no
 * Connected Folder.
 */
export async function recallEverywhere(
  state: LocalApiState,
  query: string,
  options: { kinds?: RecallKind[]; limit?: number; signal?: AbortSignal } = {},
): Promise<RecallAcrossResult> {
  const index = requireIndex(state);
  const registered = await listConnectedFolders();
  const folders = await Promise.all(registered.map(async (folder): Promise<RecallAcrossFolder> => {
    const purpose = await rolePurpose(folder.connectedFolderRoot);
    return { id: folder.id, name: folder.name, connectedFolderRoot: folder.connectedFolderRoot, ...(purpose ? { rolePurpose: purpose } : {}) };
  }));
  return recallAcrossConnectedFolders(index, folders, query, {
    ...(options.kinds ? { kinds: options.kinds } : {}),
    ...(options.limit !== undefined ? { limit: options.limit } : {}),
    ...(options.signal ? { signal: options.signal } : {}),
  });
}
