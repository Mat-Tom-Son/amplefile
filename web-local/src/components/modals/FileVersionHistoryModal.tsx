import { useCallback, useEffect, useRef, useState } from "react";
import { History, Loader2, Undo2, X } from "../chrome/icons";
import { HistoryFileComparison } from "../panes/HistoryFileComparison";
import { api, errorText } from "../../lib/api";
import { readFileVersions, restoreFileVersion } from "../../lib/file-versions";
import { queueHistoryRequest } from "../../lib/history-queue";
import { formatBytes, formatDateTime, splitConfirmMessage } from "../../lib/format";
import { SettingsError } from "../../ui/SettingsControls";
import { ModalShell } from "../../ui/ModalShell";
import { requestConfirm } from "../../ui/feedback";
import type { FileVersionEntry, ConnectedFolderSummary } from "../../types";

function fileVersionSourceLabel(source: FileVersionEntry["source"]): string {
  return source === "edit" ? "Saved during an edit" : "From a restore point";
}

function FileVersionHistoryModal({
  connectedFolder,
  filePath,
  fileName,
  onClose,
  onRestored,
}: {
  connectedFolder: ConnectedFolderSummary;
  filePath: string;
  fileName: string;
  onClose: () => void;
  onRestored: () => void;
}) {
  const [versions, setVersions] = useState<FileVersionEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [restoringHash, setRestoringHash] = useState<string | null>(null);
  const [undoing, setUndoing] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [undoRestorePointId, setUndoRestorePointId] = useState<string | null>(null);
  const [comparisonVersion, setComparisonVersion] = useState<FileVersionEntry | null>(null);
  const [comparisonTarget, setComparisonTarget] = useState("");
  const loadRequestRef = useRef(0);
  const closeButtonRef = useRef<HTMLButtonElement>(null);
  const selectedCompare = useRef<string | null>(null);
  const otherVersions = versions?.filter(version => version.checkpointId !== comparisonVersion?.checkpointId) ?? [];
  const busy = restoringHash !== null || undoing;

  const loadVersions = useCallback(async (): Promise<void> => {
    const requestId = loadRequestRef.current + 1;
    loadRequestRef.current = requestId;
    setLoadError(null);
    try {
      const body = await readFileVersions(connectedFolder.id, filePath);
      if (loadRequestRef.current !== requestId) return;
      setVersions(body.versions);
    } catch (caught) {
      if (loadRequestRef.current !== requestId) return;
      setLoadError(errorText(caught));
    }
  }, [connectedFolder.id, filePath]);

  useEffect(() => {
    setVersions(null);
    setComparisonVersion(null);
    setComparisonTarget("");
    setNotice(null);
    setUndoRestorePointId(null);
    void loadVersions();
    return () => { loadRequestRef.current += 1; };
  }, [loadVersions]);

  async function restoreVersion(version: FileVersionEntry): Promise<void> {
    const restoreConfirm = splitConfirmMessage(
      `Restore "${fileName}" to the version from ${formatDateTime(version.capturedAt)}? AmpleFile saves a restore point first, so you can undo this.`,
    );
    const confirmed = await requestConfirm({
      ...restoreConfirm,
      confirmLabel: "Restore",
      tone: "danger",
    });
    if (!confirmed) return;
    setRestoringHash(version.hashSha256);
    setError(null);
    try {
      const result = await restoreFileVersion(connectedFolder.id, filePath, version.hashSha256);
      setUndoRestorePointId(result.safetyCheckpointId);
      setNotice(`Restored "${fileName}" to the version from ${formatDateTime(version.capturedAt)}.`);
      onRestored();
      await loadVersions();
    } catch (restoreError) {
      setError(errorText(restoreError));
    } finally {
      setRestoringHash(null);
    }
  }

  async function undoRestore(): Promise<void> {
    if (!undoRestorePointId) return;
    setUndoing(true);
    setError(null);
    try {
      await queueHistoryRequest(connectedFolder.id, () => api(`/api/connected-folders/${connectedFolder.id}/history/checkpoints/${undoRestorePointId}/restore`, { method: "POST" }));
      setUndoRestorePointId(null);
      setNotice(`Undo complete — "${fileName}" is back to how it was.`);
      onRestored();
      await loadVersions();
    } catch (undoError) {
      setError(errorText(undoError));
    } finally {
      setUndoing(false);
    }
  }

  return (
    <ModalShell labelledBy="file-history-title" className="publish-review-modal file-history-modal" backdropClassName="publish-review-backdrop"
      onClose={onClose} onBack={comparisonVersion ? () => setComparisonVersion(null) : undefined} blocked={busy} initialFocusRef={closeButtonRef}>
        <div className="publish-review-heading">
          <span className="publish-review-icon"><History size={15} /></span>
          <span>
            <strong id="file-history-title">Version History</strong>
            <small>{filePath}</small>
          </span>
          <button ref={closeButtonRef} className="ui-control ui-control--icon" type="button" disabled={busy} onClick={onClose} aria-label="Close Version History">
            <X size={15} />
          </button>
        </div>
        {error && <SettingsError>{error}</SettingsError>}
        {loadError && <SettingsError onRetry={() => void loadVersions()}>Couldn’t load versions. {loadError}</SettingsError>}
        {notice ? (
          <div className="publish-review-alert info file-history-notice" role="status">
            <span>{notice}</span>
            {undoRestorePointId ? (
              <button className="history-undo-button" type="button" disabled={busy} onClick={() => void undoRestore()}>
                {undoing ? <Loader2 className="spin" size={14} aria-hidden="true" /> : <Undo2 size={14} aria-hidden="true" />}
                Undo
              </button>
            ) : null}
          </div>
        ) : null}
        {!comparisonVersion && <div className="file-history-list">
          {versions === null ? !loadError && (
            <div className="readiness-rail-empty" role="status"><Loader2 size={16} className="spin" aria-hidden="true" /> Loading versions</div>
          ) : versions.length ? (
            versions.map(version => (
              <div className="file-history-row" key={version.hashSha256}>
                <span className="file-history-copy">
                  <strong>{formatDateTime(version.capturedAt)}</strong>
                  <small>
                    {formatBytes(version.sizeBytes)} · {fileVersionSourceLabel(version.source)}
                  </small>
                </span>
                <button className="ui-control" type="button" disabled={busy}
                  aria-label={`Compare version from ${formatDateTime(version.capturedAt)}`}
                  autoFocus={selectedCompare.current === version.checkpointId}
                  onClick={() => {
                    selectedCompare.current = version.checkpointId;
                    setComparisonVersion(version);
                    setComparisonTarget("");
                  }}>Compare</button>
                <button
                  className="readiness-run-button history-restore-button"
                  type="button"
                  disabled={busy}
                  aria-label={`Restore version from ${formatDateTime(version.capturedAt)}`}
                  onClick={() => void restoreVersion(version)}
                >
                  {restoringHash === version.hashSha256 ? <Loader2 className="spin" size={14} aria-hidden="true" /> : <Undo2 size={14} aria-hidden="true" />}
                  Restore…
                </button>
              </div>
            ))
          ) : (
            <div className="readiness-rail-empty">
              No saved versions.
            </div>
          )}
        </div>}
        {comparisonVersion ? <div>
          <button type="button" className="ui-control" autoFocus onClick={() => setComparisonVersion(null)}>Back to Versions</button>
          <h3>Version from {formatDateTime(comparisonVersion.capturedAt)}</h3>
          {otherVersions.length ? <label className="history-file-picker">Compare With
            <select value={comparisonTarget} onChange={(event) => setComparisonTarget(event.target.value)}>
              <option value="">Current File</option>
              {otherVersions.map((version) => <option key={version.checkpointId} value={version.checkpointId}>{formatDateTime(version.capturedAt)}</option>)}
            </select>
          </label> : <p>Compared with the current file</p>}
          <HistoryFileComparison connectedFolderId={connectedFolder.id} path={filePath} fromCheckpointId={comparisonVersion.checkpointId} toCheckpointId={comparisonTarget || undefined} />
        </div> : null}
    </ModalShell>
  );
}

export { FileVersionHistoryModal };
