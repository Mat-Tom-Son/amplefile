import { useEffect, useRef, useState } from "react";
import { Check, Circle, Loader2 } from "../chrome/icons";

import { computerControlReadiness, type ComputerControlSetupAction, type ComputerControlStatus } from "../../../../src/shared/computer-control";
import { api, errorText } from "../../lib/api";

/** How long Allow keeps watching System Settings for the person's answer. */
const watchMs = 5 * 60_000;

/**
 * Computer Control setup: one Allow button that asks macOS, then
 * watches until both permissions are on, restarting the helper by itself when
 * Screen Recording needs it. Names the helper macOS lists, AmpleFile
 * Computer, so people know what to turn on. It is machine-wide, so first run
 * can offer it before any folder is connected.
 */
export function ComputerControlSetup() {
  const [status, setStatus] = useState<ComputerControlStatus | null>();
  const [busy, setBusy] = useState<ComputerControlSetupAction | null>(null);
  const [error, setError] = useState<{ source: "read" | ComputerControlSetupAction; message: string } | null>(null);
  const [watching, setWatching] = useState(false);
  const watchUntil = useRef(0);
  const restarted = useRef(false);
  const request = useRef<AbortController | null>(null);
  const alive = useRef(true);

  function publish(next: ComputerControlStatus | null) {
    setStatus(next);
    if (next?.state === "ready") setWatching(false);
  }

  useEffect(() => {
    alive.current = true;
    const controller = new AbortController();
    const read = () => {
      if (request.current || document.visibilityState === "hidden") return;
      void api<{ status: ComputerControlStatus | null }>("/api/computer-control", { signal: controller.signal })
        .then(({ status: next }) => {
          if (!alive.current || request.current) return;
          publish(next);
          setError((current) => current?.source === "read" ? null : current);
        })
        .catch((caught) => { if (alive.current && !controller.signal.aborted) setError({ source: "read", message: errorText(caught) }); });
    };
    read();
    const timer = window.setInterval(read, 5_000);
    window.addEventListener("focus", read);
    return () => { alive.current = false; controller.abort(); request.current?.abort(); window.clearInterval(timer); window.removeEventListener("focus", read); };
  }, []);

  async function act(action: ComputerControlSetupAction, quiet = false): Promise<ComputerControlStatus | null> {
    if (request.current) return null;
    const controller = new AbortController();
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
  const label = busy === "request-permissions" ? "Asking macOS…" : watching ? "Waiting for Your OK" : unavailable ? "Unavailable" : computerControlReadiness(status).label;
  const permissions: Array<{ key: "accessibility" | "screenRecording"; action: ComputerControlSetupAction; title: string; detail: string }> = [
    { key: "accessibility", action: "accessibility", title: "Accessibility", detail: "lets it click and type" },
    { key: "screenRecording", action: "screen-recording", title: "Screen Recording", detail: "lets it see the screen" },
  ];
  const known = "accessibility" in facts || watching;

  return (
    <section className="computer-control-setup" aria-label="Computer Control setup" aria-busy={Boolean(busy)}>
      <div className="computer-control-status"><strong role="status">{label}</strong></div>
      {!ready && canSetUp ? <p>Computer Control lets your Worker see your screen and use the mouse and keyboard when you ask it to. macOS needs your OK first.</p> : null}
      {unavailable ? <p>{status?.detail ?? "Computer Control is unavailable in this app."}</p> : null}
      {ready ? <p>Your Worker can see the screen and use apps when you ask it to.</p> : null}
      {!ready && canSetUp ? (
        <>
          {known ? (
            <ul className="setup-checklist" aria-label="Permissions">
              {permissions.map((item) => {
                const allowed = facts[item.key] === true;
                return (
                  <li key={item.key} className={allowed ? "done" : ""}>
                    {allowed ? <Check size={16} aria-hidden="true" /> : <Circle size={16} aria-hidden="true" />}
                    <span><strong>{item.title}</strong> {item.detail}</span>
                    {allowed ? <span className="setup-checklist-state">Allowed</span> : <button className="ui-control" type="button" disabled={Boolean(busy)} onClick={() => void act(item.action)}>Open Settings</button>}
                  </li>
                );
              })}
            </ul>
          ) : null}
          <p className="setup-hint">In System Settings → Privacy &amp; Security, turn on <strong>AmpleFile Computer</strong>. That is the small helper, part of AmpleFile, that does the clicking and typing.</p>
          {watching ? <p className="setup-waiting" role="status"><Loader2 className="spin" size={14} aria-hidden="true" />Watching for your OK. This updates by itself.</p>
            : <button className="ui-control ui-control--primary" type="button" disabled={Boolean(busy)} onClick={() => void allow()}>{busy === "request-permissions" ? "Asking macOS…" : "Allow Computer Control"}</button>}
        </>
      ) : null}
      {ready ? <div className="computer-control-actions"><button className="ui-control" type="button" disabled={Boolean(busy)} onClick={() => void act("check")}>{busy === "check" ? "Checking…" : "Check Again"}</button></div> : null}
      {error ? <p className="computer-control-error" role="alert">{error.message} {error.source === "recheck" && <button className="ui-control" type="button" disabled={Boolean(busy)} onClick={() => void act("recheck")}>Retry Restart</button>}</p> : null}
      {canSetUp ? (
        <details className="computer-control-optional">
          <summary>Technical Details</summary>
          {facts.helper || facts.path ? (
            <dl className="computer-control-facts">
              {facts.helper ? <div><dt>Helper</dt><dd>{String(facts.helper)}</dd></div> : null}
              {facts.path ? <div><dt>Location</dt><dd>{String(facts.path)}</dd></div> : null}
            </dl>
          ) : <p>The helper starts when your Worker first uses Computer Control.</p>}
          <div className="computer-control-actions"><button className="ui-control" type="button" disabled={Boolean(busy)} onClick={() => void act("recheck")}>{busy === "recheck" ? "Restarting…" : "Restart Helper"}</button></div>
        </details>
      ) : null}
    </section>
  );
}
