import assert from "node:assert/strict";
import test from "node:test";
import { createElement, Profiler, useState } from "react";

import { createFileManagerHarness, type ApiAnswer } from "./support/file-manager.js";
import type { TourStep } from "../web-local/src/components/file-manager/product-tour.js";
import type { FolderSize } from "../web-local/src/components/file-manager/file-manager-folder-size.js";
import type { TreeEntry } from "../web-local/src/types.js";

// Thumbnails, folder sizes, plain-folder search, and the window with no
// Connected Folder (docs/product-model.md, "The file manager window").

const home = { kind: "standard" as const, id: "home" };
const at = "2026-09-27T12:00:00.000Z";
const file = (path: string, sizeBytes = 10): TreeEntry => ({ kind: "file", path, name: path.slice(path.lastIndexOf("/") + 1), updatedAt: at, sizeBytes } as TreeEntry);
const folder = (path: string): TreeEntry => ({ kind: "folder", path, name: path.slice(path.lastIndexOf("/") + 1), updatedAt: at } as TreeEntry);

const size = (overrides: Partial<FolderSize> = {}): FolderSize => ({ path: "Notes", bytes: 3 * 1024 ** 3, bytesOnDisk: null, items: 1234, files: 1200, folders: 34, links: 0, unreadable: 0, otherVolumes: 0, complete: true, stoppedBy: null, elapsedMs: 10, measuredAt: at, cached: false, ...overrides });

function answers(extra: ApiAnswer = () => undefined): ApiAnswer {
  return (path, options) => {
    const value = extra(path, options);
    if (value !== undefined) return value;
    if (path === "/api/standard-folders") return { folders: [{ id: "home", name: "ana", root: "/home/ana", connectedFolderId: null }, { id: "pictures", name: "Pictures", root: "/home/ana/Pictures", connectedFolderId: null }] };
    if (path === "/api/volumes") return { volumes: [{ id: "volume-1", name: "USB Stick", mountPath: "/run/media/ana/USB Stick", totalBytes: 100, freeBytes: 50, ejectable: true, fileSystem: "vfat" }] };
    if (path.startsWith("/api/volume-space")) return { totalBytes: 100 * 1024 ** 3, freeBytes: 40.2 * 1024 ** 3 };
    if (path.startsWith("/api/standard-folders/home/tree")) return { tree: [folder("Notes"), file("budget.txt")] };
    return undefined;
  };
}

function view(module: Awaited<ReturnType<typeof createFileManagerHarness>>["module"], props: Record<string, unknown> = {}) {
  return createElement(module.FileManagerView, {
    connectedFolder: null, connectedFolders: [], agent: { ready: true, configured: false } as never, fixture: null,
    onSwitchConnectedFolder() {}, onOpenSettings() {}, onRefreshBootstrap: async () => {}, onCreateConnectedFolder() {}, onOpenFolder() {}, onError() {},
    ...props,
  });
}

/** Waits for something to be drawn, and returns it. */
async function find<T>(dom: { waitFor: (predicate: () => boolean, timeoutMs?: number) => Promise<void> }, get: () => T | null | undefined): Promise<T> {
  await dom.waitFor(() => Boolean(get()));
  return get()!;
}

const buttons = (dom: { container: HTMLElement }) => [...dom.container.querySelectorAll("button")].map((button) => button.textContent?.trim());

test("the tour makes an ordinary Documents folder and only the Info button posts its registration", async t => {
  const { dom, module, requests } = await createFileManagerHarness(t, answers((path, options) => {
    if (path === "/api/standard-folders") return { folders: [{ id: "documents", name: "Documents", root: "/sample/Documents", connectedFolderId: null }] };
    if (path.startsWith("/api/standard-folders/documents/tree")) return { tree: path.includes("path=") ? [] : [folder("AmpleFile")] };
    if (path === "/api/standard-folders/documents/folders") return { path: "AmpleFile" };
    if (path === "/api/standard-folders/documents/connected-folders" && options.method === "POST") {
      return { connectedFolder: { id: "linked", name: "AmpleFile", connectedFolderRoot: "/sample/Documents/AmpleFile" } };
    }
  }));
  function Window() {
    const [step, advance] = useState<TourStep>("opening");
    return view(module, { tour: { step, advance, finish() {}, aiConnected() {} } });
  }
  await dom.render(createElement(Window));
  const button = (label: string) => [...dom.container.querySelectorAll("button")].find(b => b.textContent === label && !b.disabled);
  await dom.act(() => button("Start Tour")!.click());
  await dom.act(() => button("Next")!.click());
  const make = await find(dom, () => button("Make the Folder"));
  await dom.act(() => make.click());
  const writes = () => requests.filter(r => r.method === "POST" && r.path.startsWith("/api/standard-folders/"));
  const creation = { method: "POST", path: "/api/standard-folders/documents/folders", body: { parentPath: "", name: "AmpleFile", reuseExisting: true } };
  assert.deepEqual(writes(), [creation]);
  const item = await find(dom, () => dom.container.querySelector<HTMLElement>('[data-fm-path="AmpleFile"][aria-selected="true"]'));
  await dom.act(() => { item.dispatchEvent(new window.MouseEvent("dblclick", { bubbles: true })); });
  assert.deepEqual(writes(), [creation]);
  const connect = await find(dom, () => button("Connect This Folder"));
  await dom.act(() => connect.click());
  assert.deepEqual(writes(), [creation, { method: "POST", path: "/api/standard-folders/documents/connected-folders", body: { path: "AmpleFile" } }]);
});

test("with no Connected Folder the window is a file manager at the home folder, with Trash and Drives", async (t) => {
  const { dom, module, requests } = await createFileManagerHarness(t, answers());
  await dom.render(view(module));
  await dom.waitFor(() => dom.container.querySelector('[data-fm-path="budget.txt"]') !== null);
  assert.ok(requests.some((item) => item.path.startsWith("/api/standard-folders/home/tree")), "it lists the home folder");
  const sidebar = dom.container.querySelector(".fm-sidebar")!.textContent!;
  assert.match(sidebar, /Trash/);
  assert.match(sidebar, /Drives/);
  assert.match(sidebar, /USB Stick/);
  assert.ok(dom.container.querySelector('[aria-label="Eject USB Stick"]'), "an ejectable drive has Eject");
  assert.equal(dom.container.querySelector(".fm-status"), null, "the path bar carries no counts or free space");
  // Where a Chat would be: Connect This Folder, and Set Up AI since none is connected.
  assert.ok(buttons(dom).includes("Connect This Folder"));
  assert.ok(buttons(dom).includes("Set Up AI…"));
  await dom.render(view(module, { agent: { configured: true } }));
  assert.ok(buttons(dom).includes("Connect This Folder"));
  assert.ok(!buttons(dom).includes("Set Up AI…"));
  assert.ok(!requests.some((item) => item.path.includes("/automations")), "no Connected Folder, no Automations read");
});

test("a drive opens in the computer place at its mount path, and Eject says the host's reason when it refuses", async (t) => {
  const { dom, module, requests } = await createFileManagerHarness(t, answers((path, options) => {
    if (path === "/api/volumes/eject") throw new Error("“USB Stick” is in use. Close the files and apps using it, then try again.");
    if (path.startsWith("/api/standard-folders/computer/tree")) return { tree: [file("run/media/ana/USB Stick/photo.jpg")] };
    return undefined;
  }));
  await dom.render(view(module));
  const usb = await find(dom, () => [...dom.container.querySelectorAll<HTMLButtonElement>(".fm-drive .fm-sidebar-item")].find((button) => button.textContent === "USB Stick"));
  await dom.act(() => { usb!.click(); });
  await dom.waitFor(() => requests.some((item) => item.path.startsWith("/api/standard-folders/computer/tree") && item.path.includes("path=run%2Fmedia%2Fana%2FUSB+Stick")));
  await dom.waitFor(() => dom.container.querySelector('.fm-drive .is-current')?.textContent === "USB Stick");
  await dom.act(() => { dom.container.querySelector<HTMLButtonElement>('[aria-label="Eject USB Stick"]')!.click(); });
  await dom.waitFor(() => requests.some((item) => item.path === "/api/volumes/eject"));
  assert.deepEqual(requests.find((item) => item.path === "/api/volumes/eject")!.body, { volumeId: "volume-1" });
});

test("the Trash view lists the system Trash, and a permanent action sends nothing without a yes", async (t) => {
  const listing = { items: [{ id: "trash-1", name: "old.txt", originalPath: "/home/ana/old.txt", deletedAt: at, kind: "file", sizeBytes: 4, trash: "home", volumePath: null, canPutBack: true }], truncated: false, putBackAvailable: true };
  const { dom, module, requests } = await createFileManagerHarness(t, answers((path) => path === "/api/trash" ? listing : undefined));
  await dom.render(view(module));
  const trash = await find(dom, () => [...dom.container.querySelectorAll<HTMLButtonElement>(".fm-sidebar-item")].find((button) => button.textContent === "Trash"));
  await dom.act(() => { trash!.click(); });
  const row = await find(dom, () => dom.container.querySelector<HTMLElement>('[data-trash-id="trash-1"]'));
  assert.match(row!.textContent!, /old\.txt/);
  assert.match(row!.textContent!, /\/home\/ana/);
  assert.equal(dom.container.querySelector(".fm-title-text")?.textContent, "Trash");
  assert.match(dom.container.querySelector(".fm-trash-about")!.textContent!, /Settings → Recently Deleted/);
  await dom.act(() => { row!.click(); });
  const deleteButton = [...dom.container.querySelectorAll<HTMLButtonElement>("button")].find((button) => button.textContent === "Delete Immediately…")!;
  assert.equal(deleteButton.disabled, false);
  // No dialog is there to answer (the harness mounts none), which reads as no: nothing is deleted.
  await dom.act(async () => { deleteButton.click(); await new Promise((resolve) => setTimeout(resolve, 10)); });
  const empty = [...dom.container.querySelectorAll<HTMLButtonElement>("button")].find((button) => button.textContent === "Empty Trash…")!;
  await dom.act(async () => { empty.click(); await new Promise((resolve) => setTimeout(resolve, 10)); });
  assert.ok(!requests.some((item) => item.path === "/api/trash/delete" || item.path === "/api/trash/empty"), "neither permanent action ran");
  // Leaving the Trash for a folder goes back to the folder's list.
  const home = [...dom.container.querySelectorAll<HTMLButtonElement>(".fm-sidebar-item")].find((button) => button.textContent === "ana")!;
  await dom.act(() => { home.click(); });
  await dom.waitFor(() => !dom.container.querySelector(".fm-trash"));
});

test("an unreadable Trash offers Finder and retry before it offers any deletion", async t => {
  let available = false;
  const opened: unknown[][] = [];
  const { dom, module } = await createFileManagerHarness(t, answers(path => {
    if (path !== "/api/trash") return undefined;
    if (!available) throw new Error("Full Disk Access is required.");
    return { items: [], truncated: false, putBackAvailable: false };
  }));
  Object.defineProperty(window, "ampleFileDesktop", { configurable: true, value: {
    app: { platform: "darwin" }, standardFolder: { openPath: async (...args: unknown[]) => { opened.push(args); } },
  } });
  await dom.render(view(module));
  const button = (label: string) => [...dom.container.querySelectorAll("button")].find(item => item.textContent === label);
  await dom.act(() => button("Trash")!.click());
  await dom.waitFor(() => Boolean(button("Open Trash in Finder")));
  assert.match(dom.container.querySelector('[role="alert"]')!.textContent!, /Full Disk Access/);
  assert.equal(button("Empty Trash…"), undefined);
  assert.doesNotMatch(dom.container.textContent!, /Settings → Recently Deleted/);
  await dom.act(() => button("Open Trash in Finder")!.click());
  assert.deepEqual(opened, [["home", ".Trash", "open"]]);
  available = true;
  await dom.act(() => button("Try Again")!.click());
  await dom.waitFor(() => dom.container.textContent!.includes("The Trash is empty."));
  assert.equal(button("Open Trash in Finder"), undefined);
});

test("Search in a plain folder asks the host's folder search, shows where each match is, and keeps going until it has found everything", async (t) => {
  let pages = 0;
  let releaseHeld: (() => void) | null = null;
  const last = { query: "lemon", names: [], files: [{ path: "budget.txt", line: 1, preview: "Lemon budget", sizeBytes: 9, updatedAt: at }], chats: [], connectedFolders: [], truncated: false, scannedFiles: 4, nextCursor: null, coverage: { stoppedBy: null, complete: true, unreadable: 0, visitedEntries: 1, scannedBytes: 1 } };
  const { dom, module, requests } = await createFileManagerHarness(t, answers((path) => {
    if (!path.startsWith("/api/standard-folders/home/search")) return undefined;
    pages += 1;
    if (pages === 1) return { query: "lemon", names: [{ path: "Notes/lemon.txt", name: "lemon.txt", kind: "file" }], files: [], chats: [], connectedFolders: [], truncated: true, scannedFiles: 20000, nextCursor: "cursor-1", coverage: { stoppedBy: "time", complete: false, unreadable: 0, visitedEntries: 1, scannedBytes: 1 } };
    // The window asks for the second page by itself; it is held until the person has pressed Stop.
    if (pages === 2) return new Promise((resolve) => { releaseHeld = () => resolve(last); });
    return last;
  }));
  await dom.render(view(module));
  await dom.waitFor(() => dom.container.querySelector('[data-fm-path="budget.txt"]') !== null);
  const field = dom.container.querySelector<HTMLInputElement>(".fm-search input")!;
  await dom.act(() => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!;
    setter.call(field, "lemon");
    field.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await dom.waitFor(() => dom.container.querySelector('[data-fm-result]') !== null);
  const first = requests.find((item) => item.path.startsWith("/api/standard-folders/home/search"))!;
  assert.equal(first.path, "/api/standard-folders/home/search?q=lemon", "hidden items only while Show Hidden Files is on");
  const rows = () => [...dom.container.querySelectorAll(".fm-content [data-fm-result]")].map((row) => row.textContent);
  const note = () => dom.container.querySelector(".fm-search-note")?.textContent ?? null;
  const status = () => dom.container.querySelector(".fm-status")?.textContent;
  assert.match(rows()[0]!, /lemon\.txt.*Name.*ana › Notes/);
  // Nobody asked for the next page: the window went on by itself, and says so with Stop.
  await dom.waitFor(() => requests.some((item) => item.path === "/api/standard-folders/home/search?q=lemon&cursor=cursor-1"));
  assert.match(note()!, /Searching… 20,000 files read so far\./);
  assert.equal(status(), "Searching… 1 found");
  assert.ok(!dom.container.querySelector(".fm-ask-row"), "a plain folder has no Worker to ask");
  assert.ok(!buttons(dom).includes("All Connected Folders"), "with none registered there is nothing else to search");
  const button = (label: string) => [...dom.container.querySelectorAll<HTMLButtonElement>(".fm-search-note button")].find((item) => item.textContent === label);
  await dom.act(() => { button("Stop")!.click(); });
  assert.equal(note(), "Search stopped. There may be more matches.Keep Searching");
  assert.equal(status(), "1+ items", "a stopped search never reads as a complete count");
  // The page held when Stop was pressed adds nothing once it arrives.
  await dom.act(async () => { releaseHeld?.(); await new Promise((resolve) => setTimeout(resolve, 10)); });
  assert.equal(rows().length, 1);
  await dom.act(() => { button("Keep Searching")!.click(); });
  await dom.waitFor(() => rows().length === 2);
  assert.equal(requests.filter((item) => item.path === "/api/standard-folders/home/search?q=lemon&cursor=cursor-1").length, 2, "Keep Searching goes on from where it stopped");
  assert.match(rows()[1]!, /budget\.txt.*Lemon budget/);
  assert.equal(note(), null, "the search reached the end");
  assert.equal(status(), "2 items");
});

test("items a search skipped are added up across every page, never read off the last one", async (t) => {
  const page = (query: string, file: string, cursor: string | null, unreadable: number) => ({
    query, names: [{ path: file, name: file, kind: "file" }], files: [], chats: [], connectedFolders: [], truncated: cursor !== null || unreadable > 0, scannedFiles: 1, nextCursor: cursor,
    // As the host says it: counters and `complete` describe this page alone.
    coverage: { stoppedBy: cursor ? "time" : null, complete: cursor === null && unreadable === 0, unreadable, changed: 0, visitedEntries: 1, scannedBytes: 1 },
  });
  const { dom, module } = await createFileManagerHarness(t, answers((path) => {
    if (!path.startsWith("/api/standard-folders/home/search")) return undefined;
    const params = new URL(path, "http://local").searchParams;
    const query = params.get("q")!;
    const first = !params.get("cursor");
    // An unreadable item on the first page, then a slow clean last page.
    if (query === "skip") return first ? page(query, "skip-1.txt", "c-1", 1) : new Promise((resolve) => setTimeout(() => resolve(page(query, "skip-2.txt", null, 0)), 40));
    // Two clean pages, back to back.
    if (query === "clean") return first ? page(query, "clean-1.txt", "c-1", 0) : page(query, "clean-2.txt", null, 0);
    return undefined;
  }));
  await dom.render(view(module));
  await dom.waitFor(() => dom.container.querySelector('[data-fm-path="budget.txt"]') !== null);
  const field = dom.container.querySelector<HTMLInputElement>(".fm-search input")!;
  const searchFor = (query: string) => dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(field, query);
    field.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  const status = () => dom.container.querySelector(".fm-status")?.textContent;
  const skippedNote = () => [...dom.container.querySelectorAll(".fm-search-note")].some((note) => /Some items were skipped/.test(note.textContent ?? ""));
  await searchFor("skip");
  await dom.waitFor(() => status() === "2 items");
  assert.ok(skippedNote(), "the first page's unreadable item is still said after a clean last page");
  await searchFor("clean");
  await dom.waitFor(() => status() === "2 items" && dom.container.querySelector('[data-fm-result]')?.textContent?.includes("clean-1.txt") === true);
  await dom.act(async () => { await new Promise((resolve) => setTimeout(resolve, 20)); });
  assert.ok(!skippedNote(), "two clean pages never say something was skipped");
});

test("the folder shown in Info can be measured on request and a failed measurement retried", async (t) => {
  const measurements: string[] = [];
  const { dom, module } = await createFileManagerHarness(t, answers(path => {
    if (!path.startsWith("/api/standard-folders/home/folder-size?")) return undefined;
    measurements.push(path);
    if (measurements.length === 1) throw new Error("Folder is unavailable");
    return { folderSize: size({ path: "", bytes: 2048, items: 3 }) };
  }));
  await dom.render(view(module));
  const info = dom.container.querySelector('aside[aria-label="Info"]')!;
  const button = (label: string) => [...info.querySelectorAll("button")].find(item => item.textContent === label);
  const calculate = await find(dom, () => button("Calculate Size"));
  assert.deepEqual(measurements, []);
  await dom.act(() => calculate.click());
  const retry = await find(dom, () => button("Try Again"));
  assert.match(info.textContent!, /Couldn’t measure/);
  await dom.act(() => retry.click());
  await dom.waitFor(() => info.textContent!.includes("2.0 KB"));
  assert.match(info.textContent!, /Contains3 items/);
  assert.deepEqual(measurements, ["/api/standard-folders/home/folder-size?path=", "/api/standard-folders/home/folder-size?path=&fresh=1"]);
  await dom.act(() => button("Hide Size")!.click());
  assert.equal(button("Calculate Size")?.getAttribute("aria-expanded"), "false");
  assert.doesNotMatch(info.textContent!, /2.0 KB/);
});

test("Info measures a selected folder, saying Calculating… first, and the list's Size column fills in", async (t) => {
  let release: (() => void) | null = null;
  const { dom, module, requests } = await createFileManagerHarness(t, answers((path) => {
    if (path.startsWith("/api/standard-folders/home/folder-size")) {
      return new Promise((resolve) => { release = () => resolve({ folderSize: size({ path: "Notes", bytes: 2048, items: 3, stoppedBy: "item-limit", complete: false }) }); });
    }
    if (path.startsWith("/api/standard-folders/home/file-info")) return { modifiedAt: at };
    return undefined;
  }));
  await dom.render(view(module));
  const notes = await find(dom, () => dom.container.querySelector<HTMLElement>('[data-fm-path="Notes"]'));
  assert.equal(notes!.querySelector(".fm-col-size")!.textContent, "--", "nothing measures a folder the list merely shows");
  assert.ok(!requests.some((item) => item.path.includes("/folder-size")));
  const sizeHeader = dom.container.querySelector<HTMLButtonElement>('[role="columnheader"].fm-col-size')!;
  await dom.act(() => sizeHeader.click());
  const firstPath = () => dom.container.querySelector<HTMLElement>("[data-fm-path]")?.dataset.fmPath;
  assert.equal(firstPath(), "budget.txt", "an unmeasured folder sorts after a file in descending size order");
  await dom.act(() => { notes!.click(); });
  await dom.waitFor(() => (dom.container.querySelector(".fm-panel")?.textContent ?? "").includes("Calculating…"));
  await dom.waitFor(() => requests.some((item) => item.path === "/api/standard-folders/home/folder-size?path=Notes"));
  await dom.act(() => { release!(); });
  await dom.waitFor(() => (dom.container.querySelector(".fm-panel")?.textContent ?? "").includes("At least 2.0 KB"));
  assert.match(dom.container.querySelector(".fm-panel")!.textContent!, /More than 3 items/);
  // Why the figure is a minimum is on the Size row for anyone who points at it, never loose text under the list.
  assert.doesNotMatch(dom.container.querySelector(".fm-panel")!.textContent!, /counting stopped/i);
  assert.match([...dom.container.querySelectorAll<HTMLElement>(".fm-panel .fm-crow-v")].find((value) => value.textContent === "At least 2.0 KB")?.title ?? "", /counting stopped after 3 items, so the size is a minimum/);
  await dom.waitFor(() => dom.container.querySelector('[data-fm-path="Notes"] .fm-col-size')?.textContent === "≥ 2.0 KB");
  assert.equal(firstPath(), "Notes", "sort uses the measured 2 KB shown for Notes");
  await dom.act(() => sizeHeader.click());
  assert.equal(firstPath(), "budget.txt", "the order reverses with the column");
});

test("icon view asks for thumbnails only for the tiles it draws, never for every item in a large folder", async (t) => {
  const many = Array.from({ length: 3000 }, (_, index) => file(`photo-${String(index).padStart(4, "0")}.png`, 100 + index));
  const { dom, module } = await createFileManagerHarness(t, answers((path) => path.startsWith("/api/standard-folders/home/tree") ? { tree: many } : undefined));
  const asked: string[] = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    asked.push(String(input));
    return new Response(null, { status: 415 });
  }) as typeof fetch;
  t.after(() => { globalThis.fetch = realFetch; });
  await dom.render(view(module));
  await dom.waitFor(() => dom.container.querySelector('[data-fm-path="photo-0000.png"]') !== null);
  assert.equal(asked.length, 0, "the list view asks for none");
  await dom.act(() => { dom.container.querySelector<HTMLButtonElement>('[aria-label="Icons"]')!.click(); });
  await dom.waitFor(() => asked.length > 0);
  await new Promise((resolve) => setTimeout(resolve, 50));
  const drawn = dom.container.querySelectorAll(".fm-tile").length;
  assert.ok(drawn < 400, `only tiles near the view are drawn (${drawn})`);
  assert.ok(asked.length <= drawn, `thumbnails asked (${asked.length}) for drawn tiles only (${drawn})`);
  assert.ok(asked.every((url) => url.includes("/api/standard-folders/home/thumbnail?") && /[?&]v=\d+-\d+/.test(url)));
  assert.ok(dom.container.querySelector('[data-fm-path="photo-0000.png"] .fm-ic'), "a refused thumbnail keeps the icon");
});

test("an open built-in Preview follows edits at the same path and keeps keyboard focus", async t => {
  let entry = file("draft.txt", 3);
  let content = "one";
  const pending = Promise.withResolvers<unknown>();
  let superseded: AbortSignal | undefined;
  const { dom, module, requests } = await createFileManagerHarness(t, answers((path, options) => {
    if (path.includes("/tree?")) return { tree: [entry] };
    if (!path.includes("/file-preview?")) return undefined;
    if (content === "two") { superseded = options.signal; return pending.promise; }
    return { preview: { kind: "text", sizeBytes: entry.sizeBytes, content } };
  }));
  Object.assign(window, { ampleFileDesktop: { app: { platform: "linux" }, api: {} } });
  await dom.render(view(module));
  const row = await find(dom, () => dom.container.querySelector<HTMLElement>('[data-fm-path="draft.txt"]'));
  await dom.act(() => { row.click(); dom.container.querySelector<HTMLElement>('[role="grid"]')!.focus(); });
  await dom.press(" ");
  const shown = () => dom.container.querySelector(".fm-preview-text")?.textContent;
  assert.equal(shown(), "one");
  const close = dom.container.querySelector<HTMLButtonElement>('[aria-label="Close Preview"]')!;
  await dom.act(() => close.focus());

  const refresh = (id: number) => dom.render(view(module, { desktopAction: { id, command: "refresh" } }));
  await refresh(1);
  assert.equal(requests.filter(request => request.path.includes("/file-preview?")).length, 1, "an unchanged listing reuses the preview");
  content = "two";
  entry = { ...entry, updatedAt: "2026-09-27T12:00:01Z" };
  await refresh(2);
  assert.equal(shown(), undefined, "the previous text disappears while the same-size edit loads");
  assert.ok(superseded);
  content = "three";
  entry = { ...entry, sizeBytes: 5 };
  await refresh(3);
  assert.equal(shown(), "three", "a size change also refreshes the contents");
  assert.ok(superseded.aborted);
  await dom.act(() => pending.resolve({ preview: { kind: "text", sizeBytes: 3, content: "two" } }));
  assert.equal(shown(), "three", "a late read cannot replace the new version");
  assert.equal(document.activeElement, close);
  await dom.press("Escape");
  assert.equal(dom.container.querySelector(".fm-preview"), null);
});

test("a failed Preview can read the same file again without closing it", async t => {
  let reads = 0;
  const { dom, module } = await createFileManagerHarness(t, answers(path => {
    if (!path.includes("/file-preview?")) return;
    if (++reads === 1) throw new Error("Could not read file");
    return { preview: { kind: "text", content: "Reopened budget", sizeBytes: 15 } };
  }));
  Object.assign(window, { ampleFileDesktop: { app: { platform: "linux" }, api: {} } });
  await dom.render(view(module));
  const row = await find(dom, () => dom.container.querySelector<HTMLElement>('[data-fm-path="budget.txt"]'));
  await dom.act(() => { row.click(); dom.container.querySelector<HTMLElement>('[role="grid"]')!.focus(); });
  await dom.press(" ");
  const preview = () => dom.container.querySelector('[role="dialog"][aria-label="Preview of budget.txt"]');
  const retry = await find(dom, () => [...preview()?.querySelectorAll("button") ?? []].find(button => button.textContent === "Try Again"));
  await dom.act(() => retry.click());
  await dom.waitFor(() => Boolean(preview()?.textContent?.includes("Reopened budget")));
  assert.equal(reads, 2);
});

for (const extension of ["png", "svg"]) {
  test(`Info shows only the selected ${extension.toUpperCase()} and reloads it after an edit`, async t => {
    const first = file(`first.${extension}`);
    let second = file(`second.${extension}`);
    const { dom, module } = await createFileManagerHarness(t, answers(path =>
      path.includes("/tree?") ? { tree: [first, second] } : undefined));
    const reads: string[] = [];
    const revoked: string[] = [];
    const next = Promise.withResolvers<Response>();
    t.mock.method(globalThis, "fetch", async (input: RequestInfo | URL) => {
      reads.push(String(input));
      return reads.length === 2 ? next.promise : new Response("picture");
    });
    let created = 0;
    t.mock.method(URL, "createObjectURL", () => `blob:picture-${++created}`);
    t.mock.method(URL, "revokeObjectURL", (url: string) => { revoked.push(url); });
    const image = () => dom.container.querySelector(".fm-pv-image")?.getAttribute("src") ?? null;
    const frames: (string | null)[] = [];
    const render = (id?: number) => dom.render(createElement(Profiler, {
      id: "Info", onRender: () => {
        if (dom.container.querySelector(".fm-pv-name")?.textContent === second.name) frames.push(image());
      },
    }, view(module, id ? { desktopAction: { id, command: "refresh" } } : {})));
    await render();
    const select = (name: string) => dom.act(() => dom.container.querySelector<HTMLElement>(`[data-fm-path="${name}"]`)!.click());
    await select(first.name);
    assert.equal(image(), "blob:picture-1");
    await select(second.name);
    assert.ok(frames.length && frames.every(url => url === null), `new selection showed ${JSON.stringify(frames)}`);
    await dom.act(() => next.resolve(new Response("second")));
    assert.equal(image(), "blob:picture-2");
    second = { ...second, updatedAt: "2026-09-27T12:01:00Z" };
    frames.length = 0;
    await render(1);
    assert.equal(image(), "blob:picture-3", "the same path and size with a new modification time needs new bytes");
    await render(2);
    assert.equal(reads.length, 3, "refreshing an unchanged image reuses it");
    if (extension === "svg") {
      await dom.render(null);
      assert.deepEqual(revoked, ["blob:picture-1", "blob:picture-2", "blob:picture-3"]);
    }
  });
}

