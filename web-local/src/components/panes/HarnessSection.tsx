import { useEffect, useState } from "react";
import { providerStatusLabel } from "../../../../src/shared/model-defaults";
import { copyToClipboard } from "../../lib/clipboard";
import type { AgentHarness } from "../../types";
import { SettingsEmpty, SettingsError, SettingsHeading, SettingsRow, SettingsStatus } from "../../ui/SettingsControls";

function terminalStep(app: AgentHarness) {
  if (!app.installed) return { label: "Install in Terminal", command: app.installCommand };
  // The Engine supplies a version requirement in its diagnostic, and the official command separately.
  if (app.installCommand && app.message?.includes(`Update ${app.name} to `)) return { label: "Update in Terminal", command: app.installCommand };
  if (app.signedIn === false) return { label: "Sign In from Terminal", command: app.signInCommand };
  return { label: app.ready && !app.models.length ? "No Models · Check Sign-In in Terminal" : "Check Sign-In in Terminal", command: app.signInCommand };
}

/** First run and Settings show the same single recovery step. */
export function HarnessHelp({ harness }: { harness: AgentHarness }) {
  const [copied, setCopied] = useState("");
  const [error, setError] = useState("");
  const step = terminalStep(harness);
  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(""), 1800);
    return () => window.clearTimeout(timer);
  }, [copied]);
  async function copy() {
    try {
      await copyToClipboard({ text: step.command });
      setCopied(step.command);
      setError("");
    } catch {
      setCopied("");
      setError("Select the command and copy it manually.");
    }
  }
  if (!step.command) return <a href={harness.setupUrl} target="_blank" rel="noreferrer">How to Install {harness.name}</a>;
  return <div className="harness-step">
    <span>{step.label}</span>
    <div className="harness-command"><code>{step.command}</code>
      <button type="button" className="ui-control" aria-label={`Copy ${harness.name} Command`} onClick={() => void copy()}>{copied === step.command ? "Copied" : "Copy"}</button>
    </div>
    {error && <SettingsError>{error}</SettingsError>}
    {harness.message && harness.installed && harness.signedIn !== false && step.label !== "Update in Terminal" && <details><summary>Details</summary><p>{harness.message}</p></details>}
  </div>;
}

export function HarnessSection({ harnesses, checking, error, onCheck }: {
  harnesses: AgentHarness[];
  checking: boolean;
  error?: string | null;
  onCheck: () => void;
}) {
  return <section className="ai-models-connection-section" aria-labelledby="ai-models-harness-heading">
    <SettingsHeading id="ai-models-harness-heading" action={<button type="button" className="ai-models-text-action" disabled={checking} onClick={onCheck}>{checking ? "Checking…" : "Check Again"}</button>}>AI Agent Apps</SettingsHeading>
    {error && <SettingsError>{error}</SettingsError>}
    {!checking && !error && !harnesses.length && <SettingsEmpty>No AI agent apps found. Install an app, then choose Check Again.</SettingsEmpty>}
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
