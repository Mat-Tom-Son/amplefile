/** What a Recently deleted entry can still do, and why when it cannot go back. */
export interface RecentlyDeletedEntry {
  id: string;
  kind: "file" | "folder" | "connected-folder";
  reason: "files.delete" | "agent.chat.delete" | "chats.delete" | "connected-folders.delete";
  connectedFolderId: string;
  connectedFolderName?: string;
  originalPath: string;
  name: string;
  sizeBytes: number;
  sizeApproximate?: true;
  deletedAt: string;
  restoreBy: string;
  receiptId: string | null;
  uncovered?: Array<{ path: string; reason: "too_large" | "unreadable" | "symbolic_link" | "excluded" | "not_downloaded" }>;
  held?: { reason: "unreadable"; noticedAt: string };
  /**
   * `in-place` goes back where it came from; `blocked` cannot be brought back
   * right now, and `note` says why.
   */
  restorable: "in-place" | "blocked";
  note?: string;
}
