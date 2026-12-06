import type { BrowserBridge } from "../../hooks/useBrowserPages";
import { ArrowClockwise16Regular, ArrowLeft16Regular, ArrowRight16Regular, Chat16Regular, ChevronDown16Regular, ChevronUp16Regular, Dismiss16Regular, Globe16Regular, Info16Regular, LockClosed16Regular, Open16Regular, Search16Regular, ShieldQuestion20Regular, Warning16Regular, WindowNew16Regular } from "@fluentui/react-icons";
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type RefObject } from "react";

import {
  browserConnection,
  browserDisplayAddress,
  browserPermissionNames,
  browserPermissionPhrase,
  type BrowserFindResult,
  type BrowserPageState,
  type BrowserPermissionRequest,
  type BrowserViewRequest,
} from "../../../../src/shared/browser";
import { browserAddressToOpen, browserErrorText, browserHost, browserLoadErrorText, browserQuestionGuardMs, browserTabTitle, type BrowserTab } from "../../lib/browser-pages";
import { requestConfirm } from "../../ui/feedback";
import { nativeViewBounds, nativeViewNoticeTop, nativeViewOccluded } from "../../lib/native-view";
import { isMacOS } from "../../lib/platform";

type HistoryEntry = Awaited<ReturnType<BrowserBridge["recent"]>>[number];

/** Who is using a page: a Worker, named by its Connected Folder, with a way to its Chat. */
export interface BrowserPaneWorker {
  label: string;
  title: string;
  onOpen?: () => void;
}

/** One row under the address field: what Return does with the typed text, then pages from history. */
interface AddressSuggestion {
  key: string;
  url: string;
  label: string;
  detail?: string;
}

/**
 * The tab in front: Back, Forward, Reload, the address field, what a site or
 * a Worker has to say, and the placeholder the desktop host draws the page
 * over. Only the person answers a site's question, and only here.
 */
export function BrowserPageView({ bridge, tab, sample, page, worker, onNavigate, actionsRef, takeKeyboard, onShown, onError }: {
  bridge: BrowserBridge;
  tab: BrowserTab;
  sample: boolean;
  /** The page's latest state from the desktop host; absent until the page exists. */
  page: BrowserPageState | undefined;
  worker: BrowserPaneWorker | null;
  onNavigate: (address: string) => Promise<void>;
  /** Where the pane's keys find this tab's address field and find bar. */
  actionsRef: RefObject<{ focusAddress: () => void; openFind: () => void } | null>;
  /** True once, when this tab was chosen with a key pressed in a page: its page takes the keyboard. */
  takeKeyboard: () => boolean;
  /** Whether the page is drawn where the person can see it. */
  onShown: (shown: boolean) => void;
  onError: (message: string) => void;
}) {
  const viewportRef = useRef<HTMLDivElement>(null);
  const addressRef = useRef<HTMLInputElement>(null);
  const findRef = useRef<HTMLInputElement>(null);
  const siteRef = useRef<HTMLDivElement>(null);
  const siteMenuRef = useRef<HTMLDivElement>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const [findOpen, setFindOpen] = useState(false);
  const [findText, setFindText] = useState("");
  const [findResult, setFindResult] = useState<BrowserFindResult | null>(null);
  const [siteOpen, setSiteOpen] = useState(false);
  const [suggestions, setSuggestions] = useState<AddressSuggestion[]>([]);
  const [selectedSuggestion, setSelectedSuggestion] = useState(0);
  const [historyQuery, setHistoryQuery] = useState<{ text: string; first: AddressSuggestion[] } | null>(null);
  const [recent, setRecent] = useState<HistoryEntry[] | null>(null);
  /** The address the person asked for, shown while it loads; the page's own address returns when it arrives or the load stops. */
  const [pending, setPending] = useState<string | null>(null);
  const pendingSeenLoadingRef = useRef(false);
  /** A click that brings the keyboard to the address field selects the address, as ⌘L does. */
  const selectOnMouseUpRef = useRef(false);
  const url = page?.url || tab.url;
  // A new tab has no page yet; the first address typed creates it.
  const hasPage = Boolean(page) || Boolean(tab.url);
  const blocked = Boolean(page?.error || page?.crashed);
  const latestRef = useRef({ pageId: tab.pageId, url: tab.url, blocked });
  latestRef.current = { pageId: tab.pageId, url: tab.url, blocked };
  const onShownRef = useRef(onShown);
  onShownRef.current = onShown;
  /** Places the page now rather than on the next frame: a bar that just appeared above the page must not be drawn over. */
  const placeNowRef = useRef<() => void>(() => undefined);
  /** A failed call says why in the window's notice, in the desktop's own words. */
  const run = (work: Promise<unknown>, fallback: string) => { void work.catch((caught) => onError(browserErrorText(caught, fallback))); };

  // Keeps the host's page over the placeholder: placed on mount, moved on every change of size or overlay.
  useLayoutEffect(() => {
    if (!hasPage) return;
    const element = viewportRef.current;
    if (!element) return;
    let disposed = false;
    let mounted = false;
    let frame = 0;
    let sequence = 0;
    let sent = "";
    const request = (): BrowserViewRequest => browserViewRequest(element, sequence++, latestRef.current);
    const update = () => {
      frame = 0;
      if (disposed || !mounted) return;
      const next = request();
      onShownRef.current(next.active && !next.occluded);
      const key = JSON.stringify([next.bounds, next.active, next.occluded]);
      if (key === sent) return;
      sent = key;
      bridge.layout(next);
    };
    placeNowRef.current = () => { if (frame) { window.cancelAnimationFrame(frame); } update(); };
    const schedule = () => { if (!frame) frame = window.requestAnimationFrame(update); };
    const resizeObserver = typeof window.ResizeObserver === "function" ? new window.ResizeObserver(schedule) : null;
    const mutationObserver = typeof window.MutationObserver === "function" ? new window.MutationObserver(schedule) : null;
    resizeObserver?.observe(element);
    mutationObserver?.observe(document.body, { attributes: true, childList: true, subtree: true });
    // A hidden or minimized window stops drawing frames, so the next frame cannot be what says nobody is looking.
    const visibility = () => { if (document.visibilityState !== "visible") onShownRef.current(false); schedule(); };
    window.addEventListener("resize", schedule);
    document.addEventListener("visibilitychange", visibility);
    void bridge.mount(request()).then(() => {
      if (disposed) return;
      mounted = true;
      schedule();
      if (takeKeyboard()) run(bridge.command(tab.pageId, { type: "focus" }), "The page could not take the keyboard.");
    }).catch((caught) => {
      if (!disposed) onError(browserErrorText(caught, "The page could not open."));
    });
    return () => {
      disposed = true;
      placeNowRef.current = () => undefined;
      onShownRef.current(false);
      if (frame) window.cancelAnimationFrame(frame);
      resizeObserver?.disconnect();
      mutationObserver?.disconnect();
      window.removeEventListener("resize", schedule);
      document.removeEventListener("visibilitychange", visibility);
      void bridge.unmount(tab.pageId).catch(() => undefined);
    };
  }, [bridge, hasPage, tab.pageId]); // eslint-disable-line react-hooks/exhaustive-deps

  // The site's menu closes on a click elsewhere or Escape, like the window's other menus.
  useEffect(() => {
    if (!siteOpen) return;
    const pointerDown = (event: PointerEvent) => {
      if (event.target instanceof Node && (siteRef.current?.contains(event.target) || siteMenuRef.current?.contains(event.target))) return;
      setSiteOpen(false);
    };
    const keyDown = (event: KeyboardEvent) => { if (event.key === "Escape") setSiteOpen(false); };
    document.addEventListener("pointerdown", pointerDown, true);
    document.addEventListener("keydown", keyDown, true);
    return () => {
      document.removeEventListener("pointerdown", pointerDown, true);
      document.removeEventListener("keydown", keyDown, true);
    };
  }, [siteOpen]);
  useEffect(() => { setSiteOpen(false); }, [url]);

  useEffect(() => bridge.onFindResult((result) => {
    if (result.pageId === tab.pageId) setFindResult(result);
  }), [bridge, tab.pageId]);

  // A bar above the page appears or goes: the page moves in the same frame, so it is never drawn over the bar.
  const question = page?.permissionRequest ?? null;
  useLayoutEffect(() => { placeNowRef.current(); }, [question?.requestId, page?.dialog?.id, page?.notice?.text, page?.blockedPopup?.url, findOpen, blocked]);

  useEffect(() => {
    actionsRef.current = { focusAddress, openFind };
    return () => { actionsRef.current = null; };
  });

  // A new tab is ready to type into, and lists the pages visited lately.
  useEffect(() => {
    if (hasPage) return;
    window.requestAnimationFrame(() => addressRef.current?.focus());
    void bridge.recent().then(setRecent).catch(() => setRecent([]));
  }, [bridge, hasPage]);

  function focusAddress(): void {
    window.requestAnimationFrame(() => {
      addressRef.current?.focus();
      addressRef.current?.select();
    });
  }

  function openFind(): void {
    setFindOpen(true);
    window.requestAnimationFrame(() => {
      findRef.current?.focus();
      findRef.current?.select();
    });
  }

  function closeFind(): void {
    setFindOpen(false);
    setFindResult(null);
    run(bridge.command(tab.pageId, { type: "stop-find" }), "Find could not be closed.");
    run(bridge.command(tab.pageId, { type: "focus" }), "The page could not take the keyboard.");
  }

  function find(text: string, options: { forward: boolean; newSearch: boolean }): void {
    if (!text) {
      setFindResult(null);
      run(bridge.command(tab.pageId, { type: "stop-find" }), "Find could not be closed.");
      return;
    }
    run(bridge.command(tab.pageId, { type: "find", text, ...options }), "The page could not be searched.");
  }

  /** What someone typed: Return's own row first (the address, or a search), then matching pages from history. */
  function typed(value: string, composing = false): void {
    setDraft(value);
    const text = value.trim();
    if (!text || composing) {
      closeSuggestions();
      return;
    }
    // An address the browser cannot show is searched for, so Return always leads somewhere.
    const target = browserAddressToOpen(text);
    const first: AddressSuggestion[] = target
      ? [target.search ? { key: "search", url: target.url, label: `Search Google for “${text}”` } : { key: "go", url: target.url, label: target.url }]
      : [];
    setSelectedSuggestion(0);
    setSuggestions(first);
    setHistoryQuery({ text, first });
  }

  // The typed destination is ready immediately. Search the desktop's history
  // after a short pause and drop its answer when the field changes or closes.
  useEffect(() => {
    if (!historyQuery) return;
    const { text, first } = historyQuery;
    let current = true;
    const timer = window.setTimeout(() => {
      void bridge.suggest(text).then((entries) => {
        if (!current) return;
        const found = entries
          .filter((entry) => entry.url !== first[0]?.url)
          .map((entry) => ({ key: entry.url, url: entry.url, label: entry.title || entry.url, ...(entry.title ? { detail: entry.url } : {}) }));
        setSuggestions([...first, ...found]);
      }).catch(() => undefined);
    }, 120);
    return () => { current = false; window.clearTimeout(timer); };
  }, [bridge, historyQuery]);

  function closeSuggestions(): void {
    setHistoryQuery(null);
    setSuggestions([]);
    setSelectedSuggestion(0);
  }

  function go(address: string): void {
    const target = browserAddressToOpen(address);
    closeSuggestions();
    // Nothing but spaces: the field goes back to the page's address.
    setDraft(null);
    if (!target) return;
    addressRef.current?.blur();
    pendingSeenLoadingRef.current = false;
    setPending(target.url);
    run(onNavigate(target.url).then(() => bridge.command(tab.pageId, { type: "focus" })).catch((caught) => { setPending(null); throw caught; }), "The page could not open.");
  }

  /** The answer goes to the question the bar was drawn for, never to whichever question the page has by now. */
  function answer(request: BrowserPermissionRequest, decision: "allow" | "block"): void {
    run(bridge.respondPermission(tab.pageId, request.requestId, decision), "The site’s request could not be answered.");
  }

  function command(type: "back" | "forward" | "reload" | "stop"): void {
    run(bridge.command(tab.pageId, { type }), "The browser could not do that.");
  }

  async function clearHistory(): Promise<void> {
    const confirmed = await requestConfirm({
      title: "Clear Browsing History?",
      body: "This removes every page the browser remembers visiting, for you and for your Workers. Sign-ins stay. It can’t be undone.",
      confirmLabel: "Clear History",
      tone: "danger",
    });
    if (!confirmed) return;
    run(bridge.clearHistory().then(() => setRecent([])), "History could not be cleared.");
  }

  function addressKeyDown(event: ReactKeyboardEvent<HTMLInputElement>): void {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if ((event.key === "ArrowDown" || event.key === "ArrowUp") && suggestions.length) {
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      setSelectedSuggestion((current) => Math.max(0, Math.min(suggestions.length - 1, current + step)));
    } else if (event.key === "Enter") {
      event.preventDefault();
      go(suggestions[selectedSuggestion]?.url ?? event.currentTarget.value);
    } else if (event.key === "Escape" && suggestions.length) {
      event.preventDefault();
      closeSuggestions();
    } else if (event.key === "Escape") {
      event.preventDefault();
      setDraft(null);
      event.currentTarget.blur();
      if (hasPage) run(bridge.command(tab.pageId, { type: "focus" }), "The page could not take the keyboard.");
    }
  }

  function findKeyDown(event: ReactKeyboardEvent<HTMLInputElement>): void {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === "Enter") {
      event.preventDefault();
      find(findText, { forward: !event.shiftKey, newSearch: false });
    } else if (event.key === "Escape") {
      event.preventDefault();
      closeFind();
    }
  }

  const loading = page?.loading ?? false;
  // The pending address lasts as long as its load: it goes when the page arrives, fails, is stopped, or asks to stay.
  useEffect(() => {
    if (!pending) return;
    if (loading) { pendingSeenLoadingRef.current = true; return; }
    if (pendingSeenLoadingRef.current || page?.url === pending || page?.leaveQuestion) { setPending(null); return; }
    const timer = window.setTimeout(() => setPending(null), 1_500);
    return () => window.clearTimeout(timer);
  }, [pending, loading, page?.url, page?.leaveQuestion]);
  const address = draft ?? browserDisplayAddress(pending ?? url);
  const external = /^https?:/i.test(url);
  const connection = hasPage ? browserConnection(url) : "none";
  const connectionText = connection === "secure"
    ? "Connection is secure"
    : connection === "insecure"
      ? "Connection is not secure. Don’t enter passwords or payment details on this site."
      : /^file:/i.test(url) ? "This is a file on this computer" : "This page is served by this computer";
  return <div className="fm-browser-page">
    <div className="fm-browser-nav">
      <div className="fm-capsule">
        <button type="button" className="fm-tool" disabled={!page?.canGoBack} onClick={() => command("back")} aria-label="Back" title="Back"><ArrowLeft16Regular /></button>
        <button type="button" className="fm-tool" disabled={!page?.canGoForward} onClick={() => command("forward")} aria-label="Forward" title="Forward"><ArrowRight16Regular /></button>
        <button type="button" className="fm-tool" disabled={!hasPage} onClick={() => command(loading ? "stop" : "reload")} aria-label={loading ? "Stop Loading" : "Reload"} title={loading ? "Stop Loading" : "Reload"}>
          {loading ? <Dismiss16Regular /> : <ArrowClockwise16Regular />}
        </button>
      </div>
      <div className="fm-browser-address-wrap">
        <div className={`fm-browser-address${loading ? " is-loading" : ""}`}>
          {connection !== "none" ? <div className="fm-browser-site" ref={siteRef}>
            <button
              type="button"
              className={`fm-browser-site-button${connection === "insecure" ? " is-insecure" : ""}`}
              onClick={() => setSiteOpen((open) => !open)}
              aria-label={`Site Information: ${connectionText}`}
              aria-haspopup="menu"
              aria-expanded={siteOpen}
              title="Site Information"
            >
              {connection === "secure" ? <LockClosed16Regular /> : connection === "insecure" ? <Warning16Regular /> : <Info16Regular />}
              {connection === "insecure" ? <span>Not Secure</span> : null}
            </button>
          </div> : <span className="fm-browser-address-glyph" aria-hidden="true"><Search16Regular /></span>}
          <input
            ref={addressRef}
            type="text"
            inputMode="url"
            spellCheck={false}
            autoComplete="off"
            autoCapitalize="off"
            placeholder="Search or type a web address"
            role="combobox"
            aria-label="Address"
            aria-autocomplete="list"
            aria-expanded={suggestions.length > 0}
            aria-controls={`fm-browser-suggestions-${tab.pageId}`}
            {...(suggestions[selectedSuggestion] ? { "aria-activedescendant": `fm-browser-suggestion-${tab.pageId}-${selectedSuggestion}` } : {})}
            value={address}
            onCompositionStart={closeSuggestions}
            onCompositionEnd={(event) => { if (document.activeElement === event.currentTarget) typed(event.currentTarget.value); }}
            onChange={(event) => typed(event.target.value, (event.nativeEvent as InputEvent).isComposing)}
            onMouseDown={(event) => { selectOnMouseUpRef.current = document.activeElement !== event.currentTarget; }}
            onMouseUp={(event) => {
              // The press that brings the keyboard here selects the whole address; its release must not undo that.
              if (!selectOnMouseUpRef.current) return;
              selectOnMouseUpRef.current = false;
              if (event.currentTarget.selectionStart === event.currentTarget.selectionEnd) { event.preventDefault(); event.currentTarget.select(); }
            }}
            onFocus={(event) => event.currentTarget.select()}
            onBlur={() => { setDraft(null); closeSuggestions(); }}
            onKeyDown={addressKeyDown}
          />
          {page && page.zoomPercent !== 100 ? <button type="button" className="fm-browser-zoom" onClick={() => run(bridge.command(tab.pageId, { type: "zoom-reset" }), "Zoom could not be reset.")} title="Reset Zoom" aria-label={`Zoom ${page.zoomPercent}%. Reset zoom`}>{page.zoomPercent}%</button> : null}
        </div>
        {siteOpen ? <div className="fm-browser-site-menu" ref={siteMenuRef} role="menu" aria-label={`Settings for ${browserHost(url)}`} data-native-view-occluder="true">
          <span className="fm-browser-site-menu-h">{browserHost(url) || url}</span>
          <span className={`fm-browser-site-menu-s${connection === "insecure" ? " is-insecure" : ""}`}>{connectionText}</span>
          {page?.sitePermissions.map((item) => <div className="fm-browser-site-menu-row" key={item.kind}>
            <span>{browserPermissionNames[item.kind]}</span>
            <span className="fm-browser-site-menu-decision">{item.decision === "allow" ? "Allowed" : "Blocked"}</span>
            <button type="button" className="fm-btn is-small" role="menuitem" onClick={() => run(bridge.command(tab.pageId, { type: "forget-permission", kind: item.kind }), "The site’s setting could not be changed.")} title="The site asks again the next time it needs this">Ask Again</button>
          </div>)}
        </div> : null}
        {suggestions.length ? <ul className="fm-browser-suggestions" id={`fm-browser-suggestions-${tab.pageId}`} role="listbox" aria-label="Suggestions" data-native-view-occluder="true">
          {suggestions.map((suggestion, index) => <li
            key={suggestion.key}
            id={`fm-browser-suggestion-${tab.pageId}-${index}`}
            role="option"
            aria-selected={index === selectedSuggestion}
            className={index === selectedSuggestion ? "is-selected" : undefined}
            // Keep the address field focused, so its text stays while a row is chosen.
            onMouseDown={(event) => event.preventDefault()}
            onMouseEnter={() => setSelectedSuggestion(index)}
            onClick={() => go(suggestion.url)}
          >
            {suggestion.key === "search" ? <Search16Regular aria-hidden="true" /> : <Globe16Regular aria-hidden="true" />}
            <span className="fm-browser-suggestion-label">{suggestion.label}</span>
            {suggestion.detail ? <span className="fm-browser-suggestion-detail">{suggestion.detail}</span> : null}
          </li>)}
        </ul> : null}
      </div>
      {worker ? <div className="fm-browser-worker" role="status" title={worker.title}>
        <span className="fm-dot is-run" aria-hidden="true" />
        <span className="fm-browser-worker-text">{worker.label}</span>
        {worker.onOpen ? <button type="button" className="fm-round-tool" onClick={worker.onOpen} aria-label="Open the Chat" title="Open the Chat"><Chat16Regular /></button> : null}
      </div> : null}
      <button type="button" className="fm-round-tool" disabled={!hasPage} onClick={openFind} aria-label="Find in Page" title="Find in Page"><Search16Regular /></button>
      <button type="button" className="fm-round-tool" disabled={!external} onClick={() => { const open = window.ampleFileDesktop?.shell.openExternal(url); if (open) run(open, "The page could not open."); }} aria-label="Open in Your Web Browser" title="Open in Your Web Browser"><Open16Regular /></button>
    </div>
    {question ? <SiteQuestion key={question.requestId} request={question} onAnswer={(decision) => answer(question, decision)} /> : null}
    {page?.dialog ? <form className="fm-browser-strip" aria-label="Page dialog" key={page.dialog.id}
      onSubmit={event => {
        event.preventDefault();
        const value = new window.FormData(event.currentTarget).get("promptText");
        run(bridge.command(tab.pageId, { type: "answer-dialog", id: page.dialog!.id, accept: true, ...(typeof value === "string" && { promptText: value }) }), "The dialog could not be answered.");
      }}>
      <span className="fm-browser-strip-text">{page.dialog.origin} · {page.dialog.message}</span>
      {page.dialog.type === "prompt" ? <input name="promptText" aria-label="Prompt answer" defaultValue={page.dialog.defaultPrompt} /> : null}
      {page.dialog.type !== "alert" ? <button type="button" className="fm-btn is-small" onClick={() => run(bridge.command(tab.pageId, { type: "answer-dialog", id: page.dialog!.id, accept: false }), "The dialog could not be dismissed.")}>Cancel</button> : null}
      <button type="submit" className="fm-btn is-small is-primary">OK</button>
    </form> : null}
    {page?.notice ? <div className="fm-browser-strip" role="status">
      <Warning16Regular aria-hidden="true" />
      <span className="fm-browser-strip-text">{page.notice.text}</span>
      {isMacOS() ? <button type="button" className="fm-btn is-small" onClick={() => run(bridge.command(tab.pageId, { type: "open-privacy-settings", kind: page.notice!.kind }), "System Settings could not open.")}>Open System Settings</button> : null}
      <button type="button" className="fm-round-tool" onClick={() => run(bridge.command(tab.pageId, { type: "dismiss-notice" }), "The notice could not be dismissed.")} aria-label="Dismiss" title="Dismiss"><Dismiss16Regular /></button>
    </div> : null}
    {page?.blockedPopup ? <div className="fm-browser-strip" role="status">
      <WindowNew16Regular aria-hidden="true" />
      <span className="fm-browser-strip-text">Pop-up blocked{page.blockedPopup.origin ? ` from ${browserHost(page.blockedPopup.origin)}` : ""}: <span className="fm-browser-strip-url">{page.blockedPopup.url}</span></span>
      <button type="button" className="fm-btn is-small" disabled={!page.blockedPopup.origin} onClick={() => run(bridge.command(tab.pageId, { type: "allow-popups" }), "The pop-up could not open.")}>Always Allow on This Site</button>
      <button type="button" className="fm-btn is-small is-primary" onClick={() => run(bridge.command(tab.pageId, { type: "open-blocked-popup" }), "The pop-up could not open.")}>Open It</button>
      <button type="button" className="fm-round-tool" onClick={() => run(bridge.command(tab.pageId, { type: "dismiss-blocked-popup" }), "The notice could not be dismissed.")} aria-label="Dismiss" title="Dismiss"><Dismiss16Regular /></button>
    </div> : null}
    {findOpen ? <div className="fm-browser-strip is-find" role="search">
      <input
        ref={findRef}
        type="search"
        aria-label="Find in Page"
        placeholder="Find in Page"
        maxLength={1000}
        value={findText}
        onChange={(event) => { setFindText(event.target.value); find(event.target.value, { forward: true, newSearch: true }); }}
        onKeyDown={findKeyDown}
      />
      <span className="fm-browser-find-count" aria-live="polite">{findText && findResult ? (findResult.matches ? `${findResult.activeMatch} of ${findResult.matches}` : "No Matches") : ""}</span>
      <button type="button" className="fm-round-tool" disabled={!findResult?.matches} onClick={() => find(findText, { forward: false, newSearch: false })} aria-label="Previous Match" title="Previous Match"><ChevronUp16Regular /></button>
      <button type="button" className="fm-round-tool" disabled={!findResult?.matches} onClick={() => find(findText, { forward: true, newSearch: false })} aria-label="Next Match" title="Next Match"><ChevronDown16Regular /></button>
      <button type="button" className="fm-round-tool" onClick={closeFind} aria-label="Close Find" title="Close Find"><Dismiss16Regular /></button>
    </div> : null}
    <div
      className="fm-browser-viewport"
      ref={viewportRef}
      // Tab reaches the page: this stop hands the keyboard to it. ⌘L brings the keyboard back to the address field.
      {...(hasPage && !blocked && !sample ? { tabIndex: 0, role: "group", "aria-label": `Page: ${browserTabTitle(tab, page)}`, onFocus: (event: React.FocusEvent<HTMLDivElement>) => { if (event.target === event.currentTarget) run(bridge.command(tab.pageId, { type: "focus" }), "The page could not take the keyboard."); } } : {})}
    >
      {!hasPage ? <div className="fm-browser-state is-new">
        {recent?.length ? <div className="fm-browser-recent">
          <h2 className="fm-sec-h">Recent</h2>
          <div className="fm-card">
            {recent.map((entry) => <button type="button" className="fm-browser-recent-item" key={entry.url} onClick={() => go(entry.url)} title={entry.url}>
              <Globe16Regular aria-hidden="true" />
              <span className="fm-browser-recent-title">{entry.title || browserHost(entry.url)}</span>
              {entry.title && entry.title !== browserHost(entry.url) && <span className="fm-browser-recent-host">{browserHost(entry.url)}</span>}
            </button>)}
          </div>
          <button type="button" className="fm-text-button" onClick={() => void clearHistory()}>Clear Browsing History…</button>
        </div> : null}
        <span className="fm-browser-state-note">Sign-ins here are shared by every Worker and the AmpleFile Agent.</span>
      </div> : page?.crashed ? <div className="fm-browser-state">
        <strong>This Page Stopped</strong>
        <button type="button" className="fm-btn" onClick={() => command("reload")}>Reload</button>
      </div> : page?.error ? <div className="fm-browser-state">
        <strong>This Page Couldn’t Load</strong>
        <span>{browserLoadErrorText(page.error)}</span>
        <code>{[page.error.description, page.error.url].filter(Boolean).join(" · ")}</code>
        <button type="button" className="fm-btn" onClick={() => command("reload")}>Try Again</button>
      </div> : sample ? <div className="fm-browser-sample">The page shows here in the Mac app.</div> : null}
    </div>
  </div>;
}

/**
 * A site's question, above its page. Each question is its own bar with its
 * own buttons, and the buttons take no press for a moment after the bar
 * appears: a second press of a double-click, or a press aimed at what was
 * there a moment ago, never answers a question the person has not read. The
 * answer is kept for the site, so a stray one would last.
 */
function SiteQuestion({ request, onAnswer }: { request: BrowserPermissionRequest; onAnswer: (decision: "allow" | "block") => void }) {
  const [armed, setArmed] = useState(false);
  const answered = useRef(false);
  useEffect(() => {
    const timer = window.setTimeout(() => setArmed(true), browserQuestionGuardMs);
    return () => window.clearTimeout(timer);
  }, []);
  const answer = (decision: "allow" | "block") => {
    if (!armed || answered.current) return;
    answered.current = true;
    onAnswer(decision);
  };
  return <div className="fm-browser-strip is-question" role="alert">
    <ShieldQuestion20Regular aria-hidden="true" />
    <span className="fm-browser-strip-text"><strong>{browserHost(request.origin)}</strong> wants to {browserPermissionPhrase(request.kinds)}.</span>
    <button type="button" className="fm-btn is-small" disabled={!armed} onClick={() => answer("block")}>Block</button>
    <button type="button" className="fm-btn is-small is-primary" disabled={!armed} onClick={() => answer("allow")}>Allow</button>
  </div>;
}

/** Less of a page than this is not worth drawing: it steps aside instead. */
const minimumPageHeight = 48;

function browserViewRequest(element: HTMLElement, sequence: number, latest: { pageId: string; url: string; blocked: boolean }): BrowserViewRequest {
  const box = element.getBoundingClientRect();
  const bounds = nativeViewBounds(element, box);
  const active = !element.closest("[hidden], [inert]") && document.visibilityState === "visible";
  // Notices standing over the page take its last rows; the page is drawn down to where they begin.
  const noticeTop = nativeViewNoticeTop(element, box);
  if (noticeTop !== null) bounds.height = Math.max(0, Math.min(bounds.height, noticeTop - bounds.y));
  return {
    pageId: latest.pageId,
    url: latest.url,
    sequence,
    bounds,
    active,
    // An error or a stopped page shows its message here instead of the page; so does a page with no room left.
    occluded: !active || latest.blocked || bounds.width < 1 || bounds.height < minimumPageHeight || nativeViewOccluded(element, box),
  };
}
