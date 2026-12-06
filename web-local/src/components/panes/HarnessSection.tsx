import { useEffect, useState } from "react";
import { isManagedApp, type SetupRequest } from "../../../../src/shared/harness-setup";
import { providerStatusLabel } from "../../../../src/shared/model-defaults";
import type { SetupRow } from "../../hooks/useAiAgentApps";
import { copyToClipboard } from "../../lib/clipboard";
import { SettingsEmpty, SettingsError, SettingsHeading } from "../../ui/SettingsControls";
import { tourCopy } from "../file-manager/product-tour-copy";

const copy = tourCopy.apps;

export function HarnessHelp({ harness, compact = false, embedded = false }: { harness: SetupRow; compact?: boolean; embedded?: boolean }) {
  const { id, setup } = harness;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [code, setCode] = useState("");
  const status = providerStatusLabel(harness);
  const update = Boolean(!isManagedApp(id) && harness.installed && harness.message?.includes(`Update ${harness.name} to `));
  const action = setup?.action ?? (!harness.installed || update ? "install" : "signIn");
  const label = action === "signIn" ? copy.signIn : update ? copy.update : copy.install;
  const command = action === "install" ? harness.installCommand : harness.signInCommand;
  const openTerminal = !harness.fixture && window.ampleFileDesktop?.openHarnessTerminal;
  const useCopy = id === "pi" || (id === "claudeAgent" && !openTerminal);
  const working = setup && setup.phase !== "failed";
  const failed = setup?.phase === "failed";
  const stateLabel = working ? (setup.action === "install" ? copy.installing(setup.percent) : copy.signingIn) : status;
  const failureText = action === "install" ? copy.installFailed : copy.signInFailed;
  const account = copy.accounts[id as keyof typeof copy.accounts];

  useEffect(() => { setCode(""); setError(""); setNotice(""); }, [action, status, setup?.id]);
  useEffect(() => {
    if (notice !== copy.copied) return;
    const timer = window.setTimeout(() => setNotice(""), 1800);
    return () => window.clearTimeout(timer);
  }, [notice]);

  async function run(request: SetupRequest) {
    setBusy(true); setError("");
    try {
      if (request.action === "submitCode") {
        await harness.act(request); setCode("");
      } else if (isManagedApp(id)) await harness.act(request);
      else if (useCopy) { await copyToClipboard({ text: command }); setNotice(copy.copied); }
      else if (id === "claudeAgent" && openTerminal) { await openTerminal(id, action); setNotice(copy.terminal); }
    } catch {
      setError(request.action === "submitCode" ? copy.submitFailed : request.action === "cancel" ? copy.cancelFailed
        : useCopy ? copy.manualCopy : failureText);
    } finally { setBusy(false); }
  }

  const row = <div className="harness-setup-row" data-harness-id={embedded ? undefined : id}>
    <div className="harness-setup-main">
      <div>{!embedded && <strong title={harness.version ?? undefined}>{harness.name}</strong>}
        {(!embedded || working) && <span className="harness-setup-status" role="status">{stateLabel}</span>}
        <small>{account}</small>
      </div>
      {status !== "Ready" || working ? <button type="button" className="ui-control" disabled={busy}
        aria-label={useCopy ? copy.copyCommand(harness.name) : undefined}
        onClick={() => void run(working ? { action: "cancel", id: setup.id } : { action })}>
        {working ? copy.cancel : useCopy ? (notice === copy.copied ? notice : copy.copy) : failed || error ? copy.retry : label}
      </button> : null}
    </div>
    {useCopy && status !== "Ready" && <details open={error ? true : undefined}><summary>{label}</summary><code>{command}</code></details>}
    {notice === copy.terminal && <small role="status">{notice}</small>}
    {setup?.phase === "code" && <form className="harness-code" onSubmit={event => {
      event.preventDefault(); if (code.trim()) void run({ action: "submitCode", id: setup.id, code });
    }}>
      <label>{copy.code}<input value={code} onChange={event => setCode(event.target.value)} autoComplete="off" spellCheck={false} /></label>
      <button className="ui-control" type="submit" disabled={busy || !code.trim()}>{copy.submit}</button>
    </form>}
    {(error || failed) && <SettingsError>{error || failureText}</SettingsError>}
  </div>;
  if (compact && id === "pi" && !harness.hasReadyApp) return <details className="harness-other-apps"><summary>{copy.others}</summary>{row}</details>;
  return row;
}

export function HarnessSection({ harnesses, checking, error, onCheck }: {
  harnesses: SetupRow[]; checking: boolean; error?: string | null; onCheck: () => void;
}) {
  const rows = (apps: SetupRow[]) => apps.map(harness => <HarnessHelp key={harness.id} harness={harness} />);
  const others = harnesses.filter(app => app.id === "pi");
  return <section className="ai-models-connection-section" aria-labelledby="ai-models-harness-heading">
    <SettingsHeading id="ai-models-harness-heading">{copy.title}</SettingsHeading>
    {error && <SettingsError onRetry={onCheck}>{error}</SettingsError>}
    {!checking && !error && !harnesses.length && <SettingsEmpty>{copy.empty}</SettingsEmpty>}
    <div className="ai-models-connection-panel">{rows(harnesses.filter(app => app.id !== "pi"))}
      {others.length > 0 && <details className="harness-other-apps"><summary>{copy.others}</summary>{rows(others)}</details>}
    </div>
  </section>;
}
