import assert from "node:assert/strict";
import { createRequire, registerHooks } from "node:module";
import test from "node:test";
import { createElement } from "react";
import { api, apiForm, readEventStream } from "../web-local/src/lib/api.js";
import { deleteLocalFilesRequest } from "../web-local/src/lib/pending-deletes.js";
import { connectedFolderRawFileBlob } from "../web-local/src/lib/raw-file.js";
import { createDomHarness } from "./support/dom.js";

function watchFetch(t: test.TestContext) {
  const fetches: string[] = [];
  const original = globalThis.fetch;
  globalThis.fetch = async (input) => {
    fetches.push(String(input));
    return Response.json({});
  };
  t.after(() => { globalThis.fetch = original; });
  return fetches;
}

for (const path of ["/?fixture=connected-folder", "/popover.html?fixture=agent"]) {
  test(`${path} cannot reach the API over any renderer transport`, async (t) => {
    const dom = await createDomHarness(`http://localhost:5173${path}`);
    t.after(() => dom.cleanup());
    const fetches = watchFetch(t);
    const error = /uses sample data/;
    const signal = new AbortController();
    await assert.rejects(api("/api/bootstrap"), error);
    await assert.rejects(api("/api/amplefile-agent/messages", { method: "POST", body: { content: "Preview text" } }), error);
    await assert.rejects(apiForm("/api/files", new FormData()), error);
    await assert.rejects(readEventStream("/api/events", signal, { onmessage: null, onopen: null, onerror: null, lastEventId: "", close() {} }), error);
    await assert.rejects(connectedFolderRawFileBlob("folder", "preview.pdf"), error);
    await assert.rejects(deleteLocalFilesRequest("folder", ["preview.pdf"], true), error);
    assert.deepEqual(fetches, []);
  });
}

test("the popover preview starts a sample Chat and changes reasoning locally", async (t) => {
  const dom = await createDomHarness("http://localhost:5173/popover.html?fixture=agent");
  t.after(() => dom.cleanup());
  const fetches = watchFetch(t);
  HTMLElement.prototype.scrollTo = () => {};
  const iconNames = Object.keys(createRequire(import.meta.url)("@fluentui/react-icons")).filter((name) => /^[A-Za-z_$][\w$]*$/.test(name));
  const assets = registerHooks({
    resolve(specifier, context, next) {
      return specifier === "@fluentui/react-icons" ? { url: "test:fixture-icons", shortCircuit: true } : next(specifier, context);
    },
    load(url, context, next) {
      if (url === "test:fixture-icons") return { format: "module", source: iconNames.map((name) => `export const ${name}=${name === "bundleIcon" ? "(filled)=>filled" : "()=>null"};`).join("\n"), shortCircuit: true };
      if (/\.(png|svg)$/.test(url)) return { format: "module", source: `export default ${JSON.stringify(url)};`, shortCircuit: true };
      return next(url, context);
    },
  });
  t.after(() => assets.deregister());
  const { PopoverApp } = await import("../web-local/src/popover/PopoverApp.js");
  await dom.render(createElement(PopoverApp));
  const mark = () => dom.container.querySelector<HTMLElement>('header [role="img"]');
  assert.equal(mark()?.getAttribute("aria-label"), "Runs on Codex");
  assert.equal(mark()?.title, "Codex · GPT-6.2 Astra");
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>('header [aria-label="Back to Parent Chat"]')!.click());
  assert.equal(mark()?.title, "Claude Code · Claude Sonnet 5.5");
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>('header [aria-label="Chats"]')!.click());
  assert.equal(mark(), null);
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>('[aria-label="New Chat"]')!.click());
  assert.equal(mark()?.title, "Claude Code · Claude Sonnet 5.5");
  await dom.act(() => {
    const input = dom.container.querySelector("textarea")!;
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(input, "Preview message");
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>('[aria-label="Send Message"]')!.click());
  assert.equal(dom.container.querySelector(".popover-message.user")?.textContent, "Preview message");
  assert.equal(dom.container.querySelector("textarea")?.value, "");

  const model = () => dom.container.querySelector<HTMLButtonElement>('button[aria-label^="Change the model"]')!;
  await dom.act(() => model().click());
  const high = [...dom.container.querySelectorAll<HTMLButtonElement>('[role="radio"]')].find(option => option.textContent === "High")!;
  await dom.act(() => high.click());
  assert.match(model().getAttribute("aria-label")!, /Reasoning: High/);
  assert.deepEqual(fetches, []);
});
