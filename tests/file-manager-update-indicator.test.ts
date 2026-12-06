import assert from "node:assert/strict";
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


test("each AI agent app updates from its own sidebar row above AmpleFile and Settings", async t => {
  const apps = ["Claude Code", "Codex", "Pi"].map((name, i) => ({
    id: ["claudeAgent", "codex", "pi"][i], name, installed: true, ready: true, models: [{ id: "model" }],
    update: { phase: "available", version: "2" } as { phase: string; version: string } | undefined,
  }));
  const codex = apps[1]!;
  const { dom, module, requests } = await createFileManagerHarness(t, (path, options) => {
    if (path === "/api/agent/apps/update") {
      assert.deepEqual(options.body, { app: "codex" });
      codex.update!.phase = "working";
      return {};
    }
    if (path.startsWith("/api/agent/apps")) return { harnesses: structuredClone(apps) };
    return answer(path);
  });
  await dom.render(createElement(module.FileManagerView, {
    connectedFolder: lab, connectedFolders: [lab], agent: { ready: true, configured: true } as never, fixture: null,
    onSwitchConnectedFolder() {}, onOpenSettings() {}, onRefreshBootstrap: async () => {}, onCreateConnectedFolder() {}, onOpenFolder() {}, onError() {},
    updateStatus: status("ready"), onUpdateAction() {},
  }));
  const buttons = () => [...dom.container.querySelectorAll<HTMLButtonElement>(".fm-sidebar-foot button:not(.fm-update-hide)")].filter(b => !b.closest("[data-exit-ghost]"));
  const refresh = () => dom.act(() => { window.dispatchEvent(new Event("amplefile-app-setup")); });
  await dom.waitFor(() => buttons().length === 5);
  assert.deepEqual(buttons().map(b => b.getAttribute("aria-label") || b.textContent).slice(0, 3), ["Update Claude Code", "Update Codex", "Update Pi"]);
  assert.match(buttons()[3]!.textContent!, /Restart/);
  assert.equal(buttons()[4]!.textContent, "Settings");
  await dom.act(() => buttons()[1]!.click());
  await dom.waitFor(() => buttons()[1]?.textContent === "Updating Codex…");
  assert.equal(buttons()[1]!.getAttribute("aria-disabled"), "true");
  await dom.act(() => buttons()[1]!.click());
  codex.update!.phase = "failed"; await refresh();
  assert.match(buttons()[1]!.textContent!, /Codex update failed\.Try Again/);
  await dom.act(() => buttons()[1]!.click());
  assert.equal(requests.filter(r => r.path === "/api/agent/apps/update").length, 2);
  codex.update = undefined; await refresh();
  assert.deepEqual(buttons().slice(0, 2).map(b => b.textContent), ["Update Claude Code", "Update Pi"]);
  // Hide keeps that version out of the sidebar on this computer; a newer one comes back.
  const hide = () => dom.container.querySelector<HTMLButtonElement>('.fm-sidebar-foot button[aria-label="Hide Pi Update"]')!;
  await dom.act(() => hide().click());
  await dom.waitFor(() => !buttons().some(b => b.textContent === "Update Pi"));
  await refresh();
  assert.ok(!buttons().some(b => b.textContent === "Update Pi"));
  apps[2]!.update = { phase: "available", version: "3" }; await refresh();
  await dom.waitFor(() => buttons().some(b => b.textContent === "Update Pi"));
});
