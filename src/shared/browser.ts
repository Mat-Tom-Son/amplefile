/**
 * The built-in browser (docs/built-in-browser.md): one set of browser tabs
 * that belongs to no Connected Folder. Every Connected Folder's tab strip shows them,
 * and every Worker and the AmpleFile Agent can use them. These are the shapes
 * the desktop host, the renderer, and the agent tools share.
 */

/** One persistent profile for every browser tab: cookies and sign-ins survive restarts. */
export const browserPartition = "persist:amplefile-browser";

/** Where a search typed into the address bar goes. */
export const browserSearchUrl = "https://www.google.com/search?q=";

/** What a site can ask the person for; each is allowed or blocked per site. */
export const browserSitePermissions = ["camera", "microphone", "location", "notifications", "midi", "clipboard", "windows", "idle", "popups"] as const;
export type BrowserSitePermission = (typeof browserSitePermissions)[number];
export type BrowserSiteDecision = "allow" | "block";

/** A site's request the person has not answered yet. */
export interface BrowserPermissionRequest {
  requestId: string;
  origin: string;
  kinds: BrowserSitePermission[];
}

const permissionPhrases: Record<BrowserSitePermission, string> = {
  camera: "use your camera",
  microphone: "use your microphone",
  location: "know your location",
  notifications: "show notifications",
  midi: "use your MIDI devices",
  clipboard: "see what you copy",
  windows: "manage windows on all your displays",
  idle: "know when you're using this computer",
  popups: "open pop-ups",
};

/** "use your camera and microphone", "know your location and show notifications". */
export function browserPermissionPhrase(kinds: readonly BrowserSitePermission[]): string {
  const ordered = browserSitePermissions.filter((kind) => kinds.includes(kind));
  const phrases = ordered.includes("camera") && ordered.includes("microphone")
    ? ["use your camera and microphone", ...ordered.filter((kind) => kind !== "camera" && kind !== "microphone").map((kind) => permissionPhrases[kind])]
    : ordered.map((kind) => permissionPhrases[kind]);
  if (phrases.length <= 1) return phrases[0] ?? "";
  return `${phrases.slice(0, -1).join(", ")} and ${phrases.at(-1)}`;
}

/** What a saved decision is called in the site's settings: "Camera", "Location". */
export const browserPermissionNames: Record<BrowserSitePermission, string> = {
  camera: "Camera",
  microphone: "Microphone",
  location: "Location",
  notifications: "Notifications",
  midi: "MIDI Devices",
  clipboard: "Clipboard",
  windows: "Window Management",
  idle: "Activity",
  popups: "Pop-Ups",
};

export interface BrowserPageDialog {
  id: string;
  type: "alert" | "confirm" | "prompt";
  message: string;
  origin: string;
  defaultPrompt?: string;
}

/** What the renderer shows for one browser tab; the desktop host sends it on every change. */
export interface BrowserPageState {
  pageId: string;
  url: string;
  title: string;
  /** A `data:` image URL; null when the page has none or it could not be read. */
  favicon: string | null;
  loading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  /** The last failed main-frame load; the next navigation clears it. */
  error: { code: number; description: string; url: string } | null;
  crashed: boolean;
  audible: boolean;
  /** What the person decided for this page's site, shown in its site settings. */
  sitePermissions: Array<{ kind: BrowserSitePermission; decision: BrowserSiteDecision }>;
  /** The site is waiting for the person to allow or block something. */
  permissionRequest: BrowserPermissionRequest | null;
  dialog?: BrowserPageDialog;
  /** Why something the person allowed still cannot work, such as macOS keeping the camera off. */
  notice: { kind: BrowserSitePermission; text: string } | null;
  muted: boolean;
  /** The page's zoom, 100 when it has none. */
  zoomPercent: number;
  /** The last tab or pop-up the site tried to open without a click, held for the person. */
  blockedPopup: { url: string; origin: string | null } | null;
  /** The Chat whose Worker is using this page right now; `owner` is `<connected-folder id>/<conversation id>`. */
  worker: { owner: string } | null;
  /** The page asked to be confirmed before it is left, and the person has not said yet. */
  leaveQuestion: { requestId: string } | null;
}

/** What a browser tab's right-click menu asks the tab strip to do; the page's own actions run in the desktop host. */
export type BrowserTabMenuCommand = "duplicate" | "close" | "close-others" | "reopen-closed";

/** What the window's toolbar, find bar, and notices ask of one page; the desktop host checks each before acting. */
export type BrowserCommand =
  | { type: "back" | "forward" | "reload" | "stop" | "focus" | "stop-find" | "inspect" | "zoom-in" | "zoom-out" | "zoom-reset" | "dismiss-notice" | "print" | "save-pdf" | "open-blocked-popup" | "allow-popups" | "dismiss-blocked-popup" | "leave-page" | "stay-on-page" }
  | { type: "answer-dialog"; id: string; accept: boolean; promptText?: string }
  | { type: "mute"; muted: boolean }
  | { type: "find"; text: string; forward: boolean; newSearch: boolean }
  | { type: "forget-permission" | "open-privacy-settings"; kind: BrowserSitePermission };

/** A page in the browser's history, for the address bar's suggestions and a new tab's recent pages. */
export interface BrowserHistoryEntry {
  url: string;
  title: string;
  visits: number;
  lastVisitedAt: string;
}

/**
 * How a page reached the browser, for the site button: over https; on this
 * computer (a local server or a file); over plain http elsewhere, which is
 * not secure; or neither (a blank page).
 */
export function browserConnection(url: string): "secure" | "local" | "insecure" | "none" {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return "none";
  }
  if (parsed.protocol === "file:") return "local";
  if (parsed.protocol === "https:") return "secure";
  if (parsed.protocol !== "http:") return "none";
  const host = parsed.hostname.toLowerCase();
  return host === "localhost" || host.endsWith(".localhost") || host === "127.0.0.1" || host === "[::1]" ? "local" : "insecure";
}

export interface BrowserViewBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** The renderer's placeholder for one browser tab: where the page shows, and whether it should. */
export interface BrowserViewRequest {
  pageId: string;
  /** Loaded when the page does not exist yet, as for a duplicated or reopened tab the window has not shown. */
  url: string;
  sequence: number;
  bounds: BrowserViewBounds;
  active: boolean;
  occluded: boolean;
}

/** The renderer's open browser tabs, so a Worker can list them and open a restored one. */
export interface BrowserTabsSync {
  tabs: Array<{ pageId: string; url: string; title: string }>;
  /** The browser tab in front, when the person is looking at one. */
  viewingPageId: string | null;
}

/** Asks the renderer to add a browser tab: a link that opens a new tab, or a Worker's page. */
export interface BrowserOpenTabCommand {
  pageId: string;
  url: string;
  title: string;
  /** Bring the tab to the front; a Worker's tabs open behind the person's. */
  show: boolean;
}

export interface BrowserFindResult {
  pageId: string;
  matches: number;
  activeMatch: number;
  final: boolean;
}

/**
 * A browser key the renderer handles while the page has keyboard focus. `key`
 * is `KeyboardReturned`, with nothing pressed, when a page that had the
 * keyboard was taken out of the window: the window then puts the keyboard
 * somewhere that takes no typing.
 */
export interface BrowserShortcut {
  pageId: string;
  key: string;
  code: string;
  metaKey: boolean;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
}

export interface BrowserDownload {
  filename: string;
  path: string;
  state: "completed" | "cancelled" | "interrupted";
}

/** A browser tab as a Worker sees it. */
export interface BrowserTabSummary {
  tab: string;
  url: string;
  title: string;
  loading: boolean;
  opener?: string;
  dialog?: { type: string; message: string };
  /** The person has this tab in front. */
  viewing: boolean;
  /** Why the page did not load, or that it stopped. */
  error?: string;
  /** What the page is waiting for the person to allow, in words. */
  asking?: string;
  /** The Worker's action left a page that had asked to be confirmed first. */
  leftUnconfirmed?: boolean;
}

export interface BrowserActionResult {
  tab: BrowserTabSummary;
  /** The action led to a new page. */
  navigated: boolean;
  effect?: string;
}

/** A target in viewport CSS pixels, or an observed element. */
export type BrowserTarget = { ref: string; x?: never; y?: never } | { ref?: never; x: number; y: number };
export type BrowserMouseModifier = "Alt" | "Control" | "Meta" | "Shift";

/** A download observed during this launch. Paths are usable only after completion. */
export interface BrowserDownloadRecord {
  id: string;
  tab: string;
  url: string;
  filename: string;
  state: "progressing" | "completed" | "cancelled" | "interrupted";
  receivedBytes: number;
  totalBytes: number;
  path: string | null;
}

/**
 * What the agent tools need from the desktop host. Present only in the
 * desktop app; a development API without Electron gives Workers no browser.
 */
/**
 * Who is calling: `owner` names the Chat (`<connected-folder id>/<conversation id>`).
 * Tabs it opens are its own to close, and the person sees which Chat's
 * Worker is using a page.
 */
export interface BrowserCaller {
  owner?: string;
  marker?: string;
  signal?: AbortSignal;
}

export type BrowserWaitState = "present" | "visible" | "enabled" | "network-idle";

export interface BrowserToolHost {
  tabs(signal?: AbortSignal): Promise<BrowserTabSummary[]>;
  open(input: BrowserCaller & { url: string; show?: boolean }): Promise<BrowserTabSummary>;
  navigate(input: BrowserCaller & { tab: string; to: string }): Promise<BrowserTabSummary>;
  read(input: BrowserCaller & { tab: string; mode: "structure" | "text" | "pdf"; frame?: string; page?: number; find?: string; offset?: number }): Promise<{ tab: BrowserTabSummary; text: string; total: number; nextOffset: number | null }>;
  screenshot(input: BrowserCaller & { tab: string; ref?: string; fullPage?: boolean }): Promise<{ tab: BrowserTabSummary; data: string; mimeType: string; width: number; height: number }>;
  click(input: BrowserCaller & { tab: string; ref?: string; x?: number; y?: number; double?: boolean; button?: "left" | "right" | "middle"; modifiers?: BrowserMouseModifier[] }): Promise<BrowserActionResult>;
  hover(input: BrowserCaller & { tab: string; ref?: string; x?: number; y?: number }): Promise<BrowserActionResult>;
  drag(input: BrowserCaller & { tab: string; from: BrowserTarget; to: BrowserTarget }): Promise<BrowserActionResult>;
  upload(input: BrowserCaller & { tab: string; ref: string; paths: string[] }): Promise<BrowserActionResult>;
  downloads(input: BrowserCaller & { tab: string; seconds?: number }): Promise<{ tab: BrowserTabSummary; downloads: BrowserDownloadRecord[] }>;
  type(input: BrowserCaller & { tab: string; ref?: string; text: string; clear?: boolean; submit?: boolean }): Promise<BrowserActionResult>;
  press(input: BrowserCaller & { tab: string; ref?: string; keys: string }): Promise<BrowserActionResult>;
  scroll(input: BrowserCaller & { tab: string; ref?: string; x?: number; y?: number; direction?: "up" | "down" | "left" | "right"; amount?: number }): Promise<BrowserActionResult>;
  evaluate(input: BrowserCaller & { tab: string; script: string }): Promise<{ tab: BrowserTabSummary; result: string }>;
  dialog(input: BrowserCaller & { tab: string; accept: boolean; promptText?: string }): Promise<BrowserTabSummary>;
  wait(input: BrowserCaller & { tab: string; frame?: string; ref?: string; selector?: string; state?: BrowserWaitState; text?: string; seconds: number }): Promise<{ tab: BrowserTabSummary; found: boolean | null }>;
  console(input: BrowserCaller & { tab: string }): Promise<{ tab: BrowserTabSummary; entries: string[] }>;
  close(input: BrowserCaller & { tab: string }): Promise<{ leftUnconfirmed?: boolean; pending?: BrowserTabSummary }>;
}

const pageIdPattern = /^[a-z0-9]{6,32}$/;

export function isBrowserPageId(value: unknown): value is string {
  return typeof value === "string" && pageIdPattern.test(value);
}

function urlProtocol(value: string): string | null {
  try {
    return new URL(value).protocol;
  } catch {
    return null;
  }
}

/**
 * Web addresses: what any page may reach on its own (a link, a redirect, a
 * pop-up, "Open Link in New Tab"). Anything else is handed to the system or
 * refused.
 */
export function isBrowserUrl(value: string): boolean {
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    return false;
  }
  if (url.protocol === "http:" || url.protocol === "https:") return true;
  return url.protocol === "about:" && url.pathname === "blank";
}

/**
 * What a tab may show when the person types it in the address bar or a Worker
 * opens it: a web address or a local file on this computer.
 */
export function isBrowserAddress(value: string): boolean {
  return isBrowserUrl(value) || urlProtocol(value) === "file:";
}

/**
 * Whether a page showing `from` may itself open `to`. Web addresses always; a
 * local file only from another local file (a saved page linking to its own
 * files), never from a web page, as in Chrome.
 */
export function isPageReachableUrl(from: string, to: string): boolean {
  if (isBrowserUrl(to)) return true;
  return urlProtocol(to) === "file:" && urlProtocol(from) === "file:";
}

const schemePattern = /^[a-z][a-z0-9+.-]*:/i;
const hostWithPortPattern = /^(?:localhost|\d{1,3}(?:\.\d{1,3}){3}|\[[0-9a-f:]+\])(?::\d{1,5})?(?:[/?#].*)?$/i;
const domainPattern = /^(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z][a-z0-9-]{1,62}\.?(?::\d{1,5})?(?:[/?#].*)?$/i;

/**
 * Turns what someone typed into the address bar into an address: a full
 * address stays as it is, a bare host gets https (http for this computer),
 * an absolute path becomes a file, and anything else becomes a search.
 */
export function browserAddressFor(input: string, searchUrl = browserSearchUrl): string | null {
  const text = input.trim();
  if (!text) return null;
  // macOS paths often hold spaces ("/Users/me/My Site/index.html").
  if (text.startsWith("/") && !text.startsWith("//")) return encodeFileUrl(text);
  if (schemePattern.test(text) && !/\s/.test(text)) {
    const scheme = text.slice(0, text.indexOf(":")).toLowerCase();
    // `localhost:3000` and `example.com:8080` read as a scheme; they are hosts.
    if (!hostWithPortPattern.test(text) && !domainPattern.test(text)) {
      if (scheme === "javascript") return `${searchUrl}${encodeURIComponent(text)}`;
      return text;
    }
  }
  if (!/\s/.test(text)) {
    if (hostWithPortPattern.test(text)) return `http://${text}`;
    if (domainPattern.test(text)) return `https://${text}`;
  }
  return `${searchUrl}${encodeURIComponent(text)}`;
}

function encodeFileUrl(path: string): string {
  return `file://${path.split("/").map((part) => encodeURIComponent(part)).join("/")}`;
}

/** What the address bar shows for an address: nothing for a blank page. */
export function browserDisplayAddress(url: string): string {
  return url === "about:blank" ? "" : url;
}

/**
 * The browser's user agent: Chromium's, with the app's own product token and
 * without Electron's. Google's sign-in refuses an embedded browser that claims
 * to be plain Chrome but accepts one that names itself, as Claude's and other
 * Electron browsers do; sites that turn away an "Electron" token see none.
 */
export function browserUserAgent(product: string, platform: NodeJS.Platform = process.platform, chromeVersion = process.versions.chrome ?? "148.0.0.0"): string {
  const system = platform === "darwin"
    ? "Macintosh; Intel Mac OS X 10_15_7"
    : platform === "win32" ? "Windows NT 10.0; Win64; x64" : "X11; Linux x86_64";
  const token = /^[A-Za-z0-9._-]+\/[A-Za-z0-9._+-]+$/.test(product) ? `${product} ` : "";
  return `Mozilla/5.0 (${system}) AppleWebKit/537.36 (KHTML, like Gecko) ${token}Chrome/${chromeVersion} Safari/537.36`;
}

/** The kinds of access one Electron permission asks for. */
export function permissionKinds(permission: string, mediaTypes: readonly string[]): BrowserSitePermission[] {
  switch (permission) {
    case "media": return browserSitePermissions.filter((kind) => (kind === "camera" && mediaTypes.includes("video")) || (kind === "microphone" && mediaTypes.includes("audio")));
    case "geolocation": return ["location"];
    case "notifications": return ["notifications"];
    case "midi":
    case "midiSysex": return ["midi"];
    case "clipboard-read":
    case "deprecated-sync-clipboard-read": return ["clipboard"];
    case "window-management": return ["windows"];
    case "idle-detection": return ["idle"];
    default: return [];
  }
}

/** The web origin a permission belongs to, or null for anything that is not a web page. */
export function siteOrigin(url: string): string | null {
  try {
    const parsed = new URL(url);
    return parsed.protocol === "https:" || parsed.protocol === "http:" ? parsed.origin : null;
  } catch {
    return null;
  }
}

/**
 * The address a page-supplied target is judged from when the opening frame is
 * not known (Electron's window-open handler names no frame): the first frame
 * in the page that is not a local file or a blank page, else the page itself.
 * A local page with a web frame inside therefore cannot open local files.
 */
export function browserOpenerAddress(pageUrl: string, frameUrls: readonly string[]): string {
  for (const url of frameUrls) {
    let protocol: string;
    try {
      protocol = new URL(url).protocol;
    } catch {
      return url;
    }
    if (protocol !== "file:" && protocol !== "about:") return url;
  }
  return pageUrl;
}

const titleControlPattern = /[\u0000-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g;

/**
 * The title of a pop-up window a site opened. A pop-up has no address bar and
 * its page controls its own title, so the real site always leads: "https"
 * sites by host, anything else by its full origin or kind, then the page's
 * title with direction and control characters removed.
 */
export function browserPopupWindowTitle(url: string, pageTitle: string): string {
  let site: string;
  try {
    const parsed = new URL(url);
    if (parsed.protocol === "https:") site = parsed.host;
    else if (parsed.protocol === "http:") site = parsed.origin;
    else if (parsed.protocol === "file:") site = "Local File";
    else if (parsed.protocol === "about:") site = "about:blank";
    else site = parsed.protocol.replace(/:$/, "");
  } catch {
    site = "Pop-up";
  }
  const title = pageTitle.replace(titleControlPattern, "").replace(/\s+/g, " ").trim().slice(0, 200);
  return title && title !== site ? `${site} — ${title}` : site;
}

/** A long address keeps its start and end: "example.com/very/…/page.html". */
export function bubbleText(url: string, limit = 120): string {
  const text = url.replace(/^https?:\/\//, "");
  if (text.length <= limit) return text;
  const head = Math.ceil((limit - 1) * 0.6);
  return `${text.slice(0, head)}…${text.slice(text.length - (limit - 1 - head))}`;
}
