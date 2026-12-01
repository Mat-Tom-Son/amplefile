import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import test from "node:test";
import { pathToFileURL } from "node:url";
import { dumpCssFixture, findCssBrowser } from "./support/css-browser.js";
import { createElement } from "react";
import { createFileManagerHarness, type ApiAnswer } from "./support/file-manager.js";
import type { ConnectedFolderSummary, TreeEntry } from "../web-local/src/types.js";

// The file manager window mounted for real (jsdom, a mocked local API), so
// these tests observe what a person would: requests made, focus, ARIA.
const lab = { id: "lab", name: "Lab", connectedFolderRoot: "/tmp/lab", location: { storage: "linked" } } as ConnectedFolderSummary;
const file = (name: string): TreeEntry => ({ kind: "file", path: name, name, updatedAt: "2026-09-27T12:00:00Z", sizeBytes: 10 } as TreeEntry);

function answers(extra: ApiAnswer = () => undefined, tree: TreeEntry[] = [file("a.md"), file("b.md")]): ApiAnswer {
  return (path, options) => {
    const value = extra(path, options);
    if (value !== undefined) return value;
    if (path.startsWith("/api/agent/status")) return { status: { ready: true, configured: true, provider: "test", model: "synthetic" } };
    if (path.startsWith("/api/agent/composer")) return { composer: { model: { provider: "test", id: "synthetic", name: "Synthetic" }, thinkingLevel: "off", thinkingLevels: ["off"] } };
    if (path === "/api/standard-folders") return { folders: [] };
    if (path.includes("/tree")) return { tree };
    if (path.endsWith("/automations")) return { automations: [] };
    if (path.endsWith("/conversations")) return { conversations: [] };
    if (path === "/api/connected-folders/activity") return { running: [] };
    if (path.endsWith("/suggestions")) return { suggestions: [] };
    if (path.includes("/history/checkpoints")) return { checkpoints: [] };
    return undefined;
  };
}

function view(module: Awaited<ReturnType<typeof createFileManagerHarness>>["module"], props: Record<string, unknown> = {}) {
  return createElement(module.FileManagerView, {
    connectedFolder: lab, connectedFolders: [lab], agent: { ready: true, configured: true } as never, fixture: null,
    onSwitchConnectedFolder() {}, onOpenSettings() {}, onRefreshBootstrap: async () => {}, onCreateConnectedFolder() {}, onOpenFolder() {}, onError() {},
    ...props,
  });
}

test("Worker changes appear only in History and Done clears the file markers", async (t) => {
  const name = "Powerline-Max-Wallpaper-Yellow-Desktop-scaled.jpg";
  const { dom, module } = await createFileManagerHarness(t, answers((path) => path.endsWith("/history/worker-changes") ? {
    changes: { beforeCheckpointId: "before", afterCheckpointId: "after", settledAt: new Date().toISOString(),
      added: [], changed: ["a.md", "b.md", "c.md", "d.md", "e.md"], removed: [], moved: [{ fromPath: "wallpaper.jpg", toPath: name }] },
  } : undefined, [file(name)]));
  await dom.render(view(module));
  const marked = () => dom.container.querySelector('[aria-label="Changed by the Worker"]');
  const receipt = () => dom.container.querySelector('[aria-label="What the Worker changed"]');
  const tab = (name: string) => [...dom.container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find((button) => button.textContent === name)!;
  await dom.waitFor(() => Boolean(marked()));
  assert.equal(tab("Info").getAttribute("aria-selected"), "true");
  assert.ok(!receipt(), "Info should not show the Worker receipt");
  await dom.act(() => tab("History").click());
  assert.equal(receipt()?.querySelector("button[title]")?.getAttribute("title"), name);
  assert.deepEqual([...receipt()!.querySelectorAll("button[title]")].map(row => row.getAttribute("title")), [name, "a.md", "b.md", "c.md"]);
  assert.match(receipt()!.textContent ?? "", /The Worker changed 6 items/);
  assert.match(receipt()!.textContent ?? "", /and 2 more/);

  await t.test("the long filename and its action fit the History card at both panel widths and text sizes", async (t) => {
    const browser = await findCssBrowser();
    if (!browser) { t.skip("This layout test needs Chromium."); return; }
    const scratch = await mkdtemp(join(tmpdir(), "amplefile-history-card-"));
    t.after(() => rm(scratch, { recursive: true, force: true, maxRetries: 8, retryDelay: 100 }));
    const sheet = pathToFileURL(resolve("web-local/src/components/file-manager/file-manager.css")).href;
    const fixture = join(scratch, "card.html");
    await writeFile(fixture, `<!doctype html><link rel="stylesheet" href="${sheet}"><style>*{box-sizing:border-box}</style>
      <main class="app-shell layout-file-manager"><div class="fm-shell"><aside class="fm-panel">
      <div class="fm-panel-scroll">${receipt()!.outerHTML}</div></aside></div></main>
      <pre id="result">pending</pre><script>
        const panel = document.querySelector(".fm-panel"), card = document.querySelector(".fm-receipt");
        const name = card.querySelector(".fm-receipt-name"), results = [];
        for (const width of [270, 320]) for (const size of ["standard", "large"]) {
          panel.style.setProperty("--fm-panel-width", width + "px");
          document.documentElement.dataset.amplefileTextSize = size;
          const bounds = card.getBoundingClientRect();
          const contained = [...card.querySelectorAll("button, span")].every(item => {
            const rect = item.getBoundingClientRect();
            return rect.left >= bounds.left && rect.right <= bounds.right;
          });
          results.push({ width, size, panelWidth: panel.offsetWidth, contained,
            truncated: name.scrollWidth > name.clientWidth && getComputedStyle(name).textOverflow === "ellipsis" });
        }
        document.querySelector("#result").textContent = JSON.stringify(results);
      </script>`);
    const page = await dumpCssFixture(browser, fixture, { profile: join(scratch, "profile"), extraArgs: ["--window-size=1200,800"] });
    const results = JSON.parse(/<pre id="result">([^<]*)<\/pre>/.exec(page)![1]!);
    assert.equal(results.length, 4);
    for (const sample of results) {
      assert.equal(sample.panelWidth, sample.width);
      assert.ok(sample.contained && sample.truncated, JSON.stringify(sample));
    }
  });
  await dom.act(() => tab("Info").click());
  assert.ok(!receipt(), "Info should not show the Worker receipt");
  await dom.render(view(module, { setUpOffers: [lab.id] }));
  assert.ok(dom.container.querySelector('[aria-label="Set up Lab"]'));
  await dom.act(() => tab("History").click());
  assert.ok(!dom.container.querySelector('[aria-label="Set up Lab"]'));
  const done = [...receipt()!.querySelectorAll("button")].find((button) => button.textContent === "Done")!;
  await dom.act(() => done.click());
  await dom.waitFor(() => !marked() && !receipt());
  assert.equal(tab("History").getAttribute("aria-selected"), "true");
});

test("Done in a second window clears only that folder's Worker receipt and preserves older dismissals", async (t) => {
  let checkpoint = "legacy";
  const { dom, module, requests } = await createFileManagerHarness(t, answers(path => path.endsWith("/history/worker-changes") ? {
    changes: { beforeCheckpointId: checkpoint, afterCheckpointId: "after", settledAt: new Date().toISOString(),
      added: ["a.md"], changed: [], removed: [], moved: [] },
  } : undefined));
  const legacyKey = "amplefile.file-manager.worker-changes-done.v1";
  const key = legacyKey + "." + lab.id;
  const saved = new Map([[legacyKey, JSON.stringify({ [lab.id]: "legacy" })]]);
  Object.defineProperty(window, "localStorage", { configurable: true, value: {
    getItem: (key: string) => saved.get(key) ?? null,
    setItem: (key: string, value: string) => saved.set(key, value), removeItem: (key: string) => saved.delete(key),
  } });
  await dom.render(view(module));
  const marked = () => dom.container.querySelector('[aria-label="Changed by the Worker"]');
  const reads = () => requests.filter(item => item.path.endsWith("/history/worker-changes")).length;
  await dom.waitFor(() => reads() > 0);
  assert.ok(!marked(), "receipts dismissed in an older version stay dismissed");

  checkpoint = "current";
  await dom.render(null);
  await dom.render(view(module));
  await dom.waitFor(() => Boolean(marked()));
  const previousReads = reads();
  saved.set(key, checkpoint);
  await dom.act(() => { window.dispatchEvent(new window.StorageEvent("storage", { key, newValue: checkpoint })); });
  assert.ok(!marked(), "another window's Done also removes the dots here");
  assert.equal(reads(), previousReads);

  checkpoint = "newer";
  await dom.render(null);
  await dom.render(view(module));
  await dom.waitFor(() => Boolean(marked()));
  const history = [...dom.container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find(tab => tab.textContent === "History")!;
  await dom.act(() => history.click());
  const done = [...dom.container.querySelectorAll<HTMLButtonElement>(".fm-receipt button")].find(button => button.textContent === "Done")!;
  const otherKey = legacyKey + ".another-folder";
  saved.set(otherKey, "other-turn");
  await dom.act(() => done.click());
  assert.equal(saved.get(key), checkpoint);
  assert.equal(saved.get(otherKey), "other-turn");
  assert.ok(!marked());
});

test("a model change made in Settings re-reads the Worker's model row", async (t) => {
  const { dom, module, requests } = await createFileManagerHarness(t, answers());
  const statusReads = () => requests.filter((item) => item.path.startsWith("/api/agent/status")).length;
  await dom.render(view(module, { modelConfigurationRevision: 0 }));
  await dom.waitFor(() => statusReads() === 1);
  await dom.render(view(module, { modelConfigurationRevision: 1 }));
  await dom.waitFor(() => statusReads() === 2);
});

test("folder suggestions are asked for only while Info shows them, once the folder has stayed shown", async (t) => {
  const { dom, module, requests } = await createFileManagerHarness(t, answers((path) => path.includes("/suggestions") ? { suggestions: ["Summarize the notes"] } : undefined));
  const suggestionReads = () => requests.filter((item) => item.path.includes("/suggestions")).length;
  await dom.render(view(module));
  const historyTab = [...dom.container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find((tab) => tab.textContent?.includes("History"))!;
  await dom.act(() => historyTab.click());
  await dom.act(async () => { await new Promise((resolve) => setTimeout(resolve, 800)); });
  assert.equal(suggestionReads(), 0, "History hides the suggestions, so no model call is made");
  const infoTab = [...dom.container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find((tab) => tab.textContent === "Info")!;
  await dom.act(() => infoTab.click());
  assert.equal(suggestionReads(), 0, "the call waits for the folder to stay shown");
  await dom.waitFor(() => suggestionReads() === 1);
  await dom.waitFor(() => dom.container.textContent?.includes("Summarize the notes") === true);
});

test("moving to another folder abandons the previous folder's suggestion request", async (t) => {
  const asked: Array<{ path: string; signal: AbortSignal }> = [];
  const { dom } = await createFileManagerHarness(t, (path, options) => {
    asked.push({ path: new URL(path, "http://local").searchParams.get("path") ?? "", signal: options.signal! });
    return new Promise(() => {});
  });
  const { useFolderSuggestions } = await import("../web-local/src/components/file-manager/useFolderSuggestions.js");
  function Probe({ path }: { path: string }) { useFolderSuggestions("abandon", path, true); return null; }
  await dom.render(createElement(Probe, { path: "One" }));
  await dom.render(createElement(Probe, { path: "Two" }));
  await dom.render(createElement(Probe, { path: "Three" }));
  await dom.waitFor(() => asked.length >= 1, 2_000);
  await dom.act(async () => { await new Promise((resolve) => setTimeout(resolve, 100)); });
  assert.equal(asked.length, 1);
  assert.equal(asked[0]!.path, "Three", "folders passed through quickly are never asked for");
  await dom.render(createElement(Probe, { path: "Four" }));
  assert.equal(asked[0]!.signal.aborted, true);
});

test("Enter on a sort header sorts instead of renaming the selected item", async (t) => {
  const { dom, module } = await createFileManagerHarness(t, answers());
  await dom.render(view(module));
  await dom.waitFor(() => Boolean(dom.container.querySelector('[data-fm-path="a.md"]')));
  await dom.act(() => dom.container.querySelector<HTMLElement>('[data-fm-path="a.md"]')!.click());
  const header = [...dom.container.querySelectorAll<HTMLButtonElement>('[role="columnheader"]')].find((item) => item.textContent?.includes("Size"))!;
  await dom.act(() => header.focus());
  await dom.press("Enter");
  assert.equal(document.querySelector('[role="dialog"]'), null, "the selected file is not put into Rename");
  const grid = dom.container.querySelector<HTMLElement>('[role="grid"]')!;
  await dom.act(() => grid.focus());
  await dom.press("Enter");
  await dom.waitFor(() => Boolean(document.querySelector('[role="dialog"]')));
});

test("the Kind column names a nested Connected Folder in the window's words, not by its identifier", async (t) => {
  const folder = (name: string, nestedFolder?: true): TreeEntry => ({ kind: "folder", path: name, name, updatedAt: "2026-09-27T12:00:00Z", ...(nestedFolder ? { nestedFolder } : {}) } as TreeEntry);
  const { dom, module } = await createFileManagerHarness(t, answers(undefined, [folder("Inner", true), folder("Plain"), file("a.md")]));
  await dom.render(view(module));
  await dom.waitFor(() => Boolean(dom.container.querySelector('[data-fm-path="Inner"]')));
  const kind = (path: string) => dom.container.querySelector<HTMLElement>(`[data-fm-path="${path}"] .fm-col-kind`)!;
  assert.equal(kind("Inner").textContent, "Connected Folder");
  assert.equal(kind("Inner").title, "Connected Folder");
  assert.equal(kind("Plain").textContent, "Folder");
  assert.equal(kind("a.md").textContent, "Markdown document");
});

test("every list names its active row, and icon view keeps grid, row and cell roles in order", async (t) => {
  const { dom, module } = await createFileManagerHarness(t, answers((path) => path === "/api/recents"
    ? { recents: [{ place: { kind: "connected-folder", id: "lab" }, path: "Notes/a.md", name: "a.md", kind: "file", updatedAt: "2026-09-27T12:00:00Z", where: "Lab" }] }
    : undefined));
  await dom.render(view(module));
  await dom.waitFor(() => Boolean(dom.container.querySelector('[data-fm-path="a.md"]')));
  const grid = () => dom.container.querySelector<HTMLElement>('[role="grid"]')!;
  await dom.act(() => dom.container.querySelector<HTMLElement>('[data-fm-path="b.md"]')!.click());
  assert.ok(document.getElementById(grid().getAttribute("aria-activedescendant")!)?.textContent?.includes("b.md"));

  await dom.act(() => dom.container.querySelector<HTMLButtonElement>('button[aria-label="Icons"]')!.click());
  const cells = [...grid().querySelectorAll('[role="gridcell"]')];
  assert.ok(cells.length >= 2);
  assert.ok(cells.every((cell) => cell.parentElement?.getAttribute("role") === "row"), "a gridcell sits in a row");

  const recents = [...dom.container.querySelectorAll<HTMLButtonElement>(".fm-sidebar-item")].find((item) => item.textContent?.includes("Recents"))!;
  await dom.act(() => recents.click());
  await dom.waitFor(() => Boolean(grid().querySelector('.fm-rows [role="row"]')));
  await dom.act(() => grid().querySelector<HTMLElement>('.fm-rows [role="row"]')!.click());
  const active = grid().getAttribute("aria-activedescendant");
  assert.ok(active, "Recents names its active row");
  assert.equal(document.getElementById(active)?.getAttribute("aria-selected"), "true");
});

test("when a Worker reply ends, the window re-reads its bootstrap so a look the Worker applied shows", async (t) => {
  const stamp = "2026-09-27T12:00:00Z";
  const { dom, module, streams } = await createFileManagerHarness(t, answers((path) => {
    if (path.endsWith("/conversations")) return { conversations: [{ id: "chat", title: "Make it look nice", createdAt: stamp, updatedAt: stamp }] };
    if (path.endsWith("/conversations/chat")) return { messages: [] };
    if (path.endsWith("/runtime")) return { runtime: null };
    if (path.endsWith("/work")) return { work: null };
    if (path.includes("/agent/catalog")) return { commands: [] };
    if (path.includes("/paths-exist")) return { existing: [] };
    return undefined;
  }));
  let refreshes = 0;
  await dom.render(view(module, { onRefreshBootstrap: async () => { refreshes++; } }));
  const historyTab = [...dom.container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find((tab) => tab.textContent?.includes("History"))!;
  await dom.act(() => historyTab.click());
  await dom.waitFor(() => Boolean([...dom.container.querySelectorAll<HTMLButtonElement>(".fm-crow-btn")].find((row) => row.textContent?.includes("Make it look nice"))));
  await dom.act(() => [...dom.container.querySelectorAll<HTMLButtonElement>(".fm-crow-btn")].find((row) => row.textContent?.includes("Make it look nice"))!.click());
  const path = "/api/connected-folders/lab/conversations/chat/events";
  await dom.waitFor(() => Boolean(streams.get(path)?.onmessage));
  const before = refreshes;
  await dom.act(async () => { streams.get(path)!.onmessage!({ data: JSON.stringify({ conversationId: "chat", type: "done", turnId: "turn-1" }) }); await Promise.resolve(); });
  await dom.waitFor(() => refreshes === before + 1);
});

test("clicking a sort header leaves focus on the list, and the header stays reachable by keyboard", async (t) => {
  const { dom, module } = await createFileManagerHarness(t, answers());
  await dom.render(view(module));
  await dom.waitFor(() => Boolean(dom.container.querySelector('[data-fm-path="a.md"]')));
  const header = [...dom.container.querySelectorAll<HTMLButtonElement>('[role="columnheader"]')].find((item) => item.textContent?.includes("Size"))!;
  const search = dom.container.querySelector<HTMLInputElement>('input[type="search"], .fm-search input')!;
  assert.ok(search, "the toolbar search field");
  await dom.act(() => search.focus());
  const press = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
  await dom.act(() => { header.dispatchEvent(press); });
  assert.equal(press.defaultPrevented, true, "a mouse press does not move focus to the header");
  assert.equal(document.activeElement, dom.container.querySelector('[role="grid"]'), "focus moves to the list, as in Finder");
  assert.notEqual(header.tabIndex, -1);
  assert.equal(header.disabled, false);
});

test("a selected file's Info asks for its date without hashing it", async (t) => {
  const { dom, module, requests } = await createFileManagerHarness(t, answers((path) => path.includes("/file-info") ? { modifiedAt: "2026-09-27T12:00:00Z" } : undefined));
  await dom.render(view(module));
  await dom.waitFor(() => Boolean(dom.container.querySelector('[data-fm-path="a.md"]')));
  await dom.act(() => dom.container.querySelector<HTMLElement>('[data-fm-path="a.md"]')!.click());
  await dom.waitFor(() => requests.some((item) => item.path.includes("/file-info")));
  const info = requests.find((item) => item.path.includes("/file-info"))!;
  assert.equal(new URL(info.path, "http://local").searchParams.get("hash"), "0");
});

test("Connected Folder search keeps going until it has found everything, and says when something was skipped", async (t) => {
  const { dom, module, requests } = await createFileManagerHarness(t, answers((path) => {
    if (!path.startsWith("/api/connected-folders/lab/search?")) return undefined;
    const query = new URL(path, "http://local").searchParams.get("q");
    if (query === "Complete") return {
      names: [{ kind: "file", name: "Complete.md", path: "Complete.md" }], files: [], truncated: false,
      coverage: { names: { visitedEntries: 2, complete: true }, textComplete: true, complete: true },
    };
    if (query === "Missing" || query === "Absent") {
      const complete = query === "Absent";
      return { names: [], files: [], truncated: !complete,
        coverage: { names: { visitedEntries: 2, complete }, textComplete: complete, complete } };
    }
    // Held until the person stops it.
    if (query === "Held") return new Promise(() => undefined);
    if (query !== "Sales") return undefined;
    // The window asks for the next page by itself; it carries a deeper name and more text.
    if (new URL(path, "http://local").searchParams.get("cursor") === "text-page-2") return {
      query, names: [{ kind: "file", name: "Sales deep.md", path: "deep/z/Sales deep.md" }], files: [{ path: "b.md", line: 3, preview: "more Sales" }],
      truncated: false, nextCursor: null, coverage: { names: { visitedEntries: 9, complete: true }, textComplete: true, complete: true },
    };
    return { query, names: [
      { kind: "folder", name: "Sales Archive", path: "Sales Archive" },
      { kind: "file", name: " sales & ops.txt ", path: "deep/2026/November/Sales Archive/ sales & ops.txt " },
      { kind: "file", name: "Sales link", path: "deep/Sales link", link: { target: "file", targetPath: "/tmp/report.txt" } },
    ], files: [{ path: "a.md", line: 1, preview: "Sales report" }], truncated: true, nextCursor: "text-page-2",
      coverage: { names: { visitedEntries: 5_104, complete: true }, textComplete: false, complete: false } };
  }));
  const opened: unknown[][] = [];
  const rendererWindow = window;
  const originalDesktop = rendererWindow.ampleFileDesktop;
  rendererWindow.ampleFileDesktop = {
    ...originalDesktop,
    placeLink: { open: async (...args: unknown[]) => { opened.push(args); } },
  } as typeof window.ampleFileDesktop;
  t.after(() => { rendererWindow.ampleFileDesktop = originalDesktop; });
  await dom.render(view(module));
  await dom.waitFor(() => !!dom.container.querySelector('[data-fm-path="a.md"]'));
  const before = requests.filter((item) => item.path.includes("/tree")).length;
  const field = dom.container.querySelector<HTMLInputElement>(".fm-search input")!;
  const searchFor = (query: string) => dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(field, query);
    field.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  const rows = () => [...dom.container.querySelectorAll("[data-fm-result]")];
  await searchFor("Sales");
  await dom.waitFor(() => rows().length === 6);
  assert.ok(requests.some((item) => item.path.includes("cursor=text-page-2")), "the next page was asked for without a click");
  // Every name first, wherever its page came from, then every text match.
  assert.deepEqual(rows().map((row) => row.querySelector(".fm-row-name")?.textContent), ["Sales Archive", " sales & ops.txt ", "Sales link", "Sales deep.md", "a.md", "b.md"]);
  assert.deepEqual(rows().map((row) => row.querySelector(".fm-col-match")?.textContent), ["Name", "Name", "Name", "Name", "Sales report", "more Sales"]);
  assert.equal(rows()[1]?.querySelector(".fm-row-name")?.getAttribute("title"), "deep/2026/November/Sales Archive/ sales & ops.txt ");
  assert.ok(rows()[2]?.querySelector(".fm-link-badge"));
  await dom.act(() => rows()[2]?.dispatchEvent(new window.MouseEvent("dblclick", { bubbles: true })));
  assert.deepEqual(opened, [[{ kind: "connected-folder", id: lab.id }, "deep/Sales link", "open"]]);
  await dom.waitFor(() => !dom.container.querySelector(".fm-search-note"));
  assert.equal(dom.container.querySelector(".fm-status")?.textContent, "6 items", "the search reached its end");

  // A new search shows only its own results, even when it is stopped before its first page arrives.
  await searchFor("Held");
  await dom.waitFor(() => rows().length === 0);
  const stopButton = () => [...dom.container.querySelectorAll<HTMLButtonElement>(".fm-search-note button")].find((item) => item.textContent === "Stop");
  await dom.waitFor(() => !!stopButton());
  await dom.act(() => { stopButton()!.click(); });
  assert.equal(rows().length, 0, "no other query's results come back on Stop");
  assert.equal(dom.container.querySelector(".fm-status")?.textContent, "Search stopped");
  assert.equal(dom.container.querySelector(".fm-search-note")?.textContent, "Search stopped. There may be more matches.Keep Searching");

  await searchFor("Complete");
  await dom.waitFor(() => rows()[0]?.querySelector(".fm-row-name")?.textContent === "Complete.md");
  assert.ok(!dom.container.querySelector(".fm-search-note"), "both walks are complete");

  // Something it could not read: never "no matches", but said plainly.
  await searchFor("Missing");
  await dom.waitFor(() => /Some items were skipped/.test(dom.container.querySelector(".fm-search-note")?.textContent ?? ""));
  assert.equal(dom.container.querySelector(".fm-empty"), null);
  await searchFor("Absent");
  await dom.waitFor(() => dom.container.querySelector(".fm-empty")?.textContent === "No names or text match “Absent”");
  assert.ok(!dom.container.querySelector(".fm-search-note"), "Absent has no matches");
  assert.equal(requests.filter((item) => item.path.includes("/tree")).length, before);
});

test("Recalculate bypasses the size cache once for the selected folder", async t => {
  const folders: TreeEntry[] = ["First", "Second"].map(name => ({ kind: "folder", name, path: name }));
  const reads: string[] = [];
  const { dom, module } = await createFileManagerHarness(t, answers(path => {
    if (!path.includes("/folder-size?")) return undefined;
    reads.push(new URL(path, "http://local").search);
    return { folderSize: { bytes: 123, items: 1, stoppedBy: null, unreadable: 0, otherVolumes: 0 } };
  }, folders));
  await dom.render(view(module));
  const row = (name: string) => dom.container.querySelector<HTMLElement>(`[data-fm-path="${name}"]`);
  const recalculate = () => dom.container.querySelector<HTMLButtonElement>('button[title="Measure again"]');
  await dom.waitFor(() => !!row("First"));
  await dom.act(() => row("First")!.click());
  await dom.waitFor(() => !!recalculate());
  await dom.act(() => recalculate()!.click());
  await dom.waitFor(() => reads.length === 2 && !!recalculate());
  await dom.act(() => row("Second")!.click());
  await dom.waitFor(() => reads.length === 3 && !!recalculate());
  await dom.act(() => row("First")!.click());
  await dom.waitFor(() => reads.length === 4);
  assert.deepEqual(reads, ["?path=First", "?path=First&fresh=1", "?path=Second", "?path=First"]);
});

test("Info measures the folder selected in Search and shows a link's original", async t => {
  const { dom, module, requests } = await createFileManagerHarness(t, answers(path => {
    if (path.includes("/search?")) return { names: [
      { kind: "folder", name: "Reports", path: "Reports" },
      { kind: "file", name: "Reports link", path: "Reports link", link: { target: "file", targetPath: "/tmp/original.md" } },
    ], files: [], truncated: false };
    if (path.includes("/folder-size?")) return { folderSize: { bytes: 321, items: 3, stoppedBy: null, unreadable: 0, otherVolumes: 0 } };
  }));
  await dom.render(view(module));
  const field = dom.container.querySelector<HTMLInputElement>(".fm-search input")!;
  await dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(field, "Reports");
    field.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  const rows = () => [...dom.container.querySelectorAll<HTMLElement>("[data-fm-result]")];
  await dom.waitFor(() => rows().length === 2);
  await t.test("a link keeps its original path in Info", async () => {
    await dom.act(() => rows()[1]!.click());
    assert.match(dom.container.querySelector("aside.fm-panel")?.textContent ?? "", /Original.*original\.md/);
    assert.ok(!requests.some(r => r.path.includes("file-info?path=Reports%20link")));
  });
  await t.test("a folder gets its size from the place that supplied the result", async () => {
    await dom.act(() => rows()[0]!.click());
    await dom.waitFor(() => !!dom.container.querySelector('button[title="Measure again"]'));
    assert.ok(requests.some(r => r.path === "/api/connected-folders/lab/folder-size?path=Reports"));
  });
});

test("Down from the search field reaches the results and keyboard navigation reveals each active row", async t => {
  const files = ["Tax 2026", "Tax_202026", "Tax notes"];
  const { dom, module } = await createFileManagerHarness(t, answers(path => {
    if (path.includes("/search?")) return { names: files.map(name => ({ name, path: name, kind: "file" })), files: [], truncated: false };
  }));
  await dom.render(view(module));
  const field = dom.container.querySelector<HTMLInputElement>(".fm-search input")!;
  const grid = dom.container.querySelector<HTMLElement>(".fm-content")!;
  await dom.act(() => {
    field.focus();
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(field, "Tax");
    field.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  const results = () => [...grid.querySelectorAll<HTMLElement>("[data-fm-result]")];
  await dom.waitFor(() => results().length === files.length);
  const revealed: HTMLElement[] = [];
  for (const item of results()) item.scrollIntoView = () => { revealed.push(item); };
  await dom.press("ArrowDown");
  assert.ok(document.activeElement === grid, "Down moves focus from the field to the results");
  for (const [index, item] of results().entries()) {
    if (index > 0) await dom.press("ArrowDown");
    assert.equal(document.getElementById(grid.getAttribute("aria-activedescendant")!)?.dataset.fmResult, item.dataset.fmResult);
    await dom.waitFor(() => revealed.at(-1) === item);
    assert.equal(item.getAttribute("aria-rowindex"), String(index + 2));
  }
});

test("keyboard navigation in Recents brings the chosen row into view", async t => {
  const { dom, module } = await createFileManagerHarness(t, answers(path => path === "/api/recents" ? { recents: [
    { place: { kind: "connected-folder", id: "lab" }, path: "tax", name: "tax", kind: "file", updatedAt: "2026-09-27T12:00:00Z", where: "Lab" }
  ] } : undefined));
  await dom.render(view(module));
  const recents = [...dom.container.querySelectorAll<HTMLButtonElement>(".fm-sidebar-item")].find(item => item.textContent?.includes("Recents"))!;
  await dom.act(() => recents.click());
  const grid = dom.container.querySelector<HTMLElement>(".fm-content")!;
  await dom.waitFor(() => !!grid.querySelector(".fm-rows [role=row]"));
  const item = grid.querySelector<HTMLElement>(".fm-rows [role=row]")!;
  let revealed = false;
  item.scrollIntoView = () => { revealed = true; };
  await dom.act(() => grid.focus());
  await dom.press("ArrowDown");
  assert.equal(item.getAttribute("aria-selected"), "true");
  await dom.waitFor(() => revealed);
});
