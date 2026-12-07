import { useEffect, useState } from "react";
import { isManagedApp, usesHarnessTerminal, type SetupRequest } from "../../../../src/shared/harness-setup";
import { providerStatusLabel } from "../../../../src/shared/model-defaults";
import type { SetupRow } from "../../hooks/useAiAgentApps";
import { copyToClipboard } from "../../lib/clipboard";
import { ProviderRow, SettingsEmpty, SettingsError, SettingsHeading } from "../../ui/SettingsControls";
import { Disclosure } from "../../ui/Disclosure";
import { HarnessUpdate } from "./HarnessUpdate";
import { tourCopy } from "../file-manager/product-tour-copy";

const copy = tourCopy.apps;

export function HarnessHelp({ harness, compact = false, embedded = false }: { harness: SetupRow; compact?: boolean; embedded?: boolean }) {
  const { id, setup } = harness;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [code, setCode] = useState("");
  const status = providerStatusLabel(harness);
  const manualUpdate = !harness.update && harness.installed && harness.message?.includes(`Update ${harness.name} to `);
  const action = setup?.action ?? (!harness.installed || manualUpdate ? "install" : "signIn");
  const label = action === "signIn" ? copy.signIn : manualUpdate ? copy.update : copy.install;
  const command = action === "install" ? harness.installCommand : harness.signInCommand;
  const openTerminal = !harness.fixture && window.ampleFileDesktop?.openHarnessTerminal;
  const terminal = usesHarnessTerminal(id, action) && !(harness.fixture && isManagedApp(id));
  const useCopy = terminal && !openTerminal;
  const working = setup && setup.phase !== "failed";
  const failed = setup?.phase === "failed";
  const updating = harness.update?.phase === "working" || harness.update?.phase === "waiting";
  const showSetupAction = Boolean(working || (!harness.update && status !== "Ready") || (status === "Sign In Needed" && !updating));
  const stateLabel = working ? (setup.action === "install" ? copy.installing(setup.percent) : copy.signingIn) : status;
  const failureText = action === "install" ? copy.installFailed : copy.signInFailed;
  const codexSignIn = id === "codex" && action === "signIn" && (harness.signedIn === false || working);
  const account = codexSignIn ? copy.codexSignIn : copy.accounts[id as keyof typeof copy.accounts];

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
      } else if (useCopy) { await copyToClipboard({ text: command }); setNotice(copy.copied); }
      else if (terminal && openTerminal) { await openTerminal(id, action); setNotice(copy.terminal); }
      else if (isManagedApp(id)) await harness.act(request);
    } catch {
      setError(request.action === "submitCode" ? copy.submitFailed : request.action === "cancel" ? copy.cancelFailed
        : useCopy ? copy.manualCopy : failureText);
    } finally { setBusy(false); }
  }

  const setupButton = showSetupAction && <button type="button" className="ui-control" disabled={busy}
    aria-label={useCopy ? copy.copyCommand(harness.name) : undefined} title={useCopy && compact ? command : undefined}
    onClick={() => void run(working ? { action: "cancel", id: setup.id } : { action })}>
    {working ? copy.cancel : useCopy ? (notice === copy.copied ? notice : copy.copy) : failed || error ? copy.retry : label}
  </button>;
  const actions = manualUpdate && !harness.installCommand
    ? <a className="ui-control" href={harness.setupUrl} target="_blank" rel="noreferrer">{copy.update}</a>
    : <>{setupButton}{harness.update && <HarnessUpdate app={harness} />}</>;
  // A compact row shows the command on the Copy button's hover; it opens here only when copying failed.
  const showCommand = useCopy && status !== "Ready" && (!compact || Boolean(error));
  const more = (showCommand || notice === copy.terminal || setup?.phase === "code" || error || failed) && <div className="provider-row-more">
    {showCommand && <Disclosure label={copy.showCommand} forceOpen={Boolean(error)}><code>{command}</code></Disclosure>}
    {notice === copy.terminal && <small role="status">{notice}</small>}
    {setup?.phase === "code" && <form className="harness-code" onSubmit={event => {
      event.preventDefault(); if (code.trim()) void run({ action: "submitCode", id: setup.id, code });
    }}>
      <label>{copy.code}<input value={code} onChange={event => setCode(event.target.value)} autoComplete="off" spellCheck={false} /></label>
      <button className="ui-control" type="submit" disabled={busy || !code.trim()}>{copy.submit}</button>
    </form>}
    {(error || failed) && <SettingsError>{error || failureText}</SettingsError>}
  </div>;
  return <ProviderRow data-harness-id={embedded ? undefined : id} layout={compact ? "compact" : embedded ? "embedded" : "full"}
    name={embedded ? undefined : harness.name} nameTitle={harness.version ?? undefined}
    detail={compact ? copy.accountsShort[id as keyof typeof copy.accountsShort] : account} detailTitle={compact ? account : undefined}
    status={!embedded || working ? stateLabel : undefined} ready={status === "Ready" && !working}
    action={actions} more={more} />;
}

/** Settings → AI Providers → AI Agent Apps; Pi waits under Other AI Agent Apps until it is installed. */
export function HarnessSection({ harnesses, checking, error, onCheck }: {
  harnesses: SetupRow[]; checking: boolean; error?: string | null; onCheck: () => void;
}) {
  const rows = (apps: SetupRow[]) => apps.map(harness => <HarnessHelp key={harness.id} harness={harness} />);
  const others = harnesses.filter(app => app.id === "pi" && !app.installed);
  return <section className="ai-models-connection-section" aria-labelledby="ai-models-harness-heading">
    <SettingsHeading id="ai-models-harness-heading">{copy.title}</SettingsHeading>
    {error && <SettingsError onRetry={onCheck}>{error}</SettingsError>}
    {!checking && !error && !harnesses.length && <SettingsEmpty>{copy.empty}</SettingsEmpty>}
    {harnesses.length > 0 && <div className="ai-models-connection-panel provider-list">{rows(harnesses.filter(app => !others.includes(app)))}
      {others.length > 0 && <Disclosure className="harness-other-apps" label={copy.others}>{rows(others)}</Disclosure>}
    </div>}
  </section>;
}
