import { useEffect, useRef, useState } from "react";
import { Check, ChevronRight, Loader2 } from "../chrome/icons";

import { api, errorText } from "../../lib/api";
import type { AgentHarness } from "../../types";
import { providerStatusLabel } from "../../../../src/shared/model-defaults";
import { useAiAgentApps } from "../../hooks/useAiAgentApps";
import { HarnessHelp } from "../panes/HarnessSection";

export interface ConnectedAi {
  appName: string;
  modelName: string;
}

/**
 * Connect your AI: the one place a person chooses what their Workers run on,
 * used by first run and the Connect AI dialog. Workers run on an AI agent app
 * already on this Mac (Claude Code, Codex, Antigravity or Pi) with its own
 * sign-in; AmpleFile bundles none and asks for no key. One that is ready is
 * one click; one that is not shows the single next step, and the list looks
 * again by itself when the person comes back to the window from installing or
 * signing in.
 */
export function ConnectAi({ onConnected, fixtureMode = false }: {
  onConnected: (connected: ConnectedAi) => void;
  fixtureMode?: boolean;
}) {
  const { harnesses, checking, error: loadError, check } = useAiAgentApps(fixtureMode);
  const [open, setOpen] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const live = useRef(true);
  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);

  useEffect(() => {
    const onFocus = () => { void check(); };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [check]);

  async function use(harness: AgentHarness) {
    const model = harness.models[0];
    if (busy || !model) return;
    setBusy(harness.id);
    setError(null);
    try {
      if (!fixtureMode) await api("/api/agent/model-defaults", {
        method: "PUT",
        body: { target: { kind: "default" }, choice: { provider: harness.id, model: model.id } },
      });
      if (live.current) onConnected({ appName: harness.name, modelName: model.name });
    } catch (caught) {
      if (live.current) setError(errorText(caught));
    } finally {
      if (live.current) setBusy(null);
    }
  }

  // An AI agent app is usable when it is ready and has a model to start on.
  const usable = (harness: AgentHarness) => harness.ready && harness.models.length > 0;
  const anyReady = harnesses?.some(usable);
  // With nothing ready, the first harness's next step is already open: there is one thing to do.
  const shown = open ?? (anyReady ? null : harnesses?.[0]?.id ?? null);
  return <div className="connect-ai connect-harness">
    {harnesses ? <p className="connect-ai-hint">{anyReady
      ? "Choose an AI agent app for your default model. You can change it in Settings → AI Models."
      : "Install an AI agent app and sign in. AmpleFile checks again when you return."}</p> : null}
    {!harnesses && checking && !loadError ? <p className="connect-ai-loading" role="status"><Loader2 className="spin" size={16} aria-hidden="true" />Loading AI Agent Apps…</p> : null}
    {harnesses ? <>
      <ul className="connect-harness-list" aria-label="AI Agent Apps">
        {harnesses.map((harness) => {
          const ready = usable(harness);
          const expanded = !ready && shown === harness.id;
          // One button per row whatever its state, so a row that turns ready keeps the keyboard's place.
          return <li key={harness.id} className="connect-harness-item" data-harness-id={harness.id}>
            <button
              type="button"
              className={ready ? "connect-harness-row is-ready" : "connect-harness-row"}
              disabled={ready && Boolean(busy)}
              aria-busy={busy === harness.id ? "true" : undefined}
              aria-expanded={ready ? undefined : expanded}
              onClick={() => { if (ready) void use(harness); else setOpen(expanded ? "" : harness.id); }}
            >
              <span className="connect-harness-text">
                <strong>{harness.name}</strong>
                {ready
                  ? <span className="connect-ai-connected"><Check size={14} aria-hidden="true" />Ready · {harness.models[0]!.name}</span>
                  : <span>{providerStatusLabel(harness)}</span>}
              </span>
              {ready
                ? <span className="connect-harness-action">{busy === harness.id ? <Loader2 className="spin" size={16} aria-hidden="true" /> : null}Use {harness.name}</span>
                : <ChevronRight size={16} aria-hidden="true" className={expanded ? "connect-harness-chev is-open" : "connect-harness-chev"} />}
            </button>
            {expanded ? <div className="connect-harness-help">
              {harness.ready ? <p>{harness.name} is signed in but lists no model. Open it once, then choose Check Again.</p> : null}
              <HarnessHelp harness={harness} />
            </div> : null}
          </li>;
        })}
      </ul>
      <p className="sr-only" role="status">{harnesses.filter(usable).map((harness) => `${harness.name} is ready.`).join(" ")}</p>
    </> : null}
    {error || loadError ? <p className="connect-ai-error" role="alert">{error ?? loadError}</p> : null}
    <div className="connect-ai-key-actions">
      <button className="ui-control" type="button" disabled={checking || Boolean(busy)} onClick={() => { setError(null); void check(); }}>{checking ? "Checking…" : "Check Again"}</button>
    </div>
  </div>;
}
