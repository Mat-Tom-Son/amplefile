import { mkdtemp, open, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import assert from "node:assert/strict";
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
  writeWindowPlacements,
  windowCascadeStep,
  type WindowPlacement,
} from "../desktop/src/window-placements.js";


class FakeWindow {
  destroyed = false;
  constructor(readonly windowId: number) {}
  get id(): number {
    if (this.destroyed) throw new Error("Object has been destroyed");
    return this.windowId;
  }
  isDestroyed(): boolean { return this.destroyed; }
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

test("saved windows keep one placement per slot", () => {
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

test("a reader of the last saved window layout keeps a complete layout while a new one is saved", async t => {
  const dir = await mkdtemp(join(tmpdir(), "amplefile-window-layout-"));
  t.after(() => rm(dir, { force: true, recursive: true }));
  const path = join(dir, "window-state.json");
  const original = [{ slot: 1, x: 1, y: 2, width: 800, height: 600, isMaximized: false }];
  writeWindowPlacements(path, original);
  const previous = await open(path);
  try {
    const updated = [{ ...original[0]!, x: 90 }];
    writeWindowPlacements(path, updated);
    assert.deepEqual(parseWindowPlacements(JSON.parse(await previous.readFile("utf8"))), original);
    assert.deepEqual(parseWindowPlacements(JSON.parse(await readFile(path, "utf8"))), updated);
  } finally { await previous.close(); }
});
