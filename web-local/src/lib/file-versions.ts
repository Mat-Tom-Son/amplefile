import type { FileVersionEntry, FileVersionRestoreOutcome } from "../types";
import { api } from "./api";
import { queueHistoryRequest } from "./history-queue";

export function readFileVersions(folderId: string, path: string) {
  return queueHistoryRequest(folderId, () => api<{ versions: FileVersionEntry[] }>(
    `/api/connected-folders/${encodeURIComponent(folderId)}/history/file-versions?path=${encodeURIComponent(path)}`,
  ));
}

export async function restoreFileVersion(folderId: string, path: string, hashSha256: string) {
  const { result } = await queueHistoryRequest(folderId, () => api<{ result: FileVersionRestoreOutcome }>(
    `/api/connected-folders/${encodeURIComponent(folderId)}/history/file-versions`,
    { method: "POST", body: { path, hashSha256 } },
  ));
  return result;
}
