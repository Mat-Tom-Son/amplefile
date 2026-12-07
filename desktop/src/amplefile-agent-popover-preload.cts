import type { AmpleFileAgentPopoverBridge, AmpleFileAgentStagedItem, DesktopIpcRenderer } from "../../src/shared/desktop-ipc.js";
import type { ClipboardContent } from "../../src/shared/clipboard.js";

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

const rawWindowMaterial = argumentValue("window-material");
const windowMaterial = rawWindowMaterial === "vibrancy" ? "vibrancy" : "none";
const productName = argumentValue("product-name");
const internalProtocol = argumentValue("internal-protocol");
// Mirrors maxManagementAttachments; dropped text lands in the composer, so it may be long.
const maxStagedItems = 1_000;
const maxStagedValueLength = 4 * 1024 * 1024;

// A cold open may deliver the destination before React subscribes.
let showChat: ((id: string, path: string[]) => void) | undefined;
let pendingChat: [string, string[]] | undefined;
ipcRenderer.on("amplefile:agent:show-chat", (_event, id, path) => {
  if (showChat) showChat(id, path);
  else pendingChat = [id, path];
});

// This window needs the local API session, fixed popover actions, and opening
// a selected Connected Folder–relative result through the existing checked path handler. Keep
// it separate from the main renderer preload so a UI bug here cannot reach
// folder pickers, updates, settings, or shell actions.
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
    version: argumentValue("app-version"),
    platform: process.platform,
    iconUrl: internalProtocol ? `${internalProtocol}://app/_desktop-assets/icon-32.png` : "",
  },
  ampleFileAgent: {
    openResultFile: (connectedFolderId: string, path: string) => ipcRenderer.invoke("amplefile:connected-folder:open-path", { connectedFolderId, path, action: "open" }),
    getPathForFile: (file: File): string => {
      try {
        return webUtils.getPathForFile(file) ?? "";
      } catch {
        return "";
      }
    },
    hide: () => ipcRenderer.send("amplefile:agent:hide"),
    openMainWindow: () => ipcRenderer.invoke("amplefile:agent:open-main"),
    openAiModelsSettings: (destination?: "connect") => ipcRenderer.invoke("amplefile:agent:open-ai-models-settings", destination),
    onShowChat: callback => {
      showChat = callback;
      if (pendingChat) { callback(...pendingChat); pendingChat = undefined; }
      return () => { showChat = undefined; };
    },
    onStaged: (callback: (items: AmpleFileAgentStagedItem[]) => void) => {
      const listener = (_event: unknown, items: unknown) => {
        if (!Array.isArray(items)) return;
        const safe = items.slice(0, maxStagedItems).filter((item): item is AmpleFileAgentStagedItem =>
          Boolean(item) && typeof item === "object"
          && ((item as { kind?: unknown }).kind === "path" || (item as { kind?: unknown }).kind === "text")
          && typeof (item as { value?: unknown }).value === "string"
          && (item as { value: string }).value.length <= maxStagedValueLength);
        if (safe.length) callback(safe);
      };
      ipcRenderer.on("amplefile:agent:staged", listener);
      return () => ipcRenderer.removeListener("amplefile:agent:staged", listener);
    },
  },
  window: {
    material: windowMaterial,
    getAccentColor: () => ipcRenderer.invoke("amplefile:window:accent-color"),
    onAccentColorChanged: (callback: (color: string | null) => void) => {
      const listener = (_event: unknown, color: unknown) => callback(typeof color === "string" && /^#[0-9a-f]{6}$/i.test(color) ? color : null);
      ipcRenderer.on("amplefile:window:accent-color-changed", listener);
      return () => ipcRenderer.removeListener("amplefile:window:accent-color-changed", listener);
    },
  },
} satisfies AmpleFileAgentPopoverBridge);
