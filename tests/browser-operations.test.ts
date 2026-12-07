import assert from "node:assert/strict";
import { EventEmitter } from "node:events";
import { mkdtemp, rm } from "node:fs/promises";
import { registerHooks } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

/** Electron boundary for calls that never acknowledge an observation or start a replacement load. */
test("Stop drains outstanding browser reads, screenshots and scripts, and stops only the navigation it started", async t => {
  const root = await mkdtemp(join(tmpdir(), "browser-stop-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const started = new EventEmitter();
  const pending = () => new Promise<never>(() => {});
  let evaluate: ((expression: string) => unknown) | undefined;
  const cdp = Object.assign(new EventEmitter(), {
    isAttached: () => true,
    async sendCommand(method: string, args: { expression?: string } = {}) {
      if (method === "Page.getLayoutMetrics") return { cssContentSize: { width: 900, height: 1_200 } };
      if (method === "Page.getFrameTree") return { frameTree: { frame: { id: "document", url: "about:blank" } } };
      started.emit(method);
      if (method === "Runtime.evaluate" && evaluate) return { result: { value: evaluate(args.expression!) } };
      if (method === "Runtime.evaluate" || method === "Accessibility.getFullAXTree") return pending();
      return {};
    },
  });
  let loads = 0, stops = 0, loading = false;
  const contents = Object.assign(new EventEmitter(), {
    id: 12, debugger: cdp, getURL: () => "about:blank", getTitle: () => "",
    isLoading: () => loading, isDestroyed: () => false, isCurrentlyAudible: () => false, isAudioMuted: () => false,
    getZoomFactor: () => 1, navigationHistory: { canGoBack: () => false, canGoForward: () => false, clear() {} },
    executeJavaScriptInIsolatedWorld: async () => [800, 600],
    capturePage: () => { started.emit("capture"); return pending(); }, invalidate() {}, setBackgroundThrottling() {},
    loadURL: async () => { loads++; started.emit("load"); }, stop: () => { loading = false; stops++; },
    close() { started.emit("close"); }, setWindowOpenHandler() {},
  });
  let beforeRequest!: (request: { id: number; webContentsId: number; resourceType: string }, next: (decision: { cancel?: boolean }) => void) => void;
  const session = { setUserAgent() {}, setPermissionRequestHandler() {}, setPermissionCheckHandler() {}, setDisplayMediaRequestHandler() {}, on() {},
    webRequest: { onBeforeRequest(callback: typeof beforeRequest) { beforeRequest = callback; }, onCompleted() {}, onErrorOccurred() {} } };
  let viewBounds = { x: 0, y: 0, width: 0, height: 0 };
  const electron = {
    BrowserWindow: class {
      webContents = { setBackgroundThrottling() {} };
      contentView = { addChildView() {}, removeChildView() {} };
      isDestroyed() { return false; }
      destroy() {}
    },
    WebContentsView: class {
      webContents = contents;
      setVisible() {}
      setBackgroundColor() {}
      setBounds(value: typeof viewBounds) { viewBounds = value; }
      getBounds() { return viewBounds; }
    },
    session: { fromPartition: () => session },
  };
  const symbol = Symbol.for("browser-operation-test-electron");
  Object.assign(globalThis, { [symbol]: electron });
  const source = `export const { BrowserWindow, WebContentsView, session } = globalThis[Symbol.for("browser-operation-test-electron")];
    export const Menu = {}, clipboard = {}, dialog = {}, nativeImage = {}, screen = {}, shell = {}, systemPreferences = {}, nativeTheme = {};`;
  const hooks = registerHooks({ resolve(id, ctx, next) {
    return id === "electron" ? { url: "data:text/javascript," + encodeURIComponent(source), shortCircuit: true } : next(id, ctx);
  } });
  t.after(() => { hooks.deregister(); Reflect.deleteProperty(globalThis, symbol); });
  const { BuiltInBrowser } = await import("../desktop/src/built-in-browser.js");
  const window = { id: 1, isDestroyed: () => false } as Electron.BrowserWindow;
  const browser = new BuiltInBrowser({ windows: () => [window], workerWindow: () => window, send() {}, openExternal: async () => {},
    downloadsPath: () => root, sitePermissionsPath: join(root, "permissions"), historyPath: join(root, "history"), userAgentProduct: "AmpleFile/1" });
  t.after(() => browser.dispose());
  const host = browser.toolHost;
  const { tab } = await host.open({ url: "about:blank", owner: "folder/parent" });
  const initialLoads = loads;
  const observe = async (event: string, run: (signal: AbortSignal) => Promise<unknown>, message: RegExp) => {
    const dispatched = new Promise<void>(resolve => started.once(event, resolve));
    const controller = new AbortController();
    const result = run(controller.signal);
    await dispatched;
    controller.abort(new Error("Stopped."));
    await assert.rejects(result, message);
  };
  await observe("Runtime.evaluate", signal => host.evaluate({ tab, script: "new Promise(() => {})", signal }), /dispatched.*uncertain.*Stopped/s);
  await observe("Accessibility.getFullAXTree", signal => host.read({ tab, mode: "structure", signal }), /Stopped/);
  await observe("capture", signal => host.screenshot({ tab, signal }), /Stopped/);
  if (process.platform === "linux") {
    const originalBounds = { ...viewBounds };
    const capturing = new Promise<typeof viewBounds>(resolve => started.once("capture", () => resolve({ ...viewBounds })));
    await observe("capture", signal => host.screenshot({ tab, fullPage: true, signal }), /Stopped/);
    assert.equal((await capturing).height, 1_200);
    assert.deepEqual(viewBounds, originalBounds, "Stop restores the background page's viewport");
  }
  loading = true;
  await observe("load", signal => host.navigate({ tab, to: "https://example.com/slow", signal }), /Stopped/);
  assert.equal(stops, 1);
  loading = true;
  const controller = new AbortController();
  const dispatched = new Promise<void>(resolve => started.once("load", resolve));
  const old = host.navigate({ tab, to: "https://example.com/one", signal: controller.signal });
  await dispatched;
  browser.navigate(tab, "https://example.com/two", window);
  controller.abort(new Error("Stopped."));
  await assert.rejects(old, /Stopped/);
  assert.equal(stops, 1, "Stop preserves the person's later load");
  loading = false;
  assert.equal(loads - initialLoads, 3);
  await assert.rejects(host.close({ tab, owner: "folder/child" }), /Another Chat opened/);
  await assert.rejects(host.close({ tab, owner: "folder/parent", signal: AbortSignal.abort() }), /abort/i);
  assert.equal((await host.tabs()).length, 1);

  const { JSDOM } = await import("jsdom");
  const dom = new JSDOM('<button id="save" disabled>Save</button>', { runScripts: "outside-only" });
  t.after(() => dom.window.close());
  evaluate = expression => dom.window.eval(expression);
  const save = dom.window.document.querySelector("button")!;
  const condition = (state: "present" | "visible" | "enabled") => host.wait({ tab, selector: "#save", state, seconds: 0.1 });
  assert.equal((await condition("present")).found, true);
  assert.equal((await condition("enabled")).found, false);
  save.disabled = false;
  assert.equal((await condition("enabled")).found, true);
  // jsdom supplies the DOM. Chromium supplies the layout measurements in the Electron smoke.
  Object.assign(save, { checkVisibility: () => !save.hidden, getClientRects: () => save.hidden ? [] : [{}] });
  save.hidden = true;
  assert.equal((await condition("visible")).found, false);
  save.hidden = false;
  assert.equal((await condition("visible")).found, true);
  loading = true;
  assert.equal((await host.wait({ tab, state: "network-idle", seconds: 0.1 })).found, false);
  loading = false;
  assert.equal((await host.wait({ tab, state: "network-idle", seconds: 2 })).found, true);

  contents.emit("did-navigate", {}, "about:blank");
  const allowUnload = () => {
    let allowed = false;
    contents.emit("will-prevent-unload", { preventDefault() { allowed = true; } });
    return allowed;
  };

  const decisions: Array<{ cancel?: boolean }> = [];
  evaluate = () => {
    queueMicrotask(() => {
      assert.equal(allowUnload(), true);
      beforeRequest({ webContentsId: contents.id, id: 45, resourceType: "mainFrame" }, value => decisions.push(value));
    });
    return true;
  };
  const submitted = await host.evaluate({ tab, script: "submitForm()" });
  assert.deepEqual(decisions, [{}], "the document request proceeds on the first call");
  assert.equal(submitted.tab.leftUnconfirmed, true);
  assert.equal(submitted.tab.dialog, undefined);
  assert.equal((await host.tabs())[0]?.leftUnconfirmed, undefined);

  browser.navigate(tab, "https://example.com/next", window);
  assert.equal(allowUnload(), false, "the window waits for the person");
  assert.equal((await host.tabs())[0]?.dialog, undefined);
  await assert.rejects(host.dialog({ tab, accept: true }), /no page dialog/);
  assert.ok(browser.states(window)[0]?.leaveQuestion);
  evaluate = () => {
    queueMicrotask(() => {
      void browser.command(tab, { type: "leave-page" }, window);
      assert.equal(allowUnload(), true);
    });
    return true;
  };
  const overlapping = await host.evaluate({ tab, script: "observePage()" });
  assert.equal(overlapping.tab.leftUnconfirmed, undefined, "the person's Leave belongs to the window");
  assert.equal(browser.states(window)[0]?.leaveQuestion, null);

  started.once("load", () => assert.equal(allowUnload(), true));
  const moved = await host.navigate({ tab, to: "https://example.com/another" });
  assert.equal(moved.leftUnconfirmed, true);
  assert.equal((await host.tabs())[0]?.leftUnconfirmed, undefined);
  started.once("close", () => {
    assert.equal(allowUnload(), true);
    contents.emit("destroyed");
  });
  assert.deepEqual(await host.close({ tab, owner: "folder/parent" }), { leftUnconfirmed: true });
  assert.deepEqual(await host.tabs(), []);
});

test("the Engine gives each delegated thread its own browser owner and routes its marker through the active child path", async t => {
  const { EngineConversationClient } = await import("../src/local/engine/engine-conversation-client.js");
  const { fakeEngine, reply } = await import("./support/engine.js");
  type Server = import("../src/local/engine/host-tools.js").HostToolServer;
  type Session = Parameters<Server["offer"]>[1];
  let session: Session;
  const server: Server = { url: "", token: "", offer(_id, value) { session = value; return () => {}; }, close: async () => {} };
  const message = Promise.withResolvers<string>();
  const resume = Promise.withResolvers<void>();
  const { rpc } = fakeEngine((id, send, turn) => {
    message.resolve(id);
    void resume.promise.then(() => reply("Done.")(id, send, turn));
  });
  const root = await mkdtemp(join(tmpdir(), "delegated-tab-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const opens: Array<{ owner?: string; marker?: string }> = [];
  const client = new EngineConversationClient("root", root, { rpc, tools: server, harness: { id: "codex", model: "fixture" } }, {
    browserOwner: "folder/root",
    browser: { open: async input => {
      opens.push(input);
      return { tab: "opened", url: input.url, title: "Example", loading: false, viewing: false };
    } } as import("../src/shared/browser.js").BrowserToolHost,
  });
  t.after(() => client.stop());
  const pending = client.prompt("Open the example.");
  const id = await message.promise;
  try {
    for (const [thread, path] of [["one", ["first"]], ["two", ["first", "nested"]]] as const) {
      const child = session!.forChild!(thread, id, [...path])!;
      const tool = child.tools.find(tool => tool.name === "browser_open")!;
      const schema = tool.parameters.properties as { amplefileCall: { description: string } };
      const callId = /Use (\S+) for the first/.exec(schema.amplefileCall.description)![1];
      await tool.execute({ url: "https://example.com/", amplefileCall: callId }, { cwd: root, signal: new AbortController().signal });
    }
    assert.deepEqual(opens.map(({ owner, marker }) => [owner, marker]), [
      ["folder/root/thread/one", "folder/root/first"], ["folder/root/thread/two", "folder/root/first/nested"],
    ]);
  } finally { resume.resolve(); await pending; }
});

test("a settled Engine turn cancels an outstanding browser observation before draining tool calls", async t => {
  const { EngineConversationClient } = await import("../src/local/engine/engine-conversation-client.js");
  const { fakeEngine, reply } = await import("./support/engine.js");
  type Server = import("../src/local/engine/host-tools.js").HostToolServer;
  let session: Parameters<Server["offer"]>[1];
  const server: Server = { url: "", token: "", offer(_thread, value) { session = value; return () => {}; }, close: async () => {} };
  const reading = Promise.withResolvers<void>();
  const observed = Promise.withResolvers<void>();
  const root = await mkdtemp(join(tmpdir(), "drain-browser-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const { rpc } = fakeEngine((id, send, turn) => {
    const tool = session.tools.find(item => item.name === "browser_read")!;
    const result = tool.execute({ tab: "test01", amplefileCall: id.slice(0, -6) + "000001" }, { cwd: root, signal: new AbortController().signal });
    void assert.rejects(result, /abort/i).then(observed.resolve, observed.reject);
    void reading.promise.then(() => reply("Done.")(id, send, turn));
  });
  const client = new EngineConversationClient("root", root, { rpc, tools: server, harness: { id: "codex", model: "fixture" } }, {
    browser: { read: ({ signal }) => new Promise((_resolve, reject) => {
      signal!.addEventListener("abort", () => reject(signal!.reason), { once: true });
      reading.resolve();
    }) } as import("../src/shared/browser.js").BrowserToolHost,
  });
  t.after(() => client.stop());
  assert.equal(await client.prompt("Read the page."), "Done.");
  await observed.promise;
});

test("ordinary dialogs keep their message, prompt answer and dismissal separate from site decisions", async () => {
  const { BrowserDialogs } = await import("../desktop/src/browser-dialogs.js");
  const contents = new EventEmitter();
  const dialogs = new BrowserDialogs(contents as Electron.WebContents, () => {});
  const replies: unknown[][] = [];
  for (const dialogType of ["alert", "confirm", "prompt"]) {
    contents.emit("-run-dialog", { frame: { origin: "https://example.com" }, dialogType, messageText: "Review changes", defaultPromptText: "draft" },
      (...args: unknown[]) => replies.push(args));
  }
  const first = dialogs.current!;
  assert.equal(first.message, "Review changes");
  dialogs.answer(first.id, true);
  assert.throws(() => dialogs.answer(first.id, true), /closed/);
  assert.equal(dialogs.current?.type, "confirm");
  dialogs.answer(dialogs.current!.id, false);
  assert.equal(dialogs.current?.defaultPrompt, "draft");
  dialogs.answer(dialogs.current!.id, true, "");
  assert.deepEqual(replies, [[true, ""], [false, ""], [true, ""]]);
  assert.equal(dialogs.current, undefined);
});

test("a cross-origin ref stays in its frame and refuses a named cover in the embedding page", async () => {
  const { BrowserFrames } = await import("../desktop/src/browser-frames.js");
  const root = { id: "root", url: "https://parent.example" };
  const child = { id: "child", parentId: "root", url: "https://child.example" };
  const control = { nodeId: "1", backendDOMNodeId: 7, role: { value: "button" }, name: { value: "Continue" } };
  let covered = false;
  const cdp = {
    async sendCommand(method: string, args: Record<string, any> = {}, session?: string) {
      switch (method) {
        case "Page.getFrameTree": return { frameTree: { frame: session ? child : root } };
        case "Accessibility.getFullAXTree": {
          assert.equal(session, "child-session");
          assert.equal(args.frameId, child.id);
          return { nodes: [control] };
        }
        case "DOM.getFrameOwner": return { backendNodeId: 55 };
        case "DOM.getBoxModel": {
          const box = [100, 40, 300, 40, 300, 190, 100, 190];
          return { model: { content: box, border: box, width: 200, height: 150 } };
        }
        case "DOM.getNodeForLocation": {
          assert.deepEqual([args.x, args.y], session ? [25, 30] : [125, 70]);
          return { frameId: session ? child.id : root.id, backendNodeId: session ? 8 : covered ? 99 : 55 };
        }
        case "DOM.resolveNode": return { object: { objectId: String(args.backendNodeId) } };
        case "Runtime.callFunctionOn": return { result: { value: args.objectId === "7" && args.arguments[0].objectId === "8" } };
        case "Accessibility.getPartialAXTree": {
          assert.equal(args.backendNodeId, 99);
          return { nodes: [{ nodeId: "2", role: { value: "dialog" }, name: { value: "Cookie options" } }] };
        }
        default: return {};
      }
    },
  };
  const frames = new BrowserFrames(cdp as Electron.Debugger);
  frames.attached(child.id, "child-session");
  assert.deepEqual((await frames.list()).map(frame => frame.url), [root.url, child.url]);
  assert.match(await frames.structure(await frames.frame(child.id), false), /button "Continue" \[ref=e7@child\]/);
  await frames.hit("e7@child", { x: 125, y: 70 });
  covered = true;
  await assert.rejects(frames.hit("e7@child", { x: 125, y: 70 }), /covered by dialog "Cookie options".*close the overlay/);
});
