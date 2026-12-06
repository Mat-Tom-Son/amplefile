import { useEffect, useRef, useState } from "react";
import { useBrowserPages, type BrowserBridge } from "../../hooks/useBrowserPages";
import { browserHost, clampBrowserFraction, effectiveBrowserLayout, type BrowserPaneLayout } from "../../lib/browser-pages";
import { readStoredJsonValue, writeStoredJsonValue } from "../../lib/storage";
import { windowStorageKey } from "../../lib/window-storage";
import { errorText } from "../../lib/api";
import { requestConfirm, showToast } from "../../ui/feedback";

/** The Browser pane's share of the main area when the folder and the browser are both shown. */
const browserSplitStorageKey = "amplefile.file-manager.browser-split.v1";
/** How the Browser pane was left, so a window closed and reopened, or reloaded, shows the same tab the same way. Pages do not outlive a quit, so neither does this. Each window keeps its own. */
const browserPaneStorageKey = windowStorageKey("amplefile.file-manager.browser-pane.v1");
function readStoredBrowserPane(parsed: unknown): { layout: BrowserPaneLayout; activePageId: string | null } | null {
  if (!parsed || typeof parsed !== "object") return null;
  const { layout, activePageId } = parsed as { layout?: unknown; activePageId?: unknown };
  if (layout !== "hidden" && layout !== "collapsed" && layout !== "split" && layout !== "full") return null;
  return { layout, activePageId: typeof activePageId === "string" ? activePageId : null };
}

/** Window-owned browser layout, desktop page events, and notices that outlive a folder tab. */
export function useWindowBrowser(bridge: BrowserBridge | null, onError: (message: string) => void) {
  const [browserLayoutChoice, setBrowserLayout] = useState<BrowserPaneLayout>("collapsed");
  const [browserFraction, setBrowserFractionState] = useState(() => readStoredJsonValue(browserSplitStorageKey, clampBrowserFraction, clampBrowserFraction(null)));
  const setBrowserFraction = (next: number) => { setBrowserFractionState(next); writeStoredJsonValue(browserSplitStorageKey, next); };
  // The page the person can see right now, as the pane reports it: Workers are told only that.
  const [browserViewingPageId, setBrowserViewingPageId] = useState<string | null>(null);
  const browser = useBrowserPages({
    bridge,
    viewingPageId: browserViewingPageId,
    // A link the person followed, or a page a Worker was asked to show, opens the pane if it is folded away.
    onShow: () => setBrowserLayout((current) => current === "collapsed" || current === "hidden" ? "split" : current),
  });
  const browserLayout = effectiveBrowserLayout(browserLayoutChoice, browser.tabs.length);
  const browserShown = browserLayout === "split" || browserLayout === "full";
  // The toolbar's Browser button: on while the pane is drawn in any layout, off while it is put away.
  const browserOn = browserLayout !== "hidden";
  // Turned back on, the pane comes back as it was left: split, folded to its strip, or full.
  const lastShownRef = useRef<BrowserPaneLayout>("split");
  useEffect(() => { if (browserLayout !== "hidden") lastShownRef.current = browserLayout; }, [browserLayout]);
  // With its last tab closed the pane goes away, and the next tab a Worker opens arrives as the strip alone.
  useEffect(() => { if (browser.ready && !browser.tabs.length) setBrowserLayout("collapsed"); }, [browser.ready, browser.tabs.length]);
  // The window was closed and reopened, or reloaded, with pages still running: the pane comes back as it was left,
  // with the same tab in front. Read once, when the desktop's pages are known.
  const browserRestoredRef = useRef(false);
  useEffect(() => {
    if (!browser.ready || browserRestoredRef.current) return;
    browserRestoredRef.current = true;
    const stored = readStoredJsonValue(browserPaneStorageKey, readStoredBrowserPane, null);
    // Pages do not outlive a quit, so the tab that was in front still being here is what says this is the same
    // launch. A size saved in an earlier launch is not applied: a page the person never opened arrives as the strip.
    if (!stored?.activePageId || !browser.tabs.some((tab) => tab.pageId === stored.activePageId)) return;
    browser.select(stored.activePageId);
    setBrowserLayout(stored.layout);
  }, [browser.ready]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!browserRestoredRef.current) return;
    writeStoredJsonValue(browserPaneStorageKey, browser.tabs.length ? { layout: browserLayout, activePageId: browser.activeId } : null);
  }, [browserLayout, browser.activeId, browser.tabs.length]);
  // A page asked to be confirmed before it is left (a form half filled in), and the person started the leaving:
  // the window asks, and tells the desktop the answer. Nothing leaves until they say.
  const browserLeaveAskedRef = useRef(new Map<string, AbortController | null>());
  useEffect(() => {
    const asked = browserLeaveAskedRef.current;
    const standing = new Set<string>();
    for (const page of Object.values(browser.pages)) {
      const question = page.leaveQuestion;
      if (!question) continue;
      standing.add(question.requestId);
      if (asked.has(question.requestId)) continue;
      const withdraw = new AbortController();
      asked.set(question.requestId, withdraw);
      const site = browserHost(page.url);
      // The keyboard starts on Cancel: the Return that asked for the address must not also answer Leave.
      void requestConfirm({ title: "Leave This Page?", body: `Changes you made${site ? ` on ${site}` : ""} may not be saved.`, confirmLabel: "Leave", tone: "danger", signal: withdraw.signal })
        .then((leave) => {
          // Withdrawn: the page has already gone, or stayed, without the person. There is nothing left to answer.
          if (withdraw.signal.aborted) return;
          asked.set(question.requestId, null);
          return browser.bridge?.command(page.pageId, { type: leave ? "leave-page" : "stay-on-page" });
        })
        .catch((caught) => onError(errorText(caught)));
    }
    // The question went away on the desktop (a Worker moved the page on, it redirected itself, its tab closed):
    // the dialog goes with it.
    for (const [requestId, withdraw] of asked) {
      if (standing.has(requestId)) continue;
      withdraw?.abort();
      asked.delete(requestId);
    }
  }, [browser.pages]); // eslint-disable-line react-hooks/exhaustive-deps
  function toggleBrowser() {
    if (!browser.tabs.length) { browser.newTab(); setBrowserLayout("split"); }
    else setBrowserLayout(browserOn ? "hidden" : lastShownRef.current);
  }
  /** Brings one browser tab into view, from a notice; a tab closed since has nothing to show. */
  function showBrowserTab(pageId: string) {
    if (!browserTabsRef.current.some((tab) => tab.pageId === pageId)) return;
    browser.select(pageId);
    setBrowserLayout((current) => current === "full" ? current : "split");
  }
  const browserTabsRef = useRef(browser.tabs);
  browserTabsRef.current = browser.tabs;
  // A site is waiting on the person and its page is not in view: the window says so once for each question, and
  // takes the notice down when the question is answered, dropped by the page, or brought into view.
  const browserAskedRef = useRef(new Map<string, { pageId: string; dismiss: (() => void) | null }>());
  useEffect(() => {
    const asked = browserAskedRef.current;
    const pending = new Set<string>();
    for (const page of Object.values(browser.pages)) {
      const request = page.permissionRequest;
      if (!request) continue;
      pending.add(request.requestId);
      const inView = browserViewingPageId === page.pageId;
      const known = asked.get(request.requestId);
      if (known) {
        // In view, the question is in front of the person, above the page.
        if (inView && known.dismiss) { known.dismiss(); known.dismiss = null; }
        continue;
      }
      asked.set(request.requestId, {
        pageId: page.pageId,
        dismiss: inView ? null : showToast({ text: `${browserHost(request.origin)} is waiting for your answer`, tone: "info", actionLabel: "Show Page", onAction: () => showBrowserTab(page.pageId), durationMs: 12_000 }),
      });
    }
    for (const [requestId, entry] of asked) {
      if (pending.has(requestId)) continue;
      entry.dismiss?.();
      asked.delete(requestId);
    }
  }, [browser.pages, browserViewingPageId]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => () => {
    for (const withdraw of browserLeaveAskedRef.current.values()) withdraw?.abort();
    browserLeaveAskedRef.current.clear();
    for (const notice of browserAskedRef.current.values()) notice.dismiss?.();
    browserAskedRef.current.clear();
  }, []);

  return { browser, browserShown, browserOn, browserLayout, setBrowserLayout, browserFraction, setBrowserFraction, setBrowserViewingPageId, toggleBrowser };
}
