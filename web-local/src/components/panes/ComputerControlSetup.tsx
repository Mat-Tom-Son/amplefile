import { LinuxComputerControlSetup } from "./LinuxComputerControlSetup";
import { desktopPlatform } from "../../lib/platform";
import { useEffect, useRef, useState } from "react";
import { Check, Circle } from "../chrome/icons";

import { computerControlReadiness, type ComputerControlSetupAction, type ComputerControlStatus } from "../../../../src/shared/computer-control";
import { SettingsEmpty, SettingsError, SettingsStatus } from "../../ui/SettingsControls";
import { api, errorText } from "../../lib/api";
import { Disclosure } from "../../ui/Disclosure";

/** How long Allow keeps watching System Settings for the person's answer. */
const watchMs = 5 * 60_000;
const permissions = [
  { key: "accessibility", action: "accessibility", title: "Accessibility", detail: "Click and type" },
  { key: "screenRecording", action: "screen-recording", title: "Screen Recording", detail: "See the screen" },
] as const;

/**
 * Computer Control setup: one Allow button that asks macOS, then
 * watches until both permissions are on, restarting the helper by itself when
 * Screen Recording needs it. Names the helper macOS lists, AmpleFile
 * Computer, so people know what to turn on. It is machine-wide, so first run
 * can offer it before any folder is connected.
 */
export function ComputerControlSetup() {
  return desktopPlatform() === "linux" ? <LinuxComputerControlSetup /> : <MacComputerControlSetup />;
}

function MacComputerControlSetup() {
  const [status, setStatus] = useState<ComputerControlStatus | null>();
  const [busy, setBusy] = useState<ComputerControlSetupAction | null>(null);
  const [error, setError] = useState<{ source: "read" | ComputerControlSetupAction; message: string } | null>(null);
  const [watching, setWatching] = useState(false);
  const watchUntil = useRef(0);
  const restarted = useRef(false);
  const request = useRef<AbortController | null>(null);
  const alive = useRef(true);
  const generation = useRef(0);
  const [readAttempt, retryRead] = useState(0);

  function publish(next: ComputerControlStatus | null) {
    setStatus(next);
    if (next?.state === "ready") setWatching(false);
  }

  useEffect(() => {
    alive.current = true;
    const controller = new AbortController();
    const read = () => {
      if (request.current || document.visibilityState === "hidden") return;
      const current = ++generation.current;
      void api<{ status: ComputerControlStatus | null }>("/api/computer-control", { signal: controller.signal })
        .then(({ status: next }) => {
          if (!alive.current || controller.signal.aborted || current !== generation.current) return;
          publish(next);
          setError((current) => current?.source === "read" ? null : current);
        })
        .catch((caught) => { if (alive.current && !controller.signal.aborted && current === generation.current) setError({ source: "read", message: errorText(caught) }); });
    };
    read();
    const timer = window.setInterval(read, 5_000);
    window.addEventListener("focus", read);
    return () => { alive.current = false; controller.abort(); request.current?.abort(); window.clearInterval(timer); window.removeEventListener("focus", read); };
  }, [readAttempt]);

  async function act(action: ComputerControlSetupAction, quiet = false): Promise<ComputerControlStatus | null> {
    if (request.current) return null;
    const controller = new AbortController();
    ++generation.current;
    request.current = controller;
    if (!quiet) { setBusy(action); setError(null); }
    try {
      const result = await api<{ status: ComputerControlStatus }>("/api/computer-control/setup", { method: "POST", signal: controller.signal, body: { action } });
      if (alive.current && !controller.signal.aborted) {
        publish(result.status);
        if (action === "recheck") restarted.current = true;
        setError(current => current?.source === action || result.status.state === "ready" ? null : current);
      }
      return result.status;
    } catch (caught) {
      if (alive.current && !controller.signal.aborted && (!quiet || action === "recheck")) setError({ source: action, message: errorText(caught) });
      return null;
    } finally {
      if (request.current === controller) request.current = null;
      if (alive.current && !quiet) setBusy(null);
    }
  }

  async function allow() {
    restarted.current = false;
    const next = await act("request-permissions");
    if (next && next.state !== "ready") { watchUntil.current = Date.now() + watchMs; setWatching(true); }
  }

  // While the person is in System Settings, look every two seconds. macOS
  // applies Screen Recording to a helper only after it restarts, so once it
  // is allowed but not yet capturable, restart the helper once.
  useEffect(() => {
    if (!watching) return;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout>;
    const tick = async () => {
      if (document.visibilityState !== "hidden") {
        const next = await act("check", true);
        const facts = next?.facts;
        if (!stopped && facts?.screenRecordingAllowed === true && facts.screenRecording !== true && !restarted.current) {
          await act("recheck", true);
        }
      }
      if (stopped) return;
      if (Date.now() >= watchUntil.current) setWatching(false);
      else timer = setTimeout(() => void tick(), 2_000);
    };
    timer = setTimeout(() => void tick(), 2_000);
    return () => { stopped = true; clearTimeout(timer); };
  }, [watching]);

  const ready = status?.state === "ready";
  const unavailable = status === null || status?.facts?.supportedOS === false;
  const canSetUp = Boolean(status) && !unavailable;
  const facts = status?.facts ?? {};
  const label = unavailable ? "Unavailable" : computerControlReadiness(status).label;
  return (
    <section className="computer-control-setup" aria-label="Computer Control setup" aria-busy={Boolean(busy)}>
      {status === undefined ? !error && <span role="status">Reading Permissions…</span> : <div className="computer-control-actions">
        <SettingsStatus announce>{label}</SettingsStatus>
        {canSetUp && !ready && !watching && <button className="ui-control ui-control--primary" type="button" disabled={Boolean(busy)} onClick={() => void allow()}>
          {busy === "request-permissions" ? "Asking macOS…" : "Allow Computer Control"}
        </button>}
        {canSetUp && !watching && <button className="ui-control" type="button" disabled={Boolean(busy)} onClick={() => void act("check")}>{busy === "check" ? "Checking…" : "Check"}</button>}
      </div>}
      {unavailable && <SettingsEmpty>{status?.detail || "Open AmpleFile on a supported Mac to set up Computer Control."}</SettingsEmpty>}
      {canSetUp && <>
        <p className="setup-hint">{ready ? <>macOS permissions for <strong>AmpleFile Computer</strong></> : <>In System Settings → Privacy &amp; Security, turn on <strong>AmpleFile Computer</strong>.</>}</p>
        <ul className="setup-checklist" aria-label="Permissions">
          {permissions.map(({ key, action, title, detail }) => {
            const allowed = facts[key] === true;
            return <li key={key} className={allowed ? "done" : ""}>
              {allowed ? <Check size={16} aria-hidden="true" /> : <Circle size={16} aria-hidden="true" />}
              <span><strong>{title}</strong><small>{detail}</small></span>
              {allowed ? <span className="setup-checklist-state">Allowed</span>
                : (facts[key] === false || watching) && <button className="ui-control" type="button" aria-label={`Open ${title} Settings`} disabled={Boolean(busy)} onClick={() => void act(action)}>Open Settings</button>}
            </li>;
          })}
        </ul>
        {watching && <p role="status">Waiting for macOS permissions…</p>}
      </>}
      {error && <SettingsError onRetry={error.source === "read" ? () => retryRead(n => n + 1) : undefined}>
        {error.message} {error.source === "recheck" && <button className="ui-control" type="button" disabled={Boolean(busy)} onClick={() => void act("recheck")}>Retry Restart</button>}
      </SettingsError>}
      {canSetUp ? (
        <Disclosure className="computer-control-optional" label="Technical Details">
          {facts.helper || facts.path ? (
            <dl className="computer-control-facts">
              {facts.helper ? <div><dt>Helper</dt><dd>{String(facts.helper)}</dd></div> : null}
              {facts.path ? <div><dt>Location</dt><dd>{String(facts.path)}</dd></div> : null}
            </dl>
          ) : <p>The helper starts when your Worker first uses Computer Control.</p>}
          <div className="computer-control-actions"><button className="ui-control" type="button" disabled={Boolean(busy)} onClick={() => void act("recheck")}>{busy === "recheck" ? "Restarting…" : "Restart Helper"}</button></div>
        </Disclosure>
      ) : null}
    </section>
  );
}
