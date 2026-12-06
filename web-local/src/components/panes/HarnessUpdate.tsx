import { useState } from "react";
import type { SetupRow } from "../../hooks/useAiAgentApps";
import { tourCopy } from "../file-manager/product-tour-copy";

const copy = tourCopy.apps;

/** Both surfaces follow the same operation even if the window that started it closes. */
export function HarnessUpdate({ app, sidebar = false }: { app: SetupRow; sidebar?: boolean }) {
  const [sending, setSending] = useState(false);
  const [error, setError] = useState(false);
  const update = app.update;
  if (!update) return null;
  const working = sending || update.phase === "working" || update.phase === "waiting";
  const failed = !working && (error || update.phase === "failed");
  const activeLabel = update.phase === "waiting" ? copy.waitingApp(app.name) : copy.updatingApp(app.name);
  const label = working ? activeLabel : copy.updateApp(app.name);
  const percent = working && update.progress?.match(/\b\d{1,3}(?:\.\d+)?%/)?.[0];
  const version = update.version && copy.versionAvailable(update.version);
  const progress = percent && percent === update.progress ? activeLabel + " " + percent : update.progress || activeLabel;
  async function run(cancelId?: string) {
    if (sending || (working && !cancelId)) return;
    setSending(true); setError(false);
    try { await app.updateApp(cancelId); }
    catch { setError(true); }
    finally { setSending(false); }
  }
  const cancel = working && update.cancelId && <button type="button" className={sidebar ? "fm-app-update-cancel" : "ui-control"} disabled={sending}
    onClick={() => void run(update.cancelId)}>{copy.cancel}</button>;
  if (sidebar) return <div className="fm-update" data-exit-motion="collapse" data-exit-key={app.id}>
    <button type="button" className={`fm-update-button is-${working ? "installing" : failed ? "error" : "available"}`}
      aria-disabled={working || undefined} onClick={() => void run()}
      title={failed ? copy.appUpdateFailed(app.name) : working ? progress : version || label}>
      <span className="fm-update-mark" aria-hidden="true"><span className="fm-update-dot" /></span>
      <span className="fm-update-label">{failed ? copy.appUpdateFailed(app.name) : label}</span>
      {percent && <span className="fm-update-detail">{percent}</span>}
      {failed && <span className="fm-app-update-retry">{copy.retry}</span>}
    </button>
    {cancel}
  </div>;
  return <div className="harness-update">
    <small role="status">{working ? progress : failed ? copy.updateFailed : version}</small>
    {cancel || <button type="button" className="ui-control" disabled={working || Boolean(app.setup && app.setup.phase !== "failed")}
      onClick={() => void run()}>{failed ? copy.retry : copy.update}</button>}
  </div>;
}
