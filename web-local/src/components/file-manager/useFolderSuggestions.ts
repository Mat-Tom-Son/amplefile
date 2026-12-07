import { useEffect, useState } from "react";
import type { FolderSuggestions } from "../../../../src/shared/folder-suggestions";
import { api } from "../../lib/api";

const written = new Map<string, FolderSuggestions>();

export function useFolderSuggestions(id: string | null, path: string, revision: number, enabled: boolean) {
  const key = JSON.stringify([id, path, revision]);
  const [, refresh] = useState(0);
  useEffect(() => {
    if (!id || !enabled || written.has(key)) return;
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      const query = path ? `?path=${encodeURIComponent(path)}` : "";
      void api<FolderSuggestions>(`/api/connected-folders/${encodeURIComponent(id)}/suggestions${query}`, { signal: controller.signal })
        .then(answer => {
          if (controller.signal.aborted || (!answer.suggestions.length && answer.templateIds == null)) return;
          written.set(key, answer);
          refresh(value => value + 1);
        }).catch(() => undefined);
    }, 600);
    return () => { window.clearTimeout(timer); controller.abort(); };
  }, [enabled, id, key, path]);
  return written.get(key);
}
