import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";
import type { FileChangesContext } from "../web-local/src/components/file-manager/useFileChanges.js";
import type { TreeEntry } from "../web-local/src/types.js";
import { createFileManagerHarness } from "./support/file-manager.js";

test("a second Undo waits while the first Undo is waiting for its delete receipt", async (t) => {
  const older = "older.txt";
  const newer = "newer.txt";
  const restores: string[] = [];
  const errors: Array<string | null> = [];
  const { dom } = await createFileManagerHarness(t, (path, options) => {
    const point = /^\/api\/connected-folders\/lab\/history\/checkpoints\/([^/]+)\/restore$/.exec(path)?.[1];
    if (options.method === "POST" && point) {
      restores.push(point);
      return { safetyCheckpointId: `redo-${point}` };
    }
    return undefined;
  });
  const newerDelete = Promise.withResolvers<Response>();
  const deleted: string[] = [];
  t.mock.method(globalThis, "fetch", async (url: string, init?: RequestInit) => {
    assert.equal(url, "/api/connected-folders/lab/local-file");
    assert.equal(init?.method, "DELETE");
    const { path } = JSON.parse(String(init?.body)) as { path: string };
    deleted.push(path);
    return path === newer ? newerDelete.promise : Response.json({ safetyCheckpointId: path });
  });

  const { ToastHost } = await import("../web-local/src/ui/feedback.js");
  const { useFileChanges } = await import("../web-local/src/components/file-manager/useFileChanges.js");
  const { useFileOperations } = await import("../web-local/src/components/file-manager/useFileOperations.js");
  const { useConflictQuestion } = await import("../web-local/src/components/file-manager/ConflictDialog.js");
  const place = { kind: "connected-folder", id: "lab" } as const;
  const entries = new Map([older, newer].map((path) => [path, { path, name: path, kind: "file" } satisfies TreeEntry]));
  let refreshes = 0;
  let changes: ReturnType<typeof useFileChanges>;
  function Window() {
    const context: FileChangesContext = {
      fixtureMode: false, tabId: "1", folderView: true, place, location: { place, path: "" },
      apiBase: "/api/connected-folders/lab", selection: [], byPath: entries,
      listing: { refresh: async () => { refreshes++; } }, standard: { refresh: async () => undefined },
      fileOperations: useFileOperations(false), conflictQuestion: useConflictQuestion(),
      select() {}, setSelection() {}, setHiddenPaths() {}, requestRename() {},
      nameOfPlace: () => "Lab", onError: (message) => { errors.push(message); },
    };
    changes = useFileChanges(context);
    return createElement(ToastHost);
  }
  await dom.render(createElement(Window));
  const commitDelete = async (path: string) => {
    await dom.act(() => changes.deletePaths([path]));
    await dom.act(() => dom.container.querySelector<HTMLButtonElement>('[aria-label="Dismiss Notification"]')!.click());
    await dom.waitFor(() => deleted.includes(path));
  };

  await commitDelete(older);
  await dom.waitFor(() => refreshes === 1);
  await commitDelete(newer);
  let undoBoth: Promise<void[]>;
  await dom.act(() => { undoBoth = Promise.all([changes.undoFileChange(), changes.undoFileChange()]); });
  assert.deepEqual(restores, [], "the older restore cannot start while the newer receipt is outstanding");
  await dom.act(async () => {
    newerDelete.resolve(Response.json({ safetyCheckpointId: newer }));
    await undoBoth;
  });
  assert.deepEqual(restores, [newer, older]);
  assert.deepEqual(errors, []);
});

test("overlapping transfers receive their own name-conflict answers in order", async t => {
  const { dom } = await createFileManagerHarness(t);
  const { useConflictQuestion } = await import("../web-local/src/components/file-manager/ConflictDialog.js");
  let dialog: ReturnType<typeof useConflictQuestion>;
  function Window() {
    dialog = useConflictQuestion();
    return dialog.element;
  }
  await dom.render(createElement(Window));
  const item = { kind: "file" as const, sizeBytes: 3, modifiedAt: "2026-10-12T14:00:00Z" };
  const conflict = { key: "report.txt", name: "report.txt", canMerge: false, source: item, existing: item };
  const answers: unknown[] = [];
  await dom.act(() => {
    void dialog.ask([conflict, { ...conflict, key: "quote.txt", name: "quote.txt" }], "Copying", "Invoices").then(answer => answers.push(answer));
    void dialog.ask([conflict], "Moving", "Reports").then(answer => answers.push(answer));
  });
  const title = () => dom.container.querySelector('[role="dialog"] h2')?.textContent;
  const choose = (name: string) => dom.act(() => {
    const button = [...dom.container.querySelectorAll<HTMLButtonElement>('[role="dialog"] button')].find(button => button.textContent === name)!;
    button.focus();
    button.click();
  });
  assert.match(title()!, /Invoices/);
  await choose("Replace");
  assert.match(title()!, /quote\.txt/);
  assert.equal(document.activeElement?.textContent, "Keep Both");
  await choose("Keep Both");
  const invoices = { items: { "report.txt": "replace", "quote.txt": "keep-both" } };
  assert.deepEqual(answers, [invoices]);
  assert.match(title()!, /Reports/);
  await choose("Stop");
  assert.deepEqual(answers, [invoices, null]);
  assert.equal(dom.container.querySelector('[role="dialog"]'), null);
});
