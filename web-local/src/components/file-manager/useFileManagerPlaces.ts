import { useCallback, useEffect, useState } from "react";

import { api } from "../../lib/api";
import type { StandardFolderSummary } from "./file-manager-places";
import { buildFixtureStandardFolders } from "./file-manager-fixture";

export function makeStandardFolder(id: string, parentPath: string, name: string, reuseExisting = false) {
  return api<{ path: string }>(`/api/standard-folders/${encodeURIComponent(id)}/folders`, {
    method: "POST", body: { parentPath, name, ...(reuseExisting && { reuseExisting }) },
  });
}

/** Desktop, Documents, and Downloads as the host found them. */
export function useStandardFolders(fixtureMode: boolean) {
  const [fixture, setFixture] = useState(() => fixtureMode ? buildFixtureStandardFolders() : null);
  const [folders, setFolders] = useState<StandardFolderSummary[]>(() => fixture?.folders ?? []);
  const refresh = useCallback(async () => {
    if (fixture) return;
    try {
      setFolders((await api<{ folders: StandardFolderSummary[] }>("/api/standard-folders")).folders);
    } catch {
      // An older local API has no standard folders; the sidebar simply omits them.
      setFolders([]);
    }
  }, [fixture]);
  useEffect(() => { void refresh(); }, [refresh]);
  async function makeFirstFolder(name: string) {
    if (!fixture) return makeStandardFolder("documents", "", name, true);
    setFixture(current => {
      if (!current || current.trees.documents.some(entry => entry.name === name)) return current;
      return { ...current, trees: { ...current.trees, documents: [...current.trees.documents, { kind: "folder", name, path: name }] } };
    });
    return { path: name };
  }
  return { folders, fixtureTrees: fixture?.trees ?? null, refresh, makeFirstFolder };
}
