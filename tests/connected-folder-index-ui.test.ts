import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";
import { createFileManagerHarness, type ApiAnswer } from "./support/file-manager.js";
import type { ConnectedFolderSummary } from "../web-local/src/types.js";
import type { ConnectedFolderIndexStatus } from "../src/local/index/indexer.js";
import type { RecallCoverage, RecallHit, RecallResult } from "../src/local/index/recall.js";

// Best Matches in Search, Info's Smart Search tile and Related, Customize's Smart
// Search card, and the @ menu in the window's Chat, in the real file manager
// window (jsdom, a mocked local API).
const lab = { id: "lab", name: "Lab", connectedFolderRoot: "/tmp/lab", location: { storage: "linked" } } as ConnectedFolderSummary;
const inner = { id: "inner", name: "Inner", connectedFolderRoot: "/tmp/lab/inner", location: { storage: "linked" } } as ConnectedFolderSummary;
const other = { id: "other", name: "Garden", connectedFolderRoot: "/tmp/garden", location: { storage: "linked" } } as ConnectedFolderSummary;
const at = "2026-11-27T10:00:00.000Z";

const entry = (name: string) => ({ kind: "file", name, path: name });
const tree = [entry("a.md"), entry("b.md"), entry("c.md")];

function fileHit(path: string, location: RecallHit["location"], extra: Partial<RecallHit> = {}): RecallHit {
  return { source: "file", path, location, excerpt: `Text from ${path}`, score: 0.03, reasons: ["lexical"], sha256: "0".repeat(64), indexedAt: at, fresh: true, ...extra } as RecallHit;
}
const chatHit: RecallHit = { source: "chat", conversationId: "chat-9", messageId: "m1", title: "Tax questions", role: "assistant", createdAt: at, location: {}, excerpt: "We talked about the deduction.", score: 0.02, reasons: ["semantic"], sha256: "1".repeat(64), indexedAt: at, fresh: true };

function coverage(extra: Partial<RecallCoverage> = {}): RecallCoverage {
  return {
    state: "complete", complete: true, chatMessages: 12, chunks: { total: 10, embedded: 10 }, embedder: "llama-granite-embedding-107m-multilingual-q8_0", ranking: "hybrid", lastSyncAt: at, running: false, walk: { complete: true, stoppedBy: null, excluded: {} }, staleHits: 0,
    files: { indexed: 3, pending: 0, "not-downloaded": 0, binary: 0, "too-large": 0, unsupported: 0, unreadable: 0 },
    ...extra,
  };
}

interface Backend {
  hits: RecallHit[];
  coverage: RecallCoverage;
  /** Leaves `ranked` out of a search, as a host that cannot rank does. */
  noRanked: boolean;
  status: ConnectedFolderIndexStatus | null;
  related: RecallHit[] | "refuse";
  searches: string[];
  similar: string[];
  indexReads: number;
  /** What each PUT to the folder's index asked for. */
  indexPuts: unknown[];
  /** The first search answers `rankedPending`; the `rankedOnly` follow-up waits for `release`. */
  pending?: { gate: Promise<void>; followUps: string[] };
}

const backend = (extra: Partial<Backend> = {}): Backend => ({ hits: [], coverage: coverage(), noRanked: false, status: null, related: [], searches: [], similar: [], indexReads: 0, indexPuts: [], ...extra });

function answerFor(state: Backend): ApiAnswer {
  return (path, options) => {
    const url = new URL(path, "http://local");
    if (url.pathname === "/api/connected-folders/lab/search") {
      if (url.searchParams.get("similarTo")) {
        state.similar.push(url.searchParams.get("similarTo")!);
        if (state.related === "refuse") throw new Error("That file is not indexed yet.");
        const candidates = url.searchParams.get("rankedScope") === "files" ? state.related : [...Array(9).fill(chatHit), ...state.related];
        return { similarTo: url.searchParams.get("similarTo"), ranked: { query: "", hits: candidates.slice(0, Number(url.searchParams.get("rankedLimit"))), coverage: coverage() } };
      }
      const ranked: RecallResult = { query: url.searchParams.get("q")!, hits: state.hits, coverage: state.coverage };
      if (state.pending && url.searchParams.get("rankedOnly") === "1") {
        state.pending.followUps.push(path);
        return state.pending.gate.then(() => ({ ranked }));
      }
      state.searches.push(path);
      return {
        names: [entry("tax-notes.md")], files: [{ path: "a.md", line: 1, preview: "tax report" }], truncated: false,
        coverage: { names: { visitedEntries: 2, complete: true }, textComplete: true, complete: true },
        ...(state.noRanked ? {} : state.pending ? { rankedPending: true } : { ranked }),
      };
    }
    if (url.pathname === "/api/connected-folders/lab/index") {
      if (options.method === "PUT") {
        state.indexPuts.push(options.body);
        const { mode, pictures } = options.body as { mode?: "on" | "paused" | "off"; pictures?: boolean };
        state.status = { ...state.status!, ...(mode ? { mode } : {}), ...(pictures !== undefined ? { pictures } : {}) };
        return { index: state.status };
      }
      state.indexReads += 1;
      if (!state.status) throw new Error("No index.");
      return { index: state.status };
    }
    if (url.pathname === "/api/connected-folders/outline") {
      return { connectedFolders: [
        { id: "lab", name: "Lab", connectedFolderRoot: "/tmp/lab", rolePurpose: "The lab’s notes." },
        { id: "inner", name: "Inner", connectedFolderRoot: "/tmp/lab/inner", rolePurpose: "Inner experiments." },
        { id: "other", name: "Garden", connectedFolderRoot: "/tmp/garden" },
      ] };
    }
    if (path === "/api/connected-folders/lab/role") return { role: null };
    if (path.startsWith("/api/agent/status")) return { status: { ready: true, configured: true } };
    if (path.startsWith("/api/agent/composer")) return { composer: null };
    if (path === "/api/standard-folders") return { folders: [] };
    if (path.includes("/tree")) return { tree };
    if (path.endsWith("/automations")) return { automations: [] };
    if (path.endsWith("/conversations")) return { conversations: [] };
    if (path === "/api/connected-folders/activity") return { running: [] };
    if (path.endsWith("/suggestions")) return { suggestions: [] };
    if (path.includes("/history/checkpoints")) return { checkpoints: [] };
    if (path.includes("/file-info")) return { modifiedAt: at };
    return undefined;
  };
}

async function mountWindow(t: Parameters<typeof createFileManagerHarness>[0], state: Backend, folders: ConnectedFolderSummary[] = [lab], answer: ApiAnswer = answerFor(state)) {
  const harness = await createFileManagerHarness(t, answer);
  const opened: unknown[][] = [];
  const scope = window as unknown as { ampleFileDesktop?: unknown };
  scope.ampleFileDesktop = { connectedFolder: { openPath: async (...args: unknown[]) => { opened.push(args); } } };
  t.after(() => { delete scope.ampleFileDesktop; });
  await harness.dom.render(createElement(harness.module.FileManagerView, {
    connectedFolder: lab, connectedFolders: folders, agent: { ready: true, configured: true } as never, fixture: null,
    onSwitchConnectedFolder() {}, onOpenSettings() {}, onRefreshBootstrap: async () => {}, onCreateConnectedFolder() {}, onOpenFolder() {}, onError() {},
  }));
  const { container } = harness.dom;
  await harness.dom.waitFor(() => Boolean(container.querySelector('[data-fm-path="a.md"]')));
  const field = container.querySelector<HTMLInputElement>(".fm-search input")!;
  const searchFor = (query: string) => harness.dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(field, query);
    field.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  const row = (path: string) => container.querySelector<HTMLElement>(`[data-fm-path="${path}"]`)!;
  const click = (element: Element) => harness.dom.act(() => { element.dispatchEvent(new window.MouseEvent("click", { bubbles: true })); });
  const tile = () => container.querySelector<HTMLButtonElement>("aside.fm-panel .fm-index-tile");
  /** Opens Customize from Info's Smart Search tile, at its Smart Search card. */
  const openSmartSearch = async () => {
    await harness.dom.waitFor(() => Boolean(tile()));
    await click(tile()!);
    await harness.dom.waitFor(() => Boolean(container.querySelector('[role="dialog"] #folder-appearance-section-search .fm-index')));
    return container.querySelector<HTMLElement>('[role="dialog"] #folder-appearance-section-search')!;
  };
  return { ...harness, container, opened, searchFor, row, click, tile, openSmartSearch, best: () => container.querySelector<HTMLElement>(".fm-best") };
}

const hitsOf = (container: HTMLElement) => [...container.querySelectorAll<HTMLElement>(".fm-best-hit")];

test("Search shows Best Matches above the name and text results, each with its place, location, and excerpt", async (t) => {
  const state = backend({ hits: [
    fileHit("Taxes/2025/Return.pdf", { page: 3 }, { excerpt: "# The **deduction** for home office use" }),
    fileHit("Notes.md", { lines: { start: 12, end: 18 }, headings: ["Receipts", "Missing"] }),
    fileHit("Budget.xlsx", { sheet: "Budget", rows: { start: 2, end: 40 } }),
    chatHit,
  ] });
  const view = await mountWindow(t, state);
  await view.searchFor("tax");
  await view.dom.waitFor(() => hitsOf(view.container).length === 4);
  const best = view.best()!;
  assert.equal(best.querySelector("h2")?.textContent, "Best Matches");
  const hits = hitsOf(view.container);
  assert.deepEqual(hits.map((hit) => hit.querySelector(".fm-best-name")?.textContent), ["Return.pdf", "Notes.md", "Budget.xlsx", "Tax questions"]);
  assert.equal(hits[0]!.querySelector(".fm-best-where")?.textContent, "Taxes › 2025");
  assert.equal(hits[0]!.querySelector(".fm-best-meta")?.textContent, "Page 3");
  assert.equal(hits[0]!.querySelector(".fm-best-excerpt")?.textContent, "The deduction for home office use", "Markdown marks are left out of the excerpt");
  assert.equal(hits[1]!.querySelector(".fm-best-meta")?.textContent, "Lines 12–18 · “Missing”");
  assert.equal(hits[2]!.querySelector(".fm-best-meta")?.textContent, "Sheet “Budget”, rows 2–40");
  assert.equal(hits[3]!.querySelector(".fm-best-where")?.textContent, "Chat");
  // Above the existing results, which are as they were.
  assert.ok(best.compareDocumentPosition(view.container.querySelector(".fm-list-head")!) & window.Node.DOCUMENT_POSITION_FOLLOWING);
  assert.deepEqual([...view.container.querySelectorAll("[data-fm-result] .fm-row-name")].map((item) => item.textContent), ["tax-notes.md", "a.md"]);
  assert.equal(view.container.querySelector("[data-fm-result] .fm-col-match mark")?.textContent, "tax");
  assert.ok(view.container.querySelector(".fm-ask-row"), "Ask the Worker is still there");
  // Nothing says the index is catching up, or how it ranked.
  assert.equal(best.querySelector(".fm-best-note"), null);
  assert.doesNotMatch(best.textContent ?? "", /indexing|lexical|words/i);
});

test("typing asks once, after the debounce, and the ranked search rides on the same request", async (t) => {
  const state = backend({ hits: [fileHit("Notes.md", { lines: { start: 1, end: 1 } })] });
  const view = await mountWindow(t, state);
  for (const text of ["t", "ta", "tax"]) await view.searchFor(text);
  await view.dom.waitFor(() => hitsOf(view.container).length === 1);
  assert.equal(state.searches.length, 1, "one request for the three keystrokes");
  const url = new URL(state.searches[0]!, "http://local");
  assert.equal(url.searchParams.get("q"), "tax");
  assert.equal(url.searchParams.get("ranked"), "1");
  assert.ok(Number(url.searchParams.get("rankedLimit")) >= 1);
  assert.equal(url.searchParams.get("scope"), "files", "the live search stays on files");
  assert.equal(url.searchParams.get("rankedScope"), "all", "the ranked part also covers Chats at the top of the Connected Folder");
});

test("opening a Best Match does what opening the same file or Chat does elsewhere", async (t) => {
  const state = backend({ hits: [fileHit("Taxes/Return.pdf", { page: 3 }), chatHit] });
  const view = await mountWindow(t, state);
  await view.searchFor("tax");
  await view.dom.waitFor(() => hitsOf(view.container).length === 2);
  await view.click(hitsOf(view.container)[0]!);
  await view.dom.waitFor(() => view.opened.length === 1);
  assert.deepEqual(view.opened, [["lab", "Taxes/Return.pdf", "open"]], "the same native open as a double-clicked result");
  await view.click(hitsOf(view.container)[1]!);
  await view.dom.waitFor(() => view.container.querySelector(".fm-ph-t")?.textContent === "Tax questions");
  assert.equal(view.container.querySelector("aside.fm-panel")?.classList.contains("is-chat"), true, "the Chat opens in the panel");
});

test("a hit that changed since it was indexed is still shown, marked quietly", async (t) => {
  const state = backend({ hits: [fileHit("Old.md", { lines: { start: 1, end: 2 } }, { fresh: false }), fileHit("New.md", { lines: { start: 1, end: 2 } })] });
  const view = await mountWindow(t, state);
  await view.searchFor("tax");
  await view.dom.waitFor(() => hitsOf(view.container).length === 2);
  const [old, fresh] = hitsOf(view.container);
  assert.equal(old!.querySelector(".fm-best-stale")?.textContent, "Changed since indexed");
  assert.match(old!.querySelector(".fm-best-meta")?.textContent ?? "", /Lines 1–2/);
  assert.equal(fresh!.querySelector(".fm-best-stale"), null);
});

test("while the index is still running or incomplete one quiet line says so, with the real counts", async (t) => {
  const running = coverage({ state: "partial", complete: false, running: true, files: { indexed: 1204, pending: 56, "not-downloaded": 0, binary: 0, "too-large": 0, unsupported: 0, unreadable: 0 } });
  const state = backend({ hits: [fileHit("Notes.md", { lines: { start: 1, end: 1 } })], coverage: running });
  const view = await mountWindow(t, state);
  await view.searchFor("tax");
  await view.dom.waitFor(() => Boolean(view.container.querySelector(".fm-best-note")));
  assert.equal(view.container.querySelector(".fm-best-note")?.textContent, "Smart Search is getting ready. More results may appear.");
  assert.equal(hitsOf(view.container).length, 1, "hits still show");

  // Never indexed: no counts to speak of, and none shown as zero.
  state.coverage = coverage({ state: "not-indexed", complete: false, files: null, chatMessages: null, chunks: null, walk: null });
  state.hits = [];
  await view.searchFor("tax notes");
  await view.dom.waitFor(() => view.container.querySelector(".fm-best-note")?.textContent === "Not indexed yet");
  assert.equal(view.container.querySelector(".fm-best-h"), null, "no hits, no Best Matches heading");
  assert.ok(view.container.querySelector("[data-fm-result]"), "the existing results are still listed");

  // Done syncing but not everything read (a walk bound): a different, still quiet, line.
  state.coverage = coverage({ complete: false, state: "partial" });
  await view.searchFor("tax notes more");
  await view.dom.waitFor(() => /^Not every file is in the index/.test(view.container.querySelector(".fm-best-note")?.textContent ?? ""));

  // Complete: nothing to say.
  state.coverage = coverage();
  state.hits = [fileHit("Notes.md", { lines: { start: 1, end: 1 } })];
  await view.searchFor("tax notes more still");
  await view.dom.waitFor(() => hitsOf(view.container).length === 1);
  assert.equal(view.container.querySelector(".fm-best-note"), null);
});

test("lexical-only ranking is not announced, and a host that cannot rank leaves Search exactly as it was", async (t) => {
  const state = backend({ hits: [fileHit("Notes.md", { lines: { start: 1, end: 1 } })], coverage: coverage({ ranking: "lexical", embedder: "none", lexicalOnlyReason: "embedder-unavailable" }) });
  const view = await mountWindow(t, state);
  await view.searchFor("tax");
  await view.dom.waitFor(() => hitsOf(view.container).length === 1);
  assert.equal(view.container.querySelector(".fm-best-note"), null);
  assert.doesNotMatch(view.best()!.textContent ?? "", /lexical|embedder|meaning/i);

  state.noRanked = true;
  await view.searchFor("tax notes");
  // Best Matches are cleared with the old query; the new one's names and text arrive with no Best Matches of their own.
  await view.dom.waitFor(() => [...view.container.querySelectorAll("[data-fm-result] .fm-row-name")].length === 2);
  assert.equal(view.best(), null);
  assert.deepEqual([...view.container.querySelectorAll("[data-fm-result] .fm-row-name")].map((item) => item.textContent), ["tax-notes.md", "a.md"]);
});

test("Info enables Smart Search for the shown folder with one click and then opens its status", async t => {
  const state = backend({ status: { connectedFolderId: "lab", ...coverage(), mode: "off", pictures: true } });
  const view = await mountWindow(t, state);
  await view.dom.waitFor(() => view.tile()?.getAttribute("aria-label") === "Turn On Smart Search");
  assert.equal(view.tile()!.textContent, "Smart Search");
  assert.ok(view.tile()!.querySelector(".fm-index-mark.is-off"));
  assert.deepEqual(state.indexPuts, []);
  await view.click(view.tile()!);
  await view.dom.waitFor(() => !!view.tile()?.querySelector(".fm-index-mark.is-ready"));
  assert.equal(view.tile()!.textContent, "Smart Search");
  assert.deepEqual(state.indexPuts, [{ mode: "on" }]);
  assert.equal(view.container.querySelector('[role="dialog"]'), null);
  await view.openSmartSearch();
  assert.deepEqual(state.indexPuts, [{ mode: "on" }], "opening status does not restart the index");
});

test("Info keeps the opt-in available after a failed attempt", async t => {
  const state = backend({ status: { connectedFolderId: "lab", ...coverage(), mode: "off" } });
  const respond = answerFor(state);
  let fail = true;
  const view = await mountWindow(t, state, [lab], (path, options) => {
    if (fail && path.endsWith("/lab/index") && options.method === "PUT") throw new Error("Could not save Smart Search.");
    return respond(path, options);
  });
  await view.dom.waitFor(() => !!view.tile());
  await view.click(view.tile()!);
  await view.dom.waitFor(() => view.container.querySelector(".fm-info-tiles [role=alert]")?.textContent === "Could not save Smart Search.");
  assert.equal(view.tile()!.disabled, false);
  fail = false;
  await view.click(view.tile()!);
  await view.dom.waitFor(() => !!view.tile()?.querySelector(".fm-index-mark.is-ready"));
  assert.equal(view.container.querySelector(".fm-info-tiles [role=alert]"), null);
});

test("Info shows Smart Search and Customize side by side, and a never-indexed folder waits, in amber, with no count", async (t) => {
  const never = backend({ status: { connectedFolderId: "lab", ...coverage({ state: "not-indexed", complete: false, files: null, chatMessages: null, chunks: null, walk: null }) } });
  const first = await mountWindow(t, never);
  await first.dom.waitFor(() => Boolean(first.tile()));
  assert.deepEqual([...first.container.querySelectorAll("aside.fm-panel .fm-info-tiles > button")].map((tile) => tile.textContent), ["Smart Search", "Customize"]);
  assert.equal(first.tile()!.getAttribute("aria-label"), "Smart Search: Waiting to Start");
  assert.equal(first.tile()!.title, "Waiting to Start");
  assert.ok(first.tile()!.querySelector(".fm-index-mark.is-waiting"));
  const section = await first.openSmartSearch();
  assert.equal(section.querySelector(".fm-index-text")?.textContent, "Waiting to Start");
  assert.equal(section.querySelector("progress"), null);
  assert.doesNotMatch(section.querySelector(".fm-index")!.textContent ?? "", /\b0\b/, "an unknown count is not shown as zero");
});

test("while a sync runs the tile turns and Smart Search shows its progress, and both read again until it stops", async (t) => {
  const state = backend({ status: { connectedFolderId: "lab", ...coverage({ state: "partial", complete: false, running: true, files: { indexed: 40, pending: 20, "not-downloaded": 0, binary: 0, "too-large": 0, unsupported: 0, unreadable: 0 } }) } });
  const view = await mountWindow(t, state);
  await view.dom.waitFor(() => view.tile()?.getAttribute("aria-label") === "Smart Search: Reading Files");
  assert.ok(view.tile()!.querySelector(".fm-index-mark.is-working .fm-index-ring"));
  const section = await view.openSmartSearch();
  await view.dom.waitFor(() => section.querySelector(".fm-index-text")?.textContent === "Reading Files");
  assert.equal(section.querySelector("progress")?.value, 40);
  const reads = state.indexReads;
  state.status = { connectedFolderId: "lab", ...coverage({ files: { indexed: 60, pending: 0, "not-downloaded": 0, binary: 0, "too-large": 0, unsupported: 0, unreadable: 0 } }) };
  await view.dom.waitFor(() => section.querySelector(".fm-index-text")?.textContent === "Search Is Up to Date", 6_000);
  await view.dom.waitFor(() => view.tile()?.getAttribute("aria-label") === "Smart Search: Search Is Up to Date");
  assert.ok(view.tile()!.querySelector(".fm-index-mark.is-ready"));
  assert.ok(state.indexReads > reads);
  const settled = state.indexReads;
  await view.dom.act(() => new Promise((resolve) => setTimeout(resolve, 3_300)));
  assert.equal(state.indexReads, settled, "a finished sync is not polled");
});

test("Customize's Smart Search gives the reasons for the files left out on expansion", async (t) => {
  const files = { indexed: 1204, pending: 0, "not-downloaded": 12, binary: 0, "too-large": 20, unsupported: 24, unreadable: 0 };
  const state = backend({ status: { connectedFolderId: "lab", ...coverage({ state: "partial", complete: false, chatsComplete: false, files }) } });
  const view = await mountWindow(t, state);
  const section = await view.openSmartSearch();
  assert.equal(section.querySelector(".fm-index-text")?.textContent, "Search Is Up to Date");
  assert.equal(section.querySelector(".fm-index-reasons"), null);
  assert.equal(section.querySelector(".fm-index-row")!.getAttribute("title"), null);
  const toggle = section.querySelector<HTMLButtonElement>(".fm-index button")!;
  assert.equal(toggle.textContent, "Details");
  assert.equal(toggle.getAttribute("aria-expanded"), "false");
  await view.click(toggle);
  assert.equal(toggle.getAttribute("aria-expanded"), "true");
  assert.equal(section.querySelector("details")?.open, false);
  assert.deepEqual([...section.querySelectorAll(".fm-index-reasons li")].map((item) => item.textContent), ["12 not downloaded", "20 too large", "24 of a kind that can’t be read", "Some Chat text may be missing or indexed only in part.", "12 Chat messages indexed", "Ranked by words and meaning with the Granite Embedding multilingual model"]);
  // The tile is Info's top level only: a selected file shows Related or nothing.
  await view.dom.press("Escape");
  await view.dom.waitFor(() => !view.container.querySelector('[role="dialog"]'));
  await view.click(view.row("a.md"));
  assert.equal(view.tile(), null);
});

test("Customize's Smart Search switches turn the folder off and picture reading off, and Info's tile follows at once", async (t) => {
  const state = backend({ status: { connectedFolderId: "lab", ...coverage(), mode: "on", pictures: true } });
  const view = await mountWindow(t, state);
  const section = await view.openSmartSearch();
  const switches = () => [...section.querySelectorAll<HTMLInputElement>('input[role="switch"]')];
  assert.deepEqual(switches().map((item) => item.closest("label")!.querySelector(".smart-search-switch-text > span")!.textContent), ["Smart Search for This Folder", "Read Text in Pictures and Scans"]);
  assert.deepEqual(switches().map((item) => item.checked), [true, true]);
  assert.equal([...section.querySelectorAll("button")].some((button) => /Turn Off|Turn On/.test(button.textContent ?? "")), false, "the switches say it; no button repeats them");
  await view.click(switches()[1]!);
  await view.dom.waitFor(() => state.indexPuts.length === 1);
  assert.deepEqual(state.indexPuts[0], { pictures: false });
  await view.dom.waitFor(() => switches()[1]?.checked === false);
  await view.click(switches()[0]!);
  await view.dom.waitFor(() => state.indexPuts.length === 2);
  assert.deepEqual(state.indexPuts[1], { mode: "off" });
  await view.dom.waitFor(() => section.querySelector(".fm-index-text")?.textContent === "Smart Search Is Off for This Folder");
  assert.equal(switches().length, 0, "only Info enables an off folder");
  await view.dom.waitFor(() => view.tile()?.getAttribute("aria-label") === "Turn On Smart Search");
  assert.ok(view.tile()!.querySelector(".fm-index-mark.is-off"));
});

test("Smart Search's details say why ranking is by words only", async (t) => {
  const state = backend({ status: { connectedFolderId: "lab", ...coverage({ state: "words-only", complete: false, embedder: "none", ranking: "lexical", lexicalOnlyReason: "embedder-unavailable", embedderUnavailableReason: "model-damaged" }) } });
  const view = await mountWindow(t, state);
  const section = await view.openSmartSearch();
  await view.click(section.querySelector<HTMLButtonElement>(".fm-index button")!);
  assert.ok([...section.querySelectorAll(".fm-index-reasons li")].some((item) => item.textContent === "Ranked by words only: the search model failed its checksum check"));
});

test("Info reports words only for code and Best Matches discloses missing vectors", async (t) => {
  const state = backend({ status: { connectedFolderId: "lab", ...coverage({ state: "words-only", complete: false,
    ranking: "lexical", lexicalOnlyReason: "no-usable-vectors", chunks: { total: 1, embedded: 0, embeddable: 0 } }) } });
  const view = await mountWindow(t, state);
  await view.dom.waitFor(() => Boolean(view.tile()));
  state.coverage = coverage({ complete: false, wordsComplete: true, state: "partial", vectors: "partial",
    chunks: { total: 2, embedded: 2, embeddable: 2, withVector: 1, withoutVector: 1 } });
  await view.searchFor("renewal");
  await view.dom.waitFor(() => view.container.querySelector(".fm-best-note")?.textContent === "Some text can only be found by its exact words.");
});

test("with no answer from the host Info shows no Smart Search tile, and Customize takes the row", async (t) => {
  const view = await mountWindow(t, backend({ status: null }));
  await view.dom.waitFor(() => Boolean(view.container.querySelector("aside.fm-panel .fm-info-tile")));
  await view.dom.act(() => new Promise((resolve) => setTimeout(resolve, 50)));
  assert.equal(view.tile(), null);
  assert.deepEqual([...view.container.querySelectorAll("aside.fm-panel .fm-info-tiles > button")].map((tile) => tile.textContent), ["Customize"]);
});

test("Related lists up to five neighbours of the selected file, and a click shows one in the list", async (t) => {
  const state = backend({ related: ["b.md", "a.md", "c.md", "d.md", "e.md", "f.md", "g.md"].map((path) => fileHit(path, {})) });
  const view = await mountWindow(t, state);
  await view.click(view.row("a.md"));
  await view.dom.waitFor(() => Boolean(view.container.querySelector(".fm-related")));
  const rows = [...view.container.querySelectorAll<HTMLElement>(".fm-related-row")];
  assert.equal(view.container.querySelector(".fm-related h2")?.textContent, "Related");
  assert.deepEqual(rows.map((item) => item.querySelector(".fm-crow-t > span")?.textContent), ["b.md", "c.md", "d.md", "e.md", "f.md"], "five, and never the file itself");
  assert.deepEqual(state.similar, ["a.md"]);
  await view.click(rows[1]!);
  await view.dom.waitFor(() => view.row("c.md").getAttribute("aria-selected") === "true");
  assert.equal(view.row("a.md").getAttribute("aria-selected"), "false");
});

test("Related is fetched when the selection settles, not on every move, and is hidden when there is nothing", async (t) => {
  const state = backend({ related: [fileHit("c.md", {})] });
  const view = await mountWindow(t, state);
  // Three quick moves through the list ask once, for where it ended.
  await view.click(view.row("a.md"));
  await view.click(view.row("b.md"));
  await view.click(view.row("c.md"));
  await view.dom.act(() => new Promise((resolve) => setTimeout(resolve, 450)));
  assert.deepEqual(state.similar, ["c.md"]);
  assert.equal(view.container.querySelector(".fm-related"), null, "its only neighbour is itself");

  state.related = [];
  await view.click(view.row("a.md"));
  await view.dom.act(() => new Promise((resolve) => setTimeout(resolve, 450)));
  assert.equal(view.container.querySelector(".fm-related"), null, "no neighbours, no section");

  // A file the index has nothing for refuses; Info shows nothing and no error.
  state.related = "refuse";
  await view.click(view.row("b.md"));
  await view.dom.act(() => new Promise((resolve) => setTimeout(resolve, 450)));
  assert.equal(view.container.querySelector(".fm-related"), null);
  assert.ok([...view.container.querySelectorAll("aside h2")].some(heading => heading.textContent === "b.md"), "Info still identifies the selected file");
  assert.deepEqual(state.similar, ["c.md", "a.md", "b.md"]);
});

test("typing @ in the window's Chat offers Workers, nested ones first, each with its Role purpose", async (t) => {
  const state = backend({ hits: [chatHit] });
  const view = await mountWindow(t, state, [lab, inner, other]);
  await view.searchFor("tax");
  await view.dom.waitFor(() => hitsOf(view.container).length === 1);
  await view.click(hitsOf(view.container)[0]!);
  await view.dom.waitFor(() => Boolean(view.container.querySelector(".fm-chat textarea")));
  const box = view.container.querySelector<HTMLTextAreaElement>(".fm-chat textarea")!;
  await view.dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(box, "ask @");
    box.setSelectionRange(5, 5);
    box.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await view.dom.waitFor(() => Boolean(view.container.querySelector('[role="listbox"][aria-label="Workers"]')));
  const options = [...view.container.querySelectorAll('[role="option"]')];
  assert.deepEqual(options.map((item) => item.querySelector(".composer-mention-name")?.textContent), ["Inner", "Garden"], "the folder inside first, then the others; never the folder itself");
  assert.equal(options[0]!.querySelector(".composer-mention-purpose")?.textContent, "Inner experiments.");
  assert.equal(options[1]!.querySelector(".composer-mention-purpose"), null);
  let revealed = false;
  options[1]!.scrollIntoView = () => { revealed = true; };
  await view.dom.act(() => box.focus());
  await view.dom.press("ArrowDown");
  assert.equal(box.getAttribute("aria-activedescendant"), options[1]!.id);
  await view.dom.waitFor(() => revealed);
});

test("a ranked half that misses the deadline shows Ranking… and then its Best Matches", async (t) => {
  let release: () => void = () => undefined;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  const state = backend({ hits: [fileHit("Notes.md", { lines: { start: 1, end: 1 } })], pending: { gate, followUps: [] } });
  const view = await mountWindow(t, state);
  await view.searchFor("tax");
  await view.dom.waitFor(() => view.container.querySelector(".fm-best-note")?.textContent === "Ranking…");
  assert.equal(hitsOf(view.container).length, 0, "no Best Matches yet");
  assert.ok(view.container.querySelector("[data-fm-result]"), "names and text are already listed");
  assert.equal(state.pending!.followUps.length, 1, "the ranked half is asked for once, alone");
  const followUp = new URL(state.pending!.followUps[0]!, "http://local");
  assert.equal(followUp.searchParams.get("rankedOnly"), "1");
  assert.equal(followUp.searchParams.get("q"), "tax");
  release();
  await view.dom.waitFor(() => hitsOf(view.container).length === 1);
  assert.equal(view.container.querySelector(".fm-best-note"), null, "the note goes once the hits arrive");
});

test("a ranked half that came back by words because meaning was not ready keeps Ranking… and is asked for again", async (t) => {
  const state = backend({ hits: [fileHit("Notes.md", { lines: { start: 1, end: 1 } })], pending: { gate: Promise.resolve(), followUps: [] } });
  // The first follow-up answers by words (the search model still starting); the next ranks by meaning.
  const answer: ApiAnswer = (path) => {
    const url = new URL(path, "http://local");
    if (url.pathname === "/api/connected-folders/lab/search" && url.searchParams.get("rankedOnly") === "1") {
      state.pending!.followUps.push(path);
      const ready = state.pending!.followUps.length > 1;
      return { ranked: { query: "tax", hits: ready ? state.hits : [], coverage: ready ? coverage() : coverage({ ranking: "lexical", lexicalOnlyReason: "embedder-not-ready" }) } };
    }
    return answerFor(state)(path);
  };
  const view = await mountWindow(t, state, [lab], answer);
  await view.searchFor("tax");
  await view.dom.waitFor(() => view.container.querySelector(".fm-best-note")?.textContent === "Ranking…");
  await view.dom.waitFor(() => hitsOf(view.container).length === 1, 6_000);
  assert.equal(state.pending!.followUps.length, 2, "asked once more after a short wait");
  assert.equal(view.container.querySelector(".fm-best-note"), null);
});

test("every weak hit, by meaning or by words, is shown labelled Possibly related", async (t) => {
  const state = backend({ hits: [
    fileHit("Clear.md", { lines: { start: 1, end: 2 } }, { strength: "strong", reasons: ["lexical", "semantic"] }),
    fileHit("Faint.md", { lines: { start: 1, end: 2 } }, { strength: "weak", reasons: ["semantic"], cosine: 0.52 }),
    fileHit("Partial.md", { lines: { start: 1, end: 2 } }, { strength: "weak", reasons: ["lexical"] }),
  ] });
  const view = await mountWindow(t, state);
  await view.searchFor("tax");
  await view.dom.waitFor(() => hitsOf(view.container).length === 3);
  const [clear, faint, partial] = hitsOf(view.container);
  assert.equal(clear!.querySelector(".fm-best-weak"), null);
  assert.equal(faint!.querySelector(".fm-best-weak")?.textContent, "Possibly related");
  assert.equal(partial!.querySelector(".fm-best-weak")?.textContent, "Possibly related");
  assert.equal(view.container.querySelector(".fm-best-none"), null, "a strong hit means something clearly matches");
});

test("when every Best Match is weak, the window says nothing clearly matches", async (t) => {
  const state = backend({ hits: [
    fileHit("Faint.md", { lines: { start: 1, end: 2 } }, { strength: "weak", reasons: ["semantic"], cosine: 0.52 }),
    fileHit("Partial.md", { lines: { start: 1, end: 2 } }, { strength: "weak", reasons: ["lexical"] }),
  ] });
  const view = await mountWindow(t, state);
  await view.searchFor("tax");
  await view.dom.waitFor(() => hitsOf(view.container).length === 2);
  assert.equal(view.container.querySelector(".fm-best-none")?.textContent, "Nothing clearly matches. These are only possibly related.");
  assert.equal(view.container.querySelectorAll(".fm-best-weak").length, 2);
});

test("Best Matches belong to the query: asked for once, kept through later pages, Stop, and Keep Searching; Stop cancels a pending follow-up", async (t) => {
  const state = backend({ hits: [fileHit("Notes.md", { lines: { start: 1, end: 1 } })] });
  const base = answerFor(state);
  const pageRequests: string[] = [];
  let release: (() => void) | null = null;
  let followUpSignal: AbortSignal | undefined;
  let followUps = 0;
  const page = (name: string, next: string | null) => ({ names: [entry(name)], files: [], truncated: next !== null, nextCursor: next, coverage: { complete: true } });
  const answer: ApiAnswer = (path, options) => {
    const url = new URL(path, "http://local");
    if (url.pathname !== "/api/connected-folders/lab/search") return base(path, options);
    pageRequests.push(path);
    if (url.searchParams.get("rankedOnly") === "1") {
      followUps++;
      // The first follow-up waits (Stop cancels it); a later one answers.
      if (followUps > 1) return { ranked: { query: url.searchParams.get("q")!, hits: state.hits, coverage: state.coverage } };
      followUpSignal = options.signal;
      return new Promise((_, reject) => options.signal?.addEventListener("abort", () => reject(Object.assign(new Error("aborted"), { name: "AbortError" }))));
    }
    const cursor = url.searchParams.get("cursor");
    const pending = url.searchParams.get("q") === "pending";
    if (!cursor) {
      const ranked: RecallResult = { query: url.searchParams.get("q")!, hits: state.hits, coverage: state.coverage };
      return { ...page(`${url.searchParams.get("q")}-1.md`, "page-2"), ...(pending ? { rankedPending: true } : { ranked }) };
    }
    // The second page waits until the test lets it go, so the search is still running.
    if (cursor === "page-2") return new Promise((resolve) => { release = () => resolve(page(`${url.searchParams.get("q")}-2.md`, "page-3")); });
    return page(`${url.searchParams.get("q")}-3.md`, null);
  };
  const view = await mountWindow(t, state, [lab], answer);
  const button = (label: string) => [...view.container.querySelectorAll<HTMLButtonElement>(".fm-search-note button")].find((item) => item.textContent === label);
  const names = () => [...view.container.querySelectorAll("[data-fm-result] .fm-row-name")].map((item) => item.textContent);

  await view.searchFor("tax");
  await view.dom.waitFor(() => hitsOf(view.container).length === 1 && release !== null && Boolean(button("Stop")));
  await view.dom.act(() => { button("Stop")!.click(); });
  assert.equal(hitsOf(view.container).length, 1, "Best Matches stay after Stop");
  await view.dom.waitFor(() => Boolean(button("Keep Searching")));
  release = null;
  await view.dom.act(() => { button("Keep Searching")!.click(); });
  await view.dom.waitFor(() => release !== null);
  await view.dom.act(() => { release!(); });
  await view.dom.waitFor(() => names().includes("tax-3.md"));
  assert.equal(hitsOf(view.container).length, 1, "and through Keep Searching and later pages");
  const asked = pageRequests.map((path) => new URL(path, "http://local").searchParams);
  assert.equal(asked.filter((params) => params.get("ranked") === "1").length, 1, "the ranked half was asked for once, with the first page");
  assert.ok(asked.filter((params) => params.has("cursor")).every((params) => !params.has("ranked")), "never on a cursor page");

  // A pending ranked half shows Ranking…; Stop cancels its follow-up, and the note goes.
  release = null;
  await view.searchFor("pending");
  await view.dom.waitFor(() => view.container.querySelector(".fm-best-note")?.textContent === "Ranking…" && Boolean(followUpSignal) && Boolean(button("Stop")));
  assert.equal(hitsOf(view.container).length, 0, "the previous query's Best Matches are cleared");
  const signal = followUpSignal!;
  await view.dom.act(() => { button("Stop")!.click(); });
  assert.equal(signal.aborted, true, "Stop cancels the ranked follow-up");
  assert.equal(view.container.querySelector(".fm-best-note"), null);
  // Keep Searching asks again, alone, for the ranked half Stop cancelled, and its Best Matches arrive.
  await view.dom.waitFor(() => Boolean(button("Keep Searching")));
  release = null;
  await view.dom.act(() => { button("Keep Searching")!.click(); });
  await view.dom.waitFor(() => hitsOf(view.container).length === 1);
  assert.equal(followUps, 2, "one more rankedOnly request");
  assert.equal(pageRequests.filter((path) => new URL(path, "http://local").searchParams.get("q") === "pending" && new URL(path, "http://local").searchParams.get("ranked") === "1" && !new URL(path, "http://local").searchParams.has("rankedOnly")).length, 1, "the first page with its ranked half is not asked for again");
});

test("Info sleeps through a scheduled pass and reads once when that folder starts", async (t) => {
  const state = backend({ status: { connectedFolderId: "lab", ...coverage(), scheduled: true } });
  const view = await mountWindow(t, state);
  await view.dom.waitFor(() => Boolean(view.tile()));
  assert.equal(view.tile()!.getAttribute("aria-label"), "Smart Search: Waiting to Start");
  const reads = state.indexReads;
  await view.dom.act(() => new Promise((resolve) => setTimeout(resolve, 3_300)));
  assert.equal(state.indexReads, reads);
  const started = (id: string) => view.streams.get("/api/amplefile-agent/control-events")?.onmessage?.({ data: JSON.stringify({ type: "index-started", connectedFolderId: id }) });
  await view.dom.act(() => started("other"));
  assert.equal(state.indexReads, reads);
  state.status = { connectedFolderId: "lab", ...coverage({ running: true }) };
  await view.dom.act(() => started("lab"));
  await view.dom.waitFor(() => state.indexReads === reads + 1);
  await view.dom.waitFor(() => /Getting Ready/.test(view.tile()?.getAttribute("aria-label") ?? ""));
});

test("turning the index off hides ranked results and leaves ordinary window search available", async (t) => {
  let enabled = true;
  const state = backend({ status: { connectedFolderId: "lab", ...coverage() }, hits: [chatHit], related: [fileHit("b.md", {})] });
  const view = await mountWindow(t, state, [lab], (path, options) => path === "/api/settings/search" ? { enabled } : answerFor(state)(path, options));
  await view.searchFor("tax");
  await view.dom.waitFor(() => hitsOf(view.container).length === 1);
  enabled = false;
  await view.dom.act(() => view.streams.get("/api/amplefile-agent/control-events")!.onmessage!({ data: '{"type":"index-setting"}' }));
  await view.dom.waitFor(() => !view.best() && state.searches.some((path) => !path.includes("ranked=")));
  assert.match(view.container.textContent!, /tax-notes.md/);
  await view.searchFor("");
  assert.equal(view.tile(), null);
  await view.click(view.row("a.md"));
  assert.equal(view.container.querySelector(".fm-related"), null);
  assert.equal(state.similar.length, 0);
});
