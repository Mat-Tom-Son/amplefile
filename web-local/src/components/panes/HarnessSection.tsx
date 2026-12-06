import { tourCopy } from "../file-manager/product-tour-copy";
import { useEffect, useState } from "react";
import { providerStatusLabel } from "../../../../src/shared/model-defaults";
import { copyToClipboard } from "../../lib/clipboard";
import type { AgentHarness } from "../../types";
import { SettingsEmpty, SettingsError, SettingsHeading, SettingsRow, SettingsStatus } from "../../ui/SettingsControls";

const copy = tourCopy.apps;

function terminalStep(app: AgentHarness) {
  if (!app.installed) return { label: copy.install, command: app.installCommand };
  // The Engine supplies a version requirement in its diagnostic, and the official command separately.
  if (app.installCommand && app.message?.includes(`Update ${app.name} to `)) return { label: copy.update, command: app.installCommand };
  if (app.signedIn === false) return { label: copy.signIn, command: app.signInCommand };
  return { label: app.ready && !app.models.length ? copy.noModels : copy.checkSignIn, command: app.signInCommand };
}

/** First run and Settings show the same single recovery step. */
export function HarnessHelp({ harness, compact = false }: { harness: AgentHarness; compact?: boolean }) {
  const [copied, setCopied] = useState("");
  const [error, setError] = useState("");
  const step = terminalStep(harness);
  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(""), 1800);
    return () => window.clearTimeout(timer);
  }, [copied]);
  async function copyCommand() {
    try {
      await copyToClipboard({ text: step.command });
      setCopied(step.command);
      setError("");
    } catch {
      setCopied("");
      setError(copy.manualCopy);
    }
  }
  const action = step.command
    ? <button type="button" className={compact ? "fm-text-button" : "ui-control"} aria-label={copy.copyCommand(harness.name)} onClick={() => void copyCommand()}>{copied === step.command ? copy.copied : copy.copy}</button>
    : <a href={harness.setupUrl} target="_blank" rel="noreferrer">{copy.installLink(harness.name)}</a>;
  if (compact) {
    const label = <><span>{harness.name}</span><span className="fm-tour-status">{providerStatusLabel(harness)}</span></>;
    return <div className="fm-tour-app-row">
      {step.command ? <details open={error ? true : undefined}>
        <summary>{label}</summary>
        <code>{step.command}</code>
      </details> : <span>{label}</span>}
      {action}
      {error && <SettingsError>{error}</SettingsError>}
    </div>;
  }
  if (!step.command) return action;
  return <div className="harness-step">
    <span>{step.label}</span>
    <div className="harness-command"><code>{step.command}</code>{action}</div>
    {error && <SettingsError>{error}</SettingsError>}
    {harness.message && harness.installed && harness.signedIn !== false && step.label !== copy.update && <details><summary>{copy.details}</summary><p>{harness.message}</p></details>}
  </div>;
}

export function HarnessSection({ harnesses, checking, error, onCheck }: {
  harnesses: AgentHarness[];
  checking: boolean;
  error?: string | null;
  onCheck: () => void;
}) {
  return <section className="ai-models-connection-section" aria-labelledby="ai-models-harness-heading">
    <SettingsHeading id="ai-models-harness-heading" action={<button type="button" className="ai-models-text-action" disabled={checking} onClick={onCheck}>{checking ? copy.checking : copy.check}</button>}>{copy.title}</SettingsHeading>
    {error && <SettingsError>{error}</SettingsError>}
    {!checking && !error && !harnesses.length && <SettingsEmpty>{copy.empty}</SettingsEmpty>}
    {harnesses.length > 0 && <div className="ai-models-connection-panel">
      {harnesses.map((harness) => {
        const status = providerStatusLabel(harness);
        return <div className="ai-models-provider-item" key={harness.id} data-harness-id={harness.id}>
          <SettingsRow label={<span title={harness.version ?? undefined}>{harness.name}</span>}>
            <SettingsStatus>{status}</SettingsStatus>
          </SettingsRow>
          {status !== "Ready" && <div className="ai-models-harness-help"><HarnessHelp harness={harness} /></div>}
        </div>;
      })}
    </div>}
  </section>;
}
