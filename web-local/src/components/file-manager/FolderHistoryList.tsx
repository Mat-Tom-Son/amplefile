import { useEffect, useMemo, useState } from "react";
import { History16Regular } from "@fluentui/react-icons";
import { api, errorText } from "../../lib/api";
import { readFileVersions, restoreFileVersion } from "../../lib/file-versions";
import { formatBytes } from "../../lib/format";
import { subscribeControlEvents } from "../../lib/control-events";
import { queueHistoryRequest } from "../../lib/history-queue";
import { showToast } from "../../ui/feedback";
import { restorePointTitle } from "../panes/connectedFolderPanes";
import type { ConnectedFolderUiFixture } from "../../fixtures/connected-folder-fixture";
import type { TreeEntry, ConnectedFolderCheckpoint, ConnectedFolderSummary } from "../../types";
import { historyTimeLabel } from "./file-manager-model";

type HistoryAction =
  | { kind: "undo" | "restore"; checkpointId: string }
  | { kind: "version"; path: string; hashSha256: string }
  | { kind: "current" };

interface HistorySectionData { rows: HistoryRow[]; error?: string }

interface HistoryRow { id: string; title: string; at: string; detail?: string; action?: HistoryAction }

/**
 * A change offers
 * Undo ("Before …") or Restore; one file's versions mark the Current one and
 * offer Restore on the others. Every restore leaves its own restore point,
 * and the toast's Undo goes back to it.
 */
export function FolderHistoryList({ connectedFolder, file, fixture, refreshKey, onRestored, onError }: {
  connectedFolder: ConnectedFolderSummary;
  file: TreeEntry | null;
  fixture: ConnectedFolderUiFixture | null;
  refreshKey: number;
  onRestored: () => void;
  onError: (message: string | null) => void;
}) {
  const [history, setHistory] = useState<HistorySectionData | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);
  // A Worker turn starting or ending can add a restore point.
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
        return { rows: file ? [] : (fixture.checkpoints[connectedFolder.id] ?? []).map(changeRow) };
      }
      if (file) {
        const [body, current] = await Promise.all([
          readFileVersions(connectedFolder.id, file.path),
          api<{ hashSha256: string | null }>(`/api/connected-folders/${connectedFolder.id}/file-info?path=${encodeURIComponent(file.path)}`).catch(() => ({ hashSha256: null })),
        ]);
        let currentShown = false;
        const rows = body.versions.map((version, index) => {
          const isCurrent = !currentShown && Boolean(current.hashSha256) && version.hashSha256 === current.hashSha256;
          if (isCurrent) currentShown = true;
          return {
            id: `version:${version.checkpointId}:${index}`,
            title: version.checkpointLabel ? restorePointTitle({ label: version.checkpointLabel, reason: "" }) : "Saved version",
            at: version.capturedAt || version.modifiedAt,
            detail: formatBytes(version.sizeBytes),
            action: isCurrent ? { kind: "current" as const } : { kind: "version" as const, path: file.path, hashSha256: version.hashSha256 },
          };
        });
        return { rows };
      }
      const { checkpoints } = await queueHistoryRequest(connectedFolder.id, () => api<{ checkpoints: ConnectedFolderCheckpoint[] }>(`/api/connected-folders/${connectedFolder.id}/history/checkpoints?view=panel`));
      return { rows: checkpoints.map(changeRow) };
    }
    load()
      .then(loaded => { if (!cancelled) setHistory(loaded); })
      .catch(caught => { if (!cancelled) setHistory({ rows: [], error: errorText(caught) }); });
    return () => { cancelled = true; };
  }, [file?.path, fixture, revision, refreshKey, connectedFolder.id]); // eslint-disable-line react-hooks/exhaustive-deps

  const rows = useMemo(() => [...(history?.rows ?? [])].sort((a, b) => Date.parse(b.at) - Date.parse(a.at)), [history]);
  const [expanded, setExpanded] = useState(false);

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
        ? await restoreFileVersion(connectedFolder.id, action.path, action.hashSha256)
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
    {row.action && row.action.kind !== "current" ? <button type="button" className="fm-btn is-small fm-history-action" disabled={busy !== null} aria-label={`${row.action.kind === "undo" ? "Undo" : "Restore"} ${row.title}, ${historyTimeLabel(row.at)}`} onClick={() => void run(row)}>{busy === row.id ? "Restoring…" : row.action.kind === "undo" ? "Undo" : "Restore"}</button> : null}
  </div>;
  if (!history) return <p className="fm-panel-empty" role="status">Loading History…</p>;
  const title = file ? "Versions" : "Changes";
  const canExpand = rows.length > historySectionRows + 1;
  return <section className="fm-sec">
    <h2 className="fm-sec-h">{title}</h2>
    {history.error ? <div className="fm-read-error" role="alert">
      <span>Couldn’t load {title}. {history.error}</span>
      <button type="button" className="fm-text-button" onClick={() => setRevision(value => value + 1)}>Try Again</button>
    </div> : rows.length ? <div className="fm-card">
      {(canExpand && !expanded ? rows.slice(0, historySectionRows) : rows).map(changeView)}
      {canExpand ? <button type="button" className="fm-crow fm-crow-btn fm-crow-more" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
        {expanded ? "Show Less" : `Show ${rows.length - historySectionRows} More`}
      </button> : null}
    </div> : <p className="fm-sec-empty">{file ? "No earlier versions yet." : "No changes yet."}</p>}
  </section>;
}

/** How many rows a History section shows before "Show More". */
const historySectionRows = 5;

function changeRow(checkpoint: ConnectedFolderCheckpoint): HistoryRow {
  const title = restorePointTitle(checkpoint);
  return {
    id: `change:${checkpoint.checkpointId}`,
    title,
    at: checkpoint.createdAt,
    detail: checkpoint.fileCount === 1 ? "1 file" : `${checkpoint.fileCount} files`,
    // A "Before …" restore point undoes what came after it; any other goes back to it.
    action: { kind: /^Before\b/.test(title) ? "undo" : "restore", checkpointId: checkpoint.checkpointId },
  };
}
