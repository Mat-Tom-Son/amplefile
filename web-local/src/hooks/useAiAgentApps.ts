import { useCallback, useEffect, useRef, useState } from "react";
import { isHarnessApp, isManagedApp, type SetupRequest } from "../../../src/shared/harness-setup";
import { changeFixtureSetup, changeFixtureUpdate, fixtureHarnesses } from "../fixtures/settings-fixture";
import { api, errorText } from "../lib/api";
import { subscribeControlEvents } from "../lib/control-events";
import type { AgentHarness } from "../types";

export interface SetupRow extends AgentHarness {
  fixture: boolean;
  act: (request: SetupRequest) => Promise<void>;
  updateApp: (cancelId?: string) => Promise<void>;
}

export function useAiAgentApps(fixtureMode: boolean, sidebar = false) {
  const [harnesses, setHarnesses] = useState<AgentHarness[] | null>(() => fixtureMode ? fixtureHarnesses() : null);
  const [checking, setChecking] = useState(!fixtureMode);
  const [error, setError] = useState<string | null>(null);
  const pending = useRef<{ controller: AbortController; refresh: boolean } | null>(null);

  const check = useCallback(async (refresh = true, options: { replace?: boolean; background?: boolean } = {}) => {
    if (fixtureMode) { setHarnesses(fixtureHarnesses()); return; }
    if (pending.current && !options.replace && (!refresh || pending.current.refresh)) return;
    pending.current?.controller.abort();
    const controller = new AbortController();
    pending.current = { controller, refresh };
    if (!options.background) setChecking(true);
    try {
      const result = await api<{ harnesses: AgentHarness[] }>(`/api/agent/apps${refresh ? "?check=1" : ""}`, { signal: controller.signal });
      if (!controller.signal.aborted) { setHarnesses(result.harnesses); setError(null); }
    } catch (caught) {
      if (!controller.signal.aborted) setError(errorText(caught));
    } finally {
      if (pending.current?.controller === controller) {
        pending.current = null;
        if (!controller.signal.aborted) setChecking(false);
      }
    }
  }, [fixtureMode]);

  const working = Boolean(harnesses?.some(app => (app.setup && app.setup.phase !== "failed") || app.update?.phase === "working" || app.update?.phase === "waiting"));
  useEffect(() => {
    const read = () => { void check(false, { background: true }); };
    const refresh = () => { void check(true, { background: true }); };
    const changed = () => { void check(false, { background: true, replace: true }); };
    let mounted = true;
    // Show the snapshot immediately, then pick up sign-in completed while setup was closed.
    void check(false, { background: true }).then(() => { if (mounted && !sidebar && !fixtureMode) refresh(); });
    const onFocus = sidebar ? read : refresh;
    const onVisible = () => { if (document.visibilityState === "visible") onFocus(); };
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onVisible);
    window.addEventListener("amplefile-app-setup", changed);
    // The Engine looks up a harness's newest version only on a full check, so the sidebar
    // asks for one soon after launch and then rarely; its other polls only read.
    const firstCheck = sidebar && !fixtureMode ? window.setTimeout(refresh, 15_000) : undefined;
    const checks = sidebar && !fixtureMode ? window.setInterval(refresh, 30 * 60_000) : undefined;
    const unsubscribe = fixtureMode ? undefined : subscribeControlEvents(hint => {
      if (hint === "models" || hint === "reset") read();
    });
    return () => {
      mounted = false;
      pending.current?.controller.abort(); pending.current = null;
      unsubscribe?.();
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", onVisible);
      window.removeEventListener("amplefile-app-setup", changed);
      window.clearTimeout(firstCheck);
      window.clearInterval(checks);
    };
  }, [check, fixtureMode, sidebar]);

  useEffect(() => {
    const poll = () => { void check(!working && !sidebar, { background: true }); };
    const timer = window.setInterval(poll, working ? 2000 : sidebar ? 30_000 : 5000);
    return () => window.clearInterval(timer);
  }, [check, sidebar, working]);

  const rows: SetupRow[] | null = harnesses?.map(app => ({
    ...app, fixture: fixtureMode,
    async updateApp(cancelId) {
      if (!isHarnessApp(app.id)) return;
      if (fixtureMode) changeFixtureUpdate(app.id, cancelId);
      else await api("/api/agent/apps/update", { method: "POST", body: { app: app.id, ...(cancelId && { cancelId }) } });
      window.dispatchEvent(new Event("amplefile-app-setup"));
    },
    async act(request) {
      if (!isManagedApp(app.id)) return;
      if (fixtureMode) changeFixtureSetup(app.id, request);
      else await api("/api/agent/apps/setup", { method: "POST", body: { ...request, app: app.id } });
      window.dispatchEvent(new Event("amplefile-app-setup"));
    },
  })) ?? null;
  return { harnesses: rows, checking, error, check };
}
