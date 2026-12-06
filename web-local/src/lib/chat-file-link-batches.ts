import { useMemo } from "react";
import type { TreeEntry } from "../types";
import { api } from "./api";
import { resolveFixtureConnectedFolderPathCandidates } from "./connected-folder-path-links";
import { maxChatFileLinkCandidates } from "../../../src/shared/chat-presentation";

interface LinkRequest {
  paths: string[];
  resolve: (links: Map<string, string>) => void;
  reject: (error: unknown) => void;
}

/** Coalesce lookups from rows mounted together in one Worker Chat. A later mount reads the folder again. */
export function batchChatFileLinks(lookup: (paths: string[], signal: AbortSignal) => Promise<Map<string, string>>) {
  type Batch = { paths: Set<string>; requests: Set<LinkRequest>; controller: AbortController };
  let pending: Batch | undefined;

  async function flush(batch: Batch) {
    if (pending === batch) pending = undefined;
    if (!batch.requests.size) return;
    const paths = new Set([...batch.requests].flatMap(request => request.paths));
    try {
      const links = await lookup([...paths], batch.controller.signal);
      for (const request of batch.requests) {
        const own = new Map<string, string>();
        for (const candidate of request.paths) {
          const path = links.get(candidate);
          if (path !== undefined) own.set(candidate, path);
        }
        request.resolve(own);
      }
    } catch (error) {
      for (const request of batch.requests) request.reject(error);
    }
  }

  return async (candidates: string[], signal?: AbortSignal): Promise<Map<string, string>> => {
    signal?.throwIfAborted();
    const paths = [...new Set(candidates)].slice(0, maxChatFileLinkCandidates);
    if (!paths.length) return new Map();
    if (!pending || pending.controller.signal.aborted || new Set([...pending.paths, ...paths]).size > maxChatFileLinkCandidates) {
      const batch: Batch = { paths: new Set(), requests: new Set(), controller: new AbortController() };
      pending = batch;
      queueMicrotask(() => { void flush(batch); });
    }
    const batch = pending;
    for (const path of paths) batch.paths.add(path);
    let cancel: (() => void) | undefined;
    try {
      return await new Promise<Map<string, string>>((resolve, reject) => {
        const request = { paths, resolve, reject };
        batch.requests.add(request);
        cancel = () => {
          batch.requests.delete(request);
          if (!batch.requests.size) batch.controller.abort();
          reject(signal?.reason);
        };
        signal?.addEventListener("abort", cancel, { once: true });
      });
    } finally {
      if (cancel) signal?.removeEventListener("abort", cancel);
    }
  };
}

export function useChatFileLinks(connectedFolderId?: string, fixtureEntries?: TreeEntry[]) {
  return useMemo(() => connectedFolderId ? batchChatFileLinks(async (paths, signal) => {
    if (fixtureEntries) return resolveFixtureConnectedFolderPathCandidates(paths, fixtureEntries);
    const result = await api<{ links: Array<[string, string]> }>(`/api/connected-folders/${encodeURIComponent(connectedFolderId)}/paths-exist?view=links`, {
      method: "POST", body: { paths }, signal,
    });
    return new Map(result.links);
  }) : undefined, [connectedFolderId, fixtureEntries]);
}
