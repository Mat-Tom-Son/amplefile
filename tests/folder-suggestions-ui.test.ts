import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";
import { createFileManagerHarness } from "./support/file-manager.js";
import { buildConnectedFolderFixture } from "../web-local/src/fixtures/connected-folder-fixture.js";
import type { FolderSuggestions } from "../src/shared/folder-suggestions.js";

test("Info abandons the folder left behind and shows only the current folder’s requests and Automation ideas", async t => {
  const calls: Array<{ path: string; signal: AbortSignal; answer: (answer: FolderSuggestions) => void }> = [];
  const { dom } = await createFileManagerHarness(t, (path, options) => {
    if (path.includes("/suggestions")) return new Promise(resolve => calls.push({ path, signal: options.signal!, answer: resolve }));
    return undefined;
  });
  const { FileManagerPanel, FileManagerComposer } = await import("../web-local/src/components/file-manager/FileManagerPanel.js");
  const fixture = buildConnectedFolderFixture();
  const [home, bathroom] = fixture.connectedFolders;
  const sent: string[] = [];
  const panel = (folder: typeof home, path: string, preview = false) => createElement(FileManagerPanel, {
    place: { kind: "connected-folder", id: folder.id }, connectedFolder: folder, placeName: folder.name,
    folderPath: path, folderName: path || folder.name, folderColor: null, itemCount: 1, selection: [],
    automations: [{ automationId: "weekly-notes", title: "Weekly notes", state: "on", triggerSummary: "Weekly", lastRun: null, nextRunAt: null, roles: [] }],
    automationError: undefined, onReloadAutomations: async () => {}, fixture: preview ? fixture : null,
    chat: null, searchItem: null, historyRefreshKey: 0, onPutToWork() {}, onRestored() {}, onError() {}, indexEnabled: false,
    composer: props => createElement(FileManagerComposer, { ...props, draft: "", preparing: false, chips: [], placeholder: "Message",
      onDraftChange() {}, onRemoveChip() {}, onSend: text => sent.push(text) }),
  });
  const labels = (selector: string) => [...dom.container.querySelectorAll(selector)].map(button => button.textContent);
  const requests = () => labels(".fm-suggest");
  const switches = () => labels('[role="switch"]');
  await dom.render(panel(home, "Garden"));
  await dom.render(panel(home, "Kitchen refresh"));
  assert.deepEqual(requests(), ["What’s in here?", "Organize this folder"]);
  await dom.waitFor(() => calls.length === 1);
  assert.match(calls[0]!.path, /path=Kitchen%20refresh$/);
  await dom.render(panel(bathroom, ""));
  assert.ok(calls[0]!.signal.aborted);
  assert.equal(switches().length, 5);
  await dom.act(() => calls[0]!.answer({ suggestions: ["Check the kitchen budget"], templateIds: [] }));
  assert.deepEqual(requests(), ["What’s in here?", "Organize this folder"]);
  await dom.waitFor(() => calls.length === 2);
  await dom.act(() => calls[1]!.answer({ suggestions: ["Compare tile quotes"], templateIds: ["weekly-tidy", "screenshots"] }));
  assert.deepEqual(requests(), ["Compare tile quotes"]);
  assert.deepEqual(switches(), ["Weekly notes", "Weekly Tidy-Up", "Keep Screenshots Together"]);
  const button = dom.container.querySelector<HTMLButtonElement>(".fm-suggest")!;
  button.focus();
  assert.equal(document.activeElement, button);
  await dom.act(() => button.click());
  assert.deepEqual(sent, ["Compare tile quotes"]);

  await dom.render(panel(home, "", true));
  assert.deepEqual(requests(), ["Plan my Saturday", "Compare kitchen quotes", "Update the garden checklist"]);
  assert.deepEqual(switches(), ["Weekly notes", "Weekly Tidy-Up", "Organize New Files"]);
  await dom.render(panel(bathroom, ""));
  assert.deepEqual(requests(), ["Compare tile quotes"], "the session answer is ready on return");
  assert.equal(calls.length, 2);
});
