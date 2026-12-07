/**
 * The built-in browser's desktop host (docs/built-in-browser.md). It owns one
 * Chromium page per browser tab, all sharing one persistent profile, and
 * shows a page over its tab's placeholder in a file manager window the same
 * way app views are shown. Each page belongs to one window, its home
 * (browser-page-homes.ts). Pages outlive their placeholder: a tab in the
 * background, a window that closes and reopens, and a page only a Worker
 * is using all keep running.
 *
 * Workers drive pages through the Chrome DevTools Protocol on Electron's own
 * debugger, so the browser needs no extension and no setup. Attaching the
 * debugger with focus emulation also makes a background page render and
 * take input as if it were in front. Focus emulation ends after a quiet period.
 */
import { randomBytes } from "node:crypto";
import { availableDownloadPath, safeFileName, stageBrowserDownload } from "./browser-downloads.js";
import { rename, rm, stat, writeFile } from "node:fs/promises";
import { isAbsolute } from "node:path";
import {
  BrowserWindow,
  Menu,
  WebContentsView,
  clipboard,
  dialog,
  nativeImage,
  screen,
  shell,
  systemPreferences,
  session as electronSession,
  type ContextMenuParams,
  type Debugger,
  type HandlerDetails,
  type MenuItemConstructorOptions,
  type NativeImage,
  type Rectangle,
  type Session,
  type WebContents,
  type WebFrameMain,
  type WebContentsViewConstructorOptions,
  type WindowOpenHandlerResponse,
} from "electron";

import { BrowserDialogs, enablePagePrompts } from "./browser-dialogs.js";
import { BrowserFrames } from "./browser-frames.js";
import { readBrowserPdf } from "./browser-pdf.js";
import { BrowserHistoryStore } from "./browser-history.js";
import type { DesktopEventArgs, DesktopEventChannel } from "../../src/shared/desktop-ipc.js";
import { pageFateOnWindowClose } from "./browser-page-homes.js";
import { BrowserStatusBubble } from "./browser-status-bubble.js";
import { macSpellingGuesses } from "./mac-spelling.js";
import { BrowserSitePermissionStore } from "./browser-site-permissions.js";
import { parseBrowserKeys, type BrowserKeyPress } from "../../src/shared/browser-keys.js";
import { findInSnapshot } from "../../src/shared/browser-snapshot.js";
import {
  browserAddressFor,
  browserPartition,
  browserPermissionPhrase,
  browserUserAgent,
  bubbleText,
  permissionKinds,
  siteOrigin,
  browserSearchUrl,
  browserSitePermissions,
  isBrowserPageId,
  isBrowserAddress,
  isPageReachableUrl,
  browserOpenerAddress,
  type BrowserPermissionRequest,
  type BrowserSiteDecision,
  type BrowserSitePermission,
  type BrowserActionResult,
  type BrowserCommand,
  type BrowserDownload,
  type BrowserDownloadRecord,
  type BrowserTarget,
  type BrowserFindResult,
  type BrowserHistoryEntry,
  type BrowserOpenTabCommand,
  type BrowserPageState,
  type BrowserShortcut,
  type BrowserTabMenuCommand,
  type BrowserTabSummary,
  type BrowserTabsSync,
  type BrowserToolHost,
  type BrowserViewRequest,
} from "../../src/shared/browser.js";

export const browserChannels = {
  state: "amplefile:browser:state",
  openTab: "amplefile:browser:open-tab",
  closeTab: "amplefile:browser:close-tab",
  shortcut: "amplefile:browser:shortcut",
  findResult: "amplefile:browser:find-result",
  download: "amplefile:browser:download",
} as const satisfies Record<string, DesktopEventChannel>;

type BrowserEventChannel = (typeof browserChannels)[keyof typeof browserChannels];


export interface BuiltInBrowserOptions {
  /** The file manager windows, most recently focused first; each page shows in the one that is its home. */
  windows: () => BrowserWindow[];
  /** Where a Worker's page appears: the window showing that Chat's Connected Folder, else the front window. */
  workerWindow: (owner: string | null) => BrowserWindow | null;
  /** Delivers an event to one window's renderer. */
  send: <C extends BrowserEventChannel>(window: BrowserWindow, channel: C, ...payload: DesktopEventArgs<C>) => void;
  openExternal: (url: string) => Promise<void>;
  downloadsPath: () => string;
  /** The file that keeps what the person allowed or blocked for each site. */
  sitePermissionsPath: string;
  /** The file that keeps the pages browser tabs visited. */
  historyPath: string;
  /** The app's own product token for the user agent, such as `amplefile/0.13.0`. */
  userAgentProduct: string;
  /** Runs after a page joins a window, so that window's host overlays stay above it. */
  onViewAttached?: (window: BrowserWindow) => void;
  /** Runs after the person copies an address from a menu here: the clipboard holds it now. */
  onCopied?: () => void;
  /** Runs after the person asks a page to copy a picture, which the page puts on the clipboard in its own time, or fails to. */
  onCopyingImage?: () => void;
  /** How long a Worker's script waits on a site's unanswered question before it is told the person has to answer. */
  questionWaitMs?: number;
  /** Whether this build declares to macOS why it uses location; the packaged app does, an unpackaged run does not. */
  declaresLocationUse?: boolean;
  partition?: string;
}

interface BrowserPage {
  pageId: string;
  opener?: string;
  frames: BrowserFrames;
  dialogs: BrowserDialogs;
  navigation: number;
  navigationStarted: boolean;
  requests: Set<number>;
  networkChanged: number;
  view: WebContentsView;
  openedBy: "person" | "agent";
  /** The Chat that opened an agent tab; only it may close the tab. */
  owner: string | null;
  /** The end of this page's queue of Worker input operations. */
  operations: Promise<void>;
  favicon: string | null;
  faviconUrl: string | null;
  error: BrowserPageState["error"];
  crashed: boolean;
  layout: { sequence: number; bounds: Rectangle; active: boolean; occluded: boolean } | null;
  /** The window the page belongs to: its tab is in that window's strip, and only that window shows it or answers its site. Null while no window has it. */
  home: BrowserWindow | null;
  attachedTo: BrowserWindow | null;
  console: string[];
  monitorReady: Promise<void> | null;
  /**
   * A new tab holds a blank document while the monitor starts: DevTools answers nothing on a page
   * that has never loaded one. The blank page is hidden from the tab and dropped from its history.
   */
  priming: Promise<void> | null;
  dropBlankHistory: boolean;
  debuggerReady: Promise<Debugger> | null;
  debuggerIdle: ReturnType<typeof setTimeout> | null;
  fullscreen: { restoreWindowFullScreen: boolean } | null;
  /** When the renderer was last asked to show this page as a tab. */
  announcedAt: number;
  closed: boolean;
  /** The site's questions for the person, oldest first; the first one shows. */
  permissions: Array<{ request: BrowserPermissionRequest; resolve: (decision: BrowserSiteDecision | null) => void }>;
  /** Why something the person allowed still cannot work, such as macOS keeping the camera off. */
  notice: { kind: BrowserSitePermission; text: string } | null;
  /** When a person, or a Worker's click or key, last pressed something in the page: what lets it open a tab or pop-up. */
  lastInputAt: number;
  blockedPopup: BrowserPageState["blockedPopup"];
  /** The Chat whose Worker is using the page, kept a moment after its last step so the marker does not flicker. */
  worker: { owner: string } | null;
  workerSteps: Map<string, number>;
  workerLinger: ReturnType<typeof setTimeout> | null;
  /** Who is leaving the page right now and how to do it again, for a page that asks to be confirmed first (beforeunload). */
  leaving: { by: "person" | "agent"; redo: () => void; at: number } | null;
  /** The person is being asked, in the window, whether to leave; Leave runs `redo`. */
  leaveQuestion: { requestId: string; redo: () => void } | null;
  /** The person chose Leave: the unload that follows goes through. */
  leaveAllowedUntil: number;
  /** A Worker's step left a page that had asked to be confirmed; its result says so. */
  leftUnconfirmed: boolean;
  /** How many of a Worker's or the AmpleFile Agent's actions are acting on the page right now: a click, a key, a script. */
  agentActs: number;
}

/** A page a Worker opened but no window has shown yet still lays out at this size. */
const defaultPageSize = { width: 1280, height: 800 };
const agentIdleDetachMs = 120_000;
const navigationTimeoutMs = 30_000;
const actionSettleMs = 10_000;
const readChunkLength = 50_000;
const consoleLimit = 300;
const fullPageMaxHeight = 8_000;
const isolatedWorldId = 1_001;
/** A page may open a tab or pop-up this long after a press, as Chrome allows after a click. */
const popupGestureMs = 5_000;
/** How long a Worker's script waits on a site's unanswered question; the person may be about to answer. */
const questionWaitMs = 30_000;
/** How long the window has to move its own focus before the keyboard is handed to it. */
const keyboardReturnMs = 40;
/** A page asks to be confirmed within moments of what made it leave; later than this, it was something else. */
const leaveIntentMs = 1_500;
/** How long the person's Leave still counts when the page asks again as it is left. */
const leaveGraceMs = 5_000;
/** How long a tab the person closed may take to close on its own before it is closed anyway. */
const closeGraceMs = 1_500;
/** How long the Worker marker stays after a Worker's last step on a page. */
const workerLingerMs = 3_000;
const gestureInputTypes = new Set(["mouseDown", "keyDown", "rawKeyDown", "touchStart", "gestureTap"]);
/** Granted without asking, as Chrome does: full screen, writing what the page copies, pointer and keyboard lock, saving to a file the person picked, and protected media. */
const silentPermissions = new Set(["fullscreen", "clipboard-sanitized-write", "pointerLock", "keyboardLock", "fileSystem", "mediaKeySystem", "speaker-selection", "storage-access", "top-level-storage-access", "display-capture"]);

export class BuiltInBrowser {
  #session?: Session;
  readonly toolHost: BrowserToolHost;
  readonly #options: BuiltInBrowserOptions;
  readonly #pages = new Map<string, BrowserPage>();
  /** Files this browser downloaded during this run: the only paths it shows in the file manager. */
  readonly #downloads = new Set<string>();
  readonly #downloadRecords = new Map<string, BrowserDownloadRecord>();
  readonly #sitePermissions: BrowserSitePermissionStore;
  readonly #history: BrowserHistoryStore;
  readonly #bubble = new BrowserStatusBubble();
  #backgroundWindow: BrowserWindow | null = null;
  readonly #backgroundPages = new Set<BrowserPage>();
  /** Each window's open browser tabs, as its renderer last listed them, by window id. */
  readonly #synced = new Map<number, { window: BrowserWindow; tabs: BrowserTabsSync }>();

  constructor(options: BuiltInBrowserOptions) {
    this.#options = options;
    this.#sitePermissions = new BrowserSitePermissionStore(options.sitePermissionsPath);
    this.#history = new BrowserHistoryStore(options.historyPath);
    this.toolHost = this.#createToolHost();
  }

  /** Creating the persistent cookie store may ask macOS for its encryption key. */
  get session(): Session {
    if (!this.#session) {
      const session = electronSession.fromPartition(this.#options.partition ?? browserPartition);
      this.#configureSession(session);
      this.#session = session;
    }
    return this.#session;
  }

  // ── Renderer-facing operations ────────────────────────────────────────────

  /** Shows a tab's page over its placeholder in `window`, creating it from its address when needed. The page now belongs to that window. */
  mount(request: BrowserViewRequest, window: BrowserWindow): BrowserPageState | null {
    const page = this.#pages.get(request.pageId) ?? (request.url ? this.#createPage(request.pageId, request.url, "person", undefined, null, window) : null);
    if (!page) return null;
    this.#rehome(page, window);
    this.#applyRequest(page, request);
    return this.#state(page);
  }

  /** A placeholder moved or resized in `window`; only the page's own window lays it out. */
  layout(request: BrowserViewRequest, window: BrowserWindow): void {
    const page = this.#pages.get(request.pageId);
    if (!page) return;
    if (!this.#home(page)) page.home = window;
    if (page.home === window) this.#applyRequest(page, request);
  }

  /** The placeholder went away (its tab closed or the window reloaded); the page keeps running. */
  detach(pageId: string, window: BrowserWindow): void {
    const page = this.#pages.get(pageId);
    if (!page || this.#home(page) !== window) return;
    page.layout = null;
    this.#hide(page);
  }

  navigate(pageId: string, input: string, window: BrowserWindow): BrowserPageState {
    const url = browserAddressFor(input);
    if (!url) throw new Error("Type an address or something to search for.");
    const existing = this.#pages.get(pageId);
    if (!existing) return this.#state(this.#createPage(pageId, url, "person", undefined, null, window));
    if (this.#home(existing) !== window) throw new Error("That browser tab is no longer in this window.");
    this.#leave(existing, "person", () => { void this.#load(existing, url); });
    return this.#state(existing);
  }

  async command(pageId: string, command: BrowserCommand, window?: BrowserWindow): Promise<void> {
    const page = this.#pages.get(pageId);
    if (!page || page.closed || (window && this.#home(page) !== window)) return;
    const contents = page.view.webContents;
    if (contents.isDestroyed()) return;
    switch (command.type) {
      case "back": if (contents.navigationHistory.canGoBack()) this.#leave(page, "person", () => contents.navigationHistory.goBack()); break;
      case "forward": if (contents.navigationHistory.canGoForward()) this.#leave(page, "person", () => contents.navigationHistory.goForward()); break;
      case "reload":
        page.crashed = false;
        this.#leave(page, "person", () => contents.reload());
        break;
      // The person's answer to "Leave This Page?": Leave does again what was asked, and the page lets go this time.
      case "leave-page": {
        const question = page.leaveQuestion;
        page.leaveQuestion = null;
        this.#emit(page);
        if (question) {
          page.leaveAllowedUntil = Date.now() + leaveGraceMs;
          question.redo();
        }
        break;
      }
      case "stay-on-page":
        page.leaveQuestion = null;
        this.#emit(page);
        break;
      case "stop": contents.stop(); break;
      case "focus": contents.focus(); break;
      // Electron's findNext means "start a new search", not "go to the next match".
      case "find": if (command.text) contents.findInPage(command.text, { forward: command.forward, findNext: command.newSearch }); break;
      case "stop-find": contents.stopFindInPage("clearSelection"); break;
      case "inspect": contents.openDevTools({ mode: "detach" }); break;
      // Zoom belongs to a site, so every tab showing it changes together.
      case "zoom-in": contents.setZoomLevel(Math.min(contents.getZoomLevel() + 0.5, 5)); this.#emitAll(); break;
      case "zoom-out": contents.setZoomLevel(Math.max(contents.getZoomLevel() - 0.5, -5)); this.#emitAll(); break;
      case "zoom-reset": contents.setZoomLevel(0); this.#emitAll(); break;
      case "answer-dialog":
        page.dialogs.answer(command.id, command.accept, command.promptText);
        break;
      case "mute":
        contents.setAudioMuted(command.muted);
        this.#emit(page);
        break;
      case "print": this.#print(page); break;
      case "save-pdf": void this.#savePdf(page); break;
      case "open-blocked-popup":
      case "allow-popups": {
        const blocked = page.blockedPopup;
        const origin = blocked?.origin ?? null;
        if (command.type === "allow-popups" && origin) {
          await this.#sitePermissions.set(origin, ["popups"], "allow");
          this.#emitSite(origin);
        }
        page.blockedPopup = null;
        if (blocked) this.#openTab(blocked.url, true, page.openedBy, page.owner, this.#home(page)).opener = page.pageId;
        this.#emit(page);
        break;
      }
      case "dismiss-blocked-popup":
        page.blockedPopup = null;
        this.#emit(page);
        break;
      case "dismiss-notice":
        page.notice = null;
        this.#emit(page);
        break;
      case "forget-permission": {
        const origin = siteOrigin(contents.getURL());
        if (origin) { await this.#sitePermissions.forget(origin, command.kind); this.#emitSite(origin); }
        break;
      }
      case "open-privacy-settings": void this.#openPrivacySettings(command.kind); break;
    }
  }

  /**
   * A browser tab's right-click menu. The page's own actions run here; the
   * tab strip's (duplicate, close, reopen) are handed back to the renderer.
   */
  popupTabMenu(pageId: string, url: string, point: { x: number; y: number }, options: { canReopen: boolean; hasOthers: boolean }, window: BrowserWindow): Promise<BrowserTabMenuCommand | null> {
    if (window.isDestroyed() || window.webContents.isDestroyed()) return Promise.resolve(null);
    const page = this.#pages.get(pageId);
    if (page && this.#home(page) !== window) return Promise.resolve(null);
    const contents = page && !page.view.webContents.isDestroyed() ? page.view.webContents : null;
    const address = contents?.getURL() || url;
    const web = /^https?:/i.test(address);
    // A native menu can outlive the tab or be clicked after it moves.
    const whileCurrent = (action: () => void) => () => {
      const current = this.#pages.get(pageId);
      if (window.isDestroyed() || (page && current !== page) || (current && this.#home(current) !== window)) return;
      action();
    };
    return new Promise((resolve) => {
      let settled = false;
      const finish = (command: BrowserTabMenuCommand | null) => {
        if (settled) return;
        settled = true;
        resolve(command);
      };
      const template: MenuItemConstructorOptions[] = [
        { label: "Reload", enabled: Boolean(page), click: whileCurrent(() => this.command(pageId, { type: "reload" }, window)) },
        { label: "Duplicate", enabled: Boolean(address), click: whileCurrent(() => finish("duplicate")) },
        { type: "separator" },
        { label: "Copy Address", enabled: Boolean(address), click: whileCurrent(() => this.#copyText(address)) },
        { label: "Open in Your Web Browser", enabled: web, click: whileCurrent(() => { void this.#options.openExternal(address).catch(() => undefined); }) },
        { type: "separator" },
        contents?.isAudioMuted()
          ? { label: "Unmute Tab", click: whileCurrent(() => this.command(pageId, { type: "mute", muted: false }, window)) }
          : { label: "Mute Tab", enabled: Boolean(page), click: whileCurrent(() => this.command(pageId, { type: "mute", muted: true }, window)) },
        { label: "Print…", enabled: Boolean(page), click: whileCurrent(() => this.command(pageId, { type: "print" }, window)) },
        { label: "Save as PDF…", enabled: Boolean(page), click: whileCurrent(() => this.command(pageId, { type: "save-pdf" }, window)) },
        { type: "separator" },
        { label: "Close Tab", click: whileCurrent(() => finish("close")) },
        { label: "Close Other Browser Tabs", enabled: options.hasOthers, click: whileCurrent(() => finish("close-others")) },
        { label: "Reopen Closed Tab", enabled: options.canReopen, click: whileCurrent(() => finish("reopen-closed")) },
      ];
      // The point is in the app's CSS pixels; the menu goes where the pointer is in the zoomed window.
      const zoom = window.webContents.getZoomFactor() || 1;
      Menu.buildFromTemplate(template).popup({ window, x: Math.round(point.x * zoom), y: Math.round(point.y * zoom), callback: () => setTimeout(() => finish(null), 0) });
    });
  }

  /** The person answered a site's question in the tab, in the window holding the page; no other window can answer it. */
  respondPermission(pageId: string, requestId: string, decision: BrowserSiteDecision, window: BrowserWindow): void {
    const page = this.#pages.get(pageId);
    if (!page || this.#home(page) !== window) return;
    const index = page.permissions.findIndex((entry) => entry.request.requestId === requestId);
    if (index < 0) return;
    const [entry] = page.permissions.splice(index, 1);
    entry!.resolve(decision);
    this.#emit(page);
  }

  /** The person closed the tab. A page that asks to be confirmed first gets to ask; any other closes at once. */
  close(pageId: string, window?: BrowserWindow): void {
    const page = this.#pages.get(pageId);
    if (page && window && this.#home(page) !== window) return;
    this.#forgetListedTab(pageId, window);
    if (!page || page.closed) return;
    const contents = page.view.webContents;
    if (contents.isDestroyed() || page.crashed) { this.#destroy(page); return; }
    const intent = { by: "person" as const, redo: () => this.#destroy(page), at: Date.now() };
    page.leaving = intent;
    contents.close({ waitForBeforeUnload: true });
    // A page that never answers is closed anyway. One that asked has taken the intent, and waits on the person.
    setTimeout(() => { if (!page.closed && page.leaving === intent) this.#destroy(page); }, closeGraceMs);
  }

  /** Starts something that leaves the page, remembering who asked and how to do it again once the person agrees. */
  #leave(page: BrowserPage, by: "person" | "agent", action: () => void): void {
    page.navigation++;
    page.navigationStarted = false;
    page.leaving = { by, redo: action, at: Date.now() };
    action();
  }

  /** Window commands can be repeated after the person chooses Leave. Worker actions
   * proceed immediately and report that the page asked for confirmation. */
  #confirmLeaving(page: BrowserPage, event: Electron.Event): void {
    const now = Date.now();
    const leaving = page.leaving && now - page.leaving.at < leaveIntentMs ? page.leaving : null;
    const agreed = now < page.leaveAllowedUntil;
    page.leaving = null;
    if (leaving?.by === "person" && !agreed) {
      // A tab the person closed has left the window's strip; it comes back with the question.
      if (!this.#listedIn(this.#home(page), page.pageId)) this.#announce(page, true);
      page.leaveQuestion = { requestId: randomBytes(8).toString("hex"), redo: leaving.redo };
      this.#emit(page);
      return;
    }
    // The person already said Leave; a Worker step running meanwhile did not cause it.
    page.leaveAllowedUntil = 0;
    if (!agreed && (leaving?.by === "agent" || (!leaving && page.agentActs > 0))) {
      page.leftUnconfirmed = true;
    }
    event.preventDefault();
  }

  /**
   * A window's open browser tabs. Pages that belong to it and are missing from
   * its strip are offered again, and pages no window has (the last window
   * closed, or none was open when a Worker opened them) join a window now.
   */
  sync(value: BrowserTabsSync, window: BrowserWindow): void {
    this.#synced.set(window.id, { window, tabs: value });
    const known = new Set(value.tabs.map((tab) => tab.pageId));
    const now = Date.now();
    for (const page of this.#pages.values()) {
      if (page.closed || now - page.announcedAt < 3_000) continue;
      const home = this.#adopt(page, window);
      if (home === window ? known.has(page.pageId) : this.#listedIn(home, page.pageId)) continue;
      this.#announce(page, false);
    }
  }

  /** Shows a file this browser downloaded in Finder or Explorer. */
  showDownload(path: string): void {
    if (!this.#downloads.has(path)) throw new Error("That file is not one this browser downloaded.");
    shell.showItemInFolder(path);
  }

  /** Pages from history that match what someone is typing in the address bar. */
  suggest(text: string): BrowserHistoryEntry[] {
    return this.#history.suggest(text);
  }

  /** The most recently visited pages, for a new tab. */
  recentHistory(): BrowserHistoryEntry[] {
    return this.#history.recent();
  }

  clearHistory(): Promise<void> {
    return this.#history.clear();
  }

  /** The pages that belong to `window`, for its renderer as it starts (a page no window has joins it). */
  states(window: BrowserWindow): BrowserPageState[] {
    return [...this.#pages.values()].filter((page) => !page.closed && this.#adopt(page, window) === window).map((page) => this.#state(page));
  }

  /** Takes every page off a window that is closing or reloading; they keep running and show again when laid out. */
  detachWindow(window: BrowserWindow): void {
    for (const page of this.#pages.values()) {
      if (page.attachedTo !== window) continue;
      this.#hide(page);
      page.layout = null;
    }
  }

  /**
   * A window closed (not at Quit). Its pages go where browser-page-homes.ts
   * says: with other windows open, a page a Worker opened or is using moves to
   * another window as a background tab and the person's own pages close with
   * the window; with none open, every page keeps running unseen and joins the
   * next window.
   */
  windowClosed(window: BrowserWindow, windowId?: number): void {
    if (windowId !== undefined) this.#synced.delete(windowId);
    else {
      for (const [id, entry] of this.#synced) if (entry.window === window) this.#synced.delete(id);
    }
    const others = this.#options.windows().filter((other) => other !== window && !other.isDestroyed());
    for (const page of [...this.#pages.values()]) {
      if (page.closed || page.home !== window) continue;
      if (page.attachedTo === window) this.#hide(page);
      page.layout = null;
      const fate = pageFateOnWindowClose({ openedBy: page.openedBy, workerUsing: page.worker !== null || page.agentActs > 0 }, others.length);
      if (fate === "close") {
        this.#destroy(page, { announce: false });
        continue;
      }
      page.home = null;
      if (fate === "move") {
        const next = this.#options.workerWindow(page.worker?.owner ?? page.owner);
        page.home = next && next !== window && !next.isDestroyed() ? next : others[0] ?? null;
        this.#announce(page, false);
      }
    }
  }

  dispose(): void {
    for (const page of [...this.#pages.values()]) this.#destroy(page, { announce: false });
    this.#bubble.close();
    this.#backgroundWindow?.destroy();
    this.#backgroundWindow = null;
    void this.#history.flush().catch((error) => console.warn("Could not save browsing history.", error));
  }

  // ── Pages ─────────────────────────────────────────────────────────────────

  #createPage(pageId: string, url: string, openedBy: BrowserPage["openedBy"], adopt?: WebContentsViewConstructorOptions, owner: string | null = null, home: BrowserWindow | null = null): BrowserPage {
    if (!isBrowserPageId(pageId)) throw new Error("The browser tab id is invalid.");
    if (this.#pages.has(pageId)) throw new Error("That browser tab already exists.");
    const view = new WebContentsView(adopt ?? { webPreferences: this.#webPreferences() });
    view.setBackgroundColor("#ffffff");
    view.setBounds({ x: 0, y: 0, ...defaultPageSize });
    const page: BrowserPage = {
      pageId,
      view,
      frames: new BrowserFrames(view.webContents.debugger),
      dialogs: new BrowserDialogs(view.webContents, () => this.#emit(page)),
      navigation: 0,
      navigationStarted: false,
      requests: new Set(),
      networkChanged: Date.now(),
      openedBy,
      owner: openedBy === "agent" ? owner : null,
      operations: Promise.resolve(),
      favicon: null,
      faviconUrl: null,
      error: null,
      crashed: false,
      layout: null,
      home: home && !home.isDestroyed() ? home : null,
      attachedTo: null,
      console: [],
      monitorReady: null,
      priming: null,
      dropBlankHistory: false,
      debuggerReady: null,
      debuggerIdle: null,
      fullscreen: null,
      announcedAt: 0,
      closed: false,
      permissions: [],
      notice: null,
      lastInputAt: 0,
      blockedPopup: null,
      worker: null,
      workerSteps: new Map(),
      workerLinger: null,
      leaving: null,
      leaveQuestion: null,
      leaveAllowedUntil: 0,
      leftUnconfirmed: false,
      agentActs: 0,
    };
    this.#pages.set(pageId, page);
    if (!adopt) page.priming = view.webContents.loadURL("about:blank").catch(() => undefined).then(() => {
      page.priming = null;
      if (page.closed) return;
      page.navigationStarted = false;
      page.dropBlankHistory = true;
    });
    this.#wire(page);
    void this.#monitor(page).catch(() => undefined).then(() => {
      if (!adopt && url && !page.closed && !page.navigation) void this.#load(page, url);
    });
    return page;
  }

  #webPreferences(): Electron.WebPreferences {
    return {
      session: this.session,
      sandbox: true,
      contextIsolation: true,
      nodeIntegration: false,
      nodeIntegrationInSubFrames: false,
      nodeIntegrationInWorker: false,
      webviewTag: false,
      // Chromium's PDF viewer is plugin-backed.
      plugins: true,
      spellcheck: true,
      safeDialogs: true,
      devTools: true,
    };
  }

  #load(page: BrowserPage, url: string): Promise<void> {
    // What the tab shows (a page, or why one did not load) stays until the new address commits or fails:
    // a load the person stops leaves the tab as it was, never a blank page under the old address.
    // Callers are the address bar, a Worker, a restored tab, or a page-opened
    // tab that was already checked with isPageReachableUrl.
    if (!isBrowserAddress(url)) {
      void this.#openOutside(url);
      return Promise.resolve();
    }
    return page.view.webContents.loadURL(url).catch(() => undefined);
  }

  #wire(page: BrowserPage): void {
    const contents = page.view.webContents;
    const emit = () => this.#emit(page);
    contents.debugger.on("message", (_event, method, params, session) => {
      if (method === "Target.attachedToTarget" && params.targetInfo.type === "iframe") page.frames.attached(params.targetInfo.targetId, params.sessionId, session);
      if (method === "Target.detachedFromTarget") page.frames.detached(params.sessionId);
    });
    contents.on("will-navigate", () => { page.navigation++; });
    contents.on("did-start-loading", () => { if (!page.priming) emit(); });
    contents.on("did-stop-loading", () => { if (!page.priming) emit(); });
    contents.on("will-prevent-unload", (event) => this.#confirmLeaving(page, event));
    contents.on("did-navigate", (_event, url) => {
      if (page.priming) return;
      if (page.dropBlankHistory) {
        page.dropBlankHistory = false;
        contents.navigationHistory.clear();
      }
      page.error = null;
      page.crashed = false;
      page.leaving = null;
      page.leaveQuestion = null;
      // The person's Leave was for the page that has now gone.
      page.leaveAllowedUntil = 0;
      // The icon belongs to the site that set it; another site starts without one.
      if (page.faviconUrl && siteOrigin(page.faviconUrl) !== siteOrigin(url)) { page.favicon = null; page.faviconUrl = null; }
      this.#history.record(url, contents.getTitle());
      emit();
    });
    contents.on("did-navigate-in-page", (_event, url, isMainFrame) => {
      if (!isMainFrame) return;
      this.#history.record(url, contents.getTitle());
      emit();
    });
    // A question belongs to the page that asked it; leaving the page drops it.
    contents.on("did-start-navigation", (event) => {
      if (!event.isMainFrame || page.priming) return;
      if (page.navigationStarted) page.navigation++;
      page.navigationStarted = true;
      if (event.isSameDocument) return;
      page.lastInputAt = 0;
      page.notice = null;
      page.blockedPopup = null;
      this.#dropPermissions(page);
    });
    // Real presses only: these come from the window, never from page script.
    contents.on("input-event", (_event, input) => {
      if (gestureInputTypes.has(input.type)) page.lastInputAt = Date.now();
    });
    contents.on("update-target-url", (_event, url) => this.#hover(page, url));
    // Pinch and Control-scroll ask to zoom; the browser decides how much.
    contents.on("zoom-changed", (_event, direction) => this.command(page.pageId, { type: direction === "in" ? "zoom-in" : "zoom-out" }));
    contents.on("page-title-updated", (_event, title) => {
      this.#history.retitle(contents.getURL(), title);
      emit();
    });
    contents.on("audio-state-changed", emit);
    contents.on("page-favicon-updated", (_event, favicons) => { void this.#updateFavicon(page, favicons[0] ?? null); });
    contents.on("did-fail-load", (_event, code, description, url, isMainFrame) => {
      // -3 is an aborted load, which another navigation replaced.
      if (!isMainFrame || code === -3) return;
      page.error = { code, description, url };
      page.favicon = null;
      page.faviconUrl = null;
      emit();
    });
    contents.on("render-process-gone", () => {
      page.crashed = true;
      page.debuggerReady = null;
      emit();
    });
    contents.on("console-message", (event) => {
      const where = event.sourceId ? ` (${event.sourceId}:${event.lineNumber})` : "";
      pushBounded(page.console, `[${event.level}] ${event.message}${where}`);
    });
    contents.on("found-in-page", (_event, result) => {
      const found: BrowserFindResult = { pageId: page.pageId, matches: result.matches, activeMatch: result.activeMatchOrdinal, final: result.finalUpdate };
      this.#send(page, browserChannels.findResult, found);
    });
    contents.on("enter-html-full-screen", () => this.#enterFullScreen(page));
    contents.on("leave-html-full-screen", () => this.#leaveFullScreen(page));
    contents.on("will-attach-webview", (event) => event.preventDefault());
    contents.on("will-navigate", (event) => this.#guardNavigation(event, contents, event.url, event.initiator ?? event.frame));
    contents.on("will-redirect", (event) => this.#guardNavigation(event, contents, event.url, event.initiator ?? event.frame));
    contents.on("context-menu", (_event, params) => { void this.#contextMenu(page, params); });
    contents.on("before-input-event", (event, input) => {
      if (input.type !== "keyDown") return;
      if (this.#handleKey(page, input)) event.preventDefault();
    });
    contents.setWindowOpenHandler((details) => this.#windowOpen(page, details));
    contents.on("destroyed", () => {
      // The page itself, the Worker, and Electron can all close a view.
      if (this.#pages.get(page.pageId) === page) this.#destroy(page);
    });
  }

  /**
   * Navigations the page itself starts; a web page never reaches a local file.
   * Judged from the frame that started it, so a web frame inside a local page
   * cannot send the page to a file.
   */
  #guardNavigation(event: Electron.Event, contents: WebContents, url: string, initiator: WebFrameMain | null | undefined): void {
    if (isPageReachableUrl(frameAddress(initiator) ?? openerAddress(contents), url)) return;
    event.preventDefault();
    void this.#openOutside(url);
  }

  /** Mail links go to the mail app; other non-web addresses are refused. */
  async #openOutside(url: string): Promise<void> {
    if (!/^mailto:/i.test(url)) return;
    await this.#options.openExternal(url).catch(() => undefined);
  }

  #windowOpen(opener: BrowserPage, details: HandlerDetails): WindowOpenHandlerResponse {
    if (!isPageReachableUrl(openerAddress(opener.view.webContents), details.url) && details.url !== "") {
      void this.#openOutside(details.url);
      return { action: "deny" };
    }
    // A site opens a tab or pop-up only right after a press, unless the person allowed it pop-ups.
    if (!this.#canOpenPopup(opener.view.webContents, opener)) {
      this.#blockPopup(opener, opener.view.webContents, details.url);
      return { action: "deny" };
    }
    const show = details.disposition !== "background-tab";
    return {
      action: "allow",
      createWindow: (options) => {
        const page = this.#createPage(newPageId(this.#pages), details.url, opener.openedBy, options as WebContentsViewConstructorOptions, opener.owner, this.#home(opener));
        page.opener = opener.pageId;
        this.#announce(page, show, details.url);
        return page.view.webContents;
      },
    };
  }

  /** One policy for tabs and pop-up windows; a press is consumed by its first opening. */
  #canOpenPopup(contents: WebContents, input: { lastInputAt: number }): boolean {
    const origin = siteOrigin(contents.getURL());
    if (origin && this.#sitePermissions.get(origin, "popups") === "allow") return true;
    if (!input.lastInputAt || Date.now() - input.lastInputAt > popupGestureMs) return false;
    input.lastInputAt = 0;
    return true;
  }

  /** Pop-up windows use the original tab's bar, retaining the site that actually asked. */
  #blockPopup(page: BrowserPage, contents: WebContents, url: string): void {
    if (page.closed || !url || !isPageReachableUrl(openerAddress(contents), url)) return;
    page.blockedPopup = { url, origin: siteOrigin(contents.getURL()) };
    this.#emit(page);
  }

  /** A new tab: in `home` when given (the window of the page that opened it), else where browser-page-homes.ts puts it. */
  #openTab(url: string, show: boolean, openedBy: BrowserPage["openedBy"], owner: string | null = null, home?: BrowserWindow | null): BrowserPage {
    const page = this.#createPage(newPageId(this.#pages), url, openedBy, undefined, owner, home ?? (openedBy === "agent" ? this.#options.workerWindow(owner) : this.#front()));
    this.#announce(page, show, url);
    return page;
  }

  #announce(page: BrowserPage, show: boolean, url = page.view.webContents.getURL()): void {
    page.announcedAt = Date.now();
    // A page with no window joins one now; with no window open it waits, and the next window to list its tabs gets it.
    if (!this.#home(page)) page.home = page.openedBy === "agent" || page.worker ? this.#options.workerWindow(page.worker?.owner ?? page.owner) : this.#front();
    const command: BrowserOpenTabCommand = {
      pageId: page.pageId,
      url: url || page.view.webContents.getURL(),
      title: page.view.webContents.getTitle() || displayHost(url) || "New Tab",
      show,
    };
    this.#send(page, browserChannels.openTab, command);
  }

  #destroy(page: BrowserPage, options: { announce?: boolean } = {}): void {
    if (page.closed) return;
    page.closed = true;
    page.dialogs.clear();
    this.#dropPermissions(page);
    if (page.debuggerIdle) clearTimeout(page.debuggerIdle);
    if (page.workerLinger) clearTimeout(page.workerLinger);
    this.#pages.delete(page.pageId);
    if (page.fullscreen) this.#leaveFullScreen(page);
    this.#hide(page);
    const contents = page.view.webContents as WebContents | undefined;
    if (contents && !contents.isDestroyed()) contents.close({ waitForBeforeUnload: false });
    if (options.announce !== false) {
      this.#forgetListedTab(page.pageId);
      this.#send(page, browserChannels.closeTab, { pageId: page.pageId });
    }
  }

  // ── Layout ────────────────────────────────────────────────────────────────

  #applyRequest(page: BrowserPage, request: BrowserViewRequest): void {
    if (page.layout && request.sequence < page.layout.sequence) return;
    page.layout = { sequence: request.sequence, bounds: request.bounds, active: request.active, occluded: request.occluded };
    this.#applyLayout(page);
  }

  #applyLayout(page: BrowserPage): void {
    const window = this.#home(page);
    if (page.attachedTo && page.attachedTo !== window) this.#hide(page);
    const layout = page.layout;
    if (!window || window.isDestroyed() || !layout || page.view.webContents.isDestroyed()) {
      this.#hide(page);
      return;
    }
    const content = window.getContentBounds();
    const bounds = page.fullscreen
      ? { x: 0, y: 0, width: content.width, height: content.height }
      : clippedViewBounds(layout.bounds, content, window.webContents.getZoomFactor());
    const visible = (page.fullscreen !== null || (layout.active && !layout.occluded))
      && bounds.width > 0 && bounds.height > 0 && window.isVisible() && !window.isMinimized();
    if (!visible) {
      // The page keeps its last size, so a Worker using it in the background sees the same layout.
      this.#hide(page);
      return;
    }
    this.#unpark(page);
    window.contentView.addChildView(page.view);
    page.attachedTo = window;
    page.view.setBounds(bounds);
    page.view.setVisible(true);
    this.#options.onViewAttached?.(window);
  }

  #hide(page: BrowserPage): void {
    const window = this.#live(page.attachedTo);
    if (page.attachedTo) this.#bubble.hide();
    this.#unpark(page);
    const contents = page.view.webContents as WebContents | undefined;
    const liveContents = contents && !contents.isDestroyed() ? contents : null;
    // Once Electron destroys the page, the containing window may still be
    // key with no focused renderer. Return the keyboard when that happens.
    if (window && (liveContents ? liveContents.isFocused() : BrowserWindow.getFocusedWindow() === window
      && !window.webContents.isDestroyed() && !window.webContents.isFocused())) {
      const returned: BrowserShortcut = { pageId: page.pageId, key: "KeyboardReturned", code: "", metaKey: false, ctrlKey: false, shiftKey: false, altKey: false };
      this.#options.send(window, browserChannels.shortcut, returned);
      this.#focusWindow(page);
    }
    if (liveContents) page.view.setVisible(false);
    window?.contentView.removeChildView(page.view);
    page.attachedTo = null;
    if (page.debuggerReady) this.#park(page);
  }

  /** Linux needs a native parent for trusted mouse presses, even in a background page. */
  #park(page: BrowserPage): void {
    if (process.platform !== "linux" || page.closed || page.attachedTo || this.#backgroundPages.has(page)) return;
    this.#backgroundWindow ??= new BrowserWindow({
      show: false, focusable: false, skipTaskbar: true,
      width: defaultPageSize.width, height: defaultPageSize.height,
      webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false },
    });
    this.#backgroundWindow.webContents.setBackgroundThrottling(false);
    this.#backgroundWindow.contentView.addChildView(page.view);
    page.view.setVisible(true);
    page.view.webContents.setBackgroundThrottling(false);
    this.#backgroundPages.add(page);
  }

  #unpark(page: BrowserPage): void {
    if (!this.#backgroundPages.delete(page)) return;
    if (this.#backgroundWindow && !this.#backgroundWindow.isDestroyed()) this.#backgroundWindow.contentView.removeChildView(page.view);
    page.view.setVisible(false);
    const contents = page.view.webContents as WebContents | undefined;
    if (contents && !contents.isDestroyed()) contents.setBackgroundThrottling(true);
  }

  #enterFullScreen(page: BrowserPage): void {
    const window = this.#home(page);
    if (!window) return;
    page.fullscreen = { restoreWindowFullScreen: !window.isFullScreen() };
    if (!window.isFullScreen()) window.setFullScreen(true);
    this.#applyLayout(page);
    window.once("resize", () => { if (page.fullscreen) this.#applyLayout(page); });
  }

  #leaveFullScreen(page: BrowserPage): void {
    const restore = page.fullscreen?.restoreWindowFullScreen;
    page.fullscreen = null;
    const window = this.#home(page);
    if (restore && window && window.isFullScreen()) {
      // While the window is still on its way out of full screen the page is told it has full screen yet, and it is
      // told nothing more once the window arrives. One more size change then lets the page hear that it left.
      window.once("leave-full-screen", () => this.#afterFullScreen(page));
      window.setFullScreen(false);
    }
    if (!page.closed) this.#applyLayout(page);
  }

  #afterFullScreen(page: BrowserPage): void {
    if (page.closed || page.fullscreen || page.view.webContents.isDestroyed()) return;
    const bounds = page.view.getBounds();
    page.view.setBounds({ ...bounds, height: bounds.height + 1 });
    setTimeout(() => { if (!page.closed && !page.fullscreen) this.#applyLayout(page); }, 50);
  }

  // ── State ─────────────────────────────────────────────────────────────────

  #state(page: BrowserPage): BrowserPageState {
    const contents = page.view.webContents;
    if (contents.isDestroyed()) {
      return { pageId: page.pageId, url: "", title: "", favicon: null, loading: false, canGoBack: false, canGoForward: false, error: null, crashed: true, audible: false, sitePermissions: [], permissionRequest: null, notice: null, muted: false, zoomPercent: 100, blockedPopup: null, worker: null, leaveQuestion: null };
    }
    const origin = siteOrigin(contents.getURL());
    return {
      pageId: page.pageId,
      url: shownUrl(contents),
      title: shownUrl(contents) ? contents.getTitle() : "",
      favicon: page.favicon,
      loading: contents.isLoading(),
      canGoBack: contents.navigationHistory.canGoBack(),
      canGoForward: contents.navigationHistory.canGoForward(),
      error: page.error,
      crashed: page.crashed,
      audible: contents.isCurrentlyAudible(),
      sitePermissions: origin ? this.#sitePermissions.forSite(origin) : [],
      permissionRequest: page.permissions[0]?.request ?? null,
      ...(page.dialogs.current && { dialog: page.dialogs.current }),
      notice: page.notice,
      muted: contents.isAudioMuted(),
      zoomPercent: Math.round(contents.getZoomFactor() * 100),
      blockedPopup: page.blockedPopup,
      worker: page.worker ? { owner: page.worker.owner } : null,
      leaveQuestion: page.leaveQuestion ? { requestId: page.leaveQuestion.requestId } : null,
    };
  }

  #emitAll(): void {
    for (const page of this.#pages.values()) this.#emit(page);
  }

  /** Every page showing this site gets its new settings. */
  #emitSite(origin: string): void {
    for (const page of this.#pages.values()) {
      if (!page.view.webContents.isDestroyed() && siteOrigin(page.view.webContents.getURL()) === origin) this.#emit(page);
    }
  }

  #emit(page: BrowserPage): void {
    if (page.closed) return;
    this.#send(page, browserChannels.state, this.#state(page));
  }

  // ── Windows ───────────────────────────────────────────────────────────────

  #live(window: BrowserWindow | null | undefined): BrowserWindow | null {
    return window && !window.isDestroyed() ? window : null;
  }

  /** The page's window, while it is open. */
  #home(page: BrowserPage): BrowserWindow | null {
    return this.#live(page.home);
  }

  /** The front file manager window, or null when none is open. */
  #front(): BrowserWindow | null {
    return this.#live(this.#options.windows()[0]);
  }

  /** A page's event goes to its own window only; an event with no page (a download it no longer has) to the front window. */
  #send<C extends BrowserEventChannel>(page: BrowserPage | null, channel: C, ...payload: DesktopEventArgs<C>): void {
    const window = page ? this.#home(page) : this.#front();
    if (window) this.#options.send(window, channel, ...payload);
  }

  /** The page's window, giving a page no window has to `window` (a Worker's page to the window showing its Connected Folder). */
  #adopt(page: BrowserPage, window: BrowserWindow): BrowserWindow {
    const home = this.#home(page);
    if (home) return home;
    const worker = page.openedBy === "agent" || page.worker ? this.#live(this.#options.workerWindow(page.worker?.owner ?? page.owner)) : null;
    page.home = worker ?? window;
    return page.home;
  }

  /** A window shows the page now; the window that had it drops its tab. */
  #rehome(page: BrowserPage, window: BrowserWindow): void {
    if (page.home === window) return;
    const previous = this.#home(page);
    this.#hide(page);
    page.home = window;
    page.layout = null;
    if (previous) this.#options.send(previous, browserChannels.closeTab, { pageId: page.pageId });
  }

  #listedIn(window: BrowserWindow | null, pageId: string): boolean {
    return Boolean(window && this.#synced.get(window.id)?.tabs.tabs.some((tab) => tab.pageId === pageId));
  }

  #forgetListedTab(pageId: string, window?: BrowserWindow): void {
    for (const entry of this.#synced.values()) {
      if (window && entry.window !== window) continue;
      entry.tabs = { ...entry.tabs, tabs: entry.tabs.tabs.filter((tab) => tab.pageId !== pageId) };
    }
  }

  /** Every window's listed tabs, front window first, each with the window that lists it. */
  #listedTabs(): Array<{ window: BrowserWindow; tab: BrowserTabsSync["tabs"][number] }> {
    const result: Array<{ window: BrowserWindow; tab: BrowserTabsSync["tabs"][number] }> = [];
    for (const window of this.#options.windows()) {
      if (window.isDestroyed()) continue;
      const entry = this.#synced.get(window.id);
      if (!entry) continue;
      for (const tab of entry.tabs.tabs) result.push({ window, tab });
    }
    return result;
  }

  /** Whether the person can see the page right now, in any window. */
  #viewing(pageId: string): boolean {
    for (const window of this.#options.windows()) {
      if (!window.isDestroyed() && this.#synced.get(window.id)?.tabs.viewingPageId === pageId) return true;
    }
    return false;
  }

  async #updateFavicon(page: BrowserPage, url: string | null): Promise<void> {
    if (url === page.faviconUrl) return;
    page.faviconUrl = url;
    let favicon: string | null = null;
    if (url && /^(https?|data):/i.test(url)) {
      try {
        favicon = /^data:/i.test(url) ? (url.length <= 200_000 && /^data:image\//i.test(url) ? url : null) : await this.#fetchImage(url);
      } catch {
        favicon = null;
      }
    }
    if (page.closed || page.faviconUrl !== url) return;
    page.favicon = favicon;
    this.#emit(page);
  }

  async #fetchImage(url: string): Promise<string | null> {
    const response = await this.session.fetch(url, { signal: AbortSignal.timeout(8_000) });
    const type = response.headers.get("content-type")?.split(";")[0]?.trim().toLowerCase() ?? "";
    const maxBytes = 150_000;
    const body = response.body;
    if (!body) return null;
    if (!response.ok || !type.startsWith("image/") || Number(response.headers.get("content-length")) > maxBytes) {
      void body.cancel().catch(() => {});
      return null;
    }

    const reader = body.getReader();
    const chunks: Uint8Array[] = [];
    let length = 0;
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        length += value.byteLength;
        if (length > maxBytes) {
          void reader.cancel().catch(() => {});
          return null;
        }
        chunks.push(value);
      }
    } finally {
      reader.releaseLock();
    }
    return length ? `data:${type};base64,${Buffer.concat(chunks, length).toString("base64")}` : null;
  }

  // ── Session ───────────────────────────────────────────────────────────────

  #configureSession(session: Session): void {
    session.setUserAgent(browserUserAgent(this.#options.userAgentProduct));
    session.setPermissionRequestHandler((contents, permission, callback, details) => {
      void this.#requestPermission(contents, permission, details).then(callback, () => callback(false));
    });
    session.setPermissionCheckHandler((_contents, permission, requestingOrigin, details) => {
      if (silentPermissions.has(permission)) return true;
      const kinds = permissionKinds(permission, details.mediaType === "video" || details.mediaType === "audio" ? [details.mediaType] : []);
      const origin = siteOrigin(requestingOrigin || details.requestingUrl || "");
      return Boolean(origin && kinds.length && kinds.every((kind) => this.#sitePermissions.get(origin, kind) === "allow"));
    });
    // Screen sharing goes through the macOS picker (macOS 15 and later), where the person chooses what to share.
    session.setDisplayMediaRequestHandler((_request, callback) => callback({}), { useSystemPicker: true });
    session.on("will-download", (_event, item, contents) => {
      const directory = this.#options.downloadsPath();
      const page = contents && this.#pageForContentsId(contents.id);
      const record: BrowserDownloadRecord | null = page ? {
        id: randomBytes(8).toString("hex"), tab: page.pageId, url: item.getURL(),
        filename: item.getFilename(), state: "progressing", receivedBytes: item.getReceivedBytes(),
        totalBytes: item.getTotalBytes(), path: null,
      } : null;
      if (record) {
        this.#downloadRecords.set(record.id, record);
        // Keep recent finished downloads; an active transfer is never forgotten.
        for (const [id, entry] of this.#downloadRecords) {
          if (this.#downloadRecords.size <= 200) break;
          if (entry.state !== "progressing") this.#downloadRecords.delete(id);
        }
      }
      let staged;
      try {
        staged = stageBrowserDownload(directory, item.getFilename());
        item.setSavePath(staged.path);
      } catch {
        void staged?.discard();
        if (record) record.state = "interrupted";
        item.cancel();
        this.#send(page ?? null, browserChannels.download, { filename: item.getFilename(), path: directory, state: "interrupted" } satisfies BrowserDownload);
        return;
      }
      item.on("updated", () => {
        if (!record) return;
        record.receivedBytes = item.getReceivedBytes();
        record.totalBytes = item.getTotalBytes();
      });
      item.once("done", async (_doneEvent, state) => {
        let path = directory;
        try {
          if (state === "completed") path = await staged.publish();
        } catch {
          state = "interrupted";
        } finally { await staged.discard(); }
        if (state === "completed") this.#downloads.add(path);
        if (record) {
          record.state = state;
          record.receivedBytes = item.getReceivedBytes();
          record.totalBytes = item.getTotalBytes();
          record.path = state === "completed" ? path : null;
        }
        const download: BrowserDownload = { filename: item.getFilename(), path, state };
        this.#send(page ?? null, browserChannels.download, download);
      });
    });
    session.webRequest.onBeforeRequest((details, next) => {
      const page = details.webContentsId === undefined ? null : this.#pageForContentsId(details.webContentsId);
      if (page) {
        page.requests.add(details.id);
        page.networkChanged = Date.now();
      }
      next({});
    });
    const finished = (details: { webContentsId?: number; id: number }) => {
      const page = details.webContentsId === undefined ? null : this.#pageForContentsId(details.webContentsId);
      if (page?.requests.delete(details.id)) page.networkChanged = Date.now();
    };
    session.webRequest.onCompleted((details) => {
      finished(details);
      if (details.statusCode < 400 || details.webContentsId === undefined) return;
      const page = this.#pageForContentsId(details.webContentsId);
      if (page) pushBounded(page.console, `[network] ${details.statusCode} ${details.method} ${details.url}`);
    });
    session.webRequest.onErrorOccurred((details) => {
      finished(details);
      if (details.webContentsId === undefined || details.error === "net::ERR_ABORTED") return;
      const page = this.#pageForContentsId(details.webContentsId);
      if (page) pushBounded(page.console, `[network] ${details.error} ${details.method} ${details.url}`);
    });
  }

  // ── Site permissions ──────────────────────────────────────────────────────

  async #requestPermission(contents: WebContents, permission: string, details: Electron.PermissionRequest | Electron.MediaAccessPermissionRequest): Promise<boolean> {
    if (silentPermissions.has(permission)) return true;
    const mediaTypes = "mediaTypes" in details && Array.isArray(details.mediaTypes) ? details.mediaTypes : [];
    const kinds = permissionKinds(permission, mediaTypes);
    const origin = siteOrigin(("securityOrigin" in details && details.securityOrigin) || details.requestingUrl || "");
    if (!kinds.length || !origin) return false;
    const saved = kinds.map((kind) => this.#sitePermissions.get(origin, kind));
    if (saved.includes("block")) return false;
    const page = this.#pageForContentsId(contents.id);
    if (saved.every((decision) => decision === "allow")) return await this.#systemAllows(kinds, page);
    const decision = page ? await this.#askOnPage(page, origin, kinds) : await this.#askInDialog(contents, origin, kinds);
    if (!decision) return false;
    await this.#sitePermissions.set(origin, kinds, decision).catch((error: Error) => {
      if (page) page.notice = { kind: kinds[0]!, text: error.message };
    });
    this.#emitSite(origin);
    return decision === "allow" && await this.#systemAllows(kinds, page);
  }

  /** The question shows above the page in its tab; the person may be looking at another tab. */
  #askOnPage(page: BrowserPage, origin: string, kinds: BrowserSitePermission[]): Promise<BrowserSiteDecision | null> {
    return new Promise((resolve) => {
      const request: BrowserPermissionRequest = { requestId: randomBytes(8).toString("hex"), origin, kinds };
      page.permissions.push({ request, resolve });
      this.#emit(page);
    });
  }

  /** A pop-up window has no tab to ask in, so it asks with a dialog over that window. */
  async #askInDialog(contents: WebContents, origin: string, kinds: BrowserSitePermission[]): Promise<BrowserSiteDecision | null> {
    const window = BrowserWindow.fromWebContents(contents);
    const options = {
      type: "question" as const,
      buttons: ["Allow", "Block"],
      defaultId: 0,
      cancelId: 1,
      message: `${displayHost(origin) || origin} wants to ${browserPermissionPhrase(kinds)}.`,
    };
    const result = window && !window.isDestroyed() ? await dialog.showMessageBox(window, options) : await dialog.showMessageBox(options);
    return result.response === 0 ? "allow" : "block";
  }

  /**
   * A script may wait on something only the person can allow. The person may
   * not be there, or no window may show the page, so the wait is bounded: once
   * a question has stood unanswered this long, the Worker is told who has to
   * answer instead of waiting on. The question stays for the person.
   */
  async #unlessAsking<T>(page: BrowserPage, work: Promise<T>): Promise<T> {
    let askedAt = 0;
    let timer: ReturnType<typeof setInterval> | undefined;
    const waiting = new Promise<never>((_resolve, reject) => {
      timer = setInterval(() => {
        if (page.dialogs.current) {
          reject(new Error(`Page dialog (${page.dialogs.current.type}): ${page.dialogs.current.message}. Use browser_dialog to accept or dismiss it.`));
          return;
        }
        const first = page.permissions[0];
        if (!first) { askedAt = 0; return; }
        askedAt ||= Date.now();
        if (Date.now() - askedAt < (this.#options.questionWaitMs ?? questionWaitMs)) return;
        reject(new Error(`The script has not finished: the page is waiting for the person to let it ${browserPermissionPhrase(first.request.kinds)}. Only the person can answer; tell them it is waiting in the tab.`));
      }, 250);
    });
    try {
      return await Promise.race([work, waiting]);
    } finally {
      clearInterval(timer);
      work.catch(() => undefined);
    }
  }

  #dropPermissions(page: BrowserPage): void {
    if (!page.permissions.length) return;
    for (const entry of page.permissions.splice(0)) entry.resolve(null);
    this.#emit(page);
  }

  /** macOS keeps its own camera and microphone switches; ask once, and say so when they are off. */
  async #systemAllows(kinds: BrowserSitePermission[], page: BrowserPage | null): Promise<boolean> {
    if (process.platform !== "darwin") return true;
    for (const kind of kinds) {
      // macOS asks for location itself, from the usage string the packaged app declares. A build without one
      // (unpackaged development) can never be granted it, and the site would wait without an answer.
      if (kind === "location" && !this.#options.declaresLocationUse) {
        if (page) {
          page.notice = { kind, text: "macOS keeps location off for this development build. The installed AmpleFile can ask for it." };
          this.#emit(page);
        }
        return false;
      }
      if (kind !== "camera" && kind !== "microphone") continue;
      const status = systemPreferences.getMediaAccessStatus(kind);
      if (status === "granted") continue;
      if (status === "not-determined" && await systemPreferences.askForMediaAccess(kind)) continue;
      if (page) {
        const device = kind === "camera" ? "camera" : "microphone";
        page.notice = { kind, text: `macOS has the ${device} turned off for AmpleFile. Turn it on in System Settings, then reload the page.` };
        this.#emit(page);
      }
      return false;
    }
    return true;
  }

  async #openPrivacySettings(kind: BrowserSitePermission): Promise<void> {
    if (process.platform !== "darwin") return;
    const pane = kind === "camera" ? "Privacy_Camera" : kind === "microphone" ? "Privacy_Microphone" : kind === "location" ? "Privacy_LocationServices" : null;
    if (pane) await shell.openExternal(`x-apple.systempreferences:com.apple.preference.security?${pane}`).catch(() => undefined);
  }

  // ── Print, PDF, and the link under the pointer ────────────────────────────

  #print(page: BrowserPage): void {
    const contents = page.view.webContents;
    if (!contents.isDestroyed()) contents.print({}, () => undefined);
  }

  /** Saves the page as a PDF where the person chooses, offering Downloads; it then shows like a download. */
  async #savePdf(page: BrowserPage): Promise<void> {
    const contents = page.view.webContents;
    if (contents.isDestroyed()) return;
    const window = page.attachedTo ?? this.#home(page) ?? this.#front();
    const name = `${safeFileName(contents.getTitle() || displayHost(contents.getURL()) || "page")}.pdf`;
    const options = { defaultPath: availableDownloadPath(this.#options.downloadsPath(), name), filters: [{ name: "PDF", extensions: ["pdf"] }] };
    const choice = window && !window.isDestroyed() ? await dialog.showSaveDialog(window, options) : await dialog.showSaveDialog(options);
    if (choice.canceled || !choice.filePath || contents.isDestroyed()) return;
    const temporary = `${choice.filePath}.${randomBytes(8).toString("hex")}.tmp`;
    try {
      await writeFile(temporary, await contents.printToPDF({ printBackground: true }), { flag: "wx" });
      await rename(temporary, choice.filePath);
      this.#downloads.add(choice.filePath);
      this.#send(page, browserChannels.download, { filename: choice.filePath.split(/[\\/]/).pop() ?? name, path: choice.filePath, state: "completed" } satisfies BrowserDownload);
    } catch {
      this.#send(page, browserChannels.download, { filename: name, path: choice.filePath, state: "interrupted" } satisfies BrowserDownload);
    } finally { await rm(temporary, { force: true }).catch(() => undefined); }
  }

  /** The address of the link under the pointer, over the page in front. */
  #hover(page: BrowserPage, url: string): void {
    const window = page.attachedTo;
    if (!url || !window || window.isDestroyed() || page.closed) {
      this.#bubble.hideSoon();
      return;
    }
    const content = window.getContentBounds();
    const cursor = screen.getCursorScreenPoint();
    this.#bubble.show(window, page.view.getBounds(), bubbleText(url), { x: cursor.x - content.x, y: cursor.y - content.y });
  }

  // ── The Worker marker ─────────────────────────────────────────────────────

  /** Marks the page as used by a Worker while a step runs, so the person sees it and can stop that Chat. */
  async #using<T>(page: BrowserPage, owner: string | undefined, step: () => Promise<T>): Promise<T> {
    page.leftUnconfirmed = false;
    if (!owner) return await step();
    if (page.workerLinger) clearTimeout(page.workerLinger);
    page.workerLinger = null;
    // Insertion order follows the most recently started Chat, including repeated calls.
    const count = page.workerSteps.get(owner) ?? 0;
    page.workerSteps.delete(owner);
    page.workerSteps.set(owner, count + 1);
    if (page.worker?.owner !== owner) {
      page.worker = { owner };
      this.#emit(page);
    }
    try {
      return await step();
    } finally {
      const remaining = (page.workerSteps.get(owner) ?? 1) - 1;
      if (remaining) page.workerSteps.set(owner, remaining);
      else page.workerSteps.delete(owner);
      const activeOwner = [...page.workerSteps.keys()].at(-1);
      if (activeOwner && page.worker?.owner !== activeOwner) {
        page.worker = { owner: activeOwner };
        this.#emit(page);
      } else if (!activeOwner && !page.closed) {
        page.workerLinger = setTimeout(() => {
          page.workerLinger = null;
          page.worker = null;
          this.#emit(page);
        }, workerLingerMs);
        page.workerLinger.unref?.();
      }
    }
  }

  #pageForContentsId(id: number): BrowserPage | null {
    for (const page of this.#pages.values()) if (!page.view.webContents.isDestroyed() && page.view.webContents.id === id) return page;
    return null;
  }

  // ── Context menu and keys ─────────────────────────────────────────────────

  #copyText(text: string): void {
    clipboard.writeText(text);
    this.#options.onCopied?.();
  }

  async #contextMenu(page: BrowserPage, params: ContextMenuParams): Promise<void> {
    const contents = page.view.webContents;
    // macOS often leaves Electron's suggestions empty; ask the system spell checker, as Chrome's menu does.
    const suggestions = params.misspelledWord && !params.dictionarySuggestions.length
      ? await macSpellingGuesses(params.misspelledWord)
      : params.dictionarySuggestions.slice(0, 5);
    if (contents.isDestroyed() || page.closed) return;
    const template: MenuItemConstructorOptions[] = [];
    // The link and image addresses come from the frame the menu was opened
    // in, so they follow that frame's reach, not the top page's.
    const menuFrameAddress = params.frameURL || contents.getURL();
    if (params.linkURL && isPageReachableUrl(menuFrameAddress, params.linkURL)) {
      template.push(
        { label: "Open Link in New Tab", click: () => { this.#openTab(params.linkURL, false, "person", null, this.#home(page)); } },
        { label: "Open Link in Your Web Browser", click: () => { void this.#options.openExternal(params.linkURL).catch(() => undefined); } },
        { label: "Copy Link Address", click: () => this.#copyText(params.linkURL) },
        { type: "separator" },
      );
    }
    if (params.mediaType === "image" && params.srcURL) {
      template.push(
        ...(isPageReachableUrl(menuFrameAddress, params.srcURL) ? [{ label: "Open Image in New Tab", click: () => { this.#openTab(params.srcURL, false, "person", null, this.#home(page)); } }] : []),
        { label: "Copy Image", click: () => { contents.copyImageAt(params.x, params.y); this.#options.onCopyingImage?.(); } },
        { label: "Copy Image Address", click: () => this.#copyText(params.srcURL) },
        { type: "separator" },
      );
    }
    if (params.misspelledWord) {
      const word = params.misspelledWord;
      template.push(
        ...suggestions.map((suggestion) => ({ label: suggestion, click: () => contents.replaceMisspelling(suggestion) })),
        ...(suggestions.length ? [] : [{ label: "No Guesses Found", enabled: false }]),
        { label: "Add to Dictionary", click: () => { this.session.addWordToSpellCheckerDictionary(word); } },
        { type: "separator" },
      );
    }
    if (params.isEditable) {
      template.push(
        { label: "Undo", enabled: params.editFlags.canUndo, click: () => contents.undo() },
        { label: "Redo", enabled: params.editFlags.canRedo, click: () => contents.redo() },
        { type: "separator" },
        { label: "Cut", enabled: params.editFlags.canCut, click: () => contents.cut() },
        { label: "Copy", enabled: params.editFlags.canCopy, click: () => contents.copy() },
        { label: "Paste", enabled: params.editFlags.canPaste, click: () => contents.paste() },
        { label: "Select All", enabled: params.editFlags.canSelectAll, click: () => contents.selectAll() },
        { type: "separator" },
      );
    } else if (params.selectionText.trim()) {
      const selection = params.selectionText.trim();
      const shown = selection.length > 30 ? `${selection.slice(0, 29)}…` : selection;
      template.push(
        { label: "Copy", click: () => contents.copy() },
        { label: `Search Google for “${shown}”`, click: () => { this.#openTab(`${browserSearchUrl}${encodeURIComponent(selection)}`, true, "person", null, this.#home(page)); } },
        { type: "separator" },
      );
    }
    if (!params.linkURL && !params.isEditable && !params.selectionText.trim()) {
      template.push(
        { label: "Back", enabled: contents.navigationHistory.canGoBack(), click: () => contents.navigationHistory.goBack() },
        { label: "Forward", enabled: contents.navigationHistory.canGoForward(), click: () => contents.navigationHistory.goForward() },
        { label: "Reload", click: () => contents.reload() },
        { type: "separator" },
        { label: "Print…", click: () => this.#print(page) },
        { label: "Save as PDF…", click: () => { void this.#savePdf(page); } },
        { type: "separator" },
      );
    }
    template.push({ label: "Inspect", click: () => contents.inspectElement(params.x, params.y) });
    const window = page.attachedTo ?? this.#home(page);
    Menu.buildFromTemplate(template).popup(window && !window.isDestroyed() ? { window } : {});
  }

  /** Browser keys while the page has focus. True when the key is handled here and must not reach the page. */
  #handleKey(page: BrowserPage, input: Electron.Input): boolean {
    const command = process.platform === "darwin" ? input.meta : input.control;
    const key = input.key.toLowerCase();
    const contents = page.view.webContents;
    if (command && !input.alt) {
      if (key === "r") {
        this.#leave(page, "person", () => { if (input.shift) contents.reloadIgnoringCache(); else contents.reload(); });
        return true;
      }
      if (key === "[" && !input.shift) { if (contents.navigationHistory.canGoBack()) this.#leave(page, "person", () => contents.navigationHistory.goBack()); return true; }
      if (key === "]" && !input.shift) { if (contents.navigationHistory.canGoForward()) this.#leave(page, "person", () => contents.navigationHistory.goForward()); return true; }
      if (key === "=" || key === "+") { this.command(page.pageId, { type: "zoom-in" }); return true; }
      if (key === "-") { this.command(page.pageId, { type: "zoom-out" }); return true; }
      if (key === "0") { this.command(page.pageId, { type: "zoom-reset" }); return true; }
      if (key === "p" && !input.shift) { this.#print(page); return true; }
      // Close Tab closes this page's tab: sent to the window with the page it came from, never to whichever tab the menu would pick.
      if ((key === "l" || key === "f" || key === "t" || key === "w") && !input.shift) return this.#forwardKey(page, input);
      // Cmd/Ctrl+Shift+T reopens the last closed browser tab, which the tab strip remembers.
      if (key === "t" && input.shift) return this.#forwardKey(page, input);
      if (/^[1-9]$/.test(key) && !input.shift) return this.#forwardKey(page, input);
    }
    if (input.control && !input.meta && !input.alt && key === "tab") return this.#forwardKey(page, input);
    return false;
  }

  #forwardKey(page: BrowserPage, input: Electron.Input): true {
    const shortcut: BrowserShortcut = {
      pageId: page.pageId,
      key: input.key,
      code: input.code,
      metaKey: input.meta,
      ctrlKey: input.control,
      shiftKey: input.shift,
      altKey: input.alt,
    };
    this.#send(page, browserChannels.shortcut, shortcut);
    // The key is the window's to act on (its address field, its find field, its
    // tabs), so the keyboard goes back to the window; left in the page, what the
    // person types next would land in the page's own fields.
    this.#focusWindow(page);
    return true;
  }

  /**
   * Hands the keyboard from a page back to the window that shows it. Only
   * inside the window the person is working in: a window behind another app
   * is never brought forward. The window is told first (the key, or
   * `KeyboardReturned` when the page was taken away) and given a moment to
   * move its own focus, because the window would otherwise give the keyboard
   * to whatever field last had it, which can be a Chat's message box.
   */
  #focusWindow(page: BrowserPage): void {
    const window = page.attachedTo ?? this.#home(page);
    if (!window || window.isDestroyed() || BrowserWindow.getFocusedWindow() !== window) return;
    setTimeout(() => {
      if (!window.isDestroyed() && !window.webContents.isDestroyed() && BrowserWindow.getFocusedWindow() === window) window.webContents.focus();
    }, keyboardReturnMs);
  }

  // ── Worker operations ─────────────────────────────────────────────────────

  #createToolHost(): BrowserToolHost {
    const operations: BrowserToolHost = {
      tabs: async signal => { signal?.throwIfAborted(); return this.#tabSummaries(); },
      open: async ({ url, show, signal, owner, marker }) => {
        const address = browserAddressFor(url);
        if (!address || !isBrowserAddress(address)) throw new Error(`"${url}" is not a web address this browser can open.`);
        signal?.throwIfAborted();
        const page = this.#createPage(newPageId(this.#pages), "", "agent", undefined, owner, this.#options.workerWindow(owner ?? null));
        this.#announce(page, show === true, address);
        return await this.#using(page, marker ?? owner, async () => {
          await abortable(this.#monitor(page), signal);
          signal?.throwIfAborted();
          if (page.navigation || page.closed) throw new Error("The tab changed before the address loaded.");
          this.#leave(page, "agent", () => { void this.#load(page, address); });
          await this.#waitForNavigation(page, signal);
          return this.#summary(page);
        });
      },
      navigate: async ({ tab, to, signal }) => {
        const page = await this.#agentPage(tab, signal);
        return await this.#exclusive(page, signal, async signal => {
          const contents = page.view.webContents;
          const target = to.trim().toLowerCase();
          page.leftUnconfirmed = false;
          if (target === "back") {
            if (!contents.navigationHistory.canGoBack()) throw new Error("This tab has no earlier page.");
            this.#leave(page, "agent", () => contents.navigationHistory.goBack());
          } else if (target === "forward") {
            if (!contents.navigationHistory.canGoForward()) throw new Error("This tab has no later page.");
            this.#leave(page, "agent", () => contents.navigationHistory.goForward());
          } else if (target === "reload") {
            page.error = null;
            this.#leave(page, "agent", () => contents.reload());
          } else {
            const address = browserAddressFor(to);
            if (!address || !isBrowserAddress(address)) throw new Error(`"${to}" is not a web address this browser can open.`);
            this.#leave(page, "agent", () => { void this.#load(page, address); });
          }
          await this.#waitForNavigation(page, signal);
          return this.#summary(page);
        });
      },
      read: async ({ tab, mode, find, offset, frame, page: firstPage, signal }) => {
        const page = await this.#agentPage(tab, signal);
        await abortable(this.#debugger(page), signal);
        const frames = await abortable(page.frames.list(), signal);
        const selected = frame ? frames.find(item => item.id === frame) : frames[0];
        if (!selected) throw new Error("That frame is gone. Read the tab again.");
        const root = selected === frames[0];
        let text: string;
        if (mode === "pdf" || (mode === "text" && selected.mimeType === "application/pdf")) {
          text = await abortable(readBrowserPdf(page.view.webContents, selected, firstPage ?? 1, signal), signal);
          if ((await abortable(page.frames.frame(selected.id), signal)).loaderId !== selected.loaderId) throw new Error("The PDF changed during this read. Read the tab again.");
        } else if (mode === "text") {
          text = String(await abortable(page.frames.evaluate(selected, "document.body?.innerText ?? ''"), signal)).trim();
        } else {
          text = await abortable(page.frames.structure(selected, root), signal);
        }
        if (find?.trim()) text = findInSnapshot(text, find);
        if (root && frames.length > 1 && mode !== "pdf") text += "\n" + frames.slice(1).map(item => `Frame ${item.id} · ${item.url}`).join("\n");
        const start = Math.max(0, Math.min(offset ?? 0, text.length));
        const end = Math.min(text.length, start + readChunkLength);
        return { tab: this.#summary(page), text: text.slice(start, end), total: text.length, nextOffset: end < text.length ? end : null };
      },
      screenshot: async ({ tab, ref, fullPage, signal }) => {
        const page = await this.#agentPage(tab, signal);
        const contents = page.view.webContents;
        const cdp = await abortable(this.#debugger(page), signal);
        const viewport = await abortable(this.#viewport(page), signal);
        let image: NativeImage;
        if (fullPage) {
          const metrics = await abortable(cdp.sendCommand("Page.getLayoutMetrics"), signal) as { cssContentSize?: { width: number; height: number } };
          const width = Math.max(1, Math.ceil(metrics.cssContentSize?.width ?? viewport.width));
          const height = Math.max(1, Math.min(fullPageMaxHeight, Math.ceil(metrics.cssContentSize?.height ?? viewport.height)));
          if (process.platform === "linux" && this.#backgroundPages.has(page)) {
            const bounds = page.view.getBounds();
            try {
              // Only the hidden native view changes size; the person's window stays put.
              page.view.setBounds({ ...bounds, width, height });
              await abortable(Promise.race([
                contents.executeJavaScriptInIsolatedWorld(isolatedWorldId, [{ code: "new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))" }]),
                delay(2_000),
              ]), signal);
              image = await this.#captureFrame(contents, signal);
            } finally {
              if (!page.closed && !contents.isDestroyed()) {
                page.view.setBounds(bounds);
                if (page.attachedTo) this.#applyLayout(page);
              }
            }
          } else {
            const shot = await abortable(cdp.sendCommand("Page.captureScreenshot", { format: "png", captureBeyondViewport: true, clip: { x: 0, y: 0, width, height, scale: 1 } }), signal) as { data: string };
            image = nativeImage.createFromBuffer(Buffer.from(shot.data, "base64"));
          }
          image = image.resize({ width });
        } else if (ref) {
          const box = await abortable(this.#elementBox(page, ref, true, signal), signal);
          const rect = {
            x: Math.max(0, Math.floor(box.x)),
            y: Math.max(0, Math.floor(box.y)),
            width: Math.max(1, Math.min(Math.ceil(box.width), viewport.width)),
            height: Math.max(1, Math.min(Math.ceil(box.height), viewport.height)),
          };
          // Recent Linux Chromium can leave a subrectangle capture of a hidden
          // native view pending forever. Capture the frame, then crop its pixels.
          image = process.platform === "linux"
            ? (await this.#captureFrame(contents, signal)).crop(rect)
            : await abortable(contents.capturePage(rect, { stayHidden: true, stayAwake: true }), signal);
          image = image.resize({ width: rect.width });
        } else {
          image = await this.#captureFrame(contents, signal);
          image = image.resize({ width: viewport.width });
        }
        this.#touch(page);
        const size = image.getSize();
        if (image.isEmpty() || !size.width || !size.height) throw new Error("The page could not be captured. Try again after it finishes loading.");
        return { tab: this.#summary(page), data: image.toJPEG(82).toString("base64"), mimeType: "image/jpeg", width: size.width, height: size.height };
      },
      click: async ({ tab, ref, x, y, double, button = "left", modifiers = [], signal }) => {
        const page = await this.#agentPage(tab, signal);
        return await this.#exclusive(page, signal, async signal => {
          const cdp = await abortable(this.#debugger(page), signal);
          const point = ref ? await this.#elementCenter(page, ref, true, signal) : pointFrom(x, y);
          const before = ref ? await this.#elementState(page, ref, signal) : "";
          const bits = { Alt: 1, Control: 2, Meta: 4, Shift: 8 };
          const held = modifiers.reduce((value, key) => value | bits[key], 0);
          const action = await this.#observeAction(page, signal, async () => {
            if (ref) await abortable(page.frames.hit(ref, point), signal);
            // Linux Chromium can send input to the previous surface while a new out-of-process
            // frame is being composited. Address the verified frame’s own target directly.
            const session = process.platform === "linux" && ref ? (await page.frames.node(ref)).session : undefined;
            const offset = session ? await page.frames.offset(session) : { x: 0, y: 0 };
            const target = { x: point.x - offset.x, y: point.y - offset.y };
            signal?.throwIfAborted();
            await cdp.sendCommand("Input.dispatchMouseEvent", { type: "mouseMoved", ...target, modifiers: held }, session);
            for (let count = 1; count <= (double ? 2 : 1); count += 1) {
              if (ref) await abortable(page.frames.hit(ref, point), signal);
              // Stop during the move, or between two clicks, presses nothing more.
              signal?.throwIfAborted();
              await cdp.sendCommand("Input.dispatchMouseEvent", { type: "mousePressed", ...target, button, modifiers: held, clickCount: count }, session);
              // A pressed button is always released, even after Stop, so the page is never left mid-click.
              await cdp.sendCommand("Input.dispatchMouseEvent", { type: "mouseReleased", ...target, button, modifiers: held, clickCount: count }, session);
            }
          });
          if (ref && before && !action.navigated && !page.dialogs.current) {
            const after = await abortable(this.#elementState(page, ref, signal).catch(() => ""), signal);
            if (after && after !== before) action.effect = `Target state changed from ${before} to ${after}.`;
          }
          return action;
        });
      },
      hover: async ({ tab, ref, x, y, signal }) => {
        const page = await this.#agentPage(tab, signal);
        return await this.#exclusive(page, signal, async signal => {
          const cdp = await abortable(this.#debugger(page), signal);
          const point = ref ? await this.#elementCenter(page, ref, true, signal) : pointFrom(x, y);
          return await this.#observeAction(page, signal, async () => {
            signal?.throwIfAborted();
            await cdp.sendCommand("Input.dispatchMouseEvent", { type: "mouseMoved", ...point });
          }, false);
        });
      },
      drag: async ({ tab, from, to, signal }) => {
        const page = await this.#agentPage(tab, signal);
        return await this.#exclusive(page, signal, async signal => {
          const cdp = await abortable(this.#debugger(page), signal);
          const target = async (value: BrowserTarget) => value.ref ? this.#elementCenter(page, value.ref, false, signal) : pointFrom(value.x, value.y);
          const start = await target(from);
          const end = await target(to);
          const viewport = await abortable(this.#viewport(page), signal);
          for (const point of [start, end]) {
            if (point.x >= viewport.width || point.y >= viewport.height) throw new Error("Both drag targets must be visible in the viewport. Scroll and read the page first.");
          }
          return await this.#observeAction(page, signal, () => this.#drag(cdp, start, end, signal, async side => {
            const ref = side === "from" ? from.ref : to.ref;
            if (ref) await abortable(page.frames.hit(ref, side === "from" ? start : end), signal);
          }));
        });
      },
      upload: async ({ tab, ref, paths, signal }) => {
        signal?.throwIfAborted();
        if (paths.length > 100) throw new Error("Attach at most 100 files at once.");
        for (const path of paths) {
          signal?.throwIfAborted();
          if (!isAbsolute(path)) throw new Error("File uploads need absolute paths.");
          if (!(await stat(path)).isFile()) throw new Error(`The upload path is not a file: ${path}`);
        }
        const page = await this.#agentPage(tab, signal);
        return await this.#exclusive(page, signal, async signal => {
          await abortable(this.#debugger(page), signal);
          const { id: backendNodeId, send } = await abortable(page.frames.node(ref), signal);
          const described = await abortable(send("DOM.describeNode", { backendNodeId }), signal).catch(() => { throw staleRef(ref); });
          const attributes = described.node?.attributes as string[] | undefined;
          const pairs = new Map<string, string>();
          for (let index = 0; index < (attributes?.length ?? 0); index += 2) pairs.set(attributes![index]!, attributes![index + 1]!);
          const attribute = (name: string) => pairs.get(name);
          if (described.node?.nodeName !== "INPUT" || attribute("type")?.toLowerCase() !== "file") throw new Error("Use the ref of a file upload field from browser_read.");
          if (attribute("disabled") !== undefined) throw new Error("That file upload field is disabled.");
          if (attribute("webkitdirectory") !== undefined) throw new Error("Folder upload fields are not supported; choose a file upload field.");
          if (paths.length > 1 && attribute("multiple") === undefined) throw new Error("That field accepts only one file.");
          return await this.#observeAction(page, signal, async () => {
            signal?.throwIfAborted();
            if (paths.length) {
              await send("DOM.setFileInputFiles", { backendNodeId, files: paths });
            } else {
              // Chromium can leave the previous FileList in place for an empty
              // setFileInputFiles call. Emptying a file input's value is permitted.
              const objectId = await abortable(this.#resolve(page, ref), signal);
              signal?.throwIfAborted();
              await send("Runtime.callFunctionOn", { objectId, functionDeclaration: "function() { this.value = ''; this.dispatchEvent(new Event('input', { bubbles: true })); this.dispatchEvent(new Event('change', { bubbles: true })); }" });
            }
          });
        });
      },
      downloads: async ({ tab, seconds = 0, signal }) => {
        const page = await this.#agentPage(tab, signal);
        const deadline = Date.now() + Math.min(60, Math.max(0, seconds)) * 1_000;
        const records = () => [...this.#downloadRecords.values()].filter((entry) => entry.tab === tab);
        while (records().some((entry) => entry.state === "progressing") && Date.now() < deadline) {
          signal?.throwIfAborted();
          await abortable(delay(100), signal);
        }
        signal?.throwIfAborted();
        return { tab: this.#summary(page), downloads: records().slice(-50).reverse().map((entry) => ({ ...entry })) };
      },
      type: async ({ tab, ref, text, clear, submit, signal }) => {
        const page = await this.#agentPage(tab, signal);
        // Focus, selection, and insertion belong together: another Chat's typing waits its turn.
        return await this.#exclusive(page, signal, async signal => {
          const cdp = await abortable(this.#debugger(page), signal);
          return await this.#observeAction(page, signal, async () => {
            if (ref) {
              const { id: backendNodeId, send } = await abortable(page.frames.node(ref), signal);
              const described = await abortable(send("DOM.describeNode", { backendNodeId }), signal).catch(() => { throw staleRef(ref); }) as { node?: { nodeName?: string } };
              if (described.node?.nodeName === "SELECT") {
                const object = await abortable(this.#resolve(page, ref), signal);
                signal?.throwIfAborted();
                const chosen = await send("Runtime.callFunctionOn", { objectId: object, functionDeclaration: chooseOptionFunction, arguments: [{ value: text }], returnByValue: true }) as { result?: { value?: unknown } };
                if (typeof chosen.result?.value !== "string") throw new Error(`No option in that list matches "${text}". Read the page to see its options.`);
                return;
              }
              signal?.throwIfAborted();
              await send("DOM.scrollIntoViewIfNeeded", { backendNodeId }).catch(() => undefined);
              signal?.throwIfAborted();
              await send("DOM.focus", { backendNodeId }).catch(async () => {
                const point = await this.#elementCenter(page, ref, true, signal);
                signal?.throwIfAborted();
                await cdp.sendCommand("Input.dispatchMouseEvent", { type: "mousePressed", x: point.x, y: point.y, button: "left", clickCount: 1 });
                await cdp.sendCommand("Input.dispatchMouseEvent", { type: "mouseReleased", x: point.x, y: point.y, button: "left", clickCount: 1 });
              });
            }
            if (clear ?? Boolean(ref)) {
              signal?.throwIfAborted();
              if (ref) {
                const { send } = await abortable(page.frames.node(ref), signal);
                const objectId = await abortable(this.#resolve(page, ref), signal);
                signal?.throwIfAborted();
                await send("Runtime.callFunctionOn", { objectId, functionDeclaration: selectElementContents });
              } else await cdp.sendCommand("Runtime.evaluate", { expression: `(${selectElementContents}).call(document.activeElement)` });
              if (!text) await this.#press(cdp, parseBrowserKeys("Backspace"), signal);
            }
            signal?.throwIfAborted();
            if (text) await cdp.sendCommand("Input.insertText", { text });
            if (submit) await this.#press(cdp, parseBrowserKeys("Enter"), signal);
          });
        });
      },
      press: async ({ tab, ref, keys, signal }) => {
        const presses = parseBrowserKeys(keys);
        const page = await this.#agentPage(tab, signal);
        return await this.#exclusive(page, signal, async signal => {
          const cdp = await abortable(this.#debugger(page), signal);
          return await this.#observeAction(page, signal, async () => {
            if (ref) {
              signal?.throwIfAborted();
              const { id, send } = await abortable(page.frames.node(ref), signal);
              signal?.throwIfAborted();
              await send("DOM.focus", { backendNodeId: id }).catch(() => { throw staleRef(ref); });
            }
            await this.#press(cdp, presses, signal);
          });
        });
      },
      scroll: async ({ tab, ref, x, y, direction, amount, signal }) => {
        const page = await this.#agentPage(tab, signal);
        return await this.#exclusive(page, signal, async signal => {
          const cdp = await abortable(this.#debugger(page), signal);
          if (ref && !direction && amount === undefined) {
            signal?.throwIfAborted();
            const { id, send } = await abortable(page.frames.node(ref), signal);
            signal?.throwIfAborted();
            await send("DOM.scrollIntoViewIfNeeded", { backendNodeId: id }).catch(() => { throw staleRef(ref); });
          } else {
            const viewport = await abortable(this.#viewport(page), signal);
            const point = ref ? await this.#elementCenter(page, ref, true, signal) : x !== undefined || y !== undefined ? pointFrom(x, y) : { x: Math.round(viewport.width / 2), y: Math.round(viewport.height / 2) };
            const screens = typeof amount === "number" && Number.isFinite(amount) && amount > 0 ? amount : 1;
            const along = direction === "left" || direction === "right" ? viewport.width : viewport.height;
            const distance = Math.round(along * 0.8 * screens) * (direction === "up" || direction === "left" ? -1 : 1);
            const horizontal = direction === "left" || direction === "right";
            signal?.throwIfAborted();
            await cdp.sendCommand("Input.dispatchMouseEvent", { type: "mouseMoved", ...point });
            signal?.throwIfAborted();
            await cdp.sendCommand("Input.dispatchMouseEvent", {
              type: "mouseWheel",
              ...point,
              deltaX: horizontal ? distance : 0,
              deltaY: horizontal ? 0 : distance,
            });
            // Wheel dispatch is queued by Chromium's compositor. Wait for its
            // frames before returning a page a caller can inspect, even when hidden.
            await abortable(Promise.race([
              cdp.sendCommand("Runtime.evaluate", { expression: "new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))", awaitPromise: true }),
              delay(2_000),
            ]), signal);
          }
          this.#touch(page);
          return { tab: this.#summary(page), navigated: false };
        });
      },
      // A script may await a page event or navigation, so it cannot hold the input
      // queue. Scripts can mutate the page; prefer the queued tools for input.
      evaluate: async ({ tab, script, signal }) => {
        const timeout = AbortSignal.timeout(navigationTimeoutMs);
        const until = signal ? AbortSignal.any([timeout, signal]) : timeout;
        const page = await this.#agentPage(tab, until);
        const cdp = await abortable(this.#debugger(page), until);
        until.throwIfAborted();
        const evaluation = cdp.sendCommand("Runtime.evaluate", { timeout: navigationTimeoutMs, expression: script, awaitPromise: true, returnByValue: true, userGesture: true }) as Promise<{
          result?: { type?: string; value?: unknown; description?: string };
          exceptionDetails?: { text?: string; exception?: { description?: string } };
        }>;
        // A script can leave the page too; while it runs, leaving is the Worker's doing.
        page.agentActs += 1;
        const outcome = await this.#unlessAsking(page, abortable(evaluation, until)).then(value => {
          until.throwIfAborted();
          return value;
        }).catch(error => {
          const reason = timeout.aborted && page.permissions.length
            ? "The page is waiting for a site permission. Only the person can answer it in the tab."
            : error instanceof Error ? error.message : String(error);
          throw new Error(`The script was dispatched. Its outcome is uncertain. ${reason}`);
        }).finally(() => { page.agentActs -= 1; });
        this.#touch(page);
        if (outcome.exceptionDetails) throw new Error(`The script failed: ${outcome.exceptionDetails.exception?.description ?? outcome.exceptionDetails.text ?? "unknown error"}`);
        const value = outcome.result?.value;
        const result = value === undefined ? (outcome.result?.description ?? outcome.result?.type ?? "undefined") : typeof value === "string" ? value : JSON.stringify(value, null, 2) ?? String(value);
        return { tab: this.#summary(page), result };
      },
      dialog: async ({ tab, accept, promptText, signal }) => {
        const page = await this.#agentPage(tab, signal);
        signal?.throwIfAborted();
        const dialog = page.dialogs.current;
        if (!dialog) throw new Error("This tab has no page dialog.");
        page.dialogs.answer(dialog.id, accept, promptText);
        return this.#summary(page);
      },
      wait: async ({ tab, text, seconds, signal, frame, selector, ref, state }) => {
        const page = await this.#agentPage(tab, signal);
        const timeout = AbortSignal.timeout(Math.max(1, Math.min(60_000, Math.round(seconds * 1_000))));
        const until = signal ? AbortSignal.any([timeout, signal]) : timeout;
        const targeted = Boolean(text || selector || ref || state);
        try {
          do {
            until.throwIfAborted();
            if (page.closed) throw new Error("That browser tab closed.");
            if (state === "network-idle") {
              if (!page.view.webContents.isLoading() && !page.requests.size && Date.now() - page.networkChanged >= 500) break;
            } else if (!targeted) {
              if (!page.view.webContents.isLoading()) break;
            } else {
              await abortable(this.#debugger(page), until);
              if (await abortable(this.#waitCondition(page, { frame, text, ref, selector, state }), until)) break;
            }
            await abortable(delay(100), until);
          } while (true);
          return { tab: this.#summary(page), found: targeted ? true : null };
        } catch (error) {
          signal?.throwIfAborted();
          if (!timeout.aborted) throw error;
          return { tab: this.#summary(page), found: targeted ? false : null };
        }
      },
      console: async ({ tab, signal }) => {
        const page = await this.#agentPage(tab, signal);
        signal?.throwIfAborted();
        return { tab: this.#summary(page), entries: [...page.console] };
      },
      close: async ({ tab, owner, signal }) => {
        const page = await this.#agentPage(tab, signal);
        if (page.openedBy !== "agent") throw new Error("That tab is the person's. Close only tabs you opened.");
        if (!owner || page.owner !== owner) throw new Error("Another Chat opened that tab. Close only tabs this Chat opened.");
        signal?.throwIfAborted();
        // The action runs as called. The page is given the chance to say it wanted confirming first, so the result can say so.
        const contents = page.view.webContents;
        if (!contents.isDestroyed() && !page.crashed) {
          page.leftUnconfirmed = false;
          page.leaving = { by: "agent", redo: () => undefined, at: Date.now() };
          contents.close({ waitForBeforeUnload: true });
          const deadline = Date.now() + closeGraceMs;
          while (!page.closed && !contents.isDestroyed() && Date.now() < deadline) {
            await abortable(delay(25), signal);
          }
        }
        signal?.throwIfAborted();
        const leftUnconfirmed = page.leftUnconfirmed;
        this.#destroy(page);
        return leftUnconfirmed ? { leftUnconfirmed: true } : {};
      },
    };
    // Every step a Chat's Worker takes in a page marks the page as in use by that Chat.
    const marked = <Input extends { tab: string; owner?: string; marker?: string; signal?: AbortSignal }, Result>(operation: (input: Input) => Promise<Result>) => async (input: Input): Promise<Result> => {
      if (!input.owner) return await operation(input);
      const page = await this.#agentPage(input.tab, input.signal);
      return await this.#using(page, input.marker ?? input.owner, () => operation(input));
    };
    return {
      ...operations,
      navigate: marked(operations.navigate),
      read: marked(operations.read),
      screenshot: marked(operations.screenshot),
      click: marked(operations.click),
      hover: marked(operations.hover),
      drag: marked(operations.drag),
      upload: marked(operations.upload),
      downloads: marked(operations.downloads),
      type: marked(operations.type),
      press: marked(operations.press),
      scroll: marked(operations.scroll),
      evaluate: marked(operations.evaluate),
      wait: marked(operations.wait),
      console: marked(operations.console),
      dialog: marked(operations.dialog),
    };
  }

  #tabSummaries(): BrowserTabSummary[] {
    const result: BrowserTabSummary[] = [];
    const seen = new Set<string>();
    for (const { tab } of this.#listedTabs()) {
      if (seen.has(tab.pageId)) continue;
      seen.add(tab.pageId);
      const page = this.#pages.get(tab.pageId);
      result.push(page ? this.#summary(page) : { tab: tab.pageId, url: tab.url, title: tab.title, loading: false, viewing: this.#viewing(tab.pageId) });
    }
    for (const page of this.#pages.values()) if (!seen.has(page.pageId) && !page.closed) result.push(this.#summary(page));
    return result;
  }

  #summary(page: BrowserPage): BrowserTabSummary {
    // Said once, in the first result after the Worker's action left the page.
    const leftUnconfirmed = page.leftUnconfirmed;
    page.leftUnconfirmed = false;
    const contents = page.view.webContents;
    const destroyed = contents.isDestroyed();
    return {
      tab: page.pageId,
      ...(page.opener && { opener: page.opener }),
      ...(page.dialogs.current ? { dialog: { type: page.dialogs.current.type, message: page.dialogs.current.message } } : {}),
      url: destroyed ? "" : shownUrl(contents),
      title: destroyed || !shownUrl(contents) ? "" : contents.getTitle(),
      loading: destroyed ? false : contents.isLoading(),
      viewing: this.#viewing(page.pageId),
      ...(page.error ? { error: `${page.error.description || "The page did not load"} (${page.error.url})` } : {}),
      ...(page.crashed ? { error: "The page stopped unexpectedly. Reload it to try again." } : {}),
      ...(page.permissions[0] ? { asking: `The page is waiting for the person to let it ${browserPermissionPhrase(page.permissions[0].request.kinds)}.` } : {}),
      ...(leftUnconfirmed ? { leftUnconfirmed: true } : {}),
    };
  }

  /** A tab a Worker named: a live page, or a restored tab that loads now. */
  async #agentPage(tab: string, signal?: AbortSignal): Promise<BrowserPage> {
    signal?.throwIfAborted();
    const pageId = tab.trim();
    const live = this.#pages.get(pageId);
    if (live && !live.closed && !live.view.webContents.isDestroyed()) return live;
    const listed = this.#listedTabs().find((item) => item.tab.pageId === pageId);
    const restored = listed?.tab;
    if (restored && restored.url && isBrowserAddress(restored.url)) {
      const page = this.#createPage(pageId, "", "person", undefined, null, listed.window);
      this.#leave(page, "agent", () => { void this.#load(page, restored.url); });
      await this.#waitForNavigation(page, signal);
      return page;
    }
    throw new Error(`There is no browser tab "${tab}". Use browser_tabs to see the open tabs, or browser_open to open one.`);
  }

  /** Keep page-dialog and embedded-target events available even between Chat turns. */
  #monitor(page: BrowserPage): Promise<void> {
    if (page.monitorReady) return page.monitorReady;
    const cdp = page.view.webContents.debugger;
    page.monitorReady = (async () => {
      await page.priming;
      // Attaching to a page that closed meanwhile brings Electron down.
      if (page.closed || page.view.webContents.isDestroyed()) throw new Error("That browser tab closed.");
      if (!cdp.isAttached()) cdp.attach("1.3");
      cdp.once("detach", () => {
        page.monitorReady = null;
        page.debuggerReady = null;
        this.#unpark(page);
        page.frames = new BrowserFrames(cdp);
      });
      await Promise.all([cdp.sendCommand("Page.enable"), page.frames.listen(), enablePagePrompts(cdp)]);
    })().catch(error => { page.monitorReady = null; throw error; });
    return page.monitorReady;
  }

  async #debugger(page: BrowserPage): Promise<Debugger> {
    this.#touch(page);
    this.#park(page);
    if (page.debuggerReady) return await page.debuggerReady;
    page.debuggerReady = (async () => {
      await this.#monitor(page);
      const cdp = page.view.webContents.debugger;
      // A background page then renders and takes input as if it were in front.
      await cdp.sendCommand("Emulation.setFocusEmulationEnabled", { enabled: true });
      await cdp.sendCommand("DOM.enable");
      return cdp;
    })();
    try {
      return await page.debuggerReady;
    } catch (error) {
      page.debuggerReady = null;
      throw new Error(`The page could not be controlled: ${error instanceof Error ? error.message : String(error)}`);
    }
  }

  /** Keeps a page awake while a Worker uses it, and lets it rest after a quiet spell. */
  #touch(page: BrowserPage): void {
    if (page.debuggerIdle) clearTimeout(page.debuggerIdle);
    page.debuggerIdle = setTimeout(() => {
      page.debuggerIdle = null;
      const contents = page.view.webContents;
      if (!contents.isDestroyed() && contents.debugger.isAttached()) {
        void contents.debugger.sendCommand("Emulation.setFocusEmulationEnabled", { enabled: false }).catch(() => undefined);
        void contents.debugger.sendCommand("DOM.disable").catch(() => undefined);
      }
      page.debuggerReady = null;
      this.#unpark(page);
    }, agentIdleDetachMs);
    page.debuggerIdle.unref?.();
  }

  #stopNavigation(page: BrowserPage, navigation: number): void {
    if (page.navigation !== navigation || page.view.webContents.isDestroyed()) return;
    page.leaving = null;
    page.view.webContents.stop();
    this.#emit(page);
  }

  async #waitForNavigation(page: BrowserPage, signal?: AbortSignal) {
    const navigation = page.navigation;
    // loadURL and the history methods may begin before or after returning. A
    // subsequent host navigation invalidates the generation synchronously;
    // renderer navigation invalidates it through will-navigate.
    const stop = () => this.#stopNavigation(page, navigation);
    signal?.addEventListener("abort", stop, { once: true });
    try {
      if (signal?.aborted) { stop(); signal.throwIfAborted(); }
      await abortable(delay(50), signal);
      await this.#waitForLoad(page, signal, navigationTimeoutMs, navigation);
    } finally {
      signal?.removeEventListener("abort", stop);
    }
  }

  async #waitCondition(page: BrowserPage, input: { frame?: string; ref?: string; selector?: string; text?: string; state?: string }) {
    const condition = `function(el) {
      if (!el?.isConnected) return false;
      if (${JSON.stringify(input.state)} === "enabled") return !el.matches(":disabled, [aria-disabled=true]") && !el.closest("[inert], [aria-disabled=true]");
      if (${JSON.stringify(input.state)} === "visible") return el.checkVisibility({ visibilityProperty: true, opacityProperty: true }) && el.getClientRects().length > 0;
      return true;
    }`;
    if (input.ref) {
      const { send } = await page.frames.node(input.ref);
      const objectId = await this.#resolve(page, input.ref).catch(() => null);
      if (!objectId) return false;
      try {
        return (await send("Runtime.callFunctionOn", { objectId, functionDeclaration: `function() { return (${condition})(this); }`, returnByValue: true })).result.value;
      } finally { void send("Runtime.releaseObject", { objectId }).catch(() => undefined); }
    }
    const frame = await page.frames.frame(input.frame);
    return page.frames.evaluate(frame, input.selector
      ? `(${condition})(document.querySelector(${JSON.stringify(input.selector)}))`
      : `(document.body?.innerText || "").toLowerCase().includes(${JSON.stringify(input.text?.toLowerCase())})`);
  }

  async #elementState(page: BrowserPage, ref: string, signal?: AbortSignal): Promise<string> {
    const { id, send } = await abortable(page.frames.node(ref), signal);
    const tree = await abortable(send("Accessibility.getPartialAXTree", { backendNodeId: id, fetchRelatives: false }).catch(() => null), signal);
    const state = (tree?.nodes?.[0]?.properties ?? []).filter((p: {name: string}) => ["focused", "checked", "expanded", "pressed", "selected"].includes(p.name));
    return state.map((p: {name: string; value: {value: unknown}}) => `${p.name}=${p.value.value}`).join(", ") || "no active state";
  }

  async #waitForLoad(page: BrowserPage, signal: AbortSignal | undefined, timeoutMs = navigationTimeoutMs, navigation?: number): Promise<void> {
    const contents = page.view.webContents;
    const deadline = Date.now() + timeoutMs;
    while (!contents.isDestroyed() && contents.isLoading() && !page.dialogs.current && Date.now() < deadline && (navigation === undefined || navigation === page.navigation)) {
      signal?.throwIfAborted();
      await abortable(delay(100), signal);
    }
    signal?.throwIfAborted();
    if (navigation !== undefined && navigation !== page.navigation) throw new Error("Another navigation replaced this load. Read the tab to see its current page.");
    this.#touch(page);
  }

  /**
   * One Worker operation at a time on a page: two Chats typing at once would
   * otherwise move focus under each other. An operation waits for the one
   * before it to finish; Stop while waiting gives up the turn without acting.
   */
  async #exclusive<T>(page: BrowserPage, signal: AbortSignal | undefined, operation: (signal: AbortSignal) => Promise<T>): Promise<T> {
    const previous = page.operations;
    const modal = new AbortController();
    const scope = signal ? AbortSignal.any([signal, modal.signal]) : modal.signal;
    const cdp = page.view.webContents.debugger;
    const onDialog = (_event: Electron.Event, method: string, params: { type?: string; message?: string }) => {
      if (method === "Page.javascriptDialogOpening" && params.type !== "beforeunload") {
        modal.abort(new Error(`Page dialog (${params.type}): ${params.message}. Use browser_dialog to accept or dismiss it, then check the page.`));
      }
    };
    const run = previous.then(async () => {
      scope.throwIfAborted();
      if (page.dialogs.current) throw new Error(`The page is asking "${page.dialogs.current.message}". Answer it with browser_dialog.`);
      page.agentActs++;
      try { return await operation(scope); }
      finally { page.agentActs--; }
    });
    // A modal can hold an input acknowledgement. Return its message immediately,
    // and leave this page's input queue behind the outstanding button/key release.
    page.operations = run.then(() => undefined, () => undefined);
    cdp.on("message", onDialog);
    try {
      await abortable(previous, scope);
      return await abortable(run, scope);
    } finally { cdp.removeListener("message", onDialog); }
  }

  /** Runs an input action and reports whether it led to a new page. */
  async #observeAction(page: BrowserPage, signal: AbortSignal | undefined, action: () => Promise<void>, gesture = true): Promise<BrowserActionResult> {
    const contents = page.view.webContents;
    const before = { url: contents.getURL(), index: contents.navigationHistory.getActiveIndex() };
    // Stop before any input reaches the page; an action already sent is not taken back.
    signal?.throwIfAborted();
    // A Worker's click or key counts as a press, so a link it opens in a new tab is not blocked.
    if (gesture) page.lastInputAt = Date.now();
    // Claim only a renderer navigation seen during input dispatch. The window's
    // address bar never emits will-navigate. A subsequent navigation changes the generation.
    let navigation: number | undefined;
    const started = () => { navigation ??= page.navigation; };
    const stop = () => {
      contents.removeListener("will-navigate", started);
      if (navigation !== undefined) this.#stopNavigation(page, navigation);
    };
    contents.once("will-navigate", started);
    signal?.addEventListener("abort", stop, { once: true });
    try {
      await action();
      contents.removeListener("will-navigate", started);
      await abortable(delay(300), signal);
      await this.#waitForLoad(page, signal, actionSettleMs);
      const navigated = !contents.isDestroyed()
        && (contents.getURL() !== before.url || contents.navigationHistory.getActiveIndex() !== before.index);
      return { tab: this.#summary(page), navigated };
    } finally {
      contents.removeListener("will-navigate", started);
      signal?.removeEventListener("abort", stop);
    }
  }

  async #press(cdp: Debugger, presses: BrowserKeyPress[], signal?: AbortSignal): Promise<void> {
    for (const press of presses) {
      signal?.throwIfAborted();
      const base = { key: press.key, code: press.code, windowsVirtualKeyCode: press.keyCode, nativeVirtualKeyCode: press.keyCode, modifiers: press.modifiers };
      await cdp.sendCommand("Input.dispatchKeyEvent", {
        ...base,
        type: press.text ? "keyDown" : "rawKeyDown",
        ...(press.text ? { text: press.text, unmodifiedText: press.text } : {}),
        ...(press.commands ? { commands: press.commands } : {}),
      });
      await cdp.sendCommand("Input.dispatchKeyEvent", { ...base, type: "keyUp" });
    }
  }

  /** Real pointer drags, including Chromium's native HTML drag-and-drop path. */
  async #drag(cdp: Debugger, start: { x: number; y: number }, end: { x: number; y: number }, signal: AbortSignal | undefined, check: (side: "from" | "to") => Promise<void>): Promise<void> {
    let data: Record<string, unknown> | null = null;
    let pressed = false;
    let dropped = false;
    let point = start;
    const intercept = (_event: Electron.Event, method: string, params: { data?: Record<string, unknown> }) => {
      if (method === "Input.dragIntercepted" && params.data) data = params.data;
    };
    cdp.on("message", intercept);
    try {
      signal?.throwIfAborted();
      await cdp.sendCommand("Input.setInterceptDrags", { enabled: true });
      signal?.throwIfAborted();
      await cdp.sendCommand("Input.dispatchMouseEvent", { type: "mouseMoved", ...start });
      signal?.throwIfAborted();
      await check("from");
      signal?.throwIfAborted();
      await cdp.sendCommand("Input.dispatchMouseEvent", { type: "mousePressed", ...start, button: "left", buttons: 1, clickCount: 1 });
      pressed = true;
      for (let step = 1; step <= 12; step += 1) {
        signal?.throwIfAborted();
        if (step === 12) await check("to");
        signal?.throwIfAborted();
        point = { x: start.x + (end.x - start.x) * step / 12, y: start.y + (end.y - start.y) * step / 12 };
        await cdp.sendCommand("Input.dispatchMouseEvent", { type: "mouseMoved", ...point, button: "left", buttons: 1 });
        await abortable(delay(16), signal);
        if (data) break;
      }
      if (data) {
        for (const type of ["dragEnter", "dragOver", "drop"]) {
          signal?.throwIfAborted();
          await check("to");
          signal?.throwIfAborted();
          await cdp.sendCommand("Input.dispatchDragEvent", { type, ...end, data });
        }
        dropped = true;
        point = end;
      }
    } finally {
      // Release even after Stop; cancel an unfinished native drag before letting go.
      if (!dropped) await cdp.sendCommand("Input.cancelDragging").catch(() => undefined);
      if (pressed) await cdp.sendCommand("Input.dispatchMouseEvent", { type: "mouseReleased", ...point, button: "left", buttons: 0, clickCount: 1 }).catch(() => undefined);
      await cdp.sendCommand("Input.setInterceptDrags", { enabled: false }).catch(() => undefined);
      cdp.removeListener("message", intercept);
    }
  }

  async #captureFrame(contents: WebContents, signal?: AbortSignal): Promise<NativeImage> {
    signal?.throwIfAborted();
    const capture = contents.capturePage(undefined, { stayHidden: process.platform !== "linux", stayAwake: true });
    // A previous hidden-view capture can consume the last compositor frame.
    // Request a repaint after installing the copy request so a second capture
    // does not depend on unrelated page damage or logging timing.
    if (process.platform === "linux") contents.invalidate();
    let timeout: ReturnType<typeof setTimeout> | undefined;
    try {
      return await abortable(Promise.race([capture, new Promise<never>((_, reject) => {
        timeout = setTimeout(() => reject(new Error("The browser did not produce a screenshot within 10 seconds.")), 10_000);
      })]), signal);
    } finally { if (timeout) clearTimeout(timeout); }
  }

  async #viewport(page: BrowserPage): Promise<{ width: number; height: number }> {
    const size = await page.view.webContents.executeJavaScriptInIsolatedWorld(isolatedWorldId, [{ code: "[innerWidth, innerHeight]" }]).catch(() => null);
    if (Array.isArray(size) && typeof size[0] === "number" && typeof size[1] === "number" && size[0] > 0 && size[1] > 0) return { width: size[0], height: size[1] };
    const bounds = page.view.getBounds();
    return { width: bounds.width || defaultPageSize.width, height: bounds.height || defaultPageSize.height };
  }

  async #resolve(page: BrowserPage, ref: string): Promise<string> {
    const { id, send } = await page.frames.node(ref);
    const resolved = await send("DOM.resolveNode", { backendNodeId: id }).catch(() => { throw staleRef(ref); }) as { object?: { objectId?: string } };
    if (!resolved.object?.objectId) throw staleRef(ref);
    return resolved.object.objectId;
  }

  async #elementCenter(page: BrowserPage, ref: string, scroll = true, signal?: AbortSignal): Promise<{ x: number; y: number }> {
    const box = await abortable(this.#elementBox(page, ref, scroll, signal), signal);
    const viewport = await abortable(this.#viewport(page), signal);
    const left = Math.max(0, box.x), top = Math.max(0, box.y);
    const right = Math.min(viewport.width, box.x + box.width), bottom = Math.min(viewport.height, box.y + box.height);
    if (right <= left || bottom <= top) throw new Error(`The element ${ref} is outside the viewport. Scroll to it first.`);
    const point = { x: Math.round((left + right) / 2), y: Math.round((top + bottom) / 2) };
    await abortable(page.frames.hit(ref, point), signal);
    return point;
  }

  /** The element's box in the viewport, after scrolling it into view. */
  async #elementBox(page: BrowserPage, ref: string, scroll = true, signal?: AbortSignal): Promise<{ x: number; y: number; width: number; height: number }> {
    await abortable(this.#debugger(page), signal);
    const { id: backendNodeId, send, session } = await page.frames.node(ref);
    signal?.throwIfAborted();
    if (scroll) await send("DOM.scrollIntoViewIfNeeded", { backendNodeId }).catch(() => { throw staleRef(ref); });
    const quads = await send("DOM.getContentQuads", { backendNodeId }).catch(() => { throw staleRef(ref); }) as { quads?: number[][] };
    for (const quad of quads.quads ?? []) {
      if (quad.length < 8) continue;
      const xs = [quad[0]!, quad[2]!, quad[4]!, quad[6]!];
      const ys = [quad[1]!, quad[3]!, quad[5]!, quad[7]!];
      const x = Math.min(...xs);
      const y = Math.min(...ys);
      const width = Math.max(...xs) - x;
      const height = Math.max(...ys) - y;
      if (width >= 1 && height >= 1) {
        const offset = await page.frames.offset(session);
        return { x: x + offset.x, y: y + offset.y, width, height };
      }
    }
    throw new Error(`The element ${ref} is not visible on the page, so it cannot be clicked. Read the page again, or scroll to it.`);
  }
}

// ── Helpers ─────────────────────────────────────────────────────────────────

/** A short, unused page id. */
export function newPageId(pages: ReadonlyMap<string, unknown>): string {
  for (;;) {
    const id = randomBytes(6).toString("base64url").toLowerCase().replace(/[^a-z0-9]/g, "").slice(0, 8);
    if (id.length >= 6 && !pages.has(id)) return id;
  }
}

export function parseBrowserViewRequest(value: unknown): BrowserViewRequest {
  const record = objectRecord(value, "The browser view request is invalid.");
  const bounds = objectRecord(record.bounds, "The browser view bounds are invalid.");
  const numbers = [bounds.x, bounds.y, bounds.width, bounds.height];
  if (!numbers.every((item) => typeof item === "number" && Number.isFinite(item) && Math.abs(item) < 100_000)) throw new Error("The browser view bounds are invalid.");
  if (!isBrowserPageId(record.pageId)) throw new Error("The browser tab id is invalid.");
  if (typeof record.url !== "string" || record.url.length > 32_768) throw new Error("The browser address is invalid.");
  if (typeof record.sequence !== "number" || !Number.isSafeInteger(record.sequence) || record.sequence < 0) throw new Error("The browser view sequence is invalid.");
  return {
    pageId: record.pageId,
    url: record.url && isBrowserAddress(record.url) ? record.url : "",
    sequence: record.sequence,
    bounds: { x: bounds.x as number, y: bounds.y as number, width: Math.max(0, bounds.width as number), height: Math.max(0, bounds.height as number) },
    active: record.active === true,
    occluded: record.occluded === true,
  };
}

export function parseBrowserTabsSync(value: unknown): BrowserTabsSync {
  const record = objectRecord(value, "The browser tab list is invalid.");
  if (!Array.isArray(record.tabs) || record.tabs.length > 1_000) throw new Error("The browser tab list is invalid.");
  const tabs = record.tabs.map((item) => {
    const tab = objectRecord(item, "The browser tab list is invalid.");
    if (!isBrowserPageId(tab.pageId) || typeof tab.url !== "string" || typeof tab.title !== "string") throw new Error("The browser tab list is invalid.");
    return { pageId: tab.pageId, url: tab.url.slice(0, 32_768), title: tab.title.slice(0, 1_000) };
  });
  const viewingPageId = isBrowserPageId(record.viewingPageId) ? record.viewingPageId : null;
  return { tabs, viewingPageId };
}

export function parseBrowserCommand(value: unknown): BrowserCommand {
  const record = objectRecord(value, "The browser command is invalid.");
  if (record.type === "find") {
    if (typeof record.text !== "string" || record.text.length > 1_000) throw new Error("The text to find is invalid.");
    return { type: "find", text: record.text, forward: record.forward !== false, newSearch: record.newSearch === true };
  }
  if (record.type === "forget-permission" || record.type === "open-privacy-settings") {
    const kind = browserSitePermissions.find((item) => item === record.kind);
    if (!kind) throw new Error("The site permission is invalid.");
    return { type: record.type, kind };
  }
  if (record.type === "answer-dialog") {
    if (typeof record.id !== "string" || typeof record.accept !== "boolean" || (record.promptText !== undefined && typeof record.promptText !== "string")) throw new Error("The page dialog answer is invalid.");
    return { type: "answer-dialog", id: record.id, accept: record.accept, ...(typeof record.promptText === "string" && { promptText: record.promptText }) };
  }
  if (record.type === "mute") {
    if (typeof record.muted !== "boolean") throw new Error("The browser command is invalid.");
    return { type: "mute", muted: record.muted };
  }
  const simple = ["back", "forward", "reload", "stop", "focus", "stop-find", "inspect", "zoom-in", "zoom-out", "zoom-reset", "dismiss-notice", "print", "save-pdf", "open-blocked-popup", "allow-popups", "dismiss-blocked-popup", "leave-page", "stay-on-page"] as const;
  const type = simple.find((item) => item === record.type);
  if (!type) throw new Error("The browser command is invalid.");
  return { type };
}

function objectRecord(value: unknown, message: string): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error(message);
  return value as Record<string, unknown>;
}

function clippedViewBounds(bounds: Rectangle, contentBounds: Rectangle, zoomFactor: number): Rectangle {
  const scale = Number.isFinite(zoomFactor) && zoomFactor > 0 ? zoomFactor : 1;
  const x = Math.max(0, Math.round(bounds.x * scale));
  const y = Math.max(0, Math.round(bounds.y * scale));
  const right = Math.min(contentBounds.width, Math.round((bounds.x + bounds.width) * scale));
  const bottom = Math.min(contentBounds.height, Math.round((bounds.y + bounds.height) * scale));
  return { x, y, width: Math.max(0, right - x), height: Math.max(0, bottom - y) };
}

function displayHost(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return "";
  }
}

function pushBounded(list: string[], entry: string): void {
  list.push(entry.length > 2_000 ? `${entry.slice(0, 1_999)}…` : entry);
  if (list.length > consoleLimit) list.splice(0, list.length - consoleLimit);
}

function staleRef(ref: string): Error {
  return new Error(`The element ${ref} is no longer on the page. Read the page again for current refs.`);
}

function pointFrom(x: number | undefined, y: number | undefined): { x: number; y: number } {
  if (typeof x !== "number" || typeof y !== "number" || !Number.isFinite(x) || !Number.isFinite(y) || x < 0 || y < 0) {
    throw new Error("Give an element ref from browser_read, or both x and y in page pixels from a screenshot.");
  }
  return { x, y };
}

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function abortable<T>(promise: Promise<T>, signal: AbortSignal | undefined): Promise<T> {
  if (!signal) return await promise;
  return await new Promise<T>((resolve, reject) => {
    const onAbort = () => reject(signal.reason instanceof Error ? signal.reason : new Error("Stopped."));
    if (signal.aborted) onAbort();
    else signal.addEventListener("abort", onAbort, { once: true });
    promise.then(resolve, reject).finally(() => signal.removeEventListener("abort", onAbort));
  });
}

/** Chooses the option whose value or visible label matches, the way a person picks from a list. */
const chooseOptionFunction = `function (wanted) {
  const target = String(wanted).trim().toLowerCase();
  const options = Array.from(this.options);
  const option = options.find((item) => item.value.toLowerCase() === target)
    || options.find((item) => item.label.trim().toLowerCase() === target)
    || options.find((item) => item.label.trim().toLowerCase().includes(target));
  if (!option) return null;
  this.value = option.value;
  this.dispatchEvent(new Event("input", { bubbles: true }));
  this.dispatchEvent(new Event("change", { bubbles: true }));
  return option.label;
}`;

/** Selects what is in the focused field, so typing replaces it. */
const selectElementContents = `function() {
  const element = this;
  if (!element) return false;
  if (typeof element.select === "function") { element.select(); return true; }
  if (element.isContentEditable) { const range = document.createRange(); range.selectNodeContents(element); const selection = getSelection(); selection.removeAllRanges(); selection.addRange(range); return true; }
  return false;
}`;

/** A frame's address, or null once it is gone. */
function frameAddress(frame: WebFrameMain | null | undefined): string | null {
  try {
    return frame && !frame.isDestroyed() ? frame.url || null : null;
  } catch {
    return null;
  }
}

/** What a page-supplied target is judged from when Electron names no frame. */
function openerAddress(contents: WebContents): string {
  const pageUrl = contents.getURL();
  try {
    return browserOpenerAddress(pageUrl, contents.mainFrame.framesInSubtree.map((frame) => frameAddress(frame) ?? ""));
  } catch {
    return pageUrl;
  }
}

/** A new tab's blank starting document is no address of its own. */
function shownUrl(contents: Electron.WebContents): string {
  const url = contents.getURL();
  return url === "about:blank" ? "" : url;
}
