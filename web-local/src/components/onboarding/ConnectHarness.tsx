import { useEffect, useRef, useState } from "react";
import { Check, ChevronRight, Loader2 } from "../chrome/icons";

import { api, errorText } from "../../lib/api";
import type { AgentHarness, AgentModel, AgentStatus } from "../../types";
import { HarnessHelp, harnessStatusLabel } from "../panes/HarnessSection";
import type { ConnectedAi } from "./ConnectAi";

type HarnessSettings = { harnesses: AgentHarness[]; models: AgentModel[]; status: AgentStatus };

/**
 * Connect your AI, when Workers run on a harness: Claude Code, Codex,
 * Antigravity or Pi, already on this Mac with its own sign-in. AmpleFile
 * bundles none and asks for no key. A harness that is ready is one click; one
 * that is not shows the single next step, and the list looks again by itself
 * when the person comes back to the window from installing or signing in.
 */
export function ConnectHarness({ harnesses: initial, onConnected }: {
  harnesses: AgentHarness[];
  onConnected: (connected: ConnectedAi) => void;
}) {
  const [harnesses, setHarnesses] = useState(initial);
  const [open, setOpen] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const live = useRef(true);
  const looking = useRef(false);
  // Set on every mount: development mounts a component twice.
  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);

  async function check() {
    if (looking.current) return;
    looking.current = true;
    setChecking(true);
    try {
      const result = await api<HarnessSettings>("/api/agent/models?scope=agent&check=1");
      if (live.current) { setHarnesses(result.harnesses); setError(null); }
    } catch (caught) {
      if (live.current) setError(errorText(caught));
    } finally {
      looking.current = false;
      if (live.current) setChecking(false);
    }
  }

  // Installing and signing in happen in Terminal; coming back to the window is the moment to look again.
  useEffect(() => {
    const onFocus = () => { void check(); };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, []);

  async function use(harness: AgentHarness) {
    const model = harness.models[0];
    if (busy || !model) return;
    setBusy(harness.id);
    setError(null);
    try {
      // The choice made here is the one every Worker starts on: saved, then made the default.
      await api("/api/agent/configure", { method: "POST", body: { scope: "agent", provider: harness.id, model: model.id } });
      const result = await api<HarnessSettings>("/api/agent/harness-default", { method: "POST", body: { scope: "agent", action: "make-default" } });
      if (live.current) onConnected({ status: result.status, providerName: harness.name, modelName: model.name });
    } catch (caught) {
      if (live.current) setError(errorText(caught));
    } finally {
      if (live.current) setBusy(null);
    }
  }

  // A harness is usable when it is ready and has a model to start on.
  const usable = (harness: AgentHarness) => harness.ready && harness.models.length > 0;
  const anyReady = harnesses.some(usable);
  // With nothing ready, the first harness's next step is already open: there is one thing to do.
  const shown = open ?? (anyReady ? null : harnesses[0]?.id ?? null);
  return <div className="connect-ai connect-harness">
    <p className="connect-ai-hint">{anyReady
      ? "Your Workers run on an AI agent app already on this Mac, with the account you use there. Choose one to start; you can change it and its model anytime in Settings → AI Models."
      : "Your Workers run on an AI agent app on this Mac, with the account you use there. Install one and sign in; AmpleFile finds it when you come back."}</p>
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
                : <span>{harness.ready ? "No Models Found" : harnessStatusLabel(harness)}</span>}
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
    {error ? <p className="connect-ai-error" role="alert">{error}</p> : null}
    <div className="connect-ai-key-actions">
      <button className="ui-control" type="button" disabled={checking || Boolean(busy)} onClick={() => void check()}>{checking ? "Checking…" : "Check Again"}</button>
    </div>
  </div>;
}
