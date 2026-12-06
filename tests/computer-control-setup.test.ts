import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import test, { type TestContext } from "node:test";
import { createElement } from "react";

import { computerControlReadiness, type ComputerControlStatus } from "../src/shared/computer-control.js";
import { createDomHarness } from "./support/dom.js";

const assets = registerHooks({
  load(url, context, next) {
    if (/\.(png|svg|css)$/.test(url)) return { format: "module", source: /\.css$/.test(url) ? "export {};" : `export default ${JSON.stringify(url)};`, shortCircuit: true };
    return next(url, context);
  },
});
const { ComputerControlSetup } = await import("../web-local/src/components/panes/ComputerControlSetup.js");
const { FileManagerWelcome } = await import("../web-local/src/components/file-manager/FileManagerWelcome.js");
assets.deregister();

test("the window's word for a status: a passed check that has aged is shown as history", () => {
  const status = (state: ComputerControlStatus["state"], stale = false): ComputerControlStatus => ({ state, detail: "", checkedAt: "", stale });
  assert.deepEqual(["ready", "setup_required", "unavailable", "unknown"].map((state) => computerControlReadiness(status(state as ComputerControlStatus["state"])).label), ["Ready", "Setup Needed", "Unavailable", "Not Checked"]);
  assert.deepEqual(computerControlReadiness(status("ready", true)), { label: "Last Check Passed", tone: "" });
  assert.equal(computerControlReadiness(null).label, "Not Checked");
});

/** Fetch stub for the setup routes; `computer` answers each setup action. */
function stubSetup(t: TestContext, computer: (action: string) => ComputerControlStatus, current: () => ComputerControlStatus) {
  const posts: Array<Record<string, unknown>> = [];
  const original = globalThis.fetch;
  globalThis.fetch = (async (input: string | URL | Request, init?: RequestInit) => {
    if (init?.method === "POST") {
      const body = JSON.parse(String(init.body)) as Record<string, unknown>;
      posts.push(body);
      return Response.json({ status: computer(String(body.action)) });
    }
    if (String(input).startsWith("/api/standard-folders")) return Response.json({ folders: [] });
    assert.equal(String(input), "/api/computer-control");
    return Response.json({ available: true, status: current() });
  }) as typeof fetch;
  t.after(() => { globalThis.fetch = original; });
  return posts;
}

test("Allow asks macOS, watches for the person's OK, and restarts the helper once Screen Recording is allowed", { timeout: 20_000 }, async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  let phase: "asked" | "allowed" | "ready" = "asked";
  const status = (): ComputerControlStatus => ({
    detail: "", checkedAt: "",
    state: phase === "ready" ? "ready" : "setup_required",
    facts: { accessibility: phase !== "asked", screenRecording: phase === "ready", screenRecordingAllowed: phase !== "asked" },
  });
  let busy = true;
  const posts = stubSetup(t, (action) => {
    if (action === "recheck") {
      if (busy) throw new Error("A Chat is working. Try again when it finishes.");
      phase = "ready";
    }
    return status();
  }, () => ({ state: "unknown", detail: "", checkedAt: "" }));
  await dom.render(createElement(ComputerControlSetup, {}));
  const button = (label: string) => [...document.querySelectorAll("button")].find((item) => item.textContent === label);
  await dom.waitFor(() => Boolean(button("Allow Computer Control")));
  assert.match(document.body.textContent!, /turn on AmpleFile Computer/);

  await dom.act(() => button("Allow Computer Control")!.click());
  await dom.waitFor(() => /Watching for your OK/.test(document.body.textContent!));
  assert.deepEqual(posts[0], { action: "request-permissions" });
  assert.deepEqual([...document.querySelectorAll(".setup-checklist li")].map((item) => item.textContent), [
    "Accessibility lets it click and typeOpen Settings", "Screen Recording lets it see the screenOpen Settings",
  ]);

  phase = "allowed";
  await dom.waitFor(() => Boolean(button("Retry Restart")), 8_000);
  assert.match(document.querySelector('[role="alert"]')!.textContent!, /A Chat is working/);
  busy = false;
  await dom.waitFor(() => document.querySelector('[role="status"]')?.textContent === "Ready", 8_000);
  assert.equal(document.querySelector('[role="alert"]'), null);
  assert.match(document.body.textContent!, /Your Worker can see the screen/);
});

test("a failed status read clears once the next read succeeds", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  let failing = true;
  const original = globalThis.fetch;
  globalThis.fetch = (async () => failing
    ? Response.json({ error: "The local service restarted." }, { status: 503 })
    : Response.json({ available: true, status: { state: "setup_required", detail: "", checkedAt: "" } })) as typeof fetch;
  t.after(() => { globalThis.fetch = original; });
  await dom.render(createElement(ComputerControlSetup, {}));
  await dom.waitFor(() => Boolean(document.querySelector(".computer-control-error")));
  failing = false;
  await dom.act(() => { window.dispatchEvent(new Event("focus")); });
  await dom.waitFor(() => !document.querySelector(".computer-control-error"));
});

test("first run offers Computer Control", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  stubSetup(t, () => ({ state: "setup_required", detail: "", checkedAt: "" }), () => ({ state: "unknown", detail: "", checkedAt: "" }));
  // The Mac app: the welcome says "Mac" there and "computer" in a plain browser.
  Object.defineProperty(window, "ampleFileDesktop", { value: { app: { platform: "darwin" }, api: {} }, configurable: true });
  await dom.render(createElement(FileManagerWelcome, { agentConfigured: true, fixtureMode: false, onAiConnected: () => {}, onPutToWork: async () => {}, onCreateConnectedFolder: () => {}, onOpenFolder: () => {} }));
  const button = (text: RegExp) => [...document.querySelectorAll("button")].find((item) => text.test(item.textContent ?? ""));
  const heading = () => document.querySelector(".fm-welcome-step h2")?.textContent;
  await dom.act(() => button(/^Get Started$/)!.click());
  await dom.waitFor(() => heading() === "Let Your Worker Use Your Mac");
  assert.equal(document.querySelector(".fm-welcome-dots")?.getAttribute("aria-label"), "Step 2 of 3");
  await dom.act(() => button(/^Computer Control/)!.click());
  await dom.waitFor(() => Boolean(button(/^Allow Computer Control$/)));
  await dom.act(() => button(/^Continue$/)!.click());
  assert.equal(heading(), "Pick a Folder to Start With");
});

test("an unsupported Mac offers no Computer Control setup in the welcome or Settings", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  const unsupported = (): ComputerControlStatus => ({
    state: "unavailable", detail: "Computer Control requires macOS 14 or later.", checkedAt: "", facts: { supportedOS: false },
  });
  const posts = stubSetup(t, unsupported, unsupported);
  Object.defineProperty(window, "ampleFileDesktop", { value: { app: { platform: "darwin" }, api: {} }, configurable: true });
  await dom.render(createElement(FileManagerWelcome, { agentConfigured: true, fixtureMode: false, onAiConnected() {}, async onPutToWork() {}, onCreateConnectedFolder() {}, onOpenFolder() {} }));
  await dom.settle();
  const start = [...document.querySelectorAll("button")].find((item) => item.textContent === "Get Started");
  await dom.act(() => start!.click());
  assert.equal(document.querySelector(".fm-welcome-step h2")?.textContent, "Pick a Folder to Start With");

  await dom.render(createElement(ComputerControlSetup));
  await dom.waitFor(() => document.querySelector('[role="status"]')?.textContent === "Unavailable");
  assert.match(dom.container.textContent!, /Requires macOS 14 or later/i);
  assert.equal(dom.container.querySelector("button"), null);
  assert.deepEqual(posts, []);
});
