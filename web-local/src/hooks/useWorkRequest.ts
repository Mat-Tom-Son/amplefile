import { useCallback, useEffect, useRef, useState } from "react";
import type { WorkRequestView } from "../../../src/shared/request-presentation";
import { api, errorText } from "../lib/api";
import { subscribeControlEvents } from "../lib/control-events";

/** How often a shown Chat re-reads work that can change at any moment. */
const workRequestActivePollMs = 2_000;
/** The safety re-read otherwise; control hints, focus, and visibility cover the rest. */
const workRequestQuietPollMs = 45_000;
const changingStates = new Set<WorkRequestView["state"]>(["working", "waiting", "handed_off"]);

/**
 * One visible surface re-reads durable work; hints are never work triggers.
 *
 * Work that is running, waiting on an answer, or handed off is re-read every
 * two seconds while its Chat is `shown`. Otherwise control hints, focus,
 * visibility, and a slow safety poll keep it current, so a Chat in a tab
 * behind costs next to nothing. Reading less never touches the turn itself:
 * a reply in a tab behind keeps running.
 */
export function useWorkRequest(path: string | null, options: { shown?: boolean } = {}) {
  const shown = options.shown ?? true;
  const [work, setWork] = useState<WorkRequestView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // The path whose first read has answered (or failed), so callers can tell
  // "no work" from "not read yet".
  const [readPath, setReadPath] = useState<string | null>(null);
  const generation = useRef(0);
  const scope = useRef(0);
  const reading = useRef<number | null>(null);
  const pending = useRef(false);
  const delivery = useRef<string | null>(null);
  const refresh = useCallback(async () => {
    if (!path || document.visibilityState === "hidden") return;
    const owner = scope.current;
    if (reading.current === owner) return;
    reading.current = owner;
    const current = ++generation.current;
    try {
      const result = await api<{ work: WorkRequestView | null }>(path);
      if (current === generation.current) {
        setWork((previous) => JSON.stringify(previous) === JSON.stringify(result.work) ? previous : result.work);
        setError(null);
        setReadPath(path);
      }
    } catch (caught) { if (current === generation.current) { setError(errorText(caught)); setReadPath(path); } }
    finally { if (reading.current === owner) reading.current = null; }
  }, [path]);
  useEffect(() => {
    scope.current++; generation.current++; reading.current = null; pending.current = false; delivery.current = null;
    setReadPath(null); setWork(null); setError(null); setActionError(null); setBusy(false);
    if (!path) return;
    void refresh();
    const unsubscribe = subscribeControlEvents(() => void refresh());
    const returned = () => void refresh();
    window.addEventListener("focus", returned);
    document.addEventListener("visibilitychange", returned);
    return () => { scope.current++; generation.current++; unsubscribe(); window.removeEventListener("focus", returned); document.removeEventListener("visibilitychange", returned); };
  }, [path, refresh]);
  const changing = shown && Boolean(work && changingStates.has(work.state));
  useEffect(() => {
    if (!path) return;
    const timer = window.setInterval(() => void refresh(), changing ? workRequestActivePollMs : workRequestQuietPollMs);
    return () => window.clearInterval(timer);
  }, [path, refresh, changing]);
  // A Chat brought to the front reads its work at once rather than at the next poll.
  const wasShown = useRef(shown);
  useEffect(() => {
    if (shown && !wasShown.current) void refresh();
    wasShown.current = shown;
  }, [shown, refresh]);
  const act = async (action: "answer" | "stop" | "continue", body: Record<string, unknown> = {}) => {
    if (!work || readPath !== path || pending.current) return false;
    pending.current = true; setBusy(true); setActionError(null);
    const owner = scope.current;
    if (action === "continue") delivery.current ??= `resume-${crypto.randomUUID()}`;
    ++generation.current;
    try {
      const result = await api<{ work: WorkRequestView }>(`/api/requests/${encodeURIComponent(work.requestId)}/${action}`, {
        method: "POST", body: { ...body, surface: window.ampleFileDesktop?.ampleFileAgent ? "popover" : "main-window", ...(action === "continue" ? { deliveryId: delivery.current } : {}) },
      });
      if (owner !== scope.current) return true;
      // The action response already contains the accepted request state.
      // Do not discard it because a poll started, or keep "Sending…" tied to
      // a second GET: reads may be delayed while the continuation is running.
      generation.current++;
      setWork(result.work);
      setError(null);
      delivery.current = null;
      return true;
    } catch (caught) {
      // Retain both the answer draft and continuation identity after a lost
      // response. Requery without hiding the failure message.
      if (owner !== scope.current) return false;
      setActionError(errorText(caught));
      void refresh();
      return false;
    } finally { if (owner === scope.current) { pending.current = false; setBusy(false); } }
  };
  const current = path !== null && readPath === path;
  return { work: current ? work : null, error: current ? actionError ?? error : null, busy: current && busy,
    refresh, act, loaded: path === null || current };
}
