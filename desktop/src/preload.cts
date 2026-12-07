import type {
  AmpleFileDesktopBridge,
  ApplicationMenuId,
  DesktopIpcRenderer,
  DesktopUpdateStatus,
  FileClipboardPasteRequest,
  RendererMenuCommand,
  WindowLocation,
  WindowMenuState,
} from "../../src/shared/desktop-ipc.js";
import type { BrowserCommand, BrowserDownload, BrowserFindResult, BrowserOpenTabCommand, BrowserPageState, BrowserShortcut, BrowserTabsSync, BrowserViewRequest } from "../../src/shared/browser.js";
import type { LinuxWindowChromeState } from "../../src/shared/linux-desktop-appearance.js";
import type { ClipboardContent } from "../../src/shared/clipboard.js";
import type { RailTooltipRequest } from "../../src/shared/rail-tooltip.js";

const electron = require("electron") as typeof import("electron");
const { contextBridge, webUtils } = electron;
// Electron's ipcRenderer, typed by the desktop IPC contract (src/shared/desktop-ipc.ts).
const ipcRenderer: DesktopIpcRenderer = electron.ipcRenderer;

function argumentValue(name: string): string {
  const prefix = `--amplefile-${name}=`;
  const argument = process.argv.find((value) => value.startsWith(prefix));
  if (!argument) return "";
  try {
    return decodeURIComponent(argument.slice(prefix.length));
  } catch {
    return "";
  }
}

const appVersion = argumentValue("app-version");
const productName = argumentValue("product-name");
const internalProtocol = argumentValue("internal-protocol");
const rawWindowMaterial = argumentValue("window-material");
const windowMaterial = rawWindowMaterial === "mica" || rawWindowMaterial === "vibrancy" ? rawWindowMaterial : "none";
// Which file manager window this is (desktop/src/file-manager-windows.ts): 1 for the first, and whether it is a new one.
const rawWindowSlot = Number(argumentValue("window-slot"));
const windowSlot = Number.isInteger(rawWindowSlot) && rawWindowSlot >= 1 && rawWindowSlot <= 64 ? rawWindowSlot : 1;
const windowFresh = argumentValue("window-fresh") === "1";

contextBridge.exposeInMainWorld("ampleFileDesktop", {
  desktop: true,
  clipboard: {
    write: (content: ClipboardContent) => ipcRenderer.invoke("amplefile:clipboard:write", content),
  },
  api: {
    getConnection: () => ipcRenderer.invoke("amplefile:api:connection"),
  },
  app: {
    name: productName,
    version: appVersion,
    platform: process.platform,
    desktopEnvironment: argumentValue("desktop-environment") ?? "",
    iconUrl: internalProtocol ? `${internalProtocol}://app/_desktop-assets/icon-32.png` : "",
  },
  runtime: {
    onRendererRecovered: (callback: () => void) => {
      const listener = () => callback();
      ipcRenderer.on("amplefile:runtime:renderer-recovered", listener);
      return () => ipcRenderer.removeListener("amplefile:runtime:renderer-recovered", listener);
    },
  },
  connectedFolder: {
    chooseFolder: () => ipcRenderer.invoke("amplefile:connected-folder:choose-folder"),
    revealFolder: (connectedFolderId: string) => ipcRenderer.invoke("amplefile:connected-folder:reveal-folder", connectedFolderId),
    openPath: (connectedFolderId: string, path: string, action: "open" | "open-native" | "reveal" = "open") => (
      ipcRenderer.invoke("amplefile:connected-folder:open-path", { connectedFolderId, path, action })
    ),
    openPathWith: (connectedFolderId: string, path: string) => ipcRenderer.invoke("amplefile:connected-folder:open-path-with", { connectedFolderId, path }),
    startDrag: (connectedFolderId: string, paths: string[]) => ipcRenderer.invoke("amplefile:connected-folder:start-drag", { connectedFolderId, paths }),
    previewFile: (connectedFolderId: string, path: string) => ipcRenderer.invoke("amplefile:connected-folder:preview-file", { connectedFolderId, path }),
    ...(process.platform === "darwin" ? {
      popupFileMenu: (request: {
        connectedFolderId: string;
        standardFolderId?: string;
        path: string;
        kind: "file" | "folder";
        capabilities: { open: boolean; attach: boolean; history: boolean; upload: boolean; rename: boolean; delete: boolean; worker?: boolean; organize?: boolean; paste?: boolean; link?: boolean };
        selection?: { files: number; folders: number };
        point: { x: number; y: number };
      }) => ipcRenderer.invoke("amplefile:connected-folder:popup-file-menu", request),
      popupTabMenu: (request: {
        chat?: { lifecycle: "active" | "snoozed" | "archived"; snooze: Array<{ id: string; label: string; detail: string }> };
        tab?: { hasOthers: boolean; hasRight: boolean; canReopen: boolean };
        point: { x: number; y: number };
      }) => ipcRenderer.invoke("amplefile:connected-folder:popup-tab-menu", request),
      popupHeaderMenu: (request: {
        actions: {
          newChat: boolean; customize: boolean; organize: boolean; reveal: boolean; settings?: boolean; manage?: boolean;
          putToWork?: boolean; removeFromSidebar?: boolean; createConnectedFolder?: boolean; useExistingFolder?: boolean; remove?: boolean;
        };
        point: { x: number; y: number };
      }) => ipcRenderer.invoke("amplefile:connected-folder:popup-header-menu", request),
    } : {}),
    setActiveConnectedFolder: (connectedFolderId: string | null) => ipcRenderer.invoke("amplefile:connected-folder:set-active-connected-folder", connectedFolderId),
    /**
     * A folder or file the system asked AmpleFile to open, as the host resolved it: a place, a folder in it, and an item to select.
     * `onTaken` runs once the place already handed to this window, if any, has been delivered, so a new window can show it from its first frame.
     */
    onOpenLocation: (callback: (location: { place: { kind: "connected-folder" | "standard"; id: string }; path: string; select: string | null }) => void, onTaken?: () => void) => {
      let disposed = false;
      const deliveredTokens = new Set<string>();
      const deliver = (value: unknown) => {
        if (disposed || !value || typeof value !== "object" || Array.isArray(value)) return;
        const request = value as { token?: unknown; location?: { place?: { kind?: unknown; id?: unknown }; path?: unknown; select?: unknown } };
        const location = request.location;
        if (typeof request.token !== "string" || !request.token || request.token.length > 128 || !location || typeof location !== "object") return;
        const place = location.place;
        if (!place || (place.kind !== "connected-folder" && place.kind !== "standard") || typeof place.id !== "string" || !place.id || place.id.length > 512) return;
        if (typeof location.path !== "string" || location.path.length > 4096 || (location.select !== null && (typeof location.select !== "string" || location.select.length > 4096))) return;
        if (deliveredTokens.has(request.token)) return;
        deliveredTokens.add(request.token);
        if (deliveredTokens.size > 32) deliveredTokens.delete(deliveredTokens.values().next().value as string);
        callback({ place: { kind: place.kind, id: place.id }, path: location.path, select: location.select });
        ipcRenderer.send("amplefile:file-manager:ack-open-location", request.token);
      };
      const listener = (_event: unknown, value: unknown) => deliver(value);
      ipcRenderer.on("amplefile:file-manager:open-location", listener);
      void ipcRenderer.invoke("amplefile:file-manager:take-open-location").then(deliver).catch(() => undefined).finally(() => { if (!disposed) onTaken?.(); });
      return () => {
        disposed = true;
        ipcRenderer.removeListener("amplefile:file-manager:open-location", listener);
      };
    },
    onOpenFolder: (callback: () => void) => {
      const listener = () => callback();
      ipcRenderer.on("amplefile:menu:open-folder", listener);
      return () => ipcRenderer.removeListener("amplefile:menu:open-folder", listener);
    },
  },
  // Desktop, Documents, and Downloads in the file manager: the host resolves each folder by id.
  standardFolder: {
    openPath: (standardFolderId: string, path: string, action: "open" | "open-native" | "reveal" = "open") => (
      ipcRenderer.invoke("amplefile:standard-folder:open-path", { standardFolderId, path, action })
    ),
    openPathWith: (standardFolderId: string, path: string) => ipcRenderer.invoke("amplefile:standard-folder:open-path-with", { standardFolderId, path }),
    startDrag: (standardFolderId: string, paths: string[]) => ipcRenderer.invoke("amplefile:standard-folder:start-drag", { standardFolderId, paths }),
    previewFile: (standardFolderId: string, path: string) => ipcRenderer.invoke("amplefile:standard-folder:preview-file", { standardFolderId, path }),
    trash: (standardFolderId: string, paths: string[]) => ipcRenderer.invoke("amplefile:standard-folder:trash", { standardFolderId, paths }),
    add: () => ipcRenderer.invoke("amplefile:standard-folder:add"),
  },
  // A symbolic link a listing showed, in any place: open what it points to (a file), or show the link itself.
  placeLink: {
    open: (place: { kind: "connected-folder" | "standard"; id: string }, path: string, action: "open" | "reveal") => ipcRenderer.invoke("amplefile:place:open-link", { place, path, action }),
  },
  // Open Terminal Here: a terminal window in the folder.
  ...(process.platform === "darwin" || process.platform === "linux" ? {
    openHarnessTerminal: (app: "claudeAgent" | "copilot" | "pi", action: "install" | "signIn") => ipcRenderer.invoke("amplefile:setup:open-terminal", app, action),
    openTerminal: (location: Pick<WindowLocation, "place" | "path">) => ipcRenderer.invoke("amplefile:place:open-terminal", location),
  } : {}),
  fileClipboard: {
    // A Copy, or with "cut" a Cut, which the host remembers for every window by the place the items are in.
    write: (paths: string[], operation: "copy" | "cut" = "copy", from?: { place: { kind: "connected-folder" | "standard"; id: string }; paths: string[] }) => (
      ipcRenderer.invoke("amplefile:file-clipboard:write", operation === "cut" ? { paths, operation, from } : paths)
    ),
    paste: (request: FileClipboardPasteRequest) => ipcRenderer.invoke("amplefile:file-clipboard:paste", request),
    // What is cut in any window, while the pasteboard still holds it; and each change, as it happens.
    cut: () => ipcRenderer.invoke("amplefile:file-clipboard:cut"),
    cancelCut: () => ipcRenderer.invoke("amplefile:file-clipboard:cancel-cut"),
    onCutChanged: (callback: (cut: { nativePaths: string[] } | null) => void) => {
      const listener = (_event: unknown, value: unknown) => {
        if (value === null) { callback(null); return; }
        if (!value || typeof value !== "object" || Array.isArray(value)) return;
        const nativePaths = (value as { nativePaths?: unknown }).nativePaths;
        if (!Array.isArray(nativePaths) || nativePaths.length > 5_000 || nativePaths.some((path) => typeof path !== "string")) return;
        callback({ nativePaths: nativePaths as string[] });
      };
      ipcRenderer.on("amplefile:file-clipboard:cut-changed", listener);
      return () => ipcRenderer.removeListener("amplefile:file-clipboard:cut-changed", listener);
    },
  },
  agent: {
    // A file dropped on the AmpleFile Agent panel becomes a path reference, as in the popover.
    getPathForFile: (file: File): string => {
      try {
        return webUtils.getPathForFile(file) ?? "";
      } catch {
        return "";
      }
    },
    openPopover: (id: string, path: string[]) => ipcRenderer.invoke("amplefile:agent:open-popover", id, path),
    openAmpleFileAgentDraft: (text: string) => ipcRenderer.invoke("amplefile:agent:open-agent-draft", text),
    onOpenSettings: (callback: (scope?: "agent" | "connect") => void) => {
      const listener = (_event: unknown, scope: unknown) => callback(scope === "agent" || scope === "connect" ? scope : undefined);
      ipcRenderer.on("amplefile:agent:open-settings", listener);
      return () => ipcRenderer.removeListener("amplefile:agent:open-settings", listener);
    },
  },
  // Main-window-only Automation management. The popover preload deliberately
  // omits this namespace; the matching main-process handlers also validate
  // the exact main renderer before reaching the in-process Settings facade.
  automations: {
    list: () => ipcRenderer.invoke("amplefile:automations:list"),
    proposals: () => ipcRenderer.invoke("amplefile:automations:proposals"),
    enableProposal: (path: string) => ipcRenderer.invoke("amplefile:automations:enable-proposal", path),
    show: (automationId: string) => ipcRenderer.invoke("amplefile:automations:show", automationId),
    history: (automationId: string) => ipcRenderer.invoke("amplefile:automations:history", automationId),
    enable: (automationId: string) => ipcRenderer.invoke("amplefile:automations:enable", automationId),
    enableTemplate: (connectedFolderId: string, templateId: string) => ipcRenderer.invoke("amplefile:automations:enable-template", { connectedFolderId, templateId }),
    run: (automationId: string) => ipcRenderer.invoke("amplefile:automations:run", automationId),
    stop: (automationId: string) => ipcRenderer.invoke("amplefile:automations:stop", automationId),
    disable: (automationId: string) => ipcRenderer.invoke("amplefile:automations:disable", automationId),
    delete: (automationId: string) => ipcRenderer.invoke("amplefile:automations:delete", automationId),
  },
  // The built-in browser's tabs (docs/built-in-browser.md). Pages run in the
  // main process; this renderer only places them and shows their state.
  browser: {
    mount: (request: BrowserViewRequest) => ipcRenderer.invoke("amplefile:browser:mount", request),
    layout: (request: BrowserViewRequest) => ipcRenderer.send("amplefile:browser:layout", request),
    unmount: (pageId: string) => ipcRenderer.invoke("amplefile:browser:unmount", pageId),
    navigate: (pageId: string, address: string) => ipcRenderer.invoke("amplefile:browser:navigate", pageId, address),
    command: (pageId: string, command: BrowserCommand) => ipcRenderer.invoke("amplefile:browser:command", pageId, command),
    close: (pageId: string) => ipcRenderer.invoke("amplefile:browser:close", pageId),
    respondPermission: (pageId: string, requestId: string, decision: "allow" | "block") => ipcRenderer.invoke("amplefile:browser:respond-permission", pageId, requestId, decision),
    sync: (tabs: BrowserTabsSync) => ipcRenderer.send("amplefile:browser:sync", tabs),
    states: () => ipcRenderer.invoke("amplefile:browser:states"),
    showDownload: (path: string) => ipcRenderer.invoke("amplefile:browser:show-download", path),
    suggest: (text: string) => ipcRenderer.invoke("amplefile:browser:suggest", text),
    popupTabMenu: (pageId: string, url: string, point: { x: number; y: number }, options: { canReopen: boolean; hasOthers: boolean }) => ipcRenderer.invoke("amplefile:browser:popup-tab-menu", pageId, url, point, options),
    recent: () => ipcRenderer.invoke("amplefile:browser:recent"),
    clearHistory: () => ipcRenderer.invoke("amplefile:browser:clear-history"),
    onState: (callback: (state: BrowserPageState) => void) => {
      const listener = (_event: unknown, state: BrowserPageState) => callback(state);
      ipcRenderer.on("amplefile:browser:state", listener);
      return () => ipcRenderer.removeListener("amplefile:browser:state", listener);
    },
    onOpenTab: (callback: (command: BrowserOpenTabCommand) => void) => {
      const listener = (_event: unknown, command: BrowserOpenTabCommand) => callback(command);
      ipcRenderer.on("amplefile:browser:open-tab", listener);
      return () => ipcRenderer.removeListener("amplefile:browser:open-tab", listener);
    },
    onCloseTab: (callback: (command: { pageId: string }) => void) => {
      const listener = (_event: unknown, command: { pageId: string }) => callback(command);
      ipcRenderer.on("amplefile:browser:close-tab", listener);
      return () => ipcRenderer.removeListener("amplefile:browser:close-tab", listener);
    },
    onShortcut: (callback: (shortcut: BrowserShortcut) => void) => {
      const listener = (_event: unknown, shortcut: BrowserShortcut) => callback(shortcut);
      ipcRenderer.on("amplefile:browser:shortcut", listener);
      return () => ipcRenderer.removeListener("amplefile:browser:shortcut", listener);
    },
    onFindResult: (callback: (result: BrowserFindResult) => void) => {
      const listener = (_event: unknown, result: BrowserFindResult) => callback(result);
      ipcRenderer.on("amplefile:browser:find-result", listener);
      return () => ipcRenderer.removeListener("amplefile:browser:find-result", listener);
    },
    onDownload: (callback: (download: BrowserDownload) => void) => {
      const listener = (_event: unknown, download: BrowserDownload) => callback(download);
      ipcRenderer.on("amplefile:browser:download", listener);
      return () => ipcRenderer.removeListener("amplefile:browser:download", listener);
    },
  },
  window: {
    material: windowMaterial,
    setTheme: (theme: "light" | "dark", source?: "light" | "dark" | "system") => ipcRenderer.send("amplefile:window:set-theme", theme, source),
    railTooltip: {
      show: (request: RailTooltipRequest) => ipcRenderer.send("amplefile:window:rail-tooltip-show", request),
      hide: () => ipcRenderer.send("amplefile:window:rail-tooltip-hide"),
    },
    getAccentColor: () => ipcRenderer.invoke("amplefile:window:accent-color"),
    getCloseToTray: () => ipcRenderer.invoke("amplefile:window:get-close-to-tray"),
    setCloseToTray: (enabled: boolean) => ipcRenderer.invoke("amplefile:window:set-close-to-tray", enabled),
    onAccentColorChanged: (callback: (accent: string | null) => void) => {
      const listener = (_event: unknown, accent: string | null) => callback(accent);
      ipcRenderer.on("amplefile:window:accent-color-changed", listener);
      return () => ipcRenderer.removeListener("amplefile:window:accent-color-changed", listener);
    },
    // Linux: the renderer draws the window buttons where the desktop's layout puts them.
    getChromeState: () => ipcRenderer.invoke("amplefile:window:chrome-state"),
    onChromeStateChanged: (callback: (state: LinuxWindowChromeState | null) => void) => {
      const listener = (_event: unknown, state: LinuxWindowChromeState | null) => callback(state);
      ipcRenderer.on("amplefile:window:chrome-state-changed", listener);
      return () => ipcRenderer.removeListener("amplefile:window:chrome-state-changed", listener);
    },
    // Closing the last folder tab closes this window (the host handles "close" alone on a Mac).
    control: (action: "minimize" | "toggle-maximize" | "close") => ipcRenderer.send("amplefile:window:control", action),
  },
  shell: {
    openExternal: (url: string) => ipcRenderer.invoke("amplefile:shell:open-external", url),
  },
  updates: {
    getStatus: () => ipcRenderer.invoke("amplefile:updates:status"),
    check: () => ipcRenderer.invoke("amplefile:updates:check"),
    install: () => ipcRenderer.invoke("amplefile:updates:install"),
    updateNow: () => ipcRenderer.invoke("amplefile:updates:update-now"),
    onStatusChanged: (callback: (status: DesktopUpdateStatus) => void) => {
      const listener = (_event: unknown, status: DesktopUpdateStatus) => callback(status);
      ipcRenderer.on("amplefile:updates:status-changed", listener);
      return () => ipcRenderer.removeListener("amplefile:updates:status-changed", listener);
    },
  },
  settings: {
    getStatus: () => ipcRenderer.invoke("amplefile:settings:status"),
  },
  commandLine: {
    status: () => ipcRenderer.invoke("amplefile:command-line:status"),
    installPath: () => ipcRenderer.invoke("amplefile:command-line:install-path"),
    removePath: () => ipcRenderer.invoke("amplefile:command-line:remove-path"),
    installSkill: (target: "claude" | "codex") => ipcRenderer.invoke("amplefile:command-line:install-skill", target),
    removeSkill: (target: "claude" | "codex") => ipcRenderer.invoke("amplefile:command-line:remove-skill", target),
    skill: () => ipcRenderer.invoke("amplefile:command-line:skill"),
  },
  // Settings → File Manager: Linux only.
  ...(process.platform === "linux" ? { fileManagerIntegration: {
    status: () => ipcRenderer.invoke("amplefile:file-manager-integration:status"),
    setShowFilesFromOtherApps: (enabled: boolean) => ipcRenderer.invoke("amplefile:file-manager-integration:set-show-files-from-other-apps", enabled),
    picker: (action: "status" | "enable" | "disable") => ipcRenderer.invoke("amplefile:file-manager-integration:picker", action),
    setOpenFoldersByDefault: (enabled: boolean) => ipcRenderer.invoke("amplefile:file-manager-integration:set-open-folders-by-default", enabled),
  } } : {}),
  // Windows: which one this is, where it is (so File → New Window opens there), and new ones.
  windows: {
    slot: windowSlot,
    fresh: windowFresh,
    newWindow: () => ipcRenderer.invoke("amplefile:window:new-window"),
    /** Opens another window at a place and folder (and an item selected there): Open in New Window. */
    openInNewWindow: (location: WindowLocation) => ipcRenderer.invoke("amplefile:window:open-in-new-window", location),
    setLocation: (location: WindowLocation | null) => ipcRenderer.send("amplefile:window:set-location", location),
  },
  menu: {
    setState: (state: Partial<WindowMenuState>) => ipcRenderer.send("amplefile:menu:set-state", state),
    popup: (menuId: ApplicationMenuId, bounds: { x: number; y: number }) => ipcRenderer.invoke("amplefile:menu:popup", menuId, bounds),
    onCommand: (callback: (command: RendererMenuCommand) => void) => {
      const listener = (_event: unknown, command: RendererMenuCommand) => callback(command);
      ipcRenderer.on("amplefile:menu-command", listener);
      return () => ipcRenderer.removeListener("amplefile:menu-command", listener);
    },
  },
} satisfies AmpleFileDesktopBridge);
