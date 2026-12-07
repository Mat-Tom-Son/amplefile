import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";

import { GoToFolderSheet, type GoToFolderLookup } from "../web-local/src/components/file-manager/GoToFolderSheet.js";
import { createDomHarness } from "./support/dom.js";

const place = { kind: "standard" as const, id: "home" };
const choices: GoToFolderLookup = {
  target: null, message: null,
  suggestions: ["Receipts", "Reports", "Returns"].map(name => ({ name, kind: "folder", path: "/home/" + name })),
};

async function openSheet(t: test.TestContext, lookup: (path: string) => Promise<GoToFolderLookup>) {
  const dom = await createDomHarness();
  t.after(dom.cleanup);
  const opened: string[] = [];
  let closed = false;
  await dom.render(createElement("main", {}, createElement("button", { id: "behind" }, "Outside"),
    createElement(GoToFolderSheet, { initialPath: "/home/R", currentFolder: "/home", lookup,
      onGo: target => { opened.push(target.path); }, onClose: () => { closed = true; } })));
  const field = dom.container.querySelector("input")!;
  const type = (value: string) => dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(field, value);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  return { dom, field, opened, type, closed: () => closed };
}

test("Go to Folder discards old completions as soon as the typed path changes", async t => {
  const sheet = await openSheet(t, async path => path === "/home/R" ? choices : { suggestions: [], target: null, message: "No file or folder at this path." });
  const { dom, field } = sheet;
  await dom.waitFor(() => !!dom.container.querySelector('[role="option"]'));
  await dom.press("ArrowDown");
  await sheet.type("/home/Tax");
  assert.equal(dom.container.querySelectorAll('[role="option"]').length, 0);
  await dom.press("Tab");
  assert.equal(field.value, "/home/Tax");
  await dom.waitFor(() => dom.container.querySelector('[role="status"]')?.textContent === "No file or folder at this path.");
  assert.deepEqual(sheet.opened, []);
});

test("Go to Folder starts Up at the last match, reveals it, and keeps backwards Tab inside the sheet", async t => {
  const { dom, field } = await openSheet(t, async () => choices);
  await dom.waitFor(() => !!dom.container.querySelector('[role="option"]'));
  const last = [...dom.container.querySelectorAll<HTMLElement>('[role="option"]')].at(-1)!;
  let revealed = false;
  last.scrollIntoView = () => { revealed = true; };
  await dom.press("ArrowUp");
  assert.equal(field.getAttribute("aria-activedescendant"), last.id);
  await dom.waitFor(() => revealed);
  await dom.press("Tab", { shiftKey: true });
  assert.equal(field.value, "/home/R", "backwards Tab does not complete a path");
  assert.equal(document.activeElement?.getAttribute("aria-label"), "Clear");
  await dom.act(() => dom.container.querySelector<HTMLElement>("#behind")!.focus());
  assert.ok(dom.container.querySelector('[role="dialog"]')!.contains(document.activeElement));
});

test("a Go to Folder lookup that settles after Escape cannot navigate", async t => {
  let finish: ((found: GoToFolderLookup) => void) | undefined;
  const { dom, opened, closed } = await openSheet(t, () => new Promise(resolve => { finish = resolve; }));
  await dom.press("Enter");
  assert.ok(finish);
  await dom.press("Escape");
  assert.ok(closed());
  await dom.render(null);
  await dom.act(() => finish!({ ...choices, target: { place, path: "Old", select: null } }));
  assert.deepEqual(opened, []);
});

test("a later Go to Folder submission wins even if the earlier path resolves last", async t => {
  const pending = new Map<string, (found: GoToFolderLookup) => void>();
  const sheet = await openSheet(t, path => new Promise(resolve => { pending.set(path, resolve); }));
  await sheet.dom.press("Enter");
  await sheet.type("/home/New");
  await sheet.dom.press("Enter");
  const settle = (tail: string) => sheet.dom.act(() => pending.get("/home/" + tail)!({ ...choices, target: { place, path: tail, select: null } }));
  await settle("New");
  await settle("R");
  assert.deepEqual(sheet.opened, ["New"]);
});

test("a bad path stays editable and Tab completes a home-relative match before Return opens it", async t => {
  const sheet = await openSheet(t, async path => {
    if (path === "~/Re") return choices;
    if (path === "/home/Receipts/") return { suggestions: [], message: null, target: { place, path: "Receipts", select: null } };
    return { suggestions: [], message: "There’s no folder or file at that path.", target: null };
  });
  await sheet.type("/missing");
  await sheet.dom.press("Enter");
  await sheet.dom.waitFor(() => sheet.dom.container.querySelector('[role="status"]')?.textContent?.includes("no folder or file") === true);
  assert.equal(document.activeElement, sheet.field);
  assert.equal(sheet.field.value, "/missing");
  assert.deepEqual(sheet.opened, []);
  await sheet.type("~/Re");
  await sheet.dom.waitFor(() => Boolean(sheet.dom.container.querySelector('[role="option"]')));
  await sheet.dom.press("Tab");
  assert.equal(sheet.field.value, "/home/Receipts/");
  await sheet.dom.press("Enter");
  assert.deepEqual(sheet.opened, ["Receipts"]);
});
