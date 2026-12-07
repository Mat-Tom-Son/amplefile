import { useCallback, useEffect, useRef, useState } from "react";
import { readStoredJsonValue, writeStoredJsonValue } from "../../lib/storage";

export const tourDoneKey = "amplefile.file-manager.tour-done.v1";
const remainingSteps = ["model", "message", "chats", "history", "browser", "settings"] as const;
export const tourSteps = ["opening", "connectAny", "folders", ...remainingSteps] as const;
export const firstFolderSteps = ["opening", "connectAny", "makeFolder", "openFolder", "connectFolder", "storage", ...remainingSteps] as const;
export type TourStep = typeof tourSteps[number] | typeof firstFolderSteps[number];

export function firstTourStep(fixture: boolean): TourStep | null {
  const show = fixture ? new URLSearchParams(window.location.search).get("tour") === "1"
    : !readStoredJsonValue(tourDoneKey, value => value === true, false);
  return show ? "opening" : null;
}

/** Restored windows share the completion flag. Only one can present first launch. */
export function useProductTour(fixture: boolean) {
  const locks = fixture ? undefined : window.navigator.locks;
  const [step, setStep] = useState<TourStep | null>(() => locks ? null : firstTourStep(fixture));
  const release = useRef<() => void>(() => {});
  useEffect(() => {
    if (!locks || !firstTourStep(false)) return;
    const controller = new AbortController();
    const held = new Promise<void>(resolve => { release.current = resolve; });
    let requested = false;
    const claim = () => {
      if (requested || !document.hasFocus()) return;
      requested = true;
      void locks.request(tourDoneKey, { signal: controller.signal }, async () => {
        if (controller.signal.aborted || !firstTourStep(false)) return;
        if (!document.hasFocus()) { requested = false; return; }
        setStep("opening");
        await held;
      }).catch(() => {
        if (!controller.signal.aborted) setStep(firstTourStep(false));
      });
    };
    claim();
    window.addEventListener("focus", claim);
    return () => {
      controller.abort();
      release.current();
      window.removeEventListener("focus", claim);
    };
  }, [locks]);
  const finish = useCallback(() => {
    if (!fixture) writeStoredJsonValue(tourDoneKey, true);
    setStep(null);
    release.current();
  }, [fixture]);
  return { step, setStep, finish };
}
