/**
 * Recall across Connected Folders (docs/index-and-recall.md): the host side
 * of a Worker's `recall` tool, and the everywhere search the AmpleFile Agent
 * and the CLI use to find which Worker knows about something.
 *
 * Both read each folder's own index through `recallAcrossConnectedFolders`;
 * neither reads a Connected Folder's Chats for another Worker, and both leave
 * managed Git working copies out.
 */
import { existsSync } from "node:fs";
import { readdir, rm } from "node:fs/promises";
import { join } from "node:path";

import type { AgentRecallToolHost } from "../agent/amplefile-agent-recall-tool.js";
import type { RecallToolHost } from "../agent/recall-tool.js";
import { resolveAmpleFileCliConnectedFolderSelector } from "../amplefile-cli-adapter.js";
import { getConnectedFolder, listConnectedFolders } from "../connected-folder.js";
import type { IndexedConnectedFolder } from "../index/indexer.js";
import { ConnectedFolderIndexStore, connectedFolderIndexFile } from "../index/store.js";
import { readConversation } from "../agent/chat-store.js";
import { ampleFileAgentRoot, ampleFileAgentScopeId, ampleFileStateRoot, connectedFolderStateKey } from "../state-paths.js";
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
      if (index.enabled === false) return recallAcrossConnectedFolders(index, [], input.query);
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
 * Asks for a sync of the Agent's Chat index, now (after a Chat is deleted or
 * restored) or soon (at startup and after an Agent turn settles). An index
 * never built is left alone: the Agent's first `recall` of its own Chats
 * builds it from the Chats that exist then. Indexing is best-effort and never
 * fails the act that asked: any error here is dropped.
 */
export function scheduleAmpleFileAgentChatIndex(state: LocalApiState, when: "now" | "soon" = "soon"): void {
  try {
    const index = state.connectedFolderIndex;
    const scope = ampleFileAgentIndexScope();
    // A plain existence check: this runs on every Agent turn's settle path, so it opens no database.
    if (index && index.enabled !== false && existsSync(connectedFolderIndexFile(scope.connectedFolderRoot))) index.schedule(scope, when === "now" ? "query" : "turn");
  } catch (error) {
    console.warn(`AmpleFile could not schedule the AmpleFile Agent's Chat index: ${(error as Error).message}`);
  }
}

/**
 * Removes one Chat's messages, and the text only they held, from the Agent's
 * Chat index, as part of deleting the Chat: a deleted Chat's passages never
 * wait for a later sync to leave the disk. It is a direct delete of that
 * conversation's rows, not a sync, in small transactions with yields. Best
 * effort: a failure is dropped, and the sync scheduled beside it, the next
 * startup's, and the search's own freshness check catch what it missed.
 */
export async function forgetAmpleFileAgentChatInIndex(conversationId: string): Promise<void> {
  try {
    const store = ConnectedFolderIndexStore.open(ampleFileAgentRoot(), { create: false });
    if (!store) return;
    try {
      store.transaction(() => store.deleteConversation(conversationId));
      // Orphans are re-read for every slice, and the check and the drop run with no await between
      // them, so a sync that yields in between and re-uses identical text (it records the Chat's
      // rows in one transaction) is never undone by a stale list.
      for (;;) {
        const slice = store.orphanedContents().slice(0, 100);
        if (!slice.length) break;
        store.dropContents(slice);
        await new Promise((resolve) => setImmediate(resolve));
      }
    } finally {
      store.close();
    }
  } catch (error) {
    console.warn(`AmpleFile could not update the AmpleFile Agent's Chat index: ${(error as Error).message}`);
  }
}

/**
 * An earlier build kept the Agent's index, and still its transcript cache, in a
 * folder keyed by a hash of the state path. That folder is removed when, and
 * only when, it holds nothing but what this code owns (the cache file, its
 * temporary files, and the index folder); anything else is left, with one log line.
 */
export async function removeLegacyAmpleFileAgentIndex(): Promise<void> {
  const legacy = join(ampleFileStateRoot(), "state", "connected-folders", connectedFolderStateKey(ampleFileAgentRoot()));
  const entries = await readdir(legacy).catch(() => null);
  if (!entries) return;
  const owned = (name: string) => name === "index" || name === "conversation-index.json" || /^conversation-index\.json\.\d+\.[0-9a-f]{8}\.tmp$/.test(name);
  const other = entries.filter((name) => !owned(name));
  if (other.length) {
    console.warn(`AmpleFile left ${legacy} in place: it holds files it did not make (${other.slice(0, 3).join(", ")}).`);
    return;
  }
  await rm(legacy, { recursive: true, force: true }).catch(() => undefined);
}

/**
 * The AmpleFile Agent's `recall` host. Everywhere (the default) asks every
 * Connected Folder's index, one folder narrows it, and `my-chats` asks the
 * Agent's own Chat index, synced first like a Worker's own folder, without
 * the Chat in progress (`currentConversationId`).
 */
export function createAmpleFileAgentRecallToolHost(state: LocalApiState, currentConversationId?: string): AgentRecallToolHost {
  return {
    async recall(input, signal) {
      const index = requireIndex(state);
      if (input.scope === "my-chats") {
        const scope = ampleFileAgentIndexScope();
        // The Chat in progress is left out before the limit applies: all of it by default; with
        // includeThisChat, only the request in progress (from the latest message the person sent
        // that is not a steer), so the model cannot find its own current question.
        let excludeChat: { id: string; from?: string } | undefined;
        if (currentConversationId && index.enabled !== false) {
          let from: string | undefined;
          if (input.includeThisChat) {
            const transcript = await readConversation(scope.connectedFolderRoot, currentConversationId).catch(() => []);
            from = transcript.filter((message) => message.role === "user" && message.delivery !== "steer" && !message.kind).at(-1)?.createdAt;
          }
          excludeChat = { id: currentConversationId, from };
        }
        const result = await index.recall(scope, input.query, { limit: input.limit, kinds: ["chats"], waitMs: 1_500, excludeChat, ...(signal ? { signal } : {}) });
        // Read after the search: a stale hit it found has asked for another sync.
        const status = index.status(scope);
        return { chats: { hits: result.hits, coverage: result.coverage, catchingUp: status.running || status.scheduled === true, ...(currentConversationId ? (input.includeThisChat ? { currentRequestLeftOut: true } : { currentChatLeftOut: true }) : {}) } };
      }
      if (index.enabled === false) return { across: await recallAcrossConnectedFolders(index, [], input.query) };
      if (input.scope === "connected-folder") {
        const folder = resolveAmpleFileCliConnectedFolderSelector(await listConnectedFolders(), input.connectedFolder)!;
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
  if (index.enabled === false) return recallAcrossConnectedFolders(index, [], query);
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
