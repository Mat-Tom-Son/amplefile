import { useCallback, useEffect, useRef, useState } from "react";

import { api, errorText } from "../lib/api";
import type { FolderAutomationsResponse, FolderAutomationView } from "../../../src/shared/automation-presentation";

const automationsChanged = "amplefile:automations-changed";

/** Refresh Connected Folder views after an Automation action in this renderer. */
export function notifyFolderAutomationsChanged(): void {
  window.dispatchEvent(new Event(automationsChanged));
}

export function folderAutomationsPath(connectedFolderId: string): string {
  return `/api/connected-folders/${encodeURIComponent(connectedFolderId)}/automations`;
}

/**
 * The automations whose trigger or steps name a Connected Folder, cached per Connected Folder
 * (docs/automations.md). The active Connected Folder is read when it changes
 * and whenever the window regains focus. The preview reads fixture data and
 * never touches the network.
 */
export function useFolderAutomations(activeConnectedFolderId: string, fixtureAutomations: Record<string, FolderAutomationView[]> | null) {
  const [byConnectedFolder, setByConnectedFolder] = useState<Record<string, FolderAutomationView[]>>({});
  const [errors, setErrors] = useState<Record<string, string | undefined>>({});
  const fixtureMode = fixtureAutomations !== null;
  const requestRef = useRef<Record<string, number>>({});

  const refresh = useCallback(async (connectedFolderId: string): Promise<void> => {
    if (fixtureMode) return;
    const request = (requestRef.current[connectedFolderId] ?? 0) + 1;
    requestRef.current[connectedFolderId] = request;
    try {
      const response = await api<FolderAutomationsResponse>(folderAutomationsPath(connectedFolderId));
      if (requestRef.current[connectedFolderId] !== request) return;
      setErrors(current => current[connectedFolderId] ? { ...current, [connectedFolderId]: undefined } : current);
      setByConnectedFolder((current) => sameAutomations(current[connectedFolderId], response.automations)
        ? current
        : { ...current, [connectedFolderId]: response.automations });
    } catch (caught) {
      if (requestRef.current[connectedFolderId] === request) setErrors(current => ({ ...current, [connectedFolderId]: errorText(caught) }));
    }
  }, [fixtureMode]);

  const refreshAll = useCallback(async () => {
    const ids = Object.keys(requestRef.current);
    if (!ids.includes(activeConnectedFolderId) && activeConnectedFolderId) ids.push(activeConnectedFolderId);
    await Promise.all(ids.map(refresh));
  }, [activeConnectedFolderId, refresh]);

  useEffect(() => {
    // No Connected Folder (the window with none registered) has no Automations to read.
    if (fixtureMode || !activeConnectedFolderId) return;
    void refresh(activeConnectedFolderId);
    const onFocus = () => { void refresh(activeConnectedFolderId); };
    const onChange = () => { void refreshAll(); };
    window.addEventListener("focus", onFocus);
    window.addEventListener(automationsChanged, onChange);
    return () => {
      window.removeEventListener("focus", onFocus);
      window.removeEventListener(automationsChanged, onChange);
    };
  }, [activeConnectedFolderId, fixtureMode, refresh, refreshAll]);

  return { byConnectedFolder: fixtureAutomations ?? byConnectedFolder, errors, refreshAll };
}

function sameAutomations(left: FolderAutomationView[] | undefined, right: FolderAutomationView[]): boolean {
  return Boolean(left) && JSON.stringify(left) === JSON.stringify(right);
}
