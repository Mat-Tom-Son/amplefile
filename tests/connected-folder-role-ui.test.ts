import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";
import { createFileManagerHarness, type ApiAnswer } from "./support/file-manager.js";
import type { ConnectedFolderSummary } from "../web-local/src/types.js";
import { applyConnectedFolderRoleInput, type ConnectedFolderRole, type ConnectedFolderRoleInput } from "../src/shared/connected-folder-role.js";

// A Connected Folder's Role in Customize Connected Folder and in the @ menu, in
// the real file manager window (jsdom, a mocked local API).
const lab = { id: "lab", name: "Lab", connectedFolderRoot: "/tmp/lab", location: { storage: "linked" } } as ConnectedFolderSummary;
const at = "2026-11-27T10:00:00.000Z";
const sampleRole: ConnectedFolderRole = {
  version: 1,
  purpose: "Tax paperwork for the household.",
  askFor: ["Which receipts are missing", "A summary of deductions"],
  produces: ["Yearly summaries"],
  updatedAt: at,
};

interface Backend { role: ConnectedFolderRole | null; refusal?: string; puts: unknown[]; refuse: string | null }

function answerFor(backend: Backend): ApiAnswer {
  return (path, options) => {
    if (path === "/api/connected-folders/lab/role") {
      if (options.method === "PUT") {
        backend.puts.push(options.body);
        if (backend.refuse) throw new Error(backend.refuse);
        const { original, ...changes } = options.body as ConnectedFolderRoleInput & { original?: ConnectedFolderRoleInput };
        backend.role = applyConnectedFolderRoleInput(backend.role, changes, at, original);
        return { role: backend.role, previousRole: null, changed: true };
      }
      return { role: backend.role, refusal: backend.refusal };
    }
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
}

async function mountWindow(t: Parameters<typeof createFileManagerHarness>[0], backend: Backend, answer = answerFor(backend)) {
  const harness = await createFileManagerHarness(t, answer);
  await harness.dom.render(createElement(harness.module.FileManagerView, {
    connectedFolder: lab, connectedFolders: [lab], agent: { ready: true, configured: true } as never, fixture: null,
    onSwitchConnectedFolder() {}, onOpenSettings() {}, onRefreshBootstrap: async () => {}, onCreateConnectedFolder() {}, onOpenFolder() {}, onError() {},
  }));
  const { container } = harness.dom;
  await harness.dom.waitFor(() => Boolean(container.querySelector("nav.fm-sidebar")));
  const customize = () => [...container.querySelectorAll<HTMLButtonElement>("aside.fm-panel .fm-info-tile")].find((tile) => tile.textContent === "Customize");
  await harness.dom.waitFor(() => Boolean(customize()));
  // Info shows no Role: its Customize tile opens the dialog where the Role lives.
  assert.equal(container.querySelector("aside.fm-panel .fm-role"), null);
  assert.doesNotMatch(container.querySelector("aside.fm-panel")!.textContent ?? "", /Role/);
  await harness.dom.act(() => customize()!.click());
  await harness.dom.waitFor(() => Boolean(container.querySelector('[role="dialog"] .fm-role')));
  const button = (label: string) => [...container.querySelectorAll<HTMLButtonElement>(".fm-role button")].find((item) => item.textContent === label || item.getAttribute("aria-label") === label)!;
  const type = async (element: HTMLInputElement | HTMLTextAreaElement, value: string) => {
    const proto = element instanceof window.HTMLTextAreaElement ? window.HTMLTextAreaElement.prototype : window.HTMLInputElement.prototype;
    await harness.dom.act(() => {
      Object.getOwnPropertyDescriptor(proto, "value")!.set!.call(element, value);
      element.dispatchEvent(new window.Event("input", { bubbles: true }));
    });
  };
  return { ...harness, container, button, type, role: () => container.querySelector<HTMLElement>(".fm-role")! };
}

test("Customize shows a Role: the purpose, then Ask It For and Produces, and no empty list", async (t) => {
  const view = await mountWindow(t, { role: sampleRole, puts: [], refuse: null });
  const text = view.role().textContent ?? "";
  assert.match(text, /Tax paperwork for the household\./);
  assert.match(text, /Ask It For.*Which receipts are missing.*A summary of deductions/s);
  assert.match(text, /Produces.*Yearly summaries/s);
  assert.doesNotMatch(text, /Accepts/, "a list with no entries is not drawn");
  // The section names it, with an ⓘ that tells a Role from Worker instructions.
  const section = view.role().closest("section")!;
  assert.equal(section.querySelector("h3")?.textContent, "Role");
  const tip = section.querySelector<HTMLButtonElement>('button[aria-label="About Role"]')!;
  assert.match(view.container.ownerDocument.getElementById(tip.getAttribute("aria-describedby")!)!.textContent ?? "", /Other Workers and the AmpleFile Agent read it/);
  assert.ok(view.button("Edit"));
  assert.ok(view.role().closest('[role="dialog"]'));
});

test("with no Role Customize says so quietly and offers Add Role", async (t) => {
  const backend: Backend = { role: null, puts: [], refuse: null };
  const view = await mountWindow(t, backend);
  assert.match(view.role().textContent ?? "", /No Role yet/);
  assert.equal(view.role().querySelector(".fm-role-view"), null);
  await view.dom.act(() => view.button("Add Role").click());
  assert.equal(view.container.ownerDocument.activeElement, view.container.querySelector("textarea"), "the purpose field takes focus");
  assert.equal(view.container.querySelector<HTMLTextAreaElement>(".fm-role textarea")!.maxLength, 280);
});

test("Save sends only edited fields and their originals, preserving a Worker’s edit to another field", async (t) => {
  const backend: Backend = { role: sampleRole, puts: [], refuse: null };
  const view = await mountWindow(t, backend);
  await view.dom.act(() => view.button("Edit").click());
  const purpose = view.container.querySelector<HTMLTextAreaElement>(".fm-role textarea")!;
  assert.equal(purpose.value, "Tax paperwork for the household.");
  assert.equal(view.container.ownerDocument.activeElement, purpose);
  assert.equal(view.role().querySelectorAll("fieldset").length, 3);
  for (const input of view.role().querySelectorAll<HTMLInputElement>("input")) assert.equal(input.maxLength, 140);
  await view.type(purpose, "Household tax paperwork.");
  await view.dom.act(() => view.button("Add Accepts Entry").click());
  const accepts = view.container.querySelector<HTMLInputElement>('input[aria-label="Accepts, entry 1"]')!;
  await view.type(accepts, "Pay stubs");
  await view.dom.act(() => view.button("Remove Produces entry 1").click());
  // Eight entries is the bound: the eighth Add Entry leaves no ninth.
  for (let i = 0; i < 7; i += 1) await view.dom.act(() => view.button("Add Ask It For Entry").click());
  assert.equal(view.button("Add Ask It For Entry").disabled, true);
  for (let i = 8; i > 2; i -= 1) await view.dom.act(() => view.button(`Remove Ask It For entry ${i}`).click());
  backend.role = { ...sampleRole, askFor: ["New question from the Worker"] };
  await view.dom.act(() => view.streams.get("/api/amplefile-agent/control-events")?.onmessage?.({ data: '{"type":"connected-folders"}' }));
  await view.dom.act(async () => { view.container.querySelector<HTMLFormElement>(".fm-role form")!.requestSubmit(); await new Promise((resolve) => setTimeout(resolve, 20)); });
  await view.dom.waitFor(() => !view.container.querySelector(".fm-role form"));
  assert.deepEqual(backend.puts, [{ purpose: "Household tax paperwork.", produces: [], accepts: ["Pay stubs"], original: { purpose: sampleRole.purpose, produces: sampleRole.produces, accepts: [] } }]);
  assert.match(view.role().textContent ?? "", /Household tax paperwork\..*Accepts.*Pay stubs/s);
  assert.match(view.role().textContent!, /New question from the Worker/);
  assert.equal(view.container.ownerDocument.activeElement, view.button("Edit"), "focus returns to Edit");
});

test("a refused Save shows the host's words, keeps the draft, and claims nothing", async (t) => {
  const backend: Backend = { role: sampleRole, puts: [], refuse: "Wait for the current change to this Connected Folder to finish." };
  const view = await mountWindow(t, backend);
  await view.dom.act(() => view.button("Edit").click());
  await view.type(view.container.querySelector<HTMLTextAreaElement>(".fm-role textarea")!, "A draft I keep");
  await view.dom.act(async () => { view.container.querySelector<HTMLFormElement>(".fm-role form")!.requestSubmit(); await new Promise((resolve) => setTimeout(resolve, 20)); });
  await view.dom.waitFor(() => Boolean(view.role().querySelector('[role="alert"]')));
  assert.equal(view.role().querySelector('[role="alert"]')!.textContent, "Wait for the current change to this Connected Folder to finish.");
  assert.equal(view.container.querySelector<HTMLTextAreaElement>(".fm-role textarea")!.value, "A draft I keep");
  assert.doesNotMatch(view.role().textContent ?? "", /Saved/);
  assert.equal(backend.role, sampleRole, "nothing changed");
  // Cancel drops the draft and shows the Role as it was; Escape does the same.
  await view.dom.act(() => view.button("Cancel").click());
  assert.match(view.role().textContent ?? "", /Tax paperwork for the household\./);
  await view.dom.act(() => view.button("Edit").click());
  assert.equal(view.container.querySelector<HTMLTextAreaElement>(".fm-role textarea")!.value, "Tax paperwork for the household.", "a new Edit starts from the saved Role");
  await view.dom.act(() => { view.container.querySelector(".fm-role textarea")!.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })); });
  assert.equal(view.container.querySelector(".fm-role form"), null);
});

test("the @ menu shows each Worker's Role purpose under its name", async (t) => {
  const harness = await createFileManagerHarness(t, () => undefined);
  const { FolderMentionMenu } = await import("../web-local/src/components/chat/FolderMentionMenu.js");
  await harness.dom.render(createElement(FolderMentionMenu, {
    id: "menu", activeIndex: 0, onHover() {}, onChoose() {},
    folders: [{ id: "a", name: "Taxes", rolePurpose: "Tax paperwork for the household." }, { id: "b", name: "Garden" }],
  }));
  const options = [...harness.dom.container.querySelectorAll('[role="option"]')];
  assert.equal(options[0]!.querySelector(".composer-mention-name")?.textContent, "Taxes");
  assert.equal(options[0]!.querySelector(".composer-mention-purpose")?.textContent, "Tax paperwork for the household.");
  assert.equal(options[1]!.querySelector(".composer-mention-purpose"), null, "no Role, no second line");
});

test("a conflicting Role save keeps the draft and Cancel returns to the current Role", async (t) => {
  const backend: Backend = { role: sampleRole, puts: [], refuse: null };
  const view = await mountWindow(t, backend);
  await view.dom.act(() => view.button("Edit").click());
  const purpose = view.role().querySelector("textarea")!;
  await view.type(purpose, "My draft purpose");
  backend.role = { ...sampleRole, purpose: "Worker’s newer purpose" };
  await view.dom.act(() => view.streams.get("/api/amplefile-agent/control-events")?.onmessage?.({ data: '{"type":"connected-folders"}' }));
  await view.dom.act(() => view.button("Save").click());
  assert.match(view.role().querySelector('[role="alert"]')?.textContent ?? "", /purpose changed/i);
  assert.equal(view.role().querySelector("textarea")!.value, "My draft purpose");
  await view.dom.act(() => view.button("Cancel").click());
  assert.match(view.role().textContent!, /Worker’s newer purpose/);
});

test("Customize explains a malformed Role instead of offering Add Role", async (t) => {
  const refusal = "The Role file is malformed.";
  const view = await mountWindow(t, { role: null, refusal, puts: [], refuse: null });
  assert.match(view.role().textContent!, /Role file is malformed/);
  assert.equal(view.button("Add Role"), undefined);
  assert.doesNotMatch(view.role().textContent!, /No Role yet/);
});

test("a late Role refresh cannot replace the newer Role shown in Customize", async t => {
  const backend: Backend = { role: sampleRole, puts: [], refuse: null };
  const answer = answerFor(backend);
  let pauseNext = false;
  let finish: (() => void) | undefined;
  const view = await mountWindow(t, backend, (path, options) => {
    const result = answer(path, options);
    if (pauseNext && path.endsWith("/role")) {
      pauseNext = false;
      return new Promise(resolve => { finish = () => resolve(result); });
    }
    return result;
  });
  const refresh = () => view.dom.act(() => view.streams.get("/api/amplefile-agent/control-events")?.onmessage?.({ data: '{"type":"connected-folders"}' }));
  pauseNext = true;
  await refresh();
  assert.ok(finish);
  backend.role = { ...sampleRole, purpose: "Track quarterly invoices." };
  await refresh();
  assert.match(view.role().textContent!, /Track quarterly invoices/);
  await view.dom.act(finish);
  assert.match(view.role().textContent!, /Track quarterly invoices/);
});

test("Customize explains a failed Role read and can retry it in place", async t => {
  const backend: Backend = { role: sampleRole, puts: [], refuse: null };
  const answer = answerFor(backend);
  let unavailable = true;
  const view = await mountWindow(t, backend, (path, options) => {
    if (path.endsWith("/role") && unavailable) throw new Error("The folder is temporarily unavailable.");
    return answer(path, options);
  });
  assert.match(view.role().querySelector('[role="alert"]')?.textContent ?? "", /temporarily unavailable/);
  assert.ok(!view.button("Add Role"), "an unread Role must not look empty");
  unavailable = false;
  await view.dom.act(() => view.button("Try Again").click());
  await view.dom.waitFor(() => !!view.button("Edit"));
  assert.match(view.role().textContent!, /Tax paperwork/);
  assert.equal(view.role().querySelector('[role="alert"]'), null);
  assert.equal(view.container.ownerDocument.activeElement, view.button("Edit"));
});

test("the first click on Role help keeps the note open after pointer focus, and the next closes it", async t => {
  const view = await mountWindow(t, { role: sampleRole, puts: [], refuse: null });
  const button = view.container.querySelector<HTMLButtonElement>('[aria-label="About Role"]')!;
  const note = view.container.ownerDocument.getElementById(button.getAttribute("aria-describedby")!)!;
  await view.dom.act(() => { button.dispatchEvent(new window.MouseEvent("mouseover", { bubbles: true })); button.focus(); });
  assert.equal(note.hidden, false);
  await view.dom.act(() => button.click());
  assert.equal(note.hidden, false);
  await view.dom.act(() => button.click());
  assert.equal(note.hidden, true);
  await view.dom.act(() => button.click());
  assert.equal(note.hidden, false);
  await view.dom.press("Escape");
  assert.equal(note.hidden, true);
  assert.ok(view.container.querySelector('[role="dialog"]'));
});

test("Escape dismisses a hovered Role note while focus stays elsewhere in Customize", async t => {
  const view = await mountWindow(t, { role: sampleRole, puts: [], refuse: null });
  const button = view.container.querySelector<HTMLButtonElement>('[aria-label="About Role"]')!;
  const note = view.container.ownerDocument.getElementById(button.getAttribute("aria-describedby")!)!;
  const edit = view.button("Edit");
  await view.dom.act(() => { edit.focus(); button.dispatchEvent(new window.MouseEvent("mouseover", { bubbles: true })); });
  assert.equal(note.hidden, false);
  await view.dom.press("Escape");
  assert.ok(view.container.querySelector('[role="dialog"]'), "the first Escape belongs to the open note");
  assert.equal(note.hidden, true);
  assert.equal(view.container.ownerDocument.activeElement, edit);
  await view.dom.press("Escape");
  assert.equal(view.container.querySelector('[role="dialog"]'), null);
});
