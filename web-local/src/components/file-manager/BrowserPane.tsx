import { Add16Regular, Dismiss12Regular, Globe16Regular, PanelBottomContract20Regular, PanelBottomExpand20Regular, PanelTopContract20Regular, PanelTopExpand20Regular, Speaker216Regular, SpeakerMute16Regular, WindowNew16Regular } from "@fluentui/react-icons";
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type MouseEvent as ReactMouseEvent, type PointerEvent as ReactPointerEvent, type RefObject } from "react";

import "./file-manager-browser.css";
import { navigateTabList } from "./navigate-tab-list";
import { keepKeyboardOutOfFields, type BrowserPages } from "../../hooks/useBrowserPages";
import { browserErrorText, browserSplitLimits, browserTabTitle, clampBrowserFraction, type BrowserPaneLayout, type BrowserTab } from "../../lib/browser-pages";
import { isMacOS } from "../../lib/platform";
import { createTabChromeMotion, settleTabStrip } from "../../lib/tab-chrome-motion";

import { BrowserPageView, type BrowserPaneWorker } from "./BrowserPageView";

/**
 * The Browser pane (docs/built-in-browser.md): the built-in browser's tabs,
 * under the folder's contents in the file manager window. Its tab strip is
 * always there while a tab is open; the address row and the page show unless
 * the pane is collapsed. The page itself is the desktop host's, drawn over
 * the placeholder at the bottom, and keeps running whatever is shown here.
 */
export function BrowserPane({ browser, layout, onLayout, onViewing, sample = false, describeWorker, onError }: {
  browser: BrowserPages;
  /** The page the person can see right now, or null: folded away, under a dialog, in a hidden window, or showing an error instead. */
  onViewing: (pageId: string | null) => void;
  /** The preview: no host draws a page, so the placeholder says where one would be. */
  sample?: boolean;
  layout: Exclude<BrowserPaneLayout, "hidden">;
  onLayout: (layout: Exclude<BrowserPaneLayout, "hidden">) => void;
  describeWorker: (owner: string) => BrowserPaneWorker | null;
  onError: (message: string) => void;
}) {
  const { bridge, tabs, pages, activeId } = browser;
  const collapsed = layout === "collapsed";
  const active = tabs.find((tab) => tab.pageId === activeId) ?? null;
  const paneRef = useRef<HTMLElement>(null);
  const stripRef = useRef<HTMLDivElement>(null);
  const chromeRef = useRef<HTMLSpanElement>(null);
  const motionRef = useRef<ReturnType<typeof createTabChromeMotion> | null>(null);
  const shownRef = useRef<string | null>(null);
  /** What the tab in front can do for the pane's keys: go to its address field, open its find bar. */
  const pageActionsRef = useRef<{ focusAddress: () => void; openFind: () => void } | null>(null);
  /** A tab chosen with a key pressed in a page: the page that comes forward takes the keyboard, as the one that had it did. */
  const focusNextPageRef = useRef(false);
  useEffect(() => { if (collapsed) onViewing(null); }, [collapsed]); // eslint-disable-line react-hooks/exhaustive-deps
  // Only a page can take the keyboard: a new tab with no page, or the folded strip, leaves the request unanswered,
  // and it must not wait for whichever page shows next.
  useEffect(() => { if (collapsed || !active || !(pages[active.pageId] || active.url)) focusNextPageRef.current = false; }, [collapsed, activeId]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => onViewing(null), []); // eslint-disable-line react-hooks/exhaustive-deps

  // The frame behind the tab in front slides to the tab you choose.
  useLayoutEffect(() => {
    const strip = stripRef.current;
    const chrome = chromeRef.current;
    if (!strip || !chrome) return;
    const motion = createTabChromeMotion(strip, chrome);
    motionRef.current = motion;
    return () => { motion.dispose(); motionRef.current = null; };
  }, []);
  const shownId = collapsed ? null : activeId;
  useLayoutEffect(() => {
    const strip = stripRef.current;
    const tab = shownId ? strip?.querySelector<HTMLElement>(`[data-browser-tab="${shownId}"]`) ?? null : null;
    motionRef.current?.select(tab, Boolean(shownRef.current && shownId && shownRef.current !== shownId));
    shownRef.current = shownId;
  }, [shownId, tabs.length]);

  // With more tabs than fit, the strip scrolls. The tab in front always stays inside it, and a fade at an edge says
  // there are more tabs that way.
  useLayoutEffect(() => {
    const strip = stripRef.current;
    if (!strip) return;
    const front = () => activeId ? strip.querySelector<HTMLElement>(`[data-browser-tab="${activeId}"]`) : null;
    const settle = () => settleTabStrip(strip, front());
    settle();
    // A new tab grows in and a closed one shrinks away, so the strip is measured again when they have.
    const timer = window.setTimeout(settle, 260);
    const observer = typeof window.ResizeObserver === "function" ? new window.ResizeObserver(settle) : null;
    observer?.observe(strip);
    const scrolled = () => settleTabStrip(strip, null);
    strip.addEventListener("scroll", scrolled, { passive: true });
    return () => { window.clearTimeout(timer); observer?.disconnect(); strip.removeEventListener("scroll", scrolled); };
  }, [activeId, tabs.length, layout]);

  // Notices rise from the bottom of the window, where the page is: keep them above it.
  useLayoutEffect(() => {
    const pane = paneRef.current;
    if (!pane) return;
    const root = document.documentElement.style;
    // Beside the folder, or folded to its strip, notices sit above the pane's top edge, over the folder's list.
    // With the folder folded away there is nothing above the page but the window's own controls, so notices keep
    // their place at the foot of the window and the page gives them its last rows (nativeViewNoticeTop).
    const place = () => {
      if (layout === "full") root.removeProperty("--fm-notice-bottom");
      else root.setProperty("--fm-notice-bottom", `${Math.max(40, Math.round(window.innerHeight - pane.getBoundingClientRect().top + 10))}px`);
    };
    place();
    const observer = typeof window.ResizeObserver === "function" ? new window.ResizeObserver(place) : null;
    observer?.observe(pane);
    window.addEventListener("resize", place);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", place);
      root.removeProperty("--fm-notice-bottom");
    };
  }, [layout]);

  // The page had the keyboard, so the browser's own keys arrive from the host, which hands the keyboard back to the window.
  const keysRef = useRef<(shortcut: { pageId: string; key: string; shiftKey: boolean; ctrlKey: boolean }) => void>(() => undefined);
  keysRef.current = (shortcut) => {
    // The keyboard is coming back to the window. Before it arrives, a field the person was typing in earlier gives
    // it up, so nothing meant for the site lands there; the key's own target, below, then takes it.
    keepKeyboardOutOfFields();
    if (shortcut.key === "KeyboardReturned") return;
    const key = shortcut.key.toLowerCase();
    // Close Tab closes the tab the key was pressed in, and the tab that comes forward takes the keyboard, so the
    // next ⌘W closes that one.
    if (key === "w") { focusNextPageRef.current = shortcut.pageId === activeId; browser.close(shortcut.pageId); return; }
    if (key === "t") { if (shortcut.shiftKey) reopenClosed(); else newTab(); return; }
    if (shortcut.pageId !== activeId) return;
    if (key === "l") pageActionsRef.current?.focusAddress();
    else if (key === "f") pageActionsRef.current?.openFind();
    else if (key === "tab" && shortcut.ctrlKey) cycle(shortcut.shiftKey ? -1 : 1, true);
    else if (/^[1-9]$/.test(key)) chooseByNumber(key, true);
  };
  useEffect(() => bridge?.onShortcut((shortcut) => keysRef.current(shortcut)), [bridge]);

  function choose(tab: BrowserTab): void {
    browser.select(tab.pageId);
    if (collapsed) onLayout("split");
  }

  function tabMenu(tab: BrowserTab, event: ReactMouseEvent<HTMLElement>): void {
    if (!bridge) return;
    event.preventDefault();
    const others = tabs.filter((item) => item.pageId !== tab.pageId);
    const url = pages[tab.pageId]?.url || tab.url;
    void bridge.popupTabMenu(tab.pageId, url, { x: event.clientX, y: event.clientY }, { canReopen: browser.canReopen, hasOthers: others.length > 0 }).then((command) => {
      if (command === "duplicate" && url) { browser.newTab(url); if (collapsed) onLayout("split"); }
      else if (command === "close") browser.close(tab.pageId);
      else if (command === "close-others") for (const other of others) browser.close(other.pageId);
      else if (command === "reopen-closed") reopenClosed();
    }).catch((caught) => onError(browserErrorText(caught, "The tab’s menu could not open.")));
  }

  /** A tab that comes to the front is shown, as a new one is: a duplicated or reopened tab has no page until then. */
  function reopenClosed(): void {
    if (!browser.canReopen) return;
    browser.reopenClosed();
    if (collapsed) onLayout("split");
  }

  function cycle(step: 1 | -1, fromPage = false): void {
    if (tabs.length < 2) return;
    const index = tabs.findIndex((tab) => tab.pageId === activeId);
    const next = tabs[(index + step + tabs.length) % tabs.length];
    if (!next) return;
    focusNextPageRef.current = fromPage;
    choose(next);
  }

  /** ⌘1 to ⌘8 choose a tab by its place, and ⌘9 the last one, as browsers do. */
  function chooseByNumber(key: string, fromPage = false): boolean {
    const tab = key === "9" ? tabs.at(-1) : tabs[Number(key) - 1];
    if (!tab) return false;
    focusNextPageRef.current = fromPage && tab.pageId !== activeId;
    choose(tab);
    return true;
  }

  function newTab(): void {
    browser.newTab();
    if (collapsed) onLayout("split");
  }

  // The browser's own keys while the pane has the keyboard, wherever in the pane it is; the same keys arrive from
  // the host while a page has it.
  function paneKeyDown(event: ReactKeyboardEvent<HTMLElement>): void {
    if (event.key === "Tab" && event.ctrlKey && !event.metaKey && !event.altKey && tabs.length > 1) {
      event.preventDefault();
      cycle(event.shiftKey ? -1 : 1);
      return;
    }
    const command = isMacOS() ? event.metaKey : event.ctrlKey;
    if (!command || event.altKey) return;
    const key = event.key.toLowerCase();
    const mine = () => { event.preventDefault(); event.nativeEvent.stopPropagation(); };
    if (key === "t") {
      mine();
      if (event.shiftKey) reopenClosed(); else newTab();
    } else if (event.shiftKey) {
      return;
    } else if (/^[1-9]$/.test(key)) {
      if (chooseByNumber(key)) mine();
    } else if (key === "l" && pageActionsRef.current) {
      mine();
      pageActionsRef.current.focusAddress();
    } else if (key === "f" && pageActionsRef.current && (pages[activeId ?? ""] || active?.url)) {
      // Find in Page, not the folder's Search, wherever in the pane the keyboard is.
      mine();
      pageActionsRef.current.openFind();
    }
  }

  return <section className="fm-browser" data-layout={layout} ref={paneRef} aria-label="Browser" onKeyDown={paneKeyDown}>
    <header className="fm-browser-bar">
      <div className="fm-browser-tabs" role="tablist" aria-label="Browser Tabs" ref={stripRef} onKeyDown={navigateTabList}>
        <span className="fm-browser-tab-chrome" aria-hidden="true" ref={chromeRef} />
        {tabs.map(tab => {
          const page = pages[tab.pageId];
          const title = browserTabTitle(tab, page);
          const selected = !collapsed && tab.pageId === activeId;
          const state = [page?.permissionRequest ? "the site is waiting for your answer" : "", page?.blockedPopup ? "a pop-up was held" : "", page?.worker ? "a Worker is using it" : "", page?.audible && !page.muted ? "playing sound" : ""].filter(Boolean).join(", ");
          return <div
            key={tab.pageId}
            className={`fm-browser-tab${selected ? " is-on" : ""}`}
            role="presentation"
            data-browser-tab={tab.pageId}
            data-exit-motion="collapse-inline"
            onContextMenu={(event) => tabMenu(tab, event)}
            onAuxClick={(event) => { if (event.button === 1) { event.preventDefault(); browser.close(tab.pageId); } }}
          >
            <button
              type="button"
              role="tab"
              className="fm-browser-tab-main"
              aria-selected={selected}
              aria-label={state ? `${title}, ${state}` : title}
              title={title}
              tabIndex={tab.pageId === activeId ? 0 : -1}
              onClick={() => choose(tab)}
            >
              <span className="fm-browser-tab-icon" aria-hidden="true">
                {page?.loading ? <span className="fm-browser-spinner" /> : page?.favicon ? <img src={page.favicon} alt="" draggable={false} /> : <Globe16Regular />}
              </span>
              <span className="fm-browser-tab-title">{title}</span>
              {page?.muted ? <SpeakerMute16Regular className="fm-browser-tab-sound" aria-hidden="true" /> : page?.audible ? <Speaker216Regular className="fm-browser-tab-sound" aria-hidden="true" /> : null}
              {page?.blockedPopup && !page.permissionRequest ? <WindowNew16Regular className="fm-browser-tab-sound fm-browser-tab-held" aria-hidden="true" /> : null}
              {page?.permissionRequest ? <span className="fm-dot is-ask" aria-hidden="true" /> : page?.worker ? <span className="fm-dot is-run" aria-hidden="true" /> : null}
            </button>
            <button type="button" className="fm-browser-tab-close" aria-label={`Close ${title}`} title="Close Tab" tabIndex={-1} onClick={() => browser.close(tab.pageId)}><Dismiss12Regular /></button>
          </div>;
        })}
      </div>
      <button type="button" className="fm-browser-tool fm-browser-new" aria-label="New Tab" title="New Tab" onClick={newTab}><Add16Regular /></button>
      <div className="fm-browser-bar-space" />
      <div className="fm-capsule fm-browser-layout" role="group" aria-label="Browser Layout">
        {layout === "full"
          ? <button type="button" className="fm-tool" aria-label="Show Folder" title="Show Folder" onClick={() => onLayout("split")}><PanelTopExpand20Regular /></button>
          : <button type="button" className="fm-tool" aria-label="Hide Folder" title="Hide Folder" onClick={() => onLayout("full")}><PanelTopContract20Regular /></button>}
        {collapsed
          ? <button type="button" className="fm-tool" aria-label="Show Browser" title="Show Browser" aria-expanded={false} onClick={() => onLayout("split")}><PanelBottomExpand20Regular /></button>
          : <button type="button" className="fm-tool" aria-label="Hide Browser" title="Hide Browser" aria-expanded={true} onClick={() => onLayout("collapsed")}><PanelBottomContract20Regular /></button>}
      </div>
    </header>
    {!collapsed && active && bridge ? <BrowserPageView
      key={active.pageId}
      bridge={bridge}
      tab={active}
      sample={sample}
      page={pages[active.pageId]}
      worker={pages[active.pageId]?.worker ? describeWorker(pages[active.pageId]!.worker!.owner) : null}
      onNavigate={(address) => browser.navigate(active.pageId, address)}
      actionsRef={pageActionsRef}
      takeKeyboard={() => { const take = focusNextPageRef.current; focusNextPageRef.current = false; return take; }}
      onShown={(shown) => onViewing(shown ? active.pageId : null)}
      onError={onError}
    /> : null}
  </section>;
}

/**
 * The slider between the folder and the Browser pane. While it is dragged the
 * share goes straight onto the main area's custom property, so both halves
 * reflow every frame without a React render; letting go saves it.
 * Double-click puts the default back, and the arrow keys, Home, End, and
 * Enter work from the keyboard.
 */
export function BrowserSplitResizer({ fraction, mainRef, onCommit }: {
  /** The Browser pane's share of the height under the toolbar. */
  fraction: number;
  mainRef: RefObject<HTMLElement | null>;
  onCommit: (fraction: number) => void;
}) {
  const drag = useRef<{ pointerId: number; current: number } | null>(null);
  const [dragging, setDragging] = useState(false);
  const show = (next: number) => mainRef.current?.style.setProperty("--fm-browser-fraction", String(next));
  const at = (clientY: number): number => {
    const main = mainRef.current;
    if (!main) return fraction;
    const box = main.getBoundingClientRect();
    const toolbar = main.querySelector<HTMLElement>(".fm-toolbar")?.getBoundingClientRect().height ?? 0;
    const available = box.height - toolbar;
    return available > 0 ? clampBrowserFraction((box.bottom - clientY) / available) : fraction;
  };

  function pointerDown(event: ReactPointerEvent<HTMLDivElement>) {
    if (event.button !== 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture?.(event.pointerId);
    drag.current = { pointerId: event.pointerId, current: fraction };
    setDragging(true);
  }
  function pointerMove(event: ReactPointerEvent<HTMLDivElement>) {
    const active = drag.current;
    if (!active || active.pointerId !== event.pointerId) return;
    const next = at(event.clientY);
    if (next === active.current) return;
    active.current = next;
    show(next);
  }
  function pointerUp(event: ReactPointerEvent<HTMLDivElement>) {
    const active = drag.current;
    if (!active || active.pointerId !== event.pointerId) return;
    drag.current = null;
    setDragging(false);
    if (active.current !== fraction) onCommit(active.current);
  }
  function keyDown(event: ReactKeyboardEvent<HTMLDivElement>) {
    const step = event.shiftKey ? 0.1 : 0.03;
    let next: number | null = null;
    if (event.key === "ArrowUp") next = fraction + step;
    else if (event.key === "ArrowDown") next = fraction - step;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = 1;
    else if (event.key === "Enter") next = browserSplitLimits.defaultFraction;
    if (next === null) return;
    event.preventDefault();
    const clamped = clampBrowserFraction(next);
    show(clamped);
    onCommit(clamped);
  }

  return <div
    className={`fm-browser-divide fm-browser-resize${dragging ? " is-dragging" : ""}`}
    role="separator"
    aria-orientation="horizontal"
    aria-label="Resize the Browser"
    aria-valuemin={15}
    aria-valuemax={85}
    aria-valuenow={Math.round(fraction * 100)}
    tabIndex={0}
    onPointerDown={pointerDown}
    onPointerMove={pointerMove}
    onPointerUp={pointerUp}
    onPointerCancel={pointerUp}
    onLostPointerCapture={pointerUp}
    onDoubleClick={() => { show(browserSplitLimits.defaultFraction); onCommit(browserSplitLimits.defaultFraction); }}
    onKeyDown={keyDown}
  />;
}
