import { useEffect, useRef, useState } from "react";
import { computerControlReadiness, type ComputerControlStatus } from "../../../../src/shared/computer-control";
import { api, errorText } from "../../lib/api";

type SetupAction = "share-screen" | "stop-sharing" | "check";

export function LinuxComputerControlSetup() {
  const [status, setStatus] = useState<ComputerControlStatus>();
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState<SetupAction>();
  const activeRequest = useRef<AbortController | null>(null);
  const generation = useRef(0);
  useEffect(() => {
    let closed = false;
    const signal = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    const refresh = async () => {
      const revision = generation.current;
      try {
        const result = await api<{ status: ComputerControlStatus | null }>("/api/computer-control", { signal: signal.signal });
        const computer = result.status;
        if (!closed && revision === generation.current && computer) setStatus(computer);
      } catch (error) { if (!closed) setError(errorText(error)); }
      finally { if (!closed) timer = setTimeout(() => void refresh(), 2_000); }
    };
    void refresh();
    return () => { closed = true; signal.abort(); clearTimeout(timer); activeRequest.current?.abort(); };
  }, []);

  async function act(action: SetupAction) {
    if (action !== "stop-sharing" && activeRequest.current) return;
    // Stop remains reachable while the compositor's chooser is open.
    activeRequest.current?.abort();
    const controller = new AbortController(); activeRequest.current = controller;
    ++generation.current; setBusy(action); setError(undefined);
    try {
      const result = await api<{ status: ComputerControlStatus }>("/api/computer-control/setup", {
        method: "POST", signal: controller.signal,
        body: { action },
      });
      if (!controller.signal.aborted) setStatus(result.status);
    } catch (error) { if (!controller.signal.aborted) setError(errorText(error)); }
    finally { if (activeRequest.current === controller) { activeRequest.current = null; if (!controller.signal.aborted) setBusy(undefined); } }
  }
  const niri = window.ampleFileDesktop?.app.desktopEnvironment?.split(":").some(name => name.toLowerCase() === "niri");
  const sharing = status?.computerSession;
  const current = sharing?.owner;
  const live = sharing && ["requesting", "active", "stopping"].includes(sharing.state);
  const failure = error || (sharing?.state === "error" ? sharing.detail : undefined);
  const active = sharing?.state === "active";
  return <section className="computer-control-setup" aria-label="Computer Control setup">
    <div className="computer-control-actions">
      <strong role="status">{computerControlReadiness(status).label}</strong>
      <button className="ui-control" type="button" disabled={Boolean(busy)} onClick={() => void act("check")}>Check Accessibility</button>
    </div>
    {status?.detail && <p>{status.detail}</p>}
    {sharing && <div aria-label="Wayland screen sharing">
      <p>{active ? "Shared with all Chats and the AmpleFile Agent." : "Share your screen with a Chat."}</p>
      {!live ? niri ? <p>Sharing lets AmpleFile see the selected display and control its mouse and keyboard. Locking the screen or Stop Sharing ends access.</p> : <p>Choose <strong>Allow interaction</strong> to enable clicks and typing.</p> : null}
      {active && (!sharing.pointer || !sharing.keyboard) ? <p>Full control is off. Share again with <strong>Allow interaction</strong>.</p> : null}
      {current ? <p role="status">{current.scope === "management" ? "AmpleFile Agent" : "Worker"} is using your screen.</p> : null}
      {sharing?.state === "requesting" ? <p role="status">Choose a screen in the Linux dialog.</p> : sharing?.state === "stopping" ? <p role="status">Stopping sharing…</p> : null}
      <div className="computer-control-actions">
        {!live ? <button className="ui-control ui-control--primary" type="button" disabled={Boolean(busy)} onClick={() => void act("share-screen")}>{niri ? "Share and Allow Control" : "Share desktop"}</button> : null}
        {live || busy === "share-screen" ? <button className="ui-control" type="button" disabled={sharing?.state === "stopping"} onClick={() => void act("stop-sharing")}>Stop sharing</button> : null}
      </div>
    </div>}
    {failure ? <p className="settings-error" role="alert">{failure}</p> : null}
  </section>;
}
