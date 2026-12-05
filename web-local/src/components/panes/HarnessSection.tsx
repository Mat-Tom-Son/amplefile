import { useEffect, useRef, useState } from "react";
import type { AgentHarness } from "../../types";

/** One Title Case status per harness, as the Included with AmpleFile strip does. */
export function harnessStatusLabel(harness: AgentHarness): string {
  if (!harness.installed) return "Not Installed";
  if (harness.ready) return "Ready";
  return harness.signedIn === false ? "Sign In Needed" : "Not Ready";
}

/** The one thing a person can do next for a harness that is not ready, as a command to run in Terminal. */
function nextStep(harness: AgentHarness): { label: string; command: string } | null {
  if (!harness.installed) return harness.installCommand ? { label: "Install it in Terminal:", command: harness.installCommand } : null;
  if (!harness.ready && harness.signedIn === false) return { label: "Sign in from Terminal:", command: harness.signInCommand };
  return null;
}

/**
 * What to do about a harness that is not ready: what it says is wrong, the one
 * command to run in Terminal with Copy, and where its own help is. Settings and
 * first run show the same step.
 */
export function HarnessHelp({ harness }: { harness: AgentHarness }) {
  const [copied, setCopied] = useState<"copied" | "failed" | null>(null);
  const reset = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(reset.current), []);
  const step = nextStep(harness);
  const copy = (command: string) => {
    const said = (result: "copied" | "failed") => {
      setCopied(result);
      window.clearTimeout(reset.current);
      reset.current = window.setTimeout(() => setCopied(null), 2000);
    };
    // The command stays selectable beside the button when the clipboard refuses.
    void navigator.clipboard.writeText(command).then(() => said("copied"), () => said("failed"));
  };
  return <>
    {harness.message ? <p>{harness.message}</p> : null}
    {step ? <p>
      {step.label} <code>{step.command}</code>{" "}
      <button type="button" className="ai-models-text-action" onClick={() => copy(step.command)}>{copied === "copied" ? "Copied" : copied === "failed" ? "Couldn’t Copy" : "Copy"}</button>
    </p> : null}
    <p><a href={harness.setupUrl} target="_blank" rel="noreferrer">{harness.installed ? `${harness.name} Help` : `How to Install ${harness.name}`}</a></p>
  </>;
}

/**
 * Settings → AI Providers → AI Agent Apps: the harnesses on this Mac that can
 * run Chats, whether each is installed and signed in, and how to get one that
 * is not. AmpleFile bundles none of them. Settings → AI Models chooses among
 * the models of every one that is ready.
 */
export function HarnessSection({ harnesses, busy, checking, error, onCheck }: {
  harnesses: AgentHarness[];
  busy: boolean;
  checking: boolean;
  /** Why the last look at this Mac failed, when it did. */
  error?: string | null;
  onCheck: () => void;
}) {
  return <section className="ai-models-connection-section" aria-labelledby="ai-models-harness-heading">
    <header className="ai-models-connections-header">
      <h3 id="ai-models-harness-heading">AI Agent Apps</h3>
      <button type="button" className="ai-models-text-action" disabled={busy || checking} onClick={onCheck}>{checking ? "Checking…" : "Check Again"}</button>
    </header>
    <p className="ai-models-row-note">Your Workers and the AmpleFile Agent run on these. Each one signs in on its own; AmpleFile never sees the sign-in.</p>
    <div className="ai-models-connection-panel">
      {error ? <p className="ai-models-harness-default ai-models-harness-error" role="alert">{error}</p> : null}
      <div className="ai-models-provider-list">
        {harnesses.map((harness) => {
          return <div className="ai-models-provider-item ai-models-harness-item" key={harness.id} data-harness-id={harness.id}>
            <div className="ai-models-harness-row">
              <span className="ai-models-provider-row-main">
                <span className={harness.ready ? "ai-models-status-dot connected" : "ai-models-status-dot"} aria-hidden="true" />
                <span className="ai-models-provider-name">{harness.name}</span>
                <span className="ai-models-auth-badge">{harnessStatusLabel(harness)}</span>
              </span>
              {harness.version ? <span className="ai-models-harness-version">{harness.version}</span> : null}
            </div>
            {harness.ready ? null : <div className="ai-models-harness-help"><HarnessHelp harness={harness} /></div>}
          </div>;
        })}
      </div>
      {harnesses.some((harness) => harness.ready) ? null : <p className="ai-models-harness-default">Install and sign in to one of these, then choose Check Again.</p>}
    </div>
  </section>;
}
