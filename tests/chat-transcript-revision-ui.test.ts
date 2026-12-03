import assert from "node:assert/strict";
import { createElement } from "react";
import { createRequire, registerHooks } from "node:module";
import test from "node:test";
import type { ConnectedFolderSummary } from "../web-local/src/types.js";
import { createDomHarness } from "./support/dom.js";

/** A Worker Chat offers the transcript revision it shows and keeps its rows when the host says unchanged. */

const connectedFolder = (id: string) => ({ id, name: id, connectedFolderRoot: `/tmp/${id}`, location: { storage: "linked" } }) as ConnectedFolderSummary;

async function loadChatPanel(t: { after: (cleanup: () => void) => void }) {
  // Vite supplies SVG URLs and CommonJS icon exports in the app. The DOM
  // test needs only inert graphics; the real Chat state/effects stay intact.
  const iconNames = Object.keys(createRequire(import.meta.url)("@fluentui/react-icons")).filter((name) => /^[A-Za-z_$][\w$]*$/.test(name));
  const assets = registerHooks({
    resolve(specifier, context, next) { return specifier === "@fluentui/react-icons" ? { url: "test:fluent-icons", shortCircuit: true } : next(specifier, context); },
    load(url, context, next) {
      if (url === "test:fluent-icons") return { format: "module", source: iconNames.map((name) => `export const ${name}=${name === "bundleIcon" ? "(filled)=>filled" : "()=>null"};`).join("\n"), shortCircuit: true };
      return /\.svg(?:\?|$)/.test(url) ? { format: "module", source: `export default ${JSON.stringify(url)};`, shortCircuit: true } : next(url, context);
    },
  });
  t.after(() => assets.deregister());
  return import("../web-local/src/components/chat/ChatPanel.js");
}

test("a Chat rereads its transcript only when the transcript's revision changed", async (t) => {
  const { ChatPanel } = await loadChatPanel(t);
  const dom = await createDomHarness();
  HTMLElement.prototype.scrollIntoView = () => {};
  const previousFetch = globalThis.fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = previousFetch; });
  const stamp = "2026-12-03T12:00:00Z";
  let messages = [{ id: "old", role: "assistant", content: "Previous reply", createdAt: stamp }];
  let revision = "r1";
  const transcriptReads: Array<string | null> = [];
  let send!: (event: Record<string, unknown>) => void;
  globalThis.fetch = (async (input, init) => {
    const url = new URL(String(input), "http://local");
    const path = url.pathname;
    if (path === "/api/events") return new Response(new ReadableStream({ start(controller) {
      init?.signal?.addEventListener("abort", () => controller.close(), { once: true });
      const write = (event: unknown) => controller.enqueue(new TextEncoder().encode(`data: ${JSON.stringify(event)}\n\n`));
      for (const subscription of JSON.parse(String(init?.body)).subscriptions) {
        if (subscription.path.endsWith("/saved/events")) {
          send = (event) => write({ subscriptionId: subscription.id, event: { conversationId: "saved", ...event } });
          send({ type: "turn_snapshot", running: false, text: "" });
          send({ type: "turn_state", running: false });
        }
        write({ subscriptionId: subscription.id, ready: true });
      }
    } }));
    if (path.includes("/agent/composer")) return Response.json({ composer: { thinkingLevel: "off", thinkingLevels: ["off"] } });
    if (path.includes("/agent/status")) return Response.json({ status: { configured: true, provider: "test", model: "synthetic" } });
    if (path.endsWith("/agent/catalog")) return Response.json({ commands: [], skills: [], extensions: [], diagnostics: [] });
    if (path.endsWith("/conversations")) return Response.json({ conversations: [{ id: "saved", title: "Answers", createdAt: stamp, updatedAt: stamp }] });
    if (path.endsWith("/saved")) {
      const known = url.searchParams.get("revision");
      transcriptReads.push(known);
      return Response.json(known === revision ? { unchanged: true, transcriptRevision: revision } : { messages, transcriptRevision: revision });
    }
    if (path.endsWith("/saved/runtime")) return Response.json({ runtime: { sessionId: "saved", usage: { contextTokens: 42, contextWindow: 4096, contextPercent: 1, totalTokens: 42, cost: 0 }, thinkingLevel: "off", thinkingLevels: ["off"], activeTools: [], isStreaming: false, isCompacting: false } });
    if (path.endsWith("/saved/work")) return Response.json({ work: null });
    throw new Error(`Unexpected request: ${path}`);
  }) as typeof fetch;
  await dom.render(createElement(ChatPanel, { connectedFolder: connectedFolder("workshop"), connectedFolderCustomizations: {}, contextPathRequest: null, selectedPath: null, onAgentFinished() {}, surfaceTabId: "saved", targetConversationId: "saved" }));
  await dom.waitFor(() => Boolean(send) && dom.container.textContent?.includes("Previous reply") === true);
  assert.equal(transcriptReads[0], null, "the first read has no revision to offer");
  await dom.settle();
  // A turn starts (an answer from elsewhere, say): the Chat rereads, offering the revision shown.
  const startFrom = transcriptReads.length;
  await dom.act(async () => send({ type: "turn_state", running: true, turnId: "next" }));
  await dom.waitFor(() => transcriptReads.length > startFrom);
  assert.equal(transcriptReads.at(-1), "r1");
  assert.match(dom.container.textContent ?? "", /Previous reply/, "an unchanged answer keeps the transcript shown");
  // The turn ends: the transcript changed, so the whole of it comes back.
  messages = [...messages, { id: "new", role: "assistant", content: "Persisted new reply", createdAt: stamp }];
  revision = "r2";
  const before = transcriptReads.length;
  await dom.act(async () => send({ type: "done", turnId: "next" }));
  await dom.waitFor(() => dom.container.textContent?.includes("Persisted new reply") === true);
  assert.equal(transcriptReads.at(-1), "r1");
  assert.ok(transcriptReads.length > before);
  // Shown again with nothing new: the revision answers, and the rows stay.
  const unchangedFrom = transcriptReads.length;
  await dom.act(async () => send({ type: "turn_state", running: true, turnId: "after" }));
  await dom.waitFor(() => transcriptReads.length > unchangedFrom);
  assert.equal(transcriptReads.at(-1), "r2");
  assert.match(dom.container.textContent ?? "", /Previous reply[\s\S]*Persisted new reply/);
});
