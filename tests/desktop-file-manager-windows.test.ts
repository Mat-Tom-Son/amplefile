import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { pageFateOnWindowClose } from "../desktop/src/browser-page-homes.js";
import { FileManagerWindows, ownerConnectedFolderId, parseWindowLocation, shownConnectedFolder } from "../desktop/src/file-manager-windows.js";
import {
  cascadeBounds,
  maximumRestoredWindows,
  parseWindowPlacements,
  placementsAfterClose,
  savePlacement,
  separateRestoredPlacements,
  serializeWindowPlacements,
  windowCascadeStep,
  type WindowPlacement,
} from "../desktop/src/window-placements.js";

const main = await readFile(new URL("../desktop/src/main.ts", import.meta.url), "utf8");
const browserHost = await readFile(new URL("../desktop/src/built-in-browser.ts", import.meta.url), "utf8");
const preload = await readFile(new URL("../desktop/src/preload.cts", import.meta.url), "utf8");
const openPathDrain = await readFile(new URL("../desktop/src/open-path-drain.ts", import.meta.url), "utf8");
const clipboardHook = await readFile(new URL("../web-local/src/components/file-manager/useFileClipboard.ts", import.meta.url), "utf8");

class FakeWindow {
  destroyed = false;
  constructor(readonly windowId: number) {}
  get id(): number {
    if (this.destroyed) throw new Error("Object has been destroyed");
    return this.windowId;
  }
  isDestroyed(): boolean { return this.destroyed; }
}

/** The body of one function or handler in main.ts, up to its closing line. */
function section(source: string, start: string, end = "\n}\n"): string {
  const index = source.indexOf(start);
  assert.ok(index >= 0, `main.ts has ${start}`);
  return source.slice(index, source.indexOf(end, index) + end.length);
}

// ── The window registry ─────────────────────────────────────────────────────

test("the registry numbers windows with the smallest free slot and keeps them in focus order", () => {
  const windows = new FileManagerWindows<FakeWindow>();
  const one = new FakeWindow(11);
  const two = new FakeWindow(12);
  const three = new FakeWindow(13);
  assert.equal(windows.add(one).slot, 1);
  assert.equal(windows.add(two).slot, 2);
  assert.deepEqual(windows.windows(), [two, one], "the newest window is in front");
  windows.focus(one);
  assert.equal(windows.mostRecent()?.window, one);
  windows.remove(one);
  assert.equal(windows.add(three).slot, 1, "a closed window's slot is used again");
  assert.equal(windows.size, 2);
  two.destroyed = true;
  assert.deepEqual(windows.windows(), [three], "a destroyed window is never a target");
  assert.equal(windows.entry(two), null);
  windows.focus(two);
  assert.equal(windows.remove(two)?.window, two);
  assert.throws(() => windows.add(new FakeWindow(14), 1), /taken/);
  assert.equal(windows.add(new FakeWindow(15), 5).slot, 5, "a saved window keeps its slot");
});

test("a command goes to the window it was given in, else the front window; nothing else is a file manager window", () => {
  const windows = new FileManagerWindows<FakeWindow>();
  const one = new FakeWindow(1);
  const two = new FakeWindow(2);
  windows.add(one);
  windows.add(two);
  windows.focus(one);
  assert.equal(windows.target(two)?.window, two, "the menu used in a window, or the window that asked");
  assert.equal(windows.target(undefined)?.window, one, "no window given: the front one");
  assert.equal(windows.target({ id: 999 })?.window, one, "the popover or a browser pop-up is not a file manager window");
  assert.equal(windows.has({ id: 999 }), false);
  const empty = new FileManagerWindows<FakeWindow>();
  assert.equal(empty.target(undefined), null);
  assert.equal(empty.mostRecent(), null);
});

test("registering a still-hidden window keeps commands and menu state with the last focused window", () => {
  const windows = new FileManagerWindows<FakeWindow>();
  const front = new FakeWindow(1);
  const opening = new FakeWindow(2);
  windows.add(front);
  windows.focus(front);
  windows.updateMenuState(front, { showHiddenFiles: true });
  windows.add(opening);
  assert.equal(windows.target()?.window, front);
  assert.equal(windows.menuState().showHiddenFiles, true);
  assert.equal(windows.target(opening)?.window, opening, "a request with an explicit window keeps its destination");
  windows.focus(opening);
  assert.equal(windows.target()?.window, opening);
  assert.equal(windows.menuState().showHiddenFiles, false);
  windows.remove(opening);
  assert.equal(windows.target()?.window, front);
});

test("each window keeps its own menu state, and the application menu shows the front window's", () => {
  const windows = new FileManagerWindows<FakeWindow>();
  const one = new FakeWindow(1);
  const two = new FakeWindow(2);
  windows.add(one);
  windows.add(two);
  const closed = { folderTabsOpen: false, showTabBar: false };
  assert.deepEqual(windows.menuState(), { connectedFolderOpen: false, showHiddenFiles: false, ...closed });
  windows.updateMenuState(one, { connectedFolderOpen: true, showHiddenFiles: true, folderTabsOpen: true, showTabBar: true });
  assert.deepEqual(windows.menuState(), { connectedFolderOpen: false, showHiddenFiles: false, ...closed }, "window 2 is in front");
  windows.focus(one);
  assert.deepEqual(windows.menuState(), { connectedFolderOpen: true, showHiddenFiles: true, folderTabsOpen: true, showTabBar: true }, "each window's own folder tabs and Show Tab Bar");
  windows.updateMenuState(one, { showHiddenFiles: false, unknown: 1 });
  assert.deepEqual(windows.entry(one)?.menuState, { connectedFolderOpen: true, showHiddenFiles: false, folderTabsOpen: true, showTabBar: true }, "a key left out keeps its value");
  assert.equal(windows.updateMenuState({ id: 99 }, { connectedFolderOpen: true }), null);
  assert.equal(windows.updateMenuState(null, { connectedFolderOpen: true }), null);
});

test("a location handed to a window waits for that window's renderer alone, and is taken once", async () => {
  const windows = new FileManagerWindows<FakeWindow, { path: string }>();
  const one = new FakeWindow(1);
  const two = new FakeWindow(2);
  windows.add(one);
  windows.add(two);
  assert.equal(windows.handOpenLocation(two, { token: "t-2", location: { path: "Projects" } }), true);
  assert.equal(await windows.takeOpenLocation(one), null, "another window never takes it");
  windows.acknowledgeOpenLocation(one, "t-2");
  assert.deepEqual(await windows.takeOpenLocation(two), { token: "t-2", location: { path: "Projects" } });
  assert.equal(await windows.takeOpenLocation(two), null, "taken once");
  windows.handOpenLocation(one, { token: "t-1", location: { path: "Docs" } });
  windows.acknowledgeOpenLocation(one, "other");
  assert.notEqual(windows.entry(one)?.pendingOpenLocation, null, "only its own token clears it");
  windows.acknowledgeOpenLocation(one, "t-1");
  assert.equal(windows.entry(one)?.pendingOpenLocation, null);
  assert.equal(windows.handOpenLocation({ id: 42 }, { token: "x", location: { path: "" } }), false);
});

/** Whether a promise has settled yet, without waiting for it. */
async function settled(promise: Promise<unknown>): Promise<boolean> {
  let done = false;
  void promise.then(() => { done = true; });
  await new Promise((resolve) => setImmediate(resolve));
  return done;
}

test("a window owed a place answers its renderer's take only with that place, even when the renderer asks first", async () => {
  const windows = new FileManagerWindows<FakeWindow, { path: string }>();
  const two = new FakeWindow(2);
  windows.add(two);
  // The host is still resolving the folder it will hand this window when the renderer asks.
  assert.equal(windows.awaitOpenLocation(two), true);
  const take = windows.takeOpenLocation(two);
  assert.equal(await settled(take), false, "the take waits: an empty answer would show some other Connected Folder");
  windows.handOpenLocation(two, { token: "t-2", location: { path: "Garden" } });
  assert.deepEqual(await take, { token: "t-2", location: { path: "Garden" } });
  assert.equal(windows.entry(two)?.pendingOpenLocation, null, "taken once, by the take that waited");
  assert.equal(await windows.takeOpenLocation(two), null);
  assert.equal(windows.entry(two)?.awaitingOpenLocation, false);
});

test("a window owed a place that gets none hears there is nothing to take, and so does one that closes", async () => {
  const windows = new FileManagerWindows<FakeWindow, { path: string }>();
  const one = new FakeWindow(1);
  const two = new FakeWindow(2);
  windows.add(one);
  windows.add(two);
  windows.awaitOpenLocation(one);
  windows.awaitOpenLocation(two);
  const first = windows.takeOpenLocation(one);
  const second = windows.takeOpenLocation(two);
  windows.handOpenLocation(two, { token: "t-2", location: { path: "Garden" } });
  // The folders given to AmpleFile are all resolved: the windows handed none show their own place.
  windows.settleOpenLocation();
  assert.equal(await first, null);
  assert.deepEqual(await second, { token: "t-2", location: { path: "Garden" } });
  windows.awaitOpenLocation(one);
  const closing = windows.takeOpenLocation(one);
  one.destroyed = true;
  windows.remove(one);
  assert.equal(await closing, null);
  // A place handed before the renderer asks is kept for it, owed or not.
  const three = new FakeWindow(3);
  windows.add(three);
  windows.handOpenLocation(three, { token: "t-3", location: { path: "Docs" } });
  windows.awaitOpenLocation(three);
  windows.settleOpenLocation(three);
  assert.deepEqual(await windows.takeOpenLocation(three), { token: "t-3", location: { path: "Docs" } });
});

test("a window opened at a place has it before its renderer loads, on every way a window opens at a folder", () => {
  // The place is kept for the renderer as the window is registered, before its page loads.
  const create = section(main, "async function createFileManagerWindow(");
  const registered = create.indexOf("const entry = fileManagerWindows.add(window, slot);");
  const queued = create.indexOf("if (options.openAt) queueOpenLocation(window, options.openAt);");
  const owed = create.indexOf("else if (options.awaitingOpenLocation) openPaths.owe(window);");
  const loaded = create.indexOf("await loadMainRenderer(window);");
  assert.ok(registered >= 0 && queued > registered && owed > queued && loaded > owed, "registered, then handed its place (or owed one), then loaded");
  // New Window and Open in New Window: the place goes in with the window, never after it has loaded.
  const open = section(main, "async function openNewWindow(");
  assert.match(open, /createFileManagerWindow\(\{ cascadeFrom: source\?\.window \?\? null, fresh: true, openAt: location \}\)/);
  assert.doesNotMatch(open, /handOpenLocation\(/);
  // Folders given to AmpleFile (open-path-drain.ts): a request's further folders open each in a new window made at
  // its place, and the windows that come back while one is found are owed a place.
  const queue = section(main, "const openPaths = new OpenPathDrain<BrowserWindow, FolderLocation>({", "\n});\n");
  assert.match(queue, /frontWindow: \(\) => ensureWindow\(\{ awaitingOpenLocation: true \}\)/);
  assert.match(queue, /newWindow: \(location\) => createFileManagerWindow\(\{ cascadeFrom: frontWindow\(\), fresh: true, openAt: location \}\)/);
  assert.match(queue, /hand: \(window, location\) => handOpenLocation\(window, location\)/);
  assert.match(queue, /overdue: \(path\) => reportOpenPathOverdue\(path\)/);
  assert.match(section(main, "async function drainPendingOpenPaths("), /await openPaths\.drain\(\);/);
  const ensure = section(main, "function ensureWindow(");
  assert.match(ensure, /const awaitingOpenLocation = options\.awaitingOpenLocation \?\? openPaths\.busy;/);
  assert.match(ensure, /createFileManagerWindow\(\{ \.\.\.\(placement \? \{ placement \} : \{\}\), awaitingOpenLocation \}\)/);
  // A window owed a place is released only by the queue, once nothing can answer it: never by a timer of the host's.
  assert.doesNotMatch(main, /settleOpenLocation/);
  // A folder given up is never opened, and the person is told so.
  const overdue = section(main, "function reportOpenPathOverdue(");
  assert.match(overdue, /dialog\.showMessageBox\(window, options\)/);
  assert.match(overdue, /couldn’t open “\$\{basename\(path\) \|\| path\}”\./);
  // The renderer releases the window only once the host has answered its take.
  assert.match(preload, /take-open-location"\)\.then\(deliver\)\.catch\(\(\) => undefined\)\.finally\(\(\) => \{ if \(!disposed\) onTaken\?\.\(\); \}\)/);
});

test("a window whose tab in front is not in a Connected Folder shows none, and a Worker's page goes to one that shows it", () => {
  const windows = new FileManagerWindows<FakeWindow>();
  const front = new FakeWindow(1);
  const back = new FakeWindow(2);
  const quotes = { id: "space-aaaa", name: "Quotes", connectedFolderRoot: "/q" };
  const showing = windows.add(back);
  showing.connectedFolder = quotes;
  showing.location = { place: { kind: "connected-folder", id: "space-aaaa" }, path: "" };
  // The front window was in Quotes and has gone to Downloads: it still names Quotes for Open Recent, but shows none.
  const away = windows.add(front);
  away.connectedFolder = quotes;
  away.location = { place: { kind: "standard", id: "downloads" }, path: "" };
  assert.equal(shownConnectedFolder(away), null);
  assert.equal(windows.workerWindow("space-aaaa/conversation-1")?.window, back, "the window that shows Quotes, not the front one");
  // The computer place, the Trash, and Recents show no Connected Folder either.
  away.location = { place: { kind: "standard", id: "computer" }, path: "home" };
  assert.equal(shownConnectedFolder(away), null);
  away.location = { place: { kind: "connected-folder", id: "space-aaaa" }, path: "", view: "trash" };
  assert.equal(shownConnectedFolder(away), null);
  away.location = { place: { kind: "connected-folder", id: "space-aaaa" }, path: "", view: "recents" };
  assert.equal(shownConnectedFolder(away), null);
  showing.location = { place: { kind: "standard", id: "documents" }, path: "" };
  assert.equal(windows.workerWindow("space-aaaa/conversation-1")?.window, front, "nobody shows it: the front window");
  // Back in Quotes, the front window shows it again and comes first.
  away.location = { place: { kind: "connected-folder", id: "space-aaaa" }, path: "Inbox" };
  assert.deepEqual(shownConnectedFolder(away), quotes);
  assert.equal(windows.workerWindow("space-aaaa/conversation-1")?.window, front);
  // Before a renderer reports where it is, the Connected Folder it named counts.
  const fresh = windows.add(new FakeWindow(3));
  fresh.connectedFolder = quotes;
  assert.deepEqual(shownConnectedFolder(fresh), quotes);
  assert.deepEqual(parseWindowLocation({ place: { kind: "standard", id: "documents" }, path: "", view: "trash" }), { place: { kind: "standard", id: "documents" }, path: "", view: "trash" });
  assert.deepEqual(parseWindowLocation({ place: { kind: "standard", id: "documents" }, path: "", view: "other" }), { place: { kind: "standard", id: "documents" }, path: "" });
});

test("a Worker's window is the one showing its Connected Folder, else the front window", () => {
  const windows = new FileManagerWindows<FakeWindow>();
  const one = new FakeWindow(1);
  const two = new FakeWindow(2);
  const three = new FakeWindow(3);
  windows.add(one).connectedFolder = { id: "space-aaaa", name: "Quotes", connectedFolderRoot: "/q" };
  windows.add(two).connectedFolder = { id: "space-bbbb", name: "Receipts", connectedFolderRoot: "/r" };
  windows.add(three).connectedFolder = { id: "space-aaaa", name: "Quotes", connectedFolderRoot: "/q" };
  windows.focus(two);
  assert.equal(windows.workerWindow("space-aaaa/conversation-1")?.window, three, "the most recent window showing it");
  assert.equal(windows.workerWindow("space-bbbb/conversation-9")?.window, two);
  assert.equal(windows.workerWindow("space-cccc/conversation-1")?.window, two, "nobody shows it: the front window");
  assert.equal(windows.workerWindow(null)?.window, two, "the AmpleFile Agent or no owner: the front window");
  assert.equal(ownerConnectedFolderId("space-aaaa/conversation-1"), "space-aaaa");
  assert.equal(ownerConnectedFolderId("no-slash"), null);
  assert.equal(ownerConnectedFolderId("/leading"), null);
  assert.equal(ownerConnectedFolderId(undefined), null);
});

test("a location from a renderer is a place and a relative folder, never an absolute or escaping path", () => {
  assert.deepEqual(parseWindowLocation({ place: { kind: "standard", id: "documents" }, path: "Taxes/2026" }), { place: { kind: "standard", id: "documents" }, path: "Taxes/2026" });
  assert.deepEqual(parseWindowLocation({ place: { kind: "connected-folder", id: "space-1" }, path: "", select: "a.pdf" }), { place: { kind: "connected-folder", id: "space-1" }, path: "", select: "a.pdf" });
  for (const bad of [
    null, "Documents", [], { place: { kind: "standard", id: "documents" } },
    { place: { kind: "drive", id: "x" }, path: "" },
    { place: { kind: "standard", id: "" }, path: "" },
    { place: { kind: "standard", id: "documents" }, path: "/etc" },
    { place: { kind: "standard", id: "documents" }, path: "a/../../etc" },
    { place: { kind: "standard", id: "documents" }, path: "C:\\Windows" },
    { place: { kind: "standard", id: "documents" }, path: "a\0b" },
    { place: { kind: "standard", id: "documents" }, path: "", select: 3 },
  ]) assert.equal(parseWindowLocation(bad), null, JSON.stringify(bad));
});

// ── Where windows open and come back ────────────────────────────────────────

test("the one-window state file reads as window 1, and the list keeps one entry per slot", () => {
  assert.deepEqual(parseWindowPlacements({ x: 10.4, y: 20, width: 1440, height: 960, isMaximized: true }), [{ slot: 1, x: 10, y: 20, width: 1440, height: 960, isMaximized: true }]);
  assert.deepEqual(parseWindowPlacements({ windows: [
    { slot: 2, x: 5, y: 5, width: 100, height: 100 },
    { slot: 2, x: 9, y: 9, width: 100, height: 100 },
    { x: 1, y: 1, width: 100, height: 100 },
    { slot: 4, x: "no" },
  ] }), [
    { slot: 2, x: 5, y: 5, width: 100, height: 100, isMaximized: false },
    { slot: 3, x: 1, y: 1, width: 100, height: 100, isMaximized: false },
  ]);
  assert.deepEqual(parseWindowPlacements(null), []);
  assert.deepEqual(parseWindowPlacements({ x: 1 }), []);
  const many = { windows: Array.from({ length: 30 }, (_, index) => ({ slot: index + 1, x: 0, y: 0, width: 10, height: 10 })) };
  assert.equal(parseWindowPlacements(many).length, maximumRestoredWindows);
  const saved: WindowPlacement[] = [{ slot: 2, x: 1, y: 2, width: 3, height: 4, isMaximized: false }, { slot: 1, x: 5, y: 6, width: 7, height: 8, isMaximized: true }];
  assert.deepEqual(parseWindowPlacements(JSON.parse(serializeWindowPlacements(saved))), [...saved].sort((a, b) => a.slot - b.slot));
});

test("a window closed while others stay open is forgotten; the last one and every window at Quit come back", () => {
  const one: WindowPlacement = { slot: 1, x: 0, y: 0, width: 1200, height: 800, isMaximized: false };
  const two: WindowPlacement = { slot: 2, x: 28, y: 28, width: 1200, height: 800, isMaximized: false };
  const both = savePlacement(savePlacement([], two), one);
  assert.deepEqual(both.map((entry) => entry.slot), [1, 2]);
  assert.deepEqual(savePlacement(both, { ...two, x: 300 }).find((entry) => entry.slot === 2)?.x, 300, "a move replaces the slot's place");
  assert.deepEqual(placementsAfterClose(both, 2, { quitting: false, othersOpen: 1 }).map((entry) => entry.slot), [1], "one of several closed");
  assert.deepEqual(placementsAfterClose([one], 1, { quitting: false, othersOpen: 0 }).map((entry) => entry.slot), [1], "the last one keeps its place");
  assert.deepEqual(placementsAfterClose(both, 2, { quitting: true, othersOpen: 1 }).map((entry) => entry.slot), [1, 2], "Quit keeps every open window");
});

test("a new window opens a step from the window it came from, clear of every open window and on the screen", () => {
  const workArea = { x: 0, y: 0, width: 2000, height: 1200 };
  const minimum = { width: 1100, height: 760 };
  const from = { x: 100, y: 100, width: 1200, height: 800 };
  assert.deepEqual(cascadeBounds(from, [from], workArea, minimum), { x: 100 + windowCascadeStep, y: 100 + windowCascadeStep, width: 1200, height: 800 });
  const taken = [from, { ...from, x: 128, y: 128 }];
  assert.deepEqual(cascadeBounds(from, taken, workArea, minimum), { x: 156, y: 156, width: 1200, height: 800 }, "a place already taken is skipped");
  const corner = cascadeBounds({ x: 780, y: 380, width: 1200, height: 800 }, [], workArea, minimum);
  assert.ok(corner.x + corner.width <= 2000 && corner.y + corner.height <= 1200, "a step off the screen starts again at the top left");
  assert.deepEqual({ x: corner.x, y: corner.y }, { x: windowCascadeStep, y: windowCascadeStep });
  const restored = separateRestoredPlacements([
    { slot: 1, x: 100, y: 100, width: 1200, height: 800, isMaximized: false },
    { slot: 2, x: 100, y: 100, width: 1200, height: 800, isMaximized: false },
  ], () => workArea, minimum);
  assert.notDeepEqual({ x: restored[1]!.x, y: restored[1]!.y }, { x: 100, y: 100 }, "two saved windows never open exactly on top of each other");
  assert.equal(restored[1]!.slot, 2);
});

test("new windows can cascade sideways or vertically when the other axis fills the display", () => {
  const display = { x: -1600, y: 40, width: 1600, height: 1000 };
  const minimum = { width: 1000, height: 750 };
  for (const [width, height] of [[1200, 1000], [1600, 800]] as const) {
    const from = { ...display, width, height };
    const next = cascadeBounds(from, [from], display, minimum);
    const third = cascadeBounds(next, [from, next], display, minimum);
    assert.notDeepEqual(next, from, "the next window leaves the first visible");
    assert.notDeepEqual(third, from);
    assert.notDeepEqual(third, next);
    assert.ok(third.x >= display.x && third.x + third.width <= display.x + display.width);
    assert.ok(third.y >= display.y && third.y + third.height <= display.y + display.height);
  }
});

// ── Browser pages and windows ───────────────────────────────────────────────

test("a closing window's pages: a Worker's page moves, the person's closes, and with no window left every page waits unseen", () => {
  assert.equal(pageFateOnWindowClose({ openedBy: "agent", workerUsing: false }, 1), "move");
  assert.equal(pageFateOnWindowClose({ openedBy: "person", workerUsing: true }, 2), "move", "a Worker is using the person's page");
  assert.equal(pageFateOnWindowClose({ openedBy: "person", workerUsing: false }, 1), "close");
  assert.equal(pageFateOnWindowClose({ openedBy: "person", workerUsing: false }, 0), "keep-unseen", "the last window: as before, nothing closes");
  assert.equal(pageFateOnWindowClose({ openedBy: "agent", workerUsing: true }, 0), "keep-unseen");
});

test("the browser host sends a page's events to its own window and lets only that window answer its site", () => {
  assert.match(browserHost, /#send<C extends BrowserEventChannel>\(page: BrowserPage \| null, channel[\s\S]*?const window = page \? this\.#home\(page\) : this\.#front\(\);/);
  assert.doesNotMatch(browserHost, /this\.#options\.send\(browserChannels\./, "every page event goes through #send");
  assert.doesNotMatch(browserHost, /this\.#options\.window\(\)/);
  assert.match(browserHost, /respondPermission\([^)]*window: BrowserWindow\): void \{\s*const page = this\.#pages\.get\(pageId\);\s*if \(!page \|\| this\.#home\(page\) !== window\) return;/);
  assert.match(browserHost, /states\(window: BrowserWindow\): BrowserPageState\[\] \{[\s\S]*?this\.#adopt\(page, window\) === window/);
  // A Worker's tab goes to its Connected Folder's window; a tab a page opens stays in that page's window.
  assert.match(browserHost, /home \?\? \(openedBy === "agent" \? this\.#options\.workerWindow\(owner\) : this\.#front\(\)\)/);
  assert.match(browserHost, /this\.#createPage\(newPageId\(this\.#pages\), details\.url, opener\.openedBy, options as WebContentsViewConstructorOptions, opener\.owner, this\.#home\(opener\)\)/);
  assert.match(browserHost, /windowClosed\(window: BrowserWindow, windowId\?: number\): void \{[\s\S]*?pageFateOnWindowClose\(/);
  // main.ts routes every browser request to the window that sent it, and closing a window hands its pages on, never at Quit.
  for (const call of ["mount(parseBrowserViewRequest(value), requireSenderWindow(event))", "sync(parseBrowserTabsSync(value), requireSenderWindow(event))", "states(requireSenderWindow(event))", "respondPermission(pageId, requestId, decision, requireSenderWindow(event))"]) {
    assert.ok(main.includes(call), call);
  }
  assert.match(section(main, 'window.on("closed", () => {', "\n  });\n"), /if \(!endingApp\) builtInBrowser\?\.windowClosed\(window, windowId\);/);
  assert.match(main, /workerWindow: \(owner\) => fileManagerWindows\.workerWindow\(owner\)\?\.window \?\? null/);
});

// ── Routing in main.ts ──────────────────────────────────────────────────────

test("there is no single main window: every former use names its window", () => {
  assert.doesNotMatch(main, /\bmainWindow\b/);
  assert.doesNotMatch(main, /activeNativeConnectedFolder\b|pendingOpenLocationRequest|rendererMenuState/);
  assert.match(main, /const fileManagerWindows = new FileManagerWindows<BrowserWindow, FolderLocation>\(\);/);
});

test("menu commands go to the window the menu was used in, else the front window", () => {
  assert.match(main, /function menuCommand\(command: RendererMenuCommand\)[\s\S]*?return \(_item, window\) => sendRendererMenuCommand\(command, window\);/);
  const send = section(main, "function sendRendererMenuCommand(");
  assert.match(send, /const window = fileManagerWindows\.target\(menuWindow\)\?\.window;/);
  assert.match(send, /ensureWindow\(\)\.then\(\(\) => sendRendererMenuCommand\(command\)\)/, "with no window open the windows come back first");
  assert.doesNotMatch(main, /click: \(\) => sendRendererMenuCommand\("(?:new-chat|close-tab|toggle-hidden-files|refresh)"\)/);
  // File → New Window takes Command-N; New Connected Folder moves to Option-Command-N.
  assert.match(main, /\{ id: "new-window", label: "New Window", accelerator: "CommandOrControl\+N", click: \(_item, window\) => \{ void openNewWindow\(\{ from: window \}\)/);
  assert.match(main, /\{ label: "New Connected Folder", accelerator: "Alt\+CommandOrControl\+N", click: menuCommand\("new-connected-folder"\) \}/);
  // Check marks and enabled items follow the front window, and each window's own state is kept.
  assert.match(main, /window\.on\("focus", \(\) => \{\s*fileManagerWindows\.focus\(window\);\s*refreshApplicationMenuState\(\);/);
  assert.match(section(main, 'onRendererMessage("amplefile:menu:set-state"', "\n  });\n"), /fileManagerWindows\.updateMenuState\(updated, value\);\s*refreshApplicationMenuState\(\);/);
  assert.match(section(main, "function popupApplicationSubmenu("), /buildApplicationSubmenuTemplate\(menuId, entry\.menuState\)\)\.popup\(\{ window: entry\.window/);
});

test("a Cut is the host's, for every window: a paste in any window moves it, and each change reaches every window", () => {
  // The host keeps the Cut (desktop/src/file-clipboard.ts) and tells every file manager window when it changes.
  const host = section(main, "const fileClipboard = new FileClipboard({", "\n});\n");
  assert.match(host, /read: readPasteboardFiles,/);
  assert.match(host, /token: \(\) => process\.platform === "darwin" \? randomBytes\(16\)\.toString\("hex"\) : null,/);
  assert.match(host, /for \(const window of fileManagerWindows\.windows\(\)\) \{\s*if \(!window\.webContents\.isDestroyed\(\)\) sendToRenderer\(window\.webContents, "amplefile:file-clipboard:cut-changed", cut\);/);
  // Paste, Cut, the question of what is cut, and Esc's cancel all go through it, from the trusted window only.
  assert.match(section(main, 'ipcMain.handle("amplefile:file-clipboard:paste"', "\n  });\n"), /assertTrustedMainRenderer\(event\);[\s\S]*?return fileClipboard\.paste\(request, await listConnectedFolders\(\), \(body\) => transferFileEntries\(body\)\)/);
  const write = section(main, 'ipcMain.handle("amplefile:file-clipboard:write"', "\n  });\n");
  assert.match(write, /value\.operation === "cut"[\s\S]*?parseCutItems\(value\)[\s\S]*?await fileClipboard\.cut\(/);
  assert.match(write, /await writePasteboardFilePaths\(paths\);\s*\/\/ A Copy replaces whatever was cut\.\s*fileClipboard\.replaced\(\);/);
  assert.match(section(main, 'ipcMain.handle("amplefile:file-clipboard:cut"', "\n  });\n"), /assertTrustedMainRenderer\(event\);\s*const cut = await fileClipboard\.current\(\);/);
  assert.match(section(main, 'ipcMain.handle("amplefile:file-clipboard:cancel-cut"', "\n  });\n"), /assertTrustedMainRenderer\(event\);\s*await fileClipboard\.cancel\(\);/);
  // Text a window puts on the clipboard replaces a Cut too, and so does everything else AmpleFile copies: a sign-in
  // code, an Extension's text, a link address, and an address or picture from a built-in browser page.
  assert.match(section(main, 'ipcMain.handle("amplefile:clipboard:write"', "\n  });\n"), /fileClipboard\.replaced\(\);/);
  assert.match(section(main, "function copyTextToClipboard("), /clipboard\.writeText\(text\);\s*fileClipboard\.replaced\(\);/);
  assert.deepEqual(main.match(/clipboard\.writeText\(\w+/g), ["clipboard.writeText(pasteboardFileText", "clipboard.writeText(text"], "every other text goes through copyTextToClipboard");
  assert.match(section(main, "function ensureBuiltInBrowser("), /onCopied: \(\) => fileClipboard\.replaced\(\),/);
  assert.deepEqual(browserHost.match(/clipboard\.writeText\(\w+/g), ["clipboard.writeText(text"], "the browser's Copy items go through #copyText");
  assert.match(browserHost, /#copyText\(text: string\): void \{\s*clipboard\.writeText\(text\);\s*this\.#options\.onCopied\?\.\(\);/);
  // A page copies a picture in its own time, or fails to: the host looks again, and forgets the Cut only once it is replaced.
  assert.match(browserHost, /contents\.copyImageAt\(params\.x, params\.y\); this\.#options\.onCopyingImage\?\.\(\);/);
  assert.match(section(main, "function ensureBuiltInBrowser("), /onCopyingImage: \(\) => \{[\s\S]*?setTimeout\(\(\) => \{ void fileClipboard\.current\(\)\.catch\(\(\) => null\); \}, delay\);/);
  // A Cut is forgotten once an item is no longer where it was cut; off the Mac the clipboard's text is read back.
  assert.match(section(main, "const fileClipboard = new FileClipboard({", "\n});\n"), /exists: existsOnDisk,/);
  assert.match(section(main, "async function readPasteboardFiles("), /unreadable: true, text: clipboard\.readText\(\)/);
  // The run after the conflicts check carries the check's plan.
  assert.match(clipboardHook, /const plan = asked\.plan;[\s\S]*?\.\.\.\(plan \? \{ plan \} : \{\}\)/);
  // The Mac's file list carries the Cut's token; the window no longer keeps a Cut of its own or checks the pasteboard itself.
  assert.match(section(main, "async function writePasteboardFilePaths("), /clipboard\.writeBuffer\("NSFilenamesPboardType", Buffer\.from\(pasteboardFileList\(paths, token\), "utf8"\)\)/);
  assert.match(section(main, "async function readPasteboardFiles("), /readPasteboardFileList\(clipboard\.read\("NSFilenamesPboardType"\)\)/);
  assert.doesNotMatch(main, /amplefile:file-clipboard:holds/);
  assert.match(preload, /cut: \(\) => ipcRenderer\.invoke\("amplefile:file-clipboard:cut"\)/);
  assert.match(preload, /cancelCut: \(\) => ipcRenderer\.invoke\("amplefile:file-clipboard:cancel-cut"\)/);
  assert.match(preload, /ipcRenderer\.on\("amplefile:file-clipboard:cut-changed", listener\);/);
  assert.doesNotMatch(preload, /holds:/);
  // Each window asks what is cut when it opens and when it comes to the front, and hears each change.
  assert.match(clipboardHook, /desktop\.onCutChanged\(/);
  assert.match(clipboardHook, /check\(\);\s*window\.addEventListener\("focus", check\);/);
  assert.match(clipboardHook, /desktop\.write\(nativePaths, "cut", \{ place, paths \}\)/);
});

test("replies, dialogs, and native menus go to the window that asked", () => {
  assert.match(section(main, "function senderWindow("), /BrowserWindow\.fromWebContents\(event\.sender\)[\s\S]*?entry\.window\.webContents === event\.sender/);
  assert.match(section(main, 'ipcMain.handle("amplefile:connected-folder:choose-folder"', "\n  });\n"), /const window = senderWindow\(event\);/);
  assert.equal((main.match(/const window = senderWindow\(event\);\n\s*if \(process\.platform === "linux"\) return pickLinuxOpenWithApp\(window, filePath\);/g) ?? []).length, 2);
  assert.equal((main.match(/const window = senderWindow\(event\);\n\s*if \(!window\) throw new Error\("The AmpleFile window is not available\."\);\n\s*window\.previewFile/g) ?? []).length, 2);
  assert.match(section(main, 'ipcMain.handle("amplefile:window:chrome-state"', "\n  });\n"), /linuxWindowChromeState\(senderWindow\(event\)\)/);
  assert.match(section(main, 'onRendererMessage("amplefile:window:control"', "\n  });\n"), /const window = senderWindow\(event\);/);
  // A file manager window's renderer is trusted in its top frame; any registered window, not only the first.
  assert.match(section(main, "function assertTrustedMainRenderer("), /if \(!senderWindow\(event\) \|\| !mainFrameMatches\)/);
  // Events every window shows reach every window.
  assert.match(section(main, "function sendAccentColorToRenderers("), /for \(const window of fileManagerWindows\.windows\(\)\)/);
  assert.match(main, /getWindows: \(\) => fileManagerWindows\.windows\(\),/);
});

test("the active Connected Folder is each window's own, and only its title and Open Recent read it", () => {
  const set = section(main, "async function setWindowConnectedFolder(");
  assert.match(set, /const entry = fileManagerWindows\.entry\(window\);/);
  assert.match(set, /generation !== entry\.connectedFolderGeneration/, "a slower registry read never overwrites a newer choice");
  assert.match(set, /applyNativeActiveConnectedFolderToWindow\(entry\);/);
  assert.match(set, /app\.addRecentDocument\(connectedFolder\.connectedFolderRoot\)/);
  assert.match(set, /recordRecentConnectedFolder\(ids, connectedFolder\.id\)/);
  assert.match(section(main, 'ipcMain.handle("amplefile:connected-folder:set-active-connected-folder"', "\n  });\n"), /setWindowConnectedFolder\(senderWindow\(event\),/);
  // The kernel (the CLI's context) and the AmpleFile Agent popover follow no window.
  assert.equal((main.match(/entry\.connectedFolder\b|\.connectedFolder = /g) ?? []).length > 0, true);
  assert.doesNotMatch(main, /kernel[^\n]*connectedFolder(?:Generation)?\b[^\n]*entry|kernel\.[a-zA-Z]+\([^\n]*fileManagerWindows/);
  assert.doesNotMatch(section(main, "async function ensureAmpleFileAgentPopover("), /connectedFolder/);
});

test("handed-over folders open in the most recent window, a request's further folders in new windows", () => {
  assert.match(openPathDrain, /const opensNewWindow = target\.newWindow && this\.#host\.windows\.size > 0;/);
  assert.match(openPathDrain, /if \(opensNewWindow\) \{\s*this\.#host\.show\(await this\.#host\.newWindow\(location\)\);/);
  assert.match(openPathDrain, /const window = await this\.#host\.frontWindow\(\);\s*this\.#host\.show\(window\);\s*this\.#host\.hand\(window, location\);/);
  // Finder hands over one request as one open-file event per item; they open together (finder-open-paths.ts).
  assert.match(main, /openPaths\.queue\(\.\.\.finderOpenPaths\(paths, /);
  assert.match(main, /openPaths\.queue\(\.\.\.launcherOpenPaths\(openPathArguments\(process\.argv/);
  assert.match(main, /openPaths\.queue\(\.\.\.launcherOpenPaths\(openPathArguments\(argv/);
  const hand = section(main, "function handOpenLocation(");
  assert.match(hand, /const request = queueOpenLocation\(window, location\);/);
  assert.match(hand, /sendToRenderer\(window\.webContents, "amplefile:file-manager:open-location", request\)/);
  assert.match(section(main, "function queueOpenLocation("), /fileManagerWindows\.handOpenLocation\(window, request\)/);
  // New Window opens at the folder the window it came from shows, else the home folder.
  const open = section(main, "async function openNewWindow(");
  assert.match(open, /options\.location\s*\?\? \(shown \? \{ place: shown\.place, path: shown\.path, select: null \} : null\)\s*\?\? await folderLocationForOpenPath\(homedir\(\)\)/);
  assert.match(open, /createFileManagerWindow\(\{ cascadeFrom: source\?\.window \?\? null, fresh: true, openAt: location \}\)/);
});

test("Open in New Window and New Window are preload methods the host checks", () => {
  assert.match(preload, /openInNewWindow: \(location: WindowLocation\) => ipcRenderer\.invoke\("amplefile:window:open-in-new-window", location\)/);
  assert.match(preload, /newWindow: \(\) => ipcRenderer\.invoke\("amplefile:window:new-window"\)/);
  assert.match(preload, /setLocation: \(location: WindowLocation \| null\) => ipcRenderer\.send\("amplefile:window:set-location", location\)/);
  const handler = section(main, 'ipcMain.handle("amplefile:window:open-in-new-window"', "\n  });\n");
  assert.match(handler, /assertTrustedMainRenderer\(event\);\s*const location = parseWindowLocation\(value\);/);
  assert.match(handler, /await getConnectedFolder\(location\.place\.id\)/, "a Connected Folder must be registered");
  assert.match(handler, /isStandardFolderId\(location\.place\.id\)/);
});

test("closing one of several windows closes only it; the last keeps the app and its work running", () => {
  assert.match(main, /app\.on\("window-all-closed", \(\) => \{\s*if \(quittingForUpdate\) return;\s*if \(process\.platform === "win32"\) app\.quit\(\);\s*\}\);/);
  const closed = section(main, 'window.on("closed", () => {', "\n  });\n");
  assert.match(closed, /fileManagerWindows\.remove\(windowId\);\s*const othersOpen = fileManagerWindows\.size;/);
  assert.match(closed, /storeWindowPlacements\(placementsAfterClose\(currentWindowPlacements\(\), slot, \{ quitting: endingApp, othersOpen \}\)\);/);
  assert.match(closed, /if \(othersOpen > 0\) return;\s*if \(process\.platform === "win32" && !endingApp\) app\.quit\(\);/);
  assert.doesNotMatch(closed, /localApiLifetime|shutdown\(/, "closing a window never stops accepted work");
  // Windows' close-to-tray applies to the last window only.
  assert.match(main, /if \(process\.platform !== "win32" \|\| !tray \|\| !desktopPreferences\.closeToTray \|\| fileManagerWindows\.size > 1\) return;/);
  // Reopening brings back the windows that were open, every saved one, opened together.
  const ensure = section(main, "function ensureWindow(");
  assert.match(ensure, /separateRestoredPlacements\(currentWindowPlacements\(\)/);
  assert.match(ensure, /Promise\.all\(\(saved\.length \? saved : \[undefined\]\)\.map\(\(placement\) => createFileManagerWindow\(\{ \.\.\.\(placement \? \{ placement \} : \{\}\), awaitingOpenLocation \}\)\)\)/);
  assert.match(main, /app\.on\("activate", \(\) => \{ showFrontWindow\(\); \}\);/);
  // Quit and update-restart keep their single coordinator.
  assert.match(main, /app\.on\("before-quit", \(event\) => \{\s*quitting = true;\s*if \(!quitCoordinator\.shouldPreventNativeQuit\(\)\) return;/);
});

test("each window carries its slot to its renderer, and a new window is marked fresh", () => {
  assert.match(main, /rendererArgument\("window-slot", String\(slot\)\)/);
  assert.match(main, /\.\.\.\(options\.fresh \? \[rendererArgument\("window-fresh", "1"\)\] : \[\]\)/);
  assert.match(preload, /argumentValue\("window-slot"\)/);
  assert.match(preload, /const windowFresh = argumentValue\("window-fresh"\) === "1";/);
});

test("the renderer keeps the Connected Folder shown, the folder tabs, and the Browser pane per window; window 1 keeps the keys it always had", async () => {
  const { perWindowStorageKeys, windowStorageKey } = await import("../web-local/src/lib/window-storage.js");
  assert.equal(windowStorageKey("amplefile.connected-folder.active", 1), "amplefile.connected-folder.active");
  assert.equal(windowStorageKey("amplefile.file-manager.browser-pane.v1", 3), "amplefile.file-manager.browser-pane.v1.window-3");
  assert.deepEqual([...perWindowStorageKeys], ["amplefile.connected-folder.active", "amplefile.file-manager.browser-pane.v1", "amplefile.file-manager.tabs.v1"]);
  const tabs = await readFile(new URL("../web-local/src/components/file-manager/useFolderTabs.ts", import.meta.url), "utf8");
  assert.match(tabs, /windowStorageKey\("amplefile\.file-manager\.tabs\.v1"\)/, "each window keeps its own folder tabs");
  const app = await readFile(new URL("../web-local/src/App.tsx", import.meta.url), "utf8");
  const view = await readFile(new URL("../web-local/src/components/file-manager/FileManagerView.tsx", import.meta.url), "utf8");
  const entry = await readFile(new URL("../web-local/src/main.tsx", import.meta.url), "utf8");
  assert.match(app, /const activeConnectedFolderStorageKey = windowStorageKey\("amplefile\.connected-folder\.active"\);/);
  assert.doesNotMatch(app, /localStorage\.(?:get|set|remove)Item\("amplefile\.connected-folder\.active"/);
  assert.match(view, /const browserPaneStorageKey = windowStorageKey\("amplefile\.file-manager\.browser-pane\.v1"\);/);
  assert.match(view, /reportWindowLocation\(location, activeTab\.view\)/, "the window tells the desktop where it is, for New Window");
  assert.ok(entry.indexOf("startWindowStorage();") < entry.indexOf("<App"), "a new window forgets its slot's leftovers before the app reads them");
});

test("windows never wait on each other's event streams for a connection to the local API", async () => {
  // Every window shares one Chromium session, which allows six connections per host; two windows' streams once
  // left a third window's first request waiting forever.
  // Switches must be set before the app is ready, so the entry's early launch sets it (desktop/src/early-launch.ts).
  const earlyLaunch = await readFile(new URL("../desktop/src/early-launch.ts", import.meta.url), "utf8");
  assert.match(earlyLaunch, /export const localApiHost = "127\.0\.0\.1";/);
  assert.match(earlyLaunch, /app\.commandLine\.appendSwitch\("ignore-connections-limit", localApiHost\);/);
  assert.match(main, /import \{[^}]*\blocalApiHost\b[^}]*\} from "\.\/early-launch\.js";/);
  assert.match(main, /startLocalApi\(\{\s*appMode: "desktop",\s*host: localApiHost,/);
  const api = await readFile(new URL("../web-local/src/lib/api.ts", import.meta.url), "utf8");
  assert.match(api, /control-events\|file-transfer\\\/events\|volumes\\\/events\|/, "the drives list rides the window's one multiplexed connection");
});
