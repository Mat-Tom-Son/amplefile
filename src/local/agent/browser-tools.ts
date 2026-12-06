/**
 * browser_*: the built-in browser's tools, carried by every Worker and the
 * AmpleFile Agent in the desktop app (docs/built-in-browser.md). The browser
 * is shared with the person: its tabs sit in their tab strip, a tab a Worker
 * opens appears there too, and a Worker can read and use the tab the person
 * is looking at. The desktop host behind these tools drives each page through
 * Chromium's own debugging protocol.
 */
import type { HostTool } from "../engine/host-tools.js";

import type { BrowserActionResult, BrowserMouseModifier, BrowserTarget, BrowserWaitState, BrowserTabSummary, BrowserToolHost } from "../../shared/browser.js";

interface BrowserToolsInput {
  host: BrowserToolHost;
  /** This Chat's identity: tabs it opens are its own, and it may close only those. */
  owner?: string;
  marker?: () => string;
}

const tabParameter = {
  type: "string",
  description: "The tab id from browser_tabs or browser_open. Defaults to the tab this Chat last used, or specify a tab explicitly on first use.",
} as const;

const refParameter = {
  type: "string",
  description: "An element ref such as e42 from browser_read's structure. Refs stay valid until the page changes.",
} as const;

const targetParameter = {
  type: "object", properties: { ref: refParameter, x: { type: "number", minimum: 0 }, y: { type: "number", minimum: 0 } },
  description: "Either an observed ref, or both viewport x and y. Do not combine them.", additionalProperties: false,
} as const;

function target(value: unknown, label: string): BrowserTarget {
  if (!value || typeof value !== "object") throw new Error(`${label} needs a ref, or x and y.`);
  const input = value as { ref?: unknown; x?: unknown; y?: unknown };
  const ref = optionalString(input.ref, `${label}.ref`);
  const x = optionalNumber(input.x, `${label}.x`), y = optionalNumber(input.y, `${label}.y`);
  if (ref && x === undefined && y === undefined) return { ref };
  if (!ref && x !== undefined && y !== undefined && x >= 0 && y >= 0) return { x, y };
  throw new Error(`${label} needs either a ref or both x and y.`);
}

/** One line naming a tab: its id, title, address, and whether it is loading or in front. */
export function describeBrowserTab(tab: BrowserTabSummary): string {
  const notes = [
    tab.loading ? "still loading" : "",
    tab.viewing ? "the person is looking at it" : "",
  ].filter(Boolean);
  const title = tab.title ? ` "${tab.title}"` : "";
  const line = `Tab ${tab.tab}${title} · ${tab.url || "blank"}${notes.length ? ` (${notes.join("; ")})` : ""}`;
  const lines = [line];
  if (tab.opener) lines.push(`Opened by tab ${tab.opener}.`);
  if (tab.dialog) lines.push(`Page dialog (${tab.dialog.type}): ${tab.dialog.message}. Use browser_dialog to accept or dismiss it.`);
  if (tab.error) lines.push(`The page did not load: ${tab.error}`);
  // Only the person answers a site's request; a Worker says what is waiting.
  if (tab.asking) lines.push(`${tab.asking} Only the person can answer; tell them it is waiting in the tab.`);
  // The action ran as called; the receipt says what it cost.
  if (tab.leftUnconfirmed) lines.push("The page left behind had asked to be confirmed before leaving, as a page with unsaved changes does. It was left as this action asked; anything unsaved there is gone.");
  return lines.join("\n");
}

function describeAction(result: BrowserActionResult, done: string): string {
  const after = result.navigated
    ? "It led to a new page; read it again before the next step."
    : "Read the page again if what you do next depends on the change.";
  return `${done}\n${describeBrowserTab(result.tab)}\n${result.effect ? result.effect + "\n" : ""}${after}`;
}

function text(value: string, details: Record<string, unknown> = {}) {
  return { content: [{ type: "text" as const, text: value }], details };
}

function optionalString(value: unknown, label: string): string | undefined {
  if (value === undefined || value === null || value === "") return undefined;
  if (typeof value !== "string") throw new Error(`${label} must be text.`);
  return value;
}

function optionalNumber(value: unknown, label: string): number | undefined {
  if (value === undefined || value === null) return undefined;
  if (typeof value !== "number" || !Number.isFinite(value)) throw new Error(`${label} must be a number.`);
  return value;
}

// A desktop browser lives across Engine client and turn replacements.
const chatTabs = new WeakMap<BrowserToolHost, Map<string, string>>();

export function createBrowserTools(input: BrowserToolsInput): HostTool[] {
  const { host, owner } = input;
  /** This Chat's identity on every call, so the person sees whose Worker is using a page. */
  const by = () => ({ ...(owner && { owner }), ...(input.marker && { marker: input.marker() }) });
  const remembered = chatTabs.get(host) ?? new Map<string, string>();
  chatTabs.set(host, remembered);
  /** The tab this Chat last opened or used. */
  let lastTab: string | null = null;

  async function resolveTab(value: unknown, signal?: AbortSignal): Promise<string> {
    signal?.throwIfAborted();
    const named = optionalString(value, "tab")?.trim();
    if (named) return named;
    const tabs = await host.tabs(signal);
    if (owner) lastTab = remembered.get(owner) ?? null;
    if (lastTab && tabs.some((tab) => tab.tab === lastTab)) return lastTab;
    throw new Error("No browser tab is in use yet. Open a page with browser_open, or pick a tab from browser_tabs.");
  }

  function used(tab: string): void {
    if (owner) remembered.set(owner, tab);
    lastTab = tab;
  }

  const tabs: HostTool = {
    name: "browser_tabs",
    description: "List the open tabs of AmpleFile's built-in browser: each tab's id, title, address, and which one the person is looking at. The person's own tabs are included; you can read and use them.",
    parameters: { type: "object", properties: {}, additionalProperties: false } as any,
    async execute(_, { signal }) {
      const list = await host.tabs(signal);
      if (!list.length) return text("No browser tabs are open. Open one with browser_open.", { tabs: 0 });
      return text(["Browser tabs:", ...list.map((tab) => `- ${describeBrowserTab(tab)}`)].join("\n"), { tabs: list.length });
    },
  };

  const open: HostTool = {
    name: "browser_open",
    description: "Open a web address in a new tab of the built-in browser and wait for it to load. Accepts full addresses, bare hosts (example.com), local servers (localhost:3000), absolute file paths, or words to search for. The tab opens behind the person's work unless show is true.",
    parameters: {
      type: "object",
      properties: {
        url: { type: "string", minLength: 1, description: "The address, file path, or search words." },
        show: { type: "boolean", description: "Bring the new tab to the front of the person's window. Defaults to false." },
      },
      required: ["url"],
      additionalProperties: false,
    } as any,
    async execute(params, { signal }) {
      const value = params as { url?: unknown; show?: unknown };
      const url = optionalString(value.url, "url");
      if (!url?.trim()) throw new Error("browser_open needs an address.");
      const tab = await host.open({ url, ...(value.show === true ? { show: true } : {}), ...(signal ? { signal } : {}), ...by() });
      used(tab.tab);
      return text(`Opened a tab.\n${describeBrowserTab(tab)}`, { tab: tab.tab, url: tab.url });
    },
  };

  const navigate: HostTool = {
    name: "browser_navigate",
    description: "Load an address in an existing tab, or go back, forward, or reload it, and wait for the page to load.",
    parameters: {
      type: "object",
      properties: {
        tab: tabParameter,
        to: { type: "string", minLength: 1, description: "An address or search words, or back, forward, or reload." },
      },
      required: ["to"],
      additionalProperties: false,
    } as any,
    async execute(params, { signal }) {
      const value = params as { tab?: unknown; to?: unknown };
      const to = optionalString(value.to, "to");
      if (!to?.trim()) throw new Error("browser_navigate needs an address, or back, forward, or reload.");
      const tab = await host.navigate({ tab: await resolveTab(value.tab, signal), to, ...(signal ? { signal } : {}), ...by() });
      used(tab.tab);
      return text(describeBrowserTab(tab), { tab: tab.tab, url: tab.url });
    },
  };

  const read: HostTool = {
    name: "browser_read",
    description: "Read a browser tab. structure (the default) lists the page's headings, text, and the elements you can use, each with a ref for browser_click and browser_type. text returns the page's visible text. Select a listed frame for embedded content. pdf reads numbered pages. console returns its recent console messages and failed requests. find keeps only the lines that mention it. Long pages come in parts: pass nextOffset as offset to read on.",
    parameters: {
      type: "object",
      properties: {
        tab: tabParameter,
        mode: { type: "string", enum: ["structure", "text", "console", "pdf"], description: "What to read. Defaults to structure." },
        frame: { type: "string", description: "Frame id listed by a read. Omit for the main document." },
        page: { type: "integer", minimum: 1, description: "First PDF page for mode pdf (up to eight per read)." },
        find: { type: "string", description: "Keep only lines that mention this, ignoring case." },
        offset: { type: "integer", minimum: 0, description: "Where to continue a long page, from a previous nextOffset." },
      },
      additionalProperties: false,
    } as any,
    async execute(params, { signal }) {
      const value = params as { tab?: unknown; mode?: unknown; frame?: unknown; page?: unknown; find?: unknown; offset?: unknown };
      const tabId = await resolveTab(value.tab, signal);
      const mode = value.mode === "text" || value.mode === "console" || value.mode === "pdf" ? value.mode : "structure";
      used(tabId);
      if (mode === "console") {
        const result = await host.console({ tab: tabId, ...(signal && { signal }), ...by() });
        const find = optionalString(value.find, "find")?.toLowerCase();
        const entries = find ? result.entries.filter((entry) => entry.toLowerCase().includes(find)) : result.entries;
        return text([describeBrowserTab(result.tab), entries.length ? entries.join("\n") : "No console messages or failed requests."].join("\n"), { tab: tabId, entries: entries.length });
      }
      const frame = optionalString(value.frame, "frame");
      const page = optionalNumber(value.page, "page");
      if (page !== undefined && (!Number.isSafeInteger(page) || page < 1)) throw new Error("page must be a positive page number.");
      const offset = optionalNumber(value.offset, "offset");
      const find = optionalString(value.find, "find");
      const result = await host.read({ tab: tabId, mode, ...(find ? { find } : {}), ...(frame && { frame }), ...(page !== undefined && { page }), ...(signal && { signal }), ...(offset !== undefined ? { offset: Math.max(0, Math.floor(offset)) } : {}), ...by() });
      const parts = [describeBrowserTab(result.tab)];
      if (!result.text) parts.push(find ? `Nothing on the page mentions "${find}".` : "The page has no readable content yet.");
      else parts.push("", result.text);
      if (result.nextOffset !== null) parts.push("", `Showing up to character ${result.nextOffset} of ${result.total}. Read on with offset ${result.nextOffset}.`);
      return text(parts.join("\n"), { tab: tabId, mode, total: result.total, nextOffset: result.nextOffset });
    },
  };

  const screenshot: HostTool = {
    name: "browser_screenshot",
    description: "Take a picture of a browser tab as it looks now: the visible part of the page, one element (ref), or the whole page (fullPage). Only a viewport picture's coordinates map directly to browser_click x and y. After inspecting an element or whole-page picture, use refs or take a viewport picture before clicking by coordinates.",
    parameters: {
      type: "object",
      properties: {
        tab: tabParameter,
        ref: refParameter,
        fullPage: { type: "boolean", description: "Capture the whole page instead of the visible part, up to 8,000 pixels tall." },
      },
      additionalProperties: false,
    } as any,
    async execute(params, { signal }) {
      const value = params as { tab?: unknown; ref?: unknown; fullPage?: unknown };
      const tabId = await resolveTab(value.tab, signal);
      const ref = optionalString(value.ref, "ref");
      used(tabId);
      const shot = await host.screenshot({ tab: tabId, ...(ref ? { ref } : {}), ...(value.fullPage === true ? { fullPage: true } : {}), ...(signal && { signal }), ...by() });
      return {
        content: [
          { type: "text" as const, text: `${describeBrowserTab(shot.tab)}\nPicture: ${shot.width}×${shot.height} page pixels.` },
          { type: "image" as const, data: shot.data, mimeType: shot.mimeType },
        ],
        details: { tab: tabId, width: shot.width, height: shot.height },
      };
    },
  };

  const click: HostTool = {
    name: "browser_click",
    description: "Click an element by ref, or viewport x and y from a viewport screenshot. Supports double-click, mouse button, and held modifiers. Waits briefly for what the click starts, and says whether it led to a new page.",
    parameters: {
      type: "object",
      properties: {
        tab: tabParameter,
        ref: refParameter,
        x: { type: "number", minimum: 0, description: "Horizontal position in page pixels, with y, when there is no ref." },
        y: { type: "number", minimum: 0, description: "Vertical position in page pixels, with x, when there is no ref." },
        double: { type: "boolean", description: "Double-click." },
        button: { type: "string", enum: ["left", "right", "middle"], description: "Defaults to left. Native browser menus still need the person; use this for page-defined context menus." },
        modifiers: { type: "array", items: { type: "string", enum: ["Alt", "Control", "Meta", "Shift"] }, description: "Modifier keys held for the click." },
      },
      additionalProperties: false,
    } as any,
    async execute(params, { signal }) {
      const value = params as { tab?: unknown; ref?: unknown; x?: unknown; y?: unknown; double?: unknown; button?: unknown; modifiers?: unknown };
      const tabId = await resolveTab(value.tab, signal);
      const ref = optionalString(value.ref, "ref");
      const x = optionalNumber(value.x, "x");
      const y = optionalNumber(value.y, "y");
      const button = value.button === undefined ? undefined : value.button;
      if (button !== undefined && button !== "left" && button !== "right" && button !== "middle") throw new Error("button must be left, right, or middle.");
      if (value.modifiers !== undefined && (!Array.isArray(value.modifiers) || value.modifiers.some((key) => !["Alt", "Control", "Meta", "Shift"].includes(key)))) throw new Error("modifiers must contain Alt, Control, Meta, or Shift.");
      const modifiers = value.modifiers as BrowserMouseModifier[] | undefined;
      used(tabId);
      const result = await host.click({ tab: tabId, ...(ref ? { ref } : {}), ...(x !== undefined ? { x } : {}), ...(y !== undefined ? { y } : {}), ...(button ? { button } : {}), ...(modifiers ? { modifiers } : {}), ...(value.double === true ? { double: true } : {}), ...(signal ? { signal } : {}), ...by() });
      return text(describeAction(result, ref ? `Clicked ${ref}.` : `Clicked at ${x}, ${y}.`), { tab: tabId, navigated: result.navigated });
    },
  };

  const hover: HostTool = {
    name: "browser_hover",
    description: "Move the pointer over an element by ref or viewport x and y to reveal hover menus and tooltips. Read the page afterwards to see what appeared.",
    parameters: { type: "object", properties: { tab: tabParameter, ref: refParameter, x: { type: "number", minimum: 0 }, y: { type: "number", minimum: 0 } }, additionalProperties: false } as any,
    async execute(params, { signal }) {
      const value = params as { tab?: unknown };
      const tab = await resolveTab(value.tab, signal);
      const point = target(params, "Hover target");
      used(tab);
      const result = await host.hover({ tab, ...point, ...(signal ? { signal } : {}), ...by() });
      return text(describeAction(result, "Moved the pointer over the target."), { tab });
    },
  };

  const drag: HostTool = {
    name: "browser_drag",
    description: "Drag from one observed target to another, using refs or viewport x and y. Supports sliders, custom drag handles, and HTML drag-and-drop. Both targets must be visible in the same viewport; scroll first if needed.",
    parameters: { type: "object", properties: { tab: tabParameter, from: targetParameter, to: targetParameter }, required: ["from", "to"], additionalProperties: false } as any,
    async execute(params, { signal }) {
      const value = params as { tab?: unknown; from?: unknown; to?: unknown };
      const from = target(value.from, "from"), to = target(value.to, "to");
      const tab = await resolveTab(value.tab, signal);
      used(tab);
      const result = await host.drag({ tab, from, to, ...(signal ? { signal } : {}), ...by() });
      return text(describeAction(result, "Dragged between the targets."), { tab });
    },
  };

  const upload: HostTool = {
    name: "browser_upload",
    description: "Set a file upload field (its ref from browser_read) to local files by absolute path, without a native file chooser. This shares those files with the site, which may upload immediately; use only files and a destination authorized by the person's task. An empty paths array clears the field. Folder inputs are unsupported.",
    parameters: { type: "object", properties: { tab: tabParameter, ref: refParameter, paths: { type: "array", maxItems: 100, items: { type: "string", minLength: 1 }, description: "Absolute paths to existing files, or [] to clear the field." } }, required: ["ref", "paths"], additionalProperties: false } as any,
    async execute(params, { signal }) {
      const value = params as { tab?: unknown; ref?: unknown; paths?: unknown };
      const ref = optionalString(value.ref, "ref");
      if (!ref || !Array.isArray(value.paths) || value.paths.length > 100 || value.paths.some((path) => typeof path !== "string" || !path)) throw new Error("browser_upload needs a file input ref and up to 100 absolute file paths.");
      const tab = await resolveTab(value.tab, signal);
      used(tab);
      const result = await host.upload({ tab, ref, paths: value.paths as string[], ...(signal ? { signal } : {}), ...by() });
      return text(describeAction(result, value.paths.length ? `Attached ${value.paths.length} file(s). Check the page for upload completion.` : "Cleared the file field."), { tab, files: value.paths.length });
    },
  };

  const downloads: HostTool = {
    name: "browser_downloads",
    description: "List the tab's latest 50 downloads from this app launch, newest first: id, URL, filename, bytes, status, and completed local path. seconds optionally waits for transfers already in progress, up to 60 seconds. Start the download first; a path appears only after it completes. Use the normal file tools to read the saved file.",
    parameters: { type: "object", properties: { tab: tabParameter, seconds: { type: "number", minimum: 0, maximum: 60, description: "Wait this long for active transfers. Defaults to 0." } }, additionalProperties: false } as any,
    async execute(params, { signal }) {
      const value = params as { tab?: unknown; seconds?: unknown };
      const tab = await resolveTab(value.tab, signal);
      const seconds = Math.min(60, Math.max(0, optionalNumber(value.seconds, "seconds") ?? 0));
      used(tab);
      const result = await host.downloads({ tab, seconds, ...(signal ? { signal } : {}), ...by() });
      return text(`${describeBrowserTab(result.tab)}\n${result.downloads.length ? JSON.stringify(result.downloads, null, 2) : "No downloads observed for this tab during this app launch."}`, { tab, downloads: result.downloads });
    },
  };

  const type: HostTool = {
    name: "browser_type",
    description: "Type text into a field. With a ref, the field's current contents are replaced unless clear is false; for a drop-down list, text picks the option whose value or label matches. Without a ref, the text goes where the cursor is. submit presses Enter afterwards.",
    parameters: {
      type: "object",
      properties: {
        tab: tabParameter,
        ref: refParameter,
        text: { type: "string", description: "The text to type, or the option to choose. Empty text with a ref clears the field." },
        clear: { type: "boolean", description: "Replace what the field holds. Defaults to true with a ref, false without." },
        submit: { type: "boolean", description: "Press Enter after typing." },
      },
      required: ["text"],
      additionalProperties: false,
    } as any,
    async execute(params, { signal }) {
      const value = params as { tab?: unknown; ref?: unknown; text?: unknown; clear?: unknown; submit?: unknown };
      if (typeof value.text !== "string") throw new Error("browser_type needs text.");
      const tabId = await resolveTab(value.tab, signal);
      const ref = optionalString(value.ref, "ref");
      used(tabId);
      const result = await host.type({
        tab: tabId,
        text: value.text,
        ...(ref ? { ref } : {}),
        ...(typeof value.clear === "boolean" ? { clear: value.clear } : {}),
        ...(value.submit === true ? { submit: true } : {}),
        ...(signal ? { signal } : {}),
        ...by(),
      });
      return text(describeAction(result, `Typed ${value.text.length} characters${ref ? ` into ${ref}` : ""}${value.submit === true ? " and pressed Enter" : ""}.`), { tab: tabId, navigated: result.navigated });
    },
  };

  const press: HostTool = {
    name: "browser_press",
    description: "Press keys in a browser tab, in order: names such as Enter, Tab, Escape, ArrowDown, PageDown, or combinations such as Shift+Tab and Meta+A, separated by spaces. A ref focuses that element and presses the keys in one operation, so another Chat cannot move focus between them.",
    parameters: {
      type: "object",
      properties: {
        tab: tabParameter,
        ref: refParameter,
        keys: { type: "string", minLength: 1, description: "For example \"Enter\", \"Tab Tab Enter\", or \"Meta+A Backspace\"." },
      },
      required: ["keys"],
      additionalProperties: false,
    } as any,
    async execute(params, { signal }) {
      const value = params as { tab?: unknown; ref?: unknown; keys?: unknown };
      const keys = optionalString(value.keys, "keys");
      if (!keys?.trim()) throw new Error("browser_press needs keys.");
      const tabId = await resolveTab(value.tab, signal);
      used(tabId);
      const ref = optionalString(value.ref, "ref");
      const result = await host.press({ tab: tabId, keys, ...(ref ? { ref } : {}), ...(signal ? { signal } : {}), ...by() });
      return text(describeAction(result, `Pressed ${keys.trim()}.`), { tab: tabId, navigated: result.navigated });
    },
  };

  const scroll: HostTool = {
    name: "browser_scroll",
    description: "Scroll to an element with ref alone. Give ref plus direction to scroll inside that element's panel, or viewport x and y to aim the wheel over a panel. Without a target, scroll at the viewport center. amount is screenfuls (1 by default), direction defaults to down.",
    parameters: {
      type: "object",
      properties: {
        tab: tabParameter,
        ref: refParameter,
        x: { type: "number", minimum: 0 },
        y: { type: "number", minimum: 0 },
        direction: { type: "string", enum: ["up", "down", "left", "right"], description: "Defaults to down." },
        amount: { type: "number", exclusiveMinimum: 0, description: "How many screenfuls. Defaults to 1." },
      },
      additionalProperties: false,
    } as any,
    async execute(params, { signal }) {
      const value = params as { tab?: unknown; ref?: unknown; x?: unknown; y?: unknown; direction?: unknown; amount?: unknown };
      const tabId = await resolveTab(value.tab, signal);
      const ref = optionalString(value.ref, "ref");
      const direction = value.direction === "up" || value.direction === "left" || value.direction === "right" ? value.direction : "down";
      const amount = optionalNumber(value.amount, "amount");
      const x = optionalNumber(value.x, "x"), y = optionalNumber(value.y, "y");
      const intoView = Boolean(ref && value.direction === undefined && amount === undefined);
      used(tabId);
      const result = await host.scroll({ tab: tabId, ...(ref ? { ref } : {}), ...(!intoView ? { direction } : {}), ...(x !== undefined ? { x } : {}), ...(y !== undefined ? { y } : {}), ...(amount !== undefined ? { amount } : {}), ...(signal ? { signal } : {}), ...by() });
      return text(`${intoView ? `Scrolled to ${ref}.` : `Scrolled ${direction}.`}\n${describeBrowserTab(result.tab)}`, { tab: tabId });
    },
  };

  const evaluate: HostTool = {
    name: "browser_evaluate",
    description: "Run JavaScript in a browser tab's page and return its result as text (promises are awaited, values returned as JSON). Use it to read what the page structure does not show, or to check a page you are building.",
    parameters: {
      type: "object",
      properties: {
        tab: tabParameter,
        script: { type: "string", minLength: 1, description: "An expression, for example document.title or (async () => { … })()." },
      },
      required: ["script"],
      additionalProperties: false,
    } as any,
    async execute(params, { signal }) {
      const value = params as { tab?: unknown; script?: unknown };
      const script = optionalString(value.script, "script");
      if (!script?.trim()) throw new Error("browser_evaluate needs a script.");
      const tabId = await resolveTab(value.tab, signal);
      used(tabId);
      const result = await host.evaluate({ tab: tabId, script, ...(signal ? { signal } : {}), ...by() });
      return text(`${describeBrowserTab(result.tab)}\nResult:\n${result.result}`, { tab: tabId });
    },
  };

  const dialog: HostTool = {
    name: "browser_dialog",
    description: "Answer the JavaScript dialog shown by browser_tabs. For a prompt, supply the text to enter.",
    parameters: { type: "object", properties: { tab: tabParameter, action: { type: "string", enum: ["accept", "dismiss"] }, promptText: { type: "string" } }, required: ["action"], additionalProperties: false },
    async execute(params, { signal }) {
      if (params.action !== "accept" && params.action !== "dismiss") throw new Error("Choose accept or dismiss.");
      const tab = await resolveTab(params.tab, signal);
      const promptText = params.promptText;
      if (promptText !== undefined && typeof promptText !== "string") throw new Error("promptText must be text.");
      const result = await host.dialog({ tab, accept: params.action === "accept", ...(promptText !== undefined && { promptText }), signal, ...by() });
      used(tab);
      return text(describeBrowserTab(result), { tab });
    },
  };

  const wait: HostTool = {
    name: "browser_wait",
    description: "Wait for text, a CSS selector or ref, network idle, or page load. Defaults to 10 seconds, maximum 60.",
    parameters: {
      type: "object",
      properties: {
        tab: tabParameter,
        frame: { type: "string", description: "Frame id from browser_read." },
        ref: refParameter,
        selector: { type: "string", description: "A CSS selector for a control, including one that has yet to appear." },
        state: { type: "string", enum: ["present", "visible", "enabled", "network-idle"] },
        text: { type: "string", description: "Text to wait for, ignoring case. Omit it to wait for loading to finish." },
        seconds: { type: "number", minimum: 0, description: "The longest to wait. Defaults to 10." },
      },
      additionalProperties: false,
    } as any,
    async execute(params, { signal }) {
      const value = params as { tab?: unknown; text?: unknown; seconds?: unknown };
      const tabId = await resolveTab(value.tab, signal);
      const wanted = optionalString(value.text, "text");
      const ref = optionalString(params.ref, "ref"), selector = optionalString(params.selector, "selector");
      const frame = optionalString(params.frame, "frame");
      const state = optionalString(params.state, "state") as BrowserWaitState | undefined;
      if (state && !["present", "visible", "enabled", "network-idle"].includes(state)) throw new Error("Unknown wait state.");
      if ([wanted, ref, selector, state === "network-idle"].filter(Boolean).length > 1 || (state && state !== "network-idle" && !ref && !selector)) throw new Error("Choose text, a ref, a selector, or network-idle.");
      const seconds = Math.min(60, Math.max(0, optionalNumber(value.seconds, "seconds") ?? 10));
      used(tabId);
      const result = await host.wait({ tab: tabId, seconds, ...(ref && { ref }), ...(selector && { selector }), ...(state && { state }), ...(frame && { frame }), ...(wanted ? { text: wanted } : {}), ...(signal ? { signal } : {}), ...by() });
      const condition = wanted ?? [ref ?? selector, state ?? "present"].filter(Boolean).join(" ");
      const outcome = result.found === true
        ? `Condition met: ${condition}.`
        : result.found === false ? `Condition "${condition}" was not met within ${seconds} s.` : result.tab.loading ? `Still loading after ${seconds} s.` : "The page has finished loading.";
      return text(`${outcome}\n${describeBrowserTab(result.tab)}`, { tab: tabId, found: result.found });
    },
  };

  const close: HostTool = {
    name: "browser_close",
    description: "Close a browser tab this Chat opened. The person's tabs, and tabs another Chat opened, stay open.",
    parameters: {
      type: "object",
      properties: { tab: { type: "string", minLength: 1, description: "The tab id to close." } },
      required: ["tab"],
      additionalProperties: false,
    } as any,
    async execute(params, { signal }) {
      const value = params as { tab?: unknown };
      const tabId = optionalString(value.tab, "tab");
      if (!tabId) throw new Error("browser_close needs a tab id.");
      const closed = await host.close({ tab: tabId, ...(signal && { signal }), ...by() });
      if (closed?.pending) return text(describeBrowserTab(closed.pending), { tab: tabId });
      if (owner && remembered.get(owner) === tabId) remembered.delete(owner);
      if (lastTab === tabId) lastTab = null;
      // The action ran as called; the receipt says what it cost.
      return text(closed?.leftUnconfirmed
        ? `Closed tab ${tabId}. The page had asked to be confirmed before closing, as a page with unsaved changes does; anything unsaved there is gone.`
        : `Closed tab ${tabId}.`, { tab: tabId });
    },
  };

  return [tabs, open, navigate, read, screenshot, click, hover, drag, upload, downloads, type, press, scroll, evaluate, wait, dialog, close];
}
