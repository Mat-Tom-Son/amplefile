import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { createElement } from "react";
import { createFileManagerHarness } from "./support/file-manager.js";
import type { DesktopUpdateStatus } from "../src/shared/desktop-ipc.js";
import type { ConnectedFolderSummary } from "../web-local/src/types.js";

// Its own file (and process): the file manager harness binds the module graph to this file's mock.
const lab = { id: "lab", name: "Lab", connectedFolderRoot: "/tmp/lab", location: { storage: "linked" } } as ConnectedFolderSummary;
const answer = (path: string) => {
  if (path.startsWith("/api/agent/status")) return { status: { ready: true, configured: true } };
  if (path.startsWith("/api/agent/composer")) return { composer: null };
  if (path === "/api/standard-folders") return { folders: [] };
  if (path.includes("/tree")) return { tree: [] };
  if (path.endsWith("/automations")) return { automations: [] };
  if (path.endsWith("/conversations")) return { conversations: [] };
  if (path === "/api/connected-folders/activity") return { running: [] };
  if (path.endsWith("/suggestions")) return { suggestions: [] };
  if (path.includes("/history/checkpoints")) return { checkpoints: [] };
  return undefined;
};
const status = (phase: DesktopUpdateStatus["phase"]): DesktopUpdateStatus => ({
  supported: true, phase, currentVersion: "0.1.4", availableVersion: "0.1.5", progressPercent: null, checkedAt: null, message: "", error: null,
});

test("the update indicator sits at the foot of the sidebar, after its lists, and acts through the window's props", async (t) => {
  const { dom, module } = await createFileManagerHarness(t, answer);
  let updates = 0;
  const settingsPages: unknown[] = [];
  const props = {
    connectedFolder: lab, connectedFolders: [lab], agent: { ready: true, configured: true } as never, fixture: null,
    onSwitchConnectedFolder() {}, onOpenSettings(page?: unknown) { settingsPages.push(page); }, onRefreshBootstrap: async () => {}, onCreateConnectedFolder() {}, onOpenFolder() {}, onError() {},
    onUpdateAction: () => { updates += 1; },
  };
  const sidebar = () => dom.container.querySelector<HTMLElement>("nav.fm-sidebar")!;
  const indicator = () => sidebar().querySelector<HTMLButtonElement>(".fm-update-button");

  await dom.render(createElement(module.FileManagerView, { ...props, updateStatus: status("not_available") }));
  await dom.waitFor(() => Boolean(sidebar()));
  assert.equal(sidebar().querySelector(".fm-update"), null, "nothing is drawn while AmpleFile is up to date");
  // Settings is always there, the sidebar's last row, and opens Settings where it was last left.
  const settings = () => [...sidebar().querySelectorAll<HTMLButtonElement>(".fm-sidebar-foot button")].find((button) => button.textContent === "Settings")!;
  assert.equal(settings(), [...sidebar().querySelectorAll("button")].at(-1));
  assert.ok(settings().querySelector(".fm-sidebar-icon svg"), "with an icon, like the rows above");
  await dom.act(() => settings().click());
  assert.deepEqual(settingsPages, [undefined]);
  settingsPages.length = 0;

  await dom.render(createElement(module.FileManagerView, { ...props, updateStatus: status("ready") }));
  const foot = sidebar().querySelector(".fm-sidebar-foot")!;
  assert.ok(foot.contains(sidebar().querySelector(".fm-update")), "in the foot, with Settings");
  const lists = sidebar().querySelector(".fm-sidebar-scroll")!;
  assert.equal(lists.contains(foot), false, "outside the scrolling lists, so it stays put");
  assert.ok(lists.compareDocumentPosition(foot) & Node.DOCUMENT_POSITION_FOLLOWING, "after them");
  assert.equal(foot, sidebar().lastElementChild);
  const buttons = [...sidebar().querySelectorAll("button")];
  assert.deepEqual(buttons.slice(-2).map((button) => button === indicator() ? "update" : button.textContent), ["update", "Settings"], "the update, then Settings, close the sidebar's keyboard order");
  await dom.act(() => indicator()!.click());
  assert.equal(updates, 1);

  await dom.render(createElement(module.FileManagerView, { ...props, updateStatus: status("error") }));
  await dom.act(() => indicator()!.click());
  assert.deepEqual(settingsPages, ["about"]);
  assert.equal(updates, 1);

  await dom.render(createElement(module.FileManagerView, { ...props, onUpdateAction: undefined, updateStatus: status("available") }));
  assert.equal(indicator(), null, "a window without an update action draws no indicator");
});

test("with no Connected Folder in a browser the toolbar has no Action button, and Settings is still at the sidebar's foot", async (t) => {
  const { dom, module } = await createFileManagerHarness(t, (path) => path.includes("/api/places") || path.includes("/api/folders") ? { entries: [], items: [], path: "/Users/you" } : answer(path));
  let opened = 0;
  await dom.render(createElement(module.FileManagerView, {
    connectedFolder: null, connectedFolders: [], agent: { ready: true, configured: true } as never, fixture: null, updateStatus: null,
    onSwitchConnectedFolder() {}, onOpenSettings() { opened += 1; }, onRefreshBootstrap: async () => {}, onCreateConnectedFolder() {}, onOpenFolder() {}, onError() {},
  }));
  await dom.waitFor(() => Boolean(dom.container.querySelector("nav.fm-sidebar .fm-sidebar-foot button")));
  assert.equal(dom.container.querySelector('.fm-toolbar button[aria-label="Action"]'), null, "its only item would have been Settings");
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>("nav.fm-sidebar .fm-sidebar-foot button")!.click());
  assert.equal(opened, 1);
});

test("the sidebar's foot has no rule above it and its rows start where the section headings do", async () => {
  const css = await readFile(new URL("../web-local/src/components/file-manager/file-manager.css", import.meta.url), "utf8");
  const block = (selector: string) => new RegExp(`(?:^|\\n)${selector.replace(/[.\\]/g, "\\$&")} \\{([^}]*)\\}`).exec(css)?.[1] ?? assert.fail(`${selector} has no rule`);
  for (const selector of [".fm-sidebar-foot", ".fm-update"]) assert.doesNotMatch(block(selector), /\bborder(?:-top)?\s*:|box-shadow\s*:/, `${selector} draws no line`);
  assert.match(css, /\.fm-sidebar-foot \.fm-sidebar-item,\s*\.fm-sidebar-foot \.fm-update-button \{\s*padding-left: 7px;/);
});
