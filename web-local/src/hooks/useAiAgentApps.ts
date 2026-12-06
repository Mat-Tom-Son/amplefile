import { useCallback, useEffect, useRef, useState } from "react";
import { providerStatusLabel } from "../../../src/shared/model-defaults";
import { isManagedApp, type SetupRequest } from "../../../src/shared/harness-setup";
import { changeFixtureSetup, fixtureHarnesses } from "../fixtures/settings-fixture";
import { api, errorText } from "../lib/api";
import { subscribeControlEvents } from "../lib/control-events";
import type { AgentHarness } from "../types";

export interface SetupRow extends AgentHarness {
  fixture: boolean;
  hasReadyApp: boolean;
  act: (request: SetupRequest) => Promise<void>;
}

export function useAiAgentApps(fixtureMode: boolean) {
  const [harnesses, setHarnesses] = useState<AgentHarness[] | null>(() => fixtureMode ? fixtureHarnesses() : null);
  const [checking, setChecking] = useState(!fixtureMode);
  const [error, setError] = useState<string | null>(null);
  const pending = useRef<AbortController | null>(null);

  const check = useCallback(async (refresh = true, options: { replace?: boolean; background?: boolean } = {}) => {
    if (fixtureMode) { setHarnesses(fixtureHarnesses()); return; }
    if (pending.current && !options.replace) return;
    pending.current?.abort();
    const controller = new AbortController();
    pending.current = controller;
    if (!options.background) setChecking(true);
    try {
      const result = await api<{ harnesses: AgentHarness[] }>(`/api/agent/apps${refresh ? "?check=1" : ""}`, { signal: controller.signal });
      if (!controller.signal.aborted) { setHarnesses(result.harnesses); setError(null); }
    } catch (caught) {
      if (!controller.signal.aborted) setError(errorText(caught));
    } finally {
      if (pending.current === controller) {
        pending.current = null;
        if (!controller.signal.aborted) setChecking(false);
      }
    }
  }, [fixtureMode]);

  const working = Boolean(harnesses?.some(app => app.setup && app.setup.phase !== "failed"));
  useEffect(() => {
    const read = () => { void check(false, { background: true }); };
    const refresh = () => { void check(true, { background: true }); };
    const changed = () => { void check(false, { background: true, replace: true }); };
    read();
    window.addEventListener("focus", refresh);
    window.addEventListener("amplefile-app-setup", changed);
    const timer = window.setInterval(working ? read : refresh, working ? 2000 : 5000);
    const unsubscribe = fixtureMode ? undefined : subscribeControlEvents(hint => {
      if (hint === "models" || hint === "reset") read();
    });
    return () => {
      pending.current?.abort(); pending.current = null;
      unsubscribe?.();
      window.removeEventListener("focus", refresh);
      window.removeEventListener("amplefile-app-setup", changed);
      window.clearInterval(timer);
    };
  }, [check, fixtureMode, working]);

  const hasReadyApp = harnesses?.some(row => providerStatusLabel(row) === "Ready") ?? false;
  const rows: SetupRow[] | null = harnesses?.map(app => ({
    ...app, fixture: fixtureMode, hasReadyApp,
    async act(request) {
      if (!isManagedApp(app.id)) return;
      if (fixtureMode) changeFixtureSetup(app.id, request);
      else await api("/api/agent/apps/setup", { method: "POST", body: { ...request, app: app.id } });
      window.dispatchEvent(new Event("amplefile-app-setup"));
    },
  })) ?? null;
  return { harnesses: rows, checking, error, check };
}
