import { useEffect, useState } from "react";

import type { ComputerControlStatus } from "../../../../src/shared/computer-control";
import { api } from "../../lib/api";

/**
 * Whether first run offers Computer Control: on a Mac that supports it, while
 * it is not ready yet. Never where the host has no helper, as in the browser preview.
 */
export function useComputerControlOffer(fixtureMode: boolean): boolean {
  const [offered, setOffered] = useState(false);
  useEffect(() => {
    if (fixtureMode) return;
    const controller = new AbortController();
    api<{ available: boolean; status: ComputerControlStatus | null }>("/api/computer-control", { signal: controller.signal })
      .then(({ available, status }) => {
        if (!controller.signal.aborted) setOffered(available && status?.state !== "ready" && status?.facts?.supportedOS !== false);
      })
      .catch(() => undefined);
    return () => controller.abort();
  }, [fixtureMode]);
  return offered;
}
