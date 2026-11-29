import { useEffect, useState } from "react";
import { api } from "../lib/api";
import { subscribeControlEvents } from "../lib/control-events";

const path = "/api/settings/search";
let fixtureEnabled = true;

export function useIndexSetting(fixture: boolean) {
  const [enabled, setEnabled] = useState<boolean | undefined>(fixture ? fixtureEnabled : undefined);
  useEffect(() => {
    if (fixture) {
      const read = () => setEnabled(fixtureEnabled);
      read();
      window.addEventListener("fixture-index-setting", read);
      return () => window.removeEventListener("fixture-index-setting", read);
    }
    let request: AbortController;
    const read = () => {
      request?.abort();
      const controller = request = new AbortController();
      void api<{ enabled: boolean }>(path, { signal: controller.signal }).then((value) => {
        if (!controller.signal.aborted) setEnabled(value.enabled);
      }).catch(() => undefined);
    };
    read();
    const unsubscribe = subscribeControlEvents((hint) => { if (hint === "index-setting" || hint === "reset") read(); });
    return () => { request.abort(); unsubscribe(); };
  }, [fixture]);
  return enabled;
}

export async function saveIndexSetting(enabled: boolean, fixture: boolean) {
  if (fixture) {
    fixtureEnabled = enabled;
    window.dispatchEvent(new window.Event("fixture-index-setting"));
  } else {
    await api(path, { method: "PUT", body: { enabled } });
  }
}
