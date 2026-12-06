import { useEffect, useState } from "react";
import { Checkmark16Regular } from "@fluentui/react-icons";

import { api, errorText } from "../../lib/api";
import { formatBytes, formatDateTime } from "../../lib/format";
import { buildFixtureRecentlyDeleted } from "../../fixtures/settings-fixture";
import { SettingsEmpty, SettingsError, SettingsRow } from "../../ui/SettingsControls";
import { requestConfirm, showToast } from "../../ui/feedback";
import { recentlyDeletedSettings } from "../../ui-contract";

/**
 * Settings → Recently deleted (docs/act-ledger.md).
 * Nothing AmpleFile destroys is gone at the moment it happens: History covers
 * ordinary deletion, and whatever it could not keep a copy of waits here until
 * its time runs out. This pane lists what is waiting, puts an item back,
 * removes one item early, and sets how long items are kept. Nothing here
 * empties the whole store. Items an earlier build kept for Connected Folder
 * apps are listed and can be deleted early, but cannot be put back.
 * The browser preview (`?fixture=connected-folder`) lists sample items and changes
 * nothing.
 */

import type { RecentlyDeletedEntry } from "../../../../src/shared/recently-deleted.js";
export type { RecentlyDeletedEntry } from "../../../../src/shared/recently-deleted.js";

export interface RecentlyDeletedResponse {
  entries: RecentlyDeletedEntry[];
  damaged: Array<{ id: string; error: string }>;
  retentionDays: number;
}

const kindLabels: Record<RecentlyDeletedEntry["kind"], string> = {
  file: "File",
  folder: "Folder",
  "connected-folder": "Connected Folder",
};

const uncoveredLabels: Record<"too_large" | "unreadable" | "symbolic_link" | "excluded" | "not_downloaded", string> = {
  too_large: "too large",
  unreadable: "unreadable",
  symbolic_link: "a link",
  excluded: "kept out of History",
  not_downloaded: "not downloaded",
};

export function formatDeletedSize(bytes: number, approximate?: boolean): string {
  // A deleted Connected Folder can pass a gigabyte, which the shared formatter does not show.
  const size = bytes >= 1024 ** 3 ? `${(bytes / 1024 ** 3).toFixed(1)} GB` : formatBytes(Math.round(bytes));
  return `${approximate ? "at least " : ""}${size}`;
}

/** What the item was and where it came from, such as "Chat from Notes". */
export function describeOrigin(entry: RecentlyDeletedEntry): string {
  const label = entry.reason === "agent.chat.delete" || entry.reason === "chats.delete" ? "Chat" : kindLabels[entry.kind];
  return `${label} from ${entry.connectedFolderName ?? entry.connectedFolderId}`;
}

export function describeUncovered(entry: RecentlyDeletedEntry): string | null {
  const uncovered = entry.uncovered ?? [];
  if (!uncovered.length) return null;
  const named = uncovered.slice(0, 3).map((file) => `${file.path} (${uncoveredLabels[file.reason]})`).join(", ");
  const more = uncovered.length > 3 ? `, and ${uncovered.length - 3} more` : "";
  return `History could not keep a copy of ${uncovered.length} file${uncovered.length === 1 ? "" : "s"}: ${named}${more}.`;
}

export function RecentlyDeletedPane({ fixtureMode = false }: { fixtureMode?: boolean } = {}) {
  const [data, setData] = useState<RecentlyDeletedResponse | null>(() => fixtureMode ? buildFixtureRecentlyDeleted() : null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [readAttempt, retry] = useState(0);
  const [busy, setBusy] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [retentionDraft, setRetentionDraft] = useState<string | null>(null);

  async function reload(): Promise<void> {
    const next = await api<RecentlyDeletedResponse>("/api/settings/recently-deleted");
    setData(next);
    setRetentionDraft(null);
    setLoadError(null);
  }

  useEffect(() => {
    if (fixtureMode) return;
    let cancelled = false;
    api<RecentlyDeletedResponse>("/api/settings/recently-deleted")
      .then((next) => { if (!cancelled) { setData(next); setLoadError(null); } })
      .catch((caught) => { if (!cancelled) setLoadError(errorText(caught)); });
    return () => { cancelled = true; };
  }, [fixtureMode, readAttempt]);

  async function run(key: string, operation: () => Promise<string | null>): Promise<void> {
    if (busy) return;
    if (fixtureMode) {
      showToast({ text: recentlyDeletedSettings.previewDisabled, tone: "info" });
      return;
    }
    setBusy(key);
    setActionError(null);
    setNotice(null);
    try {
      const done = await operation();
      await reload();
      if (done) setNotice(done);
    } catch (caught) {
      setActionError(errorText(caught));
      await reload().catch(() => undefined);
    } finally {
      setBusy(null);
    }
  }

  async function restore(entry: RecentlyDeletedEntry): Promise<void> {
    await run(`restore-${entry.id}`, async () => {
      await api(`/api/settings/recently-deleted/${entry.id}/restore`, { method: "POST", body: {} });
      window.dispatchEvent(new CustomEvent("amplefile:recently-deleted-restored", { detail: { entryId: entry.id, kind: entry.kind } }));
      return `${entry.name} is back`;
    });
  }

  async function deleteNow(entry: RecentlyDeletedEntry): Promise<void> {
    if (!fixtureMode && !await requestConfirm({
      title: `Delete “${entry.name}” for Good?`,
      body: "This permanently removes the item from Recently Deleted. This cannot be undone.",
      confirmLabel: recentlyDeletedSettings.deleteNow,
      tone: "danger",
    })) return;
    await run(`delete-${entry.id}`, async () => {
      await api(`/api/settings/recently-deleted/${entry.id}`, { method: "DELETE" });
      return `${entry.name} is gone`;
    });
  }

  async function saveRetention(): Promise<void> {
    const days = Number(retentionDraft);
    if (!Number.isInteger(days) || days < 1 || days > 365) {
      setActionError(recentlyDeletedSettings.retentionRange);
      return;
    }
    await run("retention", async () => {
      await api("/api/settings/recently-deleted/retention", { method: "PUT", body: { retentionDays: days } });
      return recentlyDeletedSettings.retentionSaved;
    });
  }

  const entries = data?.entries ?? [];
  const retentionValue = retentionDraft ?? String(data?.retentionDays ?? 30);

  return (
    <section className="settings-section recently-deleted-pane" aria-label={recentlyDeletedSettings.heading}>
      <div className="recently-deleted-retention">
        <label htmlFor="recently-deleted-retention-input">Keep Deleted Items</label>
        <input
          id="recently-deleted-retention-input"
          type="number"
          min={1}
          max={365}
          value={retentionValue}
          disabled={!data || Boolean(busy)}
          onChange={(event) => setRetentionDraft(event.target.value)}
        />
        <span>days</span>
        <button
          className="ui-control"
          type="button"
          disabled={!data || Boolean(busy) || retentionDraft === null || retentionDraft === String(data?.retentionDays)}
          onClick={() => { void saveRetention(); }}
        >
          {recentlyDeletedSettings.retentionSave}
        </button>
      </div>
      {loadError ? <SettingsError onRetry={() => retry(n => n + 1)}>{loadError}</SettingsError> : null}
      {notice ? <span className="settings-save-status" role="status"><Checkmark16Regular />{notice}</span> : null}
      {actionError ? <SettingsError>{actionError}</SettingsError> : null}
      {data?.damaged.length ? (
        <SettingsError>
          {recentlyDeletedSettings.damagedNote} ({data.damaged.map((item) => item.id).join(", ")})
        </SettingsError>
      ) : null}
      {!data && !loadError && <span role="status">Loading Deleted Items…</span>}
      {data && !entries.length ? <SettingsEmpty>No recently deleted items.</SettingsEmpty> : null}
      {entries.length ? (
        <div className="settings-list">
          {entries.map((entry) => {
            const uncovered = describeUncovered(entry);
            return (
              <SettingsRow key={entry.id} label={entry.name} detail={<>
                  <small>
                    {describeOrigin(entry)} · {formatDeletedSize(entry.sizeBytes, entry.sizeApproximate)}
                  </small>
                  <small>
                    Deleted {formatDateTime(entry.deletedAt)} · Kept until {new Date(entry.restoreBy).toLocaleDateString(undefined, { month: "short", day: "numeric" })}
                  </small>
                  {uncovered ? <small>{uncovered}</small> : null}
                  {entry.note ? <small>{entry.note}</small> : null}
                  {entry.held ? <small>{recentlyDeletedSettings.heldNote}</small> : null}
                </>}>
                  {entry.restorable === "in-place" ? (
                    <button
                      className="ui-control"
                      type="button"
                      disabled={Boolean(busy)}
                      onClick={() => { void restore(entry); }}
                    >
                      {recentlyDeletedSettings.restore}
                    </button>
                  ) : null}
                  <button
                    className="ui-control danger"
                    type="button"
                    disabled={Boolean(busy) || Boolean(entry.held)}
                    title={entry.held ? recentlyDeletedSettings.heldNote : undefined}
                    onClick={() => { void deleteNow(entry); }}
                  >
                    {recentlyDeletedSettings.deleteNow}
                  </button>
              </SettingsRow>
            );
          })}
        </div>
      ) : null}
    </section>
  );
}
