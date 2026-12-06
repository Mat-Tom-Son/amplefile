import { useCallback, useEffect, useRef, useState } from "react";

import { fixtureHarnesses } from "../fixtures/settings-fixture";
import { api, errorText } from "../lib/api";
import { subscribeControlEvents } from "../lib/control-events";
import type { AgentHarness } from "../types";

/** The AI agent apps shown in Settings and Connect Your AI. */
export function useAiAgentApps(fixtureMode: boolean) {
  const [harnesses, setHarnesses] = useState<AgentHarness[] | null>(() => fixtureMode ? fixtureHarnesses() : null);
  const [checking, setChecking] = useState(!fixtureMode);
  const [error, setError] = useState<string | null>(null);
  const pending = useRef<AbortController | null>(null);

  const check = useCallback(async (refresh = true) => {
    if (fixtureMode) { setHarnesses(fixtureHarnesses()); return; }
    pending.current?.abort();
    const controller = new AbortController();
    pending.current = controller;
    setChecking(true);
    setError(null);
    try {
      const result = await api<{ harnesses: AgentHarness[] }>(`/api/agent/models?scope=agent${refresh ? "&check=1" : ""}`, { signal: controller.signal });
      if (!controller.signal.aborted) setHarnesses(result.harnesses);
    } catch (caught) {
      if (!controller.signal.aborted) setError(errorText(caught));
    } finally {
      if (!controller.signal.aborted) {
        pending.current = null;
        setChecking(false);
      }
    }
  }, [fixtureMode]);

  useEffect(() => {
    if (fixtureMode) return;
    void check(false);
    const unsubscribe = subscribeControlEvents((hint) => {
      if (hint === "models" || hint === "reset") void check(false);
    });
    return () => { pending.current?.abort(); unsubscribe(); };
  }, [check, fixtureMode]);

  return { harnesses, checking, error, check };
}
