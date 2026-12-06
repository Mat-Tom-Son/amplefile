import { ActivityDot } from "../chrome/ActivityDot";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { Chat16Regular, ChevronRight16Regular, History16Regular } from "@fluentui/react-icons";
import { api, errorText } from "../../lib/api";
import { formatBytes } from "../../lib/format";
import { subscribeControlEvents } from "../../lib/control-events";
import { queueHistoryRequest } from "../../lib/history-queue";
import { showToast } from "../../ui/feedback";
import { restorePointTitle } from "../panes/connectedFolderPanes";
import type { ConnectedFolderUiFixture } from "../../fixtures/connected-folder-fixture";
import type { ConversationSummary, FileVersionEntry, TreeEntry, ConnectedFolderCheckpoint, ConnectedFolderSummary } from "../../types";
import { historyTimeLabel } from "./file-manager-model";

type HistoryAction =
  | { kind: "undo" | "restore"; checkpointId: string }
  | { kind: "version"; path: string; hashSha256: string }
  | { kind: "current" };

interface HistorySectionData { rows: HistoryRow[]; changesError?: string; chatsError?: string }

interface HistoryRow { id: string; kind: "chat" | "change"; conversationId?: string; title: string; at: string; detail?: string; action?: HistoryAction }

/**
 * History as the design draws it: Chats open in the panel; a change says
 * Undo ("Before …") or Restore; one file's versions mark the Current one and
 * offer Restore on the others. Every restore leaves its own restore point,
 * and the toast's Undo goes back to it.
 */
export function FolderHistoryList({ connectedFolder, file, fixture, chatStatuses, refreshKey, onOpenChat, onRestored, onError }: {
  connectedFolder: ConnectedFolderSummary;
  file: TreeEntry | null;
  fixture: ConnectedFolderUiFixture | null;
  chatStatuses: Readonly<Record<string, "running" | "attention">>;
  refreshKey: number;
  onOpenChat: (conversationId: string, title: string) => void;
  onRestored: () => void;
  onError: (message: string | null) => void;
}) {
  const [history, setHistory] = useState<HistorySectionData | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);
  // A Worker turn starting or ending adds a Chat or a restore point.
  useEffect(() => {
    if (fixture) return;
    let timer: number | null = null;
    const unsubscribe = subscribeControlEvents((hint) => {
      if (hint !== "activity") return;
      if (timer !== null) window.clearTimeout(timer);
      timer = window.setTimeout(() => { timer = null; setRevision((value) => value + 1); }, 300);
    });
    return () => { unsubscribe(); if (timer !== null) window.clearTimeout(timer); };
  }, [fixture]);
  useEffect(() => {
    let cancelled = false;
    async function load(): Promise<HistorySectionData> {
      if (fixture) {
        const chats = file ? [] : (fixture.conversations[connectedFolder.id] ?? []).map((chat) => chatRow(chat));
        const changes = file ? [] : (fixture.checkpoints[connectedFolder.id] ?? []).map(changeRow);
        return { rows: [...chats, ...changes] };
      }
      if (file) {
        const [body, current] = await Promise.all([
          queueHistoryRequest(connectedFolder.id, () => api<{ versions: FileVersionEntry[] }>(`/api/connected-folders/${connectedFolder.id}/history/file-versions?path=${encodeURIComponent(file.path)}`)),
          api<{ hashSha256: string | null }>(`/api/connected-folders/${connectedFolder.id}/file-info?path=${encodeURIComponent(file.path)}`).catch(() => ({ hashSha256: null })),
        ]);
        let currentShown = false;
        const rows = body.versions.map((version, index) => {
          const isCurrent = !currentShown && Boolean(current.hashSha256) && version.hashSha256 === current.hashSha256;
          if (isCurrent) currentShown = true;
          return {
            id: `version:${version.checkpointId}:${index}`,
            kind: "change" as const,
            title: version.checkpointLabel ? restorePointTitle({ label: version.checkpointLabel, reason: "" }) : "Saved version",
            at: version.capturedAt || version.modifiedAt,
            detail: formatBytes(version.sizeBytes),
            action: isCurrent ? { kind: "current" as const } : { kind: "version" as const, path: file.path, hashSha256: version.hashSha256 },
          };
        });
        return { rows };
      }
      const [chats, checkpoints] = await Promise.allSettled([
        api<{ conversations: ConversationSummary[] }>(`/api/connected-folders/${connectedFolder.id}/conversations`),
        queueHistoryRequest(connectedFolder.id, () => api<{ checkpoints: ConnectedFolderCheckpoint[] }>(`/api/connected-folders/${connectedFolder.id}/history/checkpoints?view=panel`)),
      ]);
      return {
        rows: [
          ...(chats.status === "fulfilled" ? chats.value.conversations.filter(chat => !chat.archivedAt).map(chatRow) : []),
          ...(checkpoints.status === "fulfilled" ? checkpoints.value.checkpoints.map(changeRow) : []),
        ],
        changesError: checkpoints.status === "rejected" ? errorText(checkpoints.reason) : undefined,
        chatsError: chats.status === "rejected" ? errorText(chats.reason) : undefined,
      };
    }
    load()
      .then(loaded => { if (!cancelled) setHistory(loaded); })
      .catch(caught => { if (!cancelled) setHistory({ rows: [], changesError: errorText(caught) }); });
    return () => { cancelled = true; };
  }, [file?.path, fixture, revision, refreshKey, connectedFolder.id]); // eslint-disable-line react-hooks/exhaustive-deps

  // Changes on top and Chats below, newest first in each, with no filter.
  const sections = useMemo(() => {
    const sorted = [...(history?.rows ?? [])].sort((a, b) => Date.parse(b.at) - Date.parse(a.at));
    return { changes: sorted.filter((row) => row.kind === "change"), chats: sorted.filter((row) => row.kind === "chat") };
  }, [history]);
  // Each section shows its newest few until the person asks for the rest.
  const [expanded, setExpanded] = useState<{ changes: boolean; chats: boolean }>({ changes: false, chats: false });

  async function restoreRestorePoint(checkpointId: string): Promise<{ safetyCheckpointId: string }> {
    return queueHistoryRequest(connectedFolder.id, () => api<{ safetyCheckpointId: string }>(`/api/connected-folders/${connectedFolder.id}/history/checkpoints/${encodeURIComponent(checkpointId)}/restore`, { method: "POST", body: {} }));
  }

  async function run(row: HistoryRow) {
    const action = row.action;
    if (!action || action.kind === "current") return;
    if (fixture) { showToast({ text: "Restoring is disabled in the preview", tone: "info" }); return; }
    setBusy(row.id);
    try {
      const result = action.kind === "version"
        ? (await queueHistoryRequest(connectedFolder.id, () => api<{ result: { safetyCheckpointId: string } }>(`/api/connected-folders/${connectedFolder.id}/history/file-versions`, { method: "POST", body: { path: action.path, hashSha256: action.hashSha256 } }))).result
        : await restoreRestorePoint(action.checkpointId);
      onRestored();
      setRevision((value) => value + 1);
      showToast({
        // "Before deleting budget.md" undone reads "Undid deleting budget.md".
        text: action.kind === "version" ? `Restored ${file?.name ?? "the file"}` : action.kind === "undo" ? `Undid ${row.title.replace(/^Before\s+/, "").replace(/^a /, "")}` : `Restored “${row.title}”`,
        tone: "success",
        actionLabel: "Undo",
        durationMs: 8000,
        onAction: () => {
          void restoreRestorePoint(result.safetyCheckpointId)
            .then(() => { onRestored(); setRevision((value) => value + 1); })
            .catch((caught) => onError(errorText(caught)));
        },
      });
    } catch (caught) {
      onError(errorText(caught));
    } finally {
      setBusy(null);
    }
  }

  const changeView = (row: HistoryRow) => <div className="fm-crow" key={row.id}>
    <span className="fm-crow-glyph" aria-hidden="true"><History16Regular /></span>
    <span className="fm-crow-t"><span title={row.title}>{row.title}</span><span className="fm-crow-s">{historyTimeLabel(row.at)}{row.detail ? ` · ${row.detail}` : ""}</span></span>
    {row.action?.kind === "current" ? <span className="fm-crow-tag">Current</span> : null}
    {row.action && row.action.kind !== "current" ? <button type="button" className="fm-btn is-small fm-history-action" disabled={busy !== null} onClick={() => void run(row)}>{row.action.kind === "undo" ? "Undo" : "Restore"}</button> : null}
  </div>;
  const chatView = (row: HistoryRow) => {
    const status = chatStatuses[`${connectedFolder.id}:${row.conversationId}`];
    return <button type="button" className="fm-crow fm-crow-btn" key={row.id} onClick={() => onOpenChat(row.conversationId!, row.title)}>
      <span className="fm-crow-glyph" aria-hidden="true"><Chat16Regular /></span>
      <span className="fm-crow-t"><span title={row.title}>{row.title}</span><span className="fm-crow-s">{historyTimeLabel(row.at)}</span></span>
      {status ? <ActivityDot status={status} /> : null}
      <ChevronRight16Regular className="fm-crow-chev" aria-hidden="true" />
    </button>;
  };
  const section = (key: "changes" | "chats", title: string, items: HistoryRow[], empty: string, view: (row: HistoryRow) => ReactNode) => {
    const failure = key === "changes" ? history?.changesError : history?.chatsError;
    const open = expanded[key] || items.length <= historySectionRows + 1;
    const shown = open ? items : items.slice(0, historySectionRows);
    return <section className="fm-sec" key={key}>
      <h2 className="fm-sec-h">{title}</h2>
      {failure ? <div className="fm-read-error" role="alert">
        <span>Couldn’t load {title}. {failure}</span>
        <button type="button" className="fm-text-button" onClick={() => setRevision(value => value + 1)}>Try Again</button>
      </div> : items.length ? <div className="fm-card">
        {shown.map(view)}
        {items.length > historySectionRows + 1 ? <button type="button" className="fm-crow fm-crow-btn fm-crow-more" aria-expanded={expanded[key]} onClick={() => setExpanded((current) => ({ ...current, [key]: !current[key] }))}>
          {expanded[key] ? "Show Less" : `Show ${items.length - historySectionRows} More`}
        </button> : null}
      </div> : <p className="fm-sec-empty">{empty}</p>}
    </section>;
  };

  if (!history) return <p className="fm-panel-empty" role="status">Loading History…</p>;
  if (!file && !history.rows.length && !history.changesError && !history.chatsError) {
    return <p className="fm-panel-empty">No changes or Chats yet.</p>;
  }
  return file
    ? section("changes", "Versions", sections.changes, "No earlier versions yet.", changeView)
    : <>
      {section("changes", "Changes", sections.changes, "No changes yet.", changeView)}
      {section("chats", "Chats", sections.chats, "No Chats yet.", chatView)}
    </>;
}

/** How many rows a History section shows before "Show More". */
const historySectionRows = 5;

function chatRow(chat: Pick<ConversationSummary, "id" | "title" | "updatedAt">): HistoryRow {
  return { id: `chat:${chat.id}`, kind: "chat", conversationId: chat.id, title: chat.title || "New Chat", at: chat.updatedAt };
}

function changeRow(checkpoint: ConnectedFolderCheckpoint): HistoryRow {
  const title = restorePointTitle(checkpoint);
  return {
    id: `change:${checkpoint.checkpointId}`,
    kind: "change",
    title,
    at: checkpoint.createdAt,
    detail: checkpoint.fileCount === 1 ? "1 file" : `${checkpoint.fileCount} files`,
    // A "Before …" restore point undoes what came after it; any other goes back to it.
    action: { kind: /^Before\b/.test(title) ? "undo" : "restore", checkpointId: checkpoint.checkpointId },
  };
}
