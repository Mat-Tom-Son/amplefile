// The built-in browser's desktop host in real Electron (docs/built-in-browser.md).
// Every page is served from a loopback server; nothing here reaches the network
// or a person's browser profile (the session is an in-memory partition).
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { PDFDocument } from "pdf-lib";
import { app, BrowserWindow, Menu, nativeImage, webContents } from "electron";

import { BrowserStatusBubble } from "../dist/desktop/desktop/src/browser-status-bubble.js";
import { BuiltInBrowser } from "../dist/desktop/desktop/src/built-in-browser.js";

if (process.platform === "linux" && process.env.DISPLAY && !app.commandLine.hasSwitch("ozone-platform")) app.commandLine.appendSwitch("ozone-platform", "x11");

const pages = {
  "/": `<!doctype html><title>Smoke</title><body style="background:rgb(30,180,75)">
<h1>Hello smoke</h1>
<label>Name <input id="name"></label>
<label>City <input id="city"></label>
<label>Size <select id="size"><option value="one">One</option><option value="two">Two</option></select></label>
<button id="send" onclick="document.getElementById('out').textContent = 'sent:' + document.getElementById('name').value + ':' + document.getElementById('size').value + ':' + event.isTrusted">Send</button>
<p id="out">waiting</p>
<a id="other" href="/two" target="_blank">Other page</a>
<a id="file" href="/file.txt">The file</a>
<a id="slow-a" href="/slow.txt?a" download>Slow A</a> <a id="slow-b" href="/slow.txt?b" download>Slow B</a>
<div style="height: 2400px"></div><p id="capture-footer" style="height:80px;background:rgb(180,30,75)">Bottom of the page</p>
<script>console.log("smoke console"); setTimeout(() => { const late = document.createElement("p"); late.textContent = "Arrived late"; document.body.append(late); }, 600);</script>`,
  "/two": "<!doctype html><title>Two</title><h1>Second page</h1>",
  // Asks to be confirmed before it is left, as a page with unsaved changes does; Chromium honours that only after a press in the page.
  "/leave": `<!doctype html><title>Leave</title><button id="press" style="position:fixed;left:10px;top:10px;width:160px;height:60px" onclick="window.pressed = true">Press</button>
<a id="away" href="/two" style="position:fixed;left:10px;top:100px">Go away</a>
<script>addEventListener("beforeunload", (event) => { event.preventDefault(); event.returnValue = ""; });</script>`,
  "/interactions": `<!doctype html><title>Interactions</title>
<button id="hover" onmouseenter="document.getElementById('menu').hidden = false">Hover menu</button><p id="menu" hidden>Revealed by hover</p>
<button id="modified" onclick="window.modified = [event.shiftKey, event.isTrusted]" oncontextmenu="event.preventDefault(); window.context = [event.button, event.isTrusted]">Modified click</button>
<label>First field <input id="first"></label><label>Second field <input id="second"></label>
<p><label>Volume <input id="range" type="range" min="0" max="100" value="0" style="width:240px"></label></p>
<div style="display:flex;gap:120px"><div id="source" role="button" tabindex="0" draggable="true" ondragstart="event.dataTransfer.setData('text/plain', 'dragged bytes')" style="width:100px;height:50px;background:lightblue">Drag item</div>
<div id="drop" role="button" tabindex="0" ondragover="event.preventDefault()" ondrop="event.preventDefault(); window.dropped = event.dataTransfer.getData('text/plain') + ':' + event.isTrusted" style="width:140px;height:50px;background:lightgreen">Drop here</div></div>
<div id="panel" role="listbox" aria-label="Results" tabindex="0" style="overflow:auto;height:100px;width:240px;margin-top:12px"><div style="height:900px">Panel contents</div></div>
<label>Attachments <input id="upload" type="file" multiple onchange="window.uploadResult = Promise.all([...this.files].map(async f => f.name + ':' + await f.text()))"></label>
<label>One attachment <input id="single" type="file"></label>
<script>document.addEventListener('mousedown', () => window.held = true); document.addEventListener('mouseup', () => window.held = false);
document.addEventListener('mousemove', event => { if (window.stopDrag && event.buttons === 1) { window.stopDrag = false; const r = new XMLHttpRequest(); r.open('GET', '/moved', false); r.send(); } });</script>`,
  // The first mouse move tells the server, which stops the click in progress before the button is pressed.
  "/stop-click": `<!doctype html><title>Stop</title><button id="count" onclick="window.clicks = (window.clicks || 0) + 1">Count</button>
<script>document.addEventListener("mousemove", () => { const request = new XMLHttpRequest(); request.open("GET", "/moved", false); request.send(); }, { once: true });</script>`,
};

/** The Stop a test arms; the page's first mouse move fires it. */
let stopOnMove = null;
let finishTransfer = null;
const pdfFixture = PDFDocument.create().then(async doc => {
  for (let i = 1; i <= 10; i++) doc.addPage().drawText(`Printed page ${i}`);
  return Buffer.from(await doc.save());
});

const server = createServer((request, response) => {
  if (request.url === "/paper") {
    response.writeHead(200, { "content-type": "application/pdf" });
    void pdfFixture.then(bytes => response.end(bytes));
    return;
  }
  if (request.url === "/framed") {
    response.writeHead(200, { "content-type": "text/html" });
    response.end(`<button onclick="this.innerText='Done'">Framed control</button>`);
    return;
  }
  if (request.url === "/moved") {
    stopOnMove?.abort(new Error("Stopped by person"));
    response.writeHead(204);
    response.end();
    return;
  }
  // Two downloads with one name that are still arriving at the same time.
  if (request.url === "/transfer.bin") {
    response.writeHead(200, { "content-type": "application/octet-stream", "content-disposition": 'attachment; filename="transfer.bin"', "content-length": 131072 });
    response.write(Buffer.alloc(65536, 65));
    finishTransfer = () => { response.end(Buffer.alloc(65536, 66)); finishTransfer = null; };
    return;
  }
  if (request.url?.startsWith("/slow.txt")) {
    response.writeHead(200, { "content-type": "text/plain", "content-disposition": "attachment; filename=\"same.txt\"" });
    response.write(request.url.endsWith("a") ? "AAAA" : "BBBB");
    setTimeout(() => response.end(), 600);
    return;
  }
  // A site that never answers, for a load the person stops.
  if (request.url === "/never") return;
  if (request.url === "/file.txt") {
    response.writeHead(200, { "content-type": "text/plain", "content-disposition": "attachment; filename=\"smoke file.txt\"" });
    response.end("downloaded bytes");
    return;
  }
  const body = pages[request.url ?? "/"];
  response.writeHead(body ? 200 : 404, { "content-type": "text/html; charset=utf-8" });
  response.end(body ?? "<!doctype html><title>Missing</title>missing");
});

app.on("window-all-closed", () => {});
const watchdog = setTimeout(() => {
  console.error("browser smoke timed out");
  app.exit(3);
}, 90_000);

app.whenReady().then(run).then(() => {
  clearTimeout(watchdog);
  console.log("built-in browser smoke passed");
  app.exit(0);
}).catch((error) => {
  console.error(error);
  app.exit(1);
});

async function run() {
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const base = `http://127.0.0.1:${server.address().port}`;
  const downloads = await mkdtemp(join(tmpdir(), "amplefile-browser-smoke-"));
  const events = [];
  let window = null;
  // The file manager windows, front first; a test of several windows sets its own list.
  let windowList = null;
  const windows = () => windowList ?? (window ? [window] : []);
  let workerWindow = () => windows()[0] ?? null;
  const browser = new BuiltInBrowser({
    windows,
    workerWindow: (owner) => workerWindow(owner),
    send: (target, channel, payload) => events.push({ window: target, channel, payload }),
    openExternal: async () => undefined,
    downloadsPath: () => downloads,
    sitePermissionsPath: join(downloads, "site-permissions.json"),
    historyPath: join(downloads, "history.json"),
    userAgentProduct: "AmpleFile/9.9.9",
    partition: `browser-smoke-${randomUUID()}`,
    // A Worker's script gives up waiting on an unanswered question this soon here.
    questionWaitMs: 1_200,
  });
  const host = browser.toolHost;
  try {
    // Like Claude's browser: Chromium's agent with the app's own name, never Electron's.
    assert.doesNotMatch(browser.session.getUserAgent(), /Electron/);
    assert.match(browser.session.getUserAgent(), /\(KHTML, like Gecko\) AmpleFile\/9\.9\.9 Chrome\/\d+\.\d+\.\d+\.\d+ Safari\/537\.36$/);

    // A Worker opens a page with no window at all: it loads, reads, and takes input. With no window to show its
    // tab in, nobody is told yet; the first window to start takes it.
    const tab = await host.open({ url: `${base}/`, owner: "chat-a" });
    assert.equal(tab.title, "Smoke");
    assert.equal(tab.viewing, false);
    assert.equal(events.filter((event) => event.channel === "amplefile:browser:open-tab").length, 0, "no window, no tab yet");
    window = new BrowserWindow({ show: true, x: -4000, y: -4000, width: 1200, height: 800, focusable: false, skipTaskbar: true });
    assert.ok(browser.states(window).some((state) => state.pageId === tab.tab), "the first window to start takes the page no window had");
    // With a window open, a Worker's tab is announced to it, behind the person's work.
    const behind = await host.open({ url: `${base}/two`, owner: "chat-a" });
    const announced = events.find((event) => event.channel === "amplefile:browser:open-tab" && event.payload.pageId === behind.tab);
    assert.equal(announced?.window, window);
    assert.equal(announced?.payload.show, false, "a Worker's tab opens behind the person's work");
    await host.close({ tab: behind.tab, owner: "chat-a" });

    const structure = await host.read({ tab: tab.tab, mode: "structure" });
    assert.match(structure.text, /- heading "Hello smoke" \[level=1\]/);
    const ref = (pattern) => {
      const match = pattern.exec(structure.text);
      assert.ok(match, `the structure lists ${pattern}:\n${structure.text}`);
      return match[1];
    };
    const name = ref(/textbox "Name"[^\n]*\[ref=(e\d+)\]/);
    const size = ref(/combobox "Size"[^\n]*\[ref=(e\d+)\]/);
    const send = ref(/button "Send"[^\n]*\[ref=(e\d+)\]/);
    const other = ref(/link "Other page"[^\n]*\[ref=(e\d+)\]/);
    const file = ref(/link "The file"[^\n]*\[ref=(e\d+)\]/);
    assert.match(structure.text, /link "Other page" → http:\/\/127\.0\.0\.1:\d+\/two/);

    await host.type({ tab: tab.tab, ref: name, text: "Ada" });
    await host.type({ tab: tab.tab, ref: name, text: "Grace" });
    const stopped = new AbortController();
    stopped.abort();

    // Agent interactions work in a background page, using real trusted input.
    let interaction = await host.open({ url: `${base}/interactions`, owner: "chat-a" });
    console.log("[browser smoke] background interactions");
    const interactionTree = (await host.read({ tab: interaction.tab, mode: "structure" })).text;
    const interactionRef = (label) => {
      const line = interactionTree.split("\n").find((line) => line.includes(`"${label}"`) && line.includes("[ref="));
      const value = /\[ref=(e\d+)\]/.exec(line ?? "")?.[1];
      assert.ok(value, `${label} has an actionable ref:\n${interactionTree}`);
      return value;
    };
    const inspect = async (script) => (await host.evaluate({ tab: interaction.tab, script })).result;
    await host.hover({ tab: interaction.tab, ref: interactionRef("Hover menu"), owner: "chat-a" });
    assert.match((await host.read({ tab: interaction.tab, mode: "text" })).text, /Revealed by hover/);
    const modified = interactionRef("Modified click");
    await inspect(`document.body.insertAdjacentHTML("beforeend", '<button id="cover" style="position:fixed;inset:0;width:100%;height:100%;z-index:10000">Close overlay</button>'); true`);
    await assert.rejects(host.click({ tab: interaction.tab, ref: modified }), /covered by button "Close overlay"/);
    // The button's id makes window.modified the element itself until a click sets it.
    assert.equal(await inspect("Array.isArray(window.modified)"), "false");
    await inspect("document.querySelector('#cover').remove(); true");
    const clickEvidence = await host.click({ tab: interaction.tab, ref: modified, modifiers: ["Shift"] });
    assert.match(clickEvidence.effect ?? "", /focused/);
    assert.equal(await inspect("JSON.stringify(window.modified)"), "[true,true]");
    if (process.platform === "linux") {
      // The file manager window is open; background pages share one native parent besides it.
      const parents = BrowserWindow.getAllWindows().filter((item) => item !== window);
      assert.equal(parents.length, 1, "background pages share one native parent");
      assert.equal(parents[0].isVisible(), false, "background input never shows a window");
      assert.equal(parents[0].isFocused(), false, "background input never takes desktop focus");
    }
    await host.click({ tab: interaction.tab, ref: modified, button: "right" });
    assert.equal(await inspect("JSON.stringify(window.context)"), "[2,true]");
    await Promise.all([
      host.press({ tab: interaction.tab, ref: interactionRef("First field"), keys: "a" }),
      host.press({ tab: interaction.tab, ref: interactionRef("Second field"), keys: "b" }),
    ]);
    assert.equal(await inspect("document.getElementById('first').value + '|' + document.getElementById('second').value"), "a|b");
    const rangeBox = JSON.parse(await inspect("JSON.stringify((() => { const r = document.getElementById('range').getBoundingClientRect(); return { x:r.x, y:r.y, width:r.width, height:r.height }; })())"));
    const from = { x: rangeBox.x + 8, y: rangeBox.y + rangeBox.height / 2 };
    const to = { x: rangeBox.x + rangeBox.width - 8, y: from.y };
    await host.drag({ tab: interaction.tab, from, to });
    assert.ok(Number(await inspect("document.getElementById('range').value")) > 90, "a real pointer drag moves a slider");
    await host.drag({ tab: interaction.tab, from: { ref: interactionRef("Drag item") }, to: { ref: interactionRef("Drop here") } });
    assert.equal(await inspect("window.dropped"), "dragged bytes:true", "native HTML drag-and-drop delivers its data");
    await host.scroll({ tab: interaction.tab, ref: interactionRef("Results"), direction: "down" });
    assert.ok(Number(await inspect("document.getElementById('panel').scrollTop")) > 0, "the wheel reaches the nested panel");
    assert.equal(await inspect("String(scrollY)"), "0", "scrolling the panel does not scroll the document");
    const localFile = join(downloads, "upload fixture.txt");
    await writeFile(localFile, "local file contents");
    const upload = interactionRef("Attachments");
    await host.upload({ tab: interaction.tab, ref: upload, paths: [localFile] });
    assert.equal(await inspect("window.uploadResult.then(JSON.stringify)"), '["upload fixture.txt:local file contents"]');
    await assert.rejects(host.upload({ tab: interaction.tab, ref: upload, paths: ["relative.txt"] }), /absolute paths/);
    await assert.rejects(host.upload({ tab: interaction.tab, ref: upload, paths: [downloads] }), /not a file/);
    await assert.rejects(host.upload({ tab: interaction.tab, ref: modified, paths: [localFile] }), /file upload field/);
    await assert.rejects(host.upload({ tab: interaction.tab, ref: interactionRef("One attachment"), paths: [localFile, localFile] }), /only one file/);
    await host.upload({ tab: interaction.tab, ref: upload, paths: [] });
    assert.equal(await inspect("document.getElementById('upload').files.length"), "0");
    await assert.rejects(host.upload({ tab: interaction.tab, ref: upload, paths: [localFile], signal: stopped.signal }));
    assert.equal(await inspect("document.getElementById('upload').files.length"), "0", "Stop prevents file attachment");
    await assert.rejects(host.hover({ tab: interaction.tab, ref: modified, signal: stopped.signal }));
    const dragStop = new AbortController();
    stopOnMove = dragStop;
    await inspect("window.stopDrag = true");
    await assert.rejects(host.drag({ tab: interaction.tab, from, to, signal: dragStop.signal }), /Stopped by person/);
    // Stop answers at once; the release follows in the page's input queue.
    await until(async () => await inspect("String(window.held)") === "false", "Stop releases a held mouse button");
    stopOnMove = null;
    await host.click({ tab: interaction.tab, ref: modified });
    assert.equal(await inspect("JSON.stringify(window.modified)"), "[false,true]", "the next click has no stuck modifier or button");
    await host.close({ tab: interaction.tab, owner: "chat-a" });
    console.log("[browser smoke] background interactions complete");
    await host.type({ tab: tab.tab, ref: size, text: "Two" });
    // Stop wins before any input: an aborted click never reaches the page.
    await assert.rejects(host.click({ tab: tab.tab, ref: send, signal: stopped.signal }));
    await assert.rejects(host.type({ tab: tab.tab, ref: name, text: "never", signal: stopped.signal }));
    assert.equal((await host.evaluate({ tab: tab.tab, script: "document.getElementById('out').textContent + '|' + document.getElementById('name').value" })).result, "waiting|Grace");

    // Stop that arrives while the pointer moves to the button presses nothing.
    const stopTab = await host.open({ url: `${base}/stop-click`, owner: "chat-a" });
    const count = /button "Count"[^\n]*\[ref=(e\d+)\]/.exec((await host.read({ tab: stopTab.tab, mode: "structure" })).text)?.[1];
    assert.ok(count);
    const duringMove = new AbortController();
    stopOnMove = duringMove;
    await assert.rejects(host.click({ tab: stopTab.tab, ref: count, signal: duringMove.signal }), /Stopped by person/);
    assert.equal(duringMove.signal.aborted, true, "Stop came during the click");
    assert.equal((await host.evaluate({ tab: stopTab.tab, script: "String(window.clicks || 0)" })).result, "0");
    stopOnMove = null;
    await host.close({ tab: stopTab.tab, owner: "chat-a" });

    // Two Chats typing into one page at once each reach their own field.
    const city = ref(/textbox "City"[^\n]*\[ref=(e\d+)\]/);
    await Promise.all([
      host.type({ tab: tab.tab, ref: name, text: "ALPHA" }),
      host.type({ tab: tab.tab, ref: city, text: "BETA" }),
    ]);
    assert.equal((await host.evaluate({ tab: tab.tab, script: "document.getElementById('name').value + '|' + document.getElementById('city').value" })).result, "ALPHA|BETA");
    await host.type({ tab: tab.tab, ref: name, text: "Grace" });

    const clicked = await host.click({ tab: tab.tab, ref: send });
    assert.equal(clicked.navigated, false);
    const text = await host.read({ tab: tab.tab, mode: "text" });
    assert.match(text.text, /sent:Grace:two:true/, "typing replaces a field, the list choice sticks, and the click is a trusted press");

    const found = await host.read({ tab: tab.tab, mode: "structure", find: "send" });
    assert.match(found.text, /^- button "Send"/m);
    assert.doesNotMatch(found.text, /heading/);

    await assert.rejects(host.click({ tab: tab.tab, ref: "e999999" }), /no longer on the page|not visible/);
    await assert.rejects(host.click({ tab: tab.tab }), /Give an element ref/);

    const waited = await host.wait({ tab: tab.tab, text: "arrived late", seconds: 5 });
    assert.equal(waited.found, true);

    const evaluated = await host.evaluate({ tab: tab.tab, script: "document.title + ':' + (1 + 1)" });
    assert.equal(evaluated.result, "Smoke:2");
    await assert.rejects(host.evaluate({ tab: tab.tab, script: "throw new Error('nope')" }), /The script failed: Error: nope/);

    const consoleRead = await host.console({ tab: tab.tab });
    assert.ok(consoleRead.entries.some((entry) => entry.includes("smoke console")), consoleRead.entries.join("\n"));

    console.log("[browser smoke] viewport capture");
    const shot = await host.screenshot({ tab: tab.tab });
    assert.equal(shot.mimeType, "image/jpeg");
    assert.ok(shot.width >= 1000 && shot.height >= 600, `a viewport picture in page pixels, got ${shot.width}×${shot.height}`);
    const pixel = (shot, x, y) => {
      const image = nativeImage.createFromBuffer(Buffer.from(shot.data, "base64"));
      const index = (y * image.getSize().width + x) * 4;
      return [...image.toBitmap().subarray(index, index + 3)];
    };
    assert.ok(pixel(shot, 0, 0).every((value, index) => Math.abs(value - [75, 180, 30][index]) < 5), "viewport capture contains this page's pixels");
    console.log("[browser smoke] element capture");
    const element = await host.screenshot({ tab: tab.tab, ref: send });
    assert.ok(element.width < 200 && element.height < 80, `one element, got ${element.width}×${element.height}`);
    console.log("[browser smoke] full-page capture");
    const footerY = Number((await host.evaluate({ tab: tab.tab, script: "(() => { const box = document.getElementById('capture-footer').getBoundingClientRect(); return Math.floor(box.top + scrollY + box.height / 2); })()" })).result);
    const full = await host.screenshot({ tab: tab.tab, fullPage: true });
    assert.ok(full.height > shot.height, "the whole page is taller than the viewport");
    assert.ok(footerY > shot.height && footerY < full.height, "the footer lies below the viewport in the full-page image");
    assert.ok(pixel(full, 20, footerY).every((value, index) => Math.abs(value - [75, 30, 180][index]) < 5), "full-page capture includes the footer below the viewport without stretching");
    await until(async () => (await host.evaluate({ tab: tab.tab, script: "innerHeight" })).result === String(shot.height), "full-page capture restores the viewport");
    if (process.platform === "linux") assert.equal(BrowserWindow.getAllWindows().some((item) => item !== window && item.isVisible()), false, "captures never show the background native parent");

    const scrolled = await host.scroll({ tab: tab.tab, direction: "down", amount: 1 });
    assert.equal(scrolled.navigated, false);
    assert.ok(Number((await host.evaluate({ tab: tab.tab, script: "scrollY" })).result) > 0, "scrolling moved the page");

    // A link that opens a new tab becomes a tab of its own.
    const openCount = events.filter((event) => event.channel === "amplefile:browser:open-tab").length;
    await host.click({ tab: tab.tab, ref: other });
    await until(() => events.filter((event) => event.channel === "amplefile:browser:open-tab").length > openCount, "the new tab is announced");
    const listed = await host.tabs();
    assert.equal(listed.length, 2);
    const second = listed.find((item) => item.tab !== tab.tab);
    await until(async () => (await host.tabs()).find((item) => item.tab === second.tab)?.title === "Two", "the new tab loads");

    // Downloads land in the downloads folder, never over an existing file.
    await host.click({ tab: tab.tab, ref: file });
    await until(() => events.some((event) => event.channel === "amplefile:browser:download"), "the download finishes");
    const download = events.find((event) => event.channel === "amplefile:browser:download").payload;
    assert.equal(download.state, "completed");
    assert.equal(download.path, join(downloads, "smoke file.txt"));
    assert.equal(await readFile(download.path, "utf8"), "downloaded bytes");
    const received = (await host.downloads({ tab: tab.tab })).downloads;
    assert.equal(received[0].path, download.path);
    assert.equal(received[0].state, "completed");
    assert.equal(received[0].url, `${base}/file.txt`);
    assert.equal((await host.downloads({ tab: second.tab })).downloads.length, 0, "downloads keep their source tab");
    assert.throws(() => browser.showDownload("/etc/hosts"), /not one this browser downloaded/);

    // Two downloads with the same name, arriving at once, keep both files.
    await host.evaluate({ tab: tab.tab, script: "document.getElementById('slow-a').click(); document.getElementById('slow-b').click(); true" });
    const same = () => events.filter((event) => event.channel === "amplefile:browser:download" && event.payload.filename === "same.txt");
    await until(() => same().length === 2, "both downloads finish");
    const samePaths = same().map((event) => event.payload.path).sort();
    assert.deepEqual(samePaths, [join(downloads, "same (1).txt"), join(downloads, "same.txt")]);
    assert.deepEqual((await Promise.all(samePaths.map((path) => readFile(path, "utf8")))).sort(), ["AAAA", "BBBB"]);

    // Hold a larger transfer open until progress has actually been observed.
    await host.evaluate({ tab: tab.tab, script: `(() => { const a = document.createElement('a'); a.href = ${JSON.stringify(`${base}/transfer.bin`)}; a.download = ''; a.click(); })()` });
    await until(async () => (await host.downloads({ tab: tab.tab })).downloads.some((entry) => entry.state === "progressing"), "an in-progress download is reported");
    const pending = (await host.downloads({ tab: tab.tab })).downloads.filter((entry) => entry.state === "progressing");
    assert.ok(pending.every((entry) => entry.path === null), "unfinished paths are not presented as usable files");
    await assert.rejects(host.downloads({ tab: tab.tab, seconds: 10, signal: stopped.signal }));
    finishTransfer();
    const finished = (await host.downloads({ tab: tab.tab, seconds: 5 })).downloads;
    assert.ok(finished.every((entry) => entry.state === "completed"));
    assert.equal(finished[0].receivedBytes, 131072);
    assert.equal((await readFile(finished[0].path)).length, 131072);

    // Navigation, back and forward, and a page that does not exist.
    const two = await host.navigate({ tab: tab.tab, to: `${base}/two` });
    assert.equal(two.title, "Two");
    assert.equal((await host.navigate({ tab: tab.tab, to: "back" })).title, "Smoke");
    assert.equal((await host.navigate({ tab: tab.tab, to: "forward" })).title, "Two");
    const pressed = await host.press({ tab: tab.tab, keys: "Tab Shift+Tab" });
    assert.equal(pressed.navigated, false);
    await assert.rejects(host.press({ tab: tab.tab, keys: "Hyper+Q" }), /not a modifier/);

    // The person's tabs: a restored tab loads when a Worker first uses it, and only a Worker's own tabs close.
    const restoredId = "restored1";
    browser.sync({ tabs: [{ pageId: restoredId, url: `${base}/two`, title: "Two" }, { pageId: tab.tab, url: `${base}/two`, title: "Two" }], viewingPageId: restoredId }, window);
    const withRestored = await host.tabs();
    assert.equal(withRestored[0].tab, restoredId);
    assert.equal(withRestored[0].viewing, true);
    const restoredRead = await host.read({ tab: restoredId, mode: "text" });
    assert.match(restoredRead.text, /Second page/);
    await assert.rejects(host.close({ tab: restoredId }), /the person's/);
    await assert.rejects(host.read({ tab: "missing1", mode: "text" }), /There is no browser tab "missing1"/);

    // In a window: a page shows over its placeholder only while its tab is in front.
    const placement = { pageId: restoredId, url: `${base}/two`, sequence: 1, bounds: { x: 100, y: 80, width: 700, height: 500 }, active: true, occluded: false };
    const mounted = browser.mount(placement, window);
    assert.equal(mounted?.title, "Two");
    assert.equal(window.contentView.children.length, 1, "the page joins the window");
    browser.layout({ ...placement, sequence: 2, occluded: true }, window);
    assert.equal(window.contentView.children.length, 0, "an overlay hides the page");
    browser.layout({ ...placement, sequence: 1, occluded: false }, window);
    assert.equal(window.contentView.children.length, 0, "an older layout never wins");
    browser.layout({ ...placement, sequence: 3, active: true }, window);
    assert.equal(window.contentView.children.length, 1);
    // The address of a hovered link shows at the page's bottom-left, above the page.
    const bubble = new BrowserStatusBubble();
    bubble.show(window, placement.bounds, "example.com/a <b>link</b>");
    await until(() => window.contentView.children.length === 2 && window.contentView.children[1].getVisible(), "the link bubble joins the window");
    const bubbleView = window.contentView.children[1];
    assert.deepEqual(bubbleView.getBounds(), { x: 100, y: 556, width: 185, height: 24 });
    assert.equal(await bubbleView.webContents.executeJavaScript("document.getElementById('text').textContent"), "example.com/a <b>link</b>", "the address is text, never markup");
    bubble.show(window, placement.bounds, "example.com/a <b>link</b>", { x: 120, y: 570 });
    await until(() => bubbleView.getBounds().x === 615, "a pointer in the corner moves the bubble right");
    bubble.hideSoon();
    assert.equal(bubbleView.getVisible(), true, "moving between links keeps the bubble");
    bubble.show(window, placement.bounds, "example.com/next");
    await until(() => bubbleView.getBounds().x === 100, "the next link reuses the bubble");
    bubble.hideSoon();
    await until(() => !bubbleView.getVisible(), "the bubble leaves with the pointer");
    assert.equal(window.contentView.children.length, 2, "it stays in the window, ready for the next link");
    bubble.close();
    assert.equal(window.contentView.children.length, 1);
    // A key the window acts on, pressed in a page: the window is told which page, and is given the keyboard,
    // so what is typed next goes to its address or find field and never into the page. This window is off screen
    // and cannot hold the keyboard, so what shows here is the host asking the window to take it.
    const shownPage = window.contentView.children[0].webContents;
    const forwarded = (key) => events.filter((event) => event.channel === "amplefile:browser:shortcut" && event.payload.key.toLowerCase() === key);
    const command = process.platform === "darwin" ? "meta" : "control";
    let windowAskedToFocus = 0;
    const focusWindow = window.webContents.focus.bind(window.webContents);
    window.webContents.focus = () => { windowAskedToFocus += 1; focusWindow(); };
    // The keyboard is handed back only inside the window the person is working in. This one can never be that, so
    // the test says which window is, as the system would.
    const focusedWindow = BrowserWindow.getFocusedWindow;
    BrowserWindow.getFocusedWindow = () => window;
    for (const [index, key] of ["l", "f", "t", "w"].entries()) {
      shownPage.sendInputEvent({ type: "keyDown", keyCode: key, modifiers: [command] });
      await until(() => forwarded(key).length === 1, `the window hears Command-${key.toUpperCase()}`);
      assert.equal(forwarded(key)[0].payload.pageId, restoredId, "with the page it was pressed in");
      // The window hears the key first and is given the keyboard a moment later, once it has moved its own focus.
      await until(() => windowAskedToFocus === index + 1, `the window is given the keyboard with Command-${key.toUpperCase()}`);
    }
    // A key that is the page's own is not the window's business.
    shownPage.sendInputEvent({ type: "keyDown", keyCode: "a", modifiers: [command] });
    await new Promise((resolve) => setTimeout(resolve, 150));
    assert.equal(forwarded("a").length, 0);
    assert.equal(windowAskedToFocus, 4);
    // With another app in front, AmpleFile's window is not the one the person is working in: it hears the key,
    // and is not brought forward to take the keyboard.
    BrowserWindow.getFocusedWindow = () => null;
    shownPage.sendInputEvent({ type: "keyDown", keyCode: "l", modifiers: [command] });
    await until(() => forwarded("l").length === 2, "the window hears the key");
    await new Promise((resolve) => setTimeout(resolve, 150));
    assert.equal(windowAskedToFocus, 4, "a window behind another app is not given the keyboard");
    BrowserWindow.getFocusedWindow = focusedWindow;
    window.webContents.focus = focusWindow;
    browser.detachWindow(window);
    assert.equal(window.contentView.children.length, 0, "a closing window gives its pages back");
    assert.equal((await host.read({ tab: restoredId, mode: "text" })).text.includes("Second page"), true, "the page outlives its window");

    // Several windows (docs/built-in-browser.md, "Pages and windows"): each page belongs to one window, and only that
    // window lists it, hears about it, and lays it out.
    const otherWindow = new BrowserWindow({ show: true, x: -4000, y: -4000, width: 1000, height: 700, focusable: false, skipTaskbar: true });
    windowList = [otherWindow, window];
    browser.navigate("persons1", `${base}/two`, otherWindow);
    assert.ok(browser.states(otherWindow).some((state) => state.pageId === "persons1"), "a tab belongs to the window it was opened in");
    assert.ok(!browser.states(window).some((state) => state.pageId === "persons1"), "another window does not list it");
    browser.layout({ pageId: "persons1", url: `${base}/two`, sequence: 1, bounds: { x: 10, y: 10, width: 400, height: 300 }, active: true, occluded: false }, window);
    assert.equal(window.contentView.children.length, 0, "another window cannot lay it out");
    // A tab moving to a new window uses that window's sequence and only it can operate the page.
    const bounds = { x: 10, y: 10, width: 400, height: 300 };
    const request = { pageId: "persons1", url: `${base}/two`, sequence: 100, bounds, active: true, occluded: false };
    browser.mount(request, otherWindow);
    const movedView = otherWindow.contentView.children[0];
    assert.ok(movedView);
    const nativeTabMenu = Menu.buildFromTemplate;
    let shownMenu;
    try {
      Menu.buildFromTemplate = (items) => ({ popup: (options) => { shownMenu = { items, options }; } });
      const flags = { canReopen: false, hasOthers: false };
      const point = { x: 10, y: 10 };
      const pendingMenu = browser.popupTabMenu("persons1", request.url, point, flags, otherWindow);
      assert.ok(shownMenu);
      const openedMenu = shownMenu;
      const mute = openedMenu.items.find((item) => item.label === "Mute Tab");
      assert.ok(mute?.enabled);
      mute.click();
      assert.equal(movedView.webContents.isAudioMuted(), true, "the current window's tab menu controls its page");
      browser.command("persons1", { type: "mute", muted: false }, otherWindow);

      browser.mount({ ...request, sequence: 1 }, window);
      shownMenu = undefined;
      assert.equal(await browser.popupTabMenu("persons1", request.url, point, flags, otherWindow), null);
      assert.equal(shownMenu, undefined, "the old window cannot open the tab's menu anymore");
      const dispatch = browser.command;
      const dispatched = [];
      try {
        browser.command = (...args) => { dispatched.push(args); };
        for (const label of ["Reload", "Mute Tab", "Print…", "Save as PDF…", "Close Tab"]) {
          openedMenu.items.find((item) => item.label === label).click();
        }
      } finally {
        browser.command = dispatch;
      }
      openedMenu.options.callback();
      assert.equal(await pendingMenu, null, "a menu left open in the old window cannot act on the page");
      assert.deepEqual(dispatched, []);
    } finally {
      Menu.buildFromTemplate = nativeTabMenu;
    }
    assert.equal(otherWindow.contentView.children.length, 0);
    assert.equal(window.contentView.children[0], movedView, "the new window lays it out with its own sequence");
    browser.detach("persons1", otherWindow);
    browser.command("persons1", { type: "mute", muted: true }, otherWindow);
    browser.close("persons1", otherWindow);
    assert.throws(() => browser.navigate("persons1", `${base}/`, otherWindow), /no longer in this window/);
    assert.equal(window.contentView.children[0], movedView, "the old window cannot detach the new window's view");
    assert.equal(movedView.webContents.isAudioMuted(), false);
    browser.command("persons1", { type: "mute", muted: true }, window);
    assert.equal(movedView.webContents.isAudioMuted(), true, "the new window controls its page");

    const movedContents = movedView.webContents;
    await until(() => movedContents.getURL() === request.url && !movedContents.isLoading(), "the moved page finishes loading");
    const icon = "DATA:image/png;base64,AA==";
    const favicon = () => browser.states(window).find((state) => state.pageId === "persons1")?.favicon;
    movedContents.emit("page-favicon-updated", {}, [icon]);
    assert.equal(favicon(), icon, "an uppercase data scheme is handled as an inline favicon");
    const fetchImage = browser.session.fetch;
    try {
      const cancelled = [];
      for (const declaredLength of [150_001, null]) {
        const stream = new ReadableStream({
          start(controller) {
            controller.enqueue(new Uint8Array(100_000));
            controller.enqueue(new Uint8Array(50_001));
          },
          cancel() { cancelled.push(declaredLength); },
        });
        const headers = { "content-type": "image/png", ...(declaredLength ? { "content-length": String(declaredLength) } : {}) };
        browser.session.fetch = async () => new Response(stream, { headers });
        movedContents.emit("page-favicon-updated", {}, [`${base}/icon-${declaredLength}.png`]);
        await until(() => cancelled.includes(declaredLength), "an oversized favicon stream is cancelled");
        await until(() => favicon() === null, "an oversized favicon is dropped");
      }
    } finally {
      browser.session.fetch = fetchImage;
    }

    // A page closed by Electron detaches its native view and stops a Worker's polling.
    let polled = false;
    const sendToMoved = movedContents.debugger.sendCommand.bind(movedContents.debugger);
    movedContents.debugger.sendCommand = (...args) => {
      if (args[0] === "Runtime.callFunctionOn" || args[0] === "Runtime.evaluate") polled = true;
      return sendToMoved(...args);
    };
    const waitingOnClosedPage = assert.rejects(host.wait({ tab: "persons1", text: "Never arrives", seconds: 30 }), /That browser tab closed/);
    await until(() => polled, "the Worker starts polling the moved page");
    const focused = BrowserWindow.getFocusedWindow;
    const rendererFocused = window.webContents.isFocused;
    try {
      BrowserWindow.getFocusedWindow = () => window;
      window.webContents.isFocused = () => false;
      movedContents.close();
      await until(() => !window.contentView.children.includes(movedView), "closing a page removes its attached view");
      assert.ok(events.some((event) => event.window === window && event.payload.pageId === "persons1" && event.payload.key === "KeyboardReturned"));
      assert.ok(events.some((event) => event.window === window && event.payload.pageId === "persons1" && event.channel === "amplefile:browser:close-tab"));
    } finally {
      BrowserWindow.getFocusedWindow = focused;
      window.webContents.isFocused = rendererFocused;
    }
    await waitingOnClosedPage;
    assert.ok(!browser.states(window).some((state) => state.pageId === "persons1"));

    browser.navigate("persons2", `${base}/two`, otherWindow);
    browser.sync({ tabs: [{ pageId: "persons2", url: `${base}/two`, title: "Two" }], viewingPageId: null }, otherWindow);
    // A Worker's page appears in the window showing that Worker's Connected Folder.
    workerWindow = (owner) => owner?.startsWith("folder-b/") ? otherWindow : windows()[0] ?? null;
    const folderTab = await host.open({ url: `${base}/`, owner: "folder-b/chat-1" });
    assert.equal(events.find((event) => event.channel === "amplefile:browser:open-tab" && event.payload.pageId === folderTab.tab)?.window, otherWindow);
    // One of several windows closes: the Worker's page moves to another window as a background tab and keeps
    // working; the person's own tab closes with its window.
    const otherWindowId = otherWindow.id;
    otherWindow.destroy();
    await host.tabs(); // The window list can still contain the destroyed native object.
    windowList = [window];
    browser.windowClosed(otherWindow, otherWindowId);
    const movedTab = events.filter((event) => event.channel === "amplefile:browser:open-tab" && event.payload.pageId === folderTab.tab).at(-1);
    assert.equal(movedTab?.window, window, "the Worker's page moves to the window still open");
    assert.equal(movedTab?.payload.show, false);
    assert.ok(browser.states(window).some((state) => state.pageId === folderTab.tab));
    assert.equal((await host.read({ tab: folderTab.tab, mode: "text" })).tab.title, "Smoke", "the Worker's page still works");
    assert.ok(!browser.states(window).some((state) => state.pageId === "persons2"), "the person's tab closed with its window");
    // The last window closes: every page keeps running unseen, and the next window to start takes it.
    const third = new BrowserWindow({ show: true, x: -4000, y: -4000, width: 1000, height: 700, focusable: false, skipTaskbar: true });
    windowList = [third];
    browser.navigate("lastwin1", `${base}/two`, third);
    browser.sync({ tabs: [{ pageId: "lastwin1", url: `${base}/two`, title: "Two" }], viewingPageId: null }, third);
    windowList = [];
    third.destroy();
    browser.windowClosed(third);
    windowList = [window];
    assert.ok(browser.states(window).some((state) => state.pageId === "lastwin1"), "a page outlives the last window and joins the next one");
    browser.close("lastwin1");
    windowList = null;
    workerWindow = () => windows()[0] ?? null;
    await host.close({ tab: folderTab.tab, owner: "folder-b/chat-1" });

    // A page that asks to be confirmed before it is left (a form half filled in). The person is asked in the window
    // and nothing leaves until they say; a Worker's action runs when called and its result says the page had asked.
    const pageState = (pageId) => browser.states(window).find((state) => state.pageId === pageId);
    const asksToStay = await host.open({ url: `${base}/leave` });
    const leaveId = asksToStay.tab;
    // Chromium lets a page ask only once it has been pressed in; a Worker's script counts as a press.
    const pressIn = (tab) => until(async () => {
      await host.click({ tab, x: 60, y: 40 });
      return (await host.evaluate({ tab, script: "String(navigator.userActivation.hasBeenActive && window.pressed === true)" })).result === "true";
    }, "the page is pressed in");
    await pressIn(leaveId);
    const title = async () => (await host.evaluate({ tab: leaveId, script: "document.title" })).result;
    // The person types another address.
    browser.navigate(leaveId, `${base}/two`, window);
    await until(() => pageState(leaveId)?.leaveQuestion, "the window is to ask before the page is left");
    assert.equal(await title(), "Leave", "nothing leaves until the person says");
    browser.command(leaveId, { type: "stay-on-page" });
    assert.equal(pageState(leaveId).leaveQuestion, null);
    await new Promise((resolve) => setTimeout(resolve, 200));
    assert.equal(await title(), "Leave", "Stay keeps the page");
    assert.equal((await host.evaluate({ tab: leaveId, script: "String(window.pressed)" })).result, "true", "and what was done in it");
    // Reload asks too; Leave does what was asked.
    browser.command(leaveId, { type: "reload" });
    await until(() => pageState(leaveId)?.leaveQuestion, "Reload asks");
    browser.command(leaveId, { type: "leave-page" });
    await until(async () => (await host.evaluate({ tab: leaveId, script: "String(window.pressed)" })).result === "undefined", "Leave reloads the page");
    assert.equal(pageState(leaveId).leaveQuestion, null);
    // Close Tab: the page gets to ask, and the tab the window dropped is offered back with the question.
    await pressIn(leaveId);
    const offeredBefore = events.filter((event) => event.channel === "amplefile:browser:open-tab" && event.payload.pageId === leaveId).length;
    browser.close(leaveId);
    await until(() => pageState(leaveId)?.leaveQuestion, "closing asks");
    assert.equal(events.filter((event) => event.channel === "amplefile:browser:open-tab" && event.payload.pageId === leaveId).length, offeredBefore + 1, "the tab comes back to the window with the question");
    browser.command(leaveId, { type: "stay-on-page" });
    await new Promise((resolve) => setTimeout(resolve, 1_800));
    assert.equal(await title(), "Leave", "Stay keeps the tab open, past the time an unanswering page is given");
    // A link pressed inside the page leaves it without a question: the desktop cannot ask at once, or do it again later.
    const shownLeave = webContents.getAllWebContents().find((contents) => contents.getURL() === `${base}/leave`);
    shownLeave.sendInputEvent({ type: "mouseDown", x: 30, y: 108, button: "left", clickCount: 1 });
    shownLeave.sendInputEvent({ type: "mouseUp", x: 30, y: 108, button: "left", clickCount: 1 });
    await until(() => pageState(leaveId)?.title === "Two", "the link is followed");
    assert.equal(pageState(leaveId).leaveQuestion, null);
    // The person closes it for good.
    await host.navigate({ tab: leaveId, to: `${base}/leave` });
    await pressIn(leaveId);
    browser.close(leaveId);
    await until(() => pageState(leaveId)?.leaveQuestion, "closing asks again");
    browser.command(leaveId, { type: "leave-page" });
    await until(() => !pageState(leaveId), "Leave closes the tab");

    // A Worker's navigation leaves the page and reports its request for confirmation once.
    const workerLeaves = await host.open({ url: `${base}/leave` });
    await pressIn(workerLeaves.tab);
    const moved = await host.navigate({ tab: workerLeaves.tab, to: `${base}/two` });
    assert.equal(moved.title, "Two");
    assert.equal(moved.leftUnconfirmed, true);
    assert.equal((await host.read({ tab: workerLeaves.tab, mode: "text" })).tab.leftUnconfirmed, undefined, "said once");
    // A Worker's click follows the link on the first call.
    await host.navigate({ tab: workerLeaves.tab, to: `${base}/leave` });
    await pressIn(workerLeaves.tab);
    const followed = await host.click({ tab: workerLeaves.tab, x: 30, y: 108 });
    assert.equal(followed.navigated, true);
    assert.equal(followed.tab.title, "Two");
    assert.equal(followed.tab.leftUnconfirmed, true);
    assert.equal(pageState(workerLeaves.tab).leaveQuestion, null);
    browser.close(workerLeaves.tab);
    // Only the opening Chat can close the tab. Its close result says the page had asked.
    const workerCloses = await host.open({ url: `${base}/leave`, owner: "smoke/chat-close" });
    await pressIn(workerCloses.tab);
    await assert.rejects(host.close({ tab: workerCloses.tab, owner: "another-chat" }), /Another Chat opened/);
    assert.deepEqual(await host.close({ tab: workerCloses.tab, owner: "smoke/chat-close" }), { leftUnconfirmed: true });
    assert.equal(pageState(workerCloses.tab), undefined, "the tab is closed");
    const plainClose = await host.open({ url: `${base}/two`, owner: "smoke/chat-close" });
    assert.deepEqual(await host.close({ tab: plainClose.tab, owner: "smoke/chat-close" }), {}, "a page that did not ask closes without a note");


    // A load the person stops leaves the tab as it was: after a page that did not load, its message, not a blank page.
    const failing = browser.navigate("stop01", "http://127.0.0.1:1/", window);
    assert.equal(failing.pageId, "stop01");
    await until(() => pageState("stop01")?.error, "the page says why it did not load");
    const failure = pageState("stop01").error;
    browser.navigate("stop01", `${base}/never`, window);
    await until(() => pageState("stop01")?.loading, "another address starts loading");
    assert.deepEqual(pageState("stop01").error, failure, "the message stays while the other address loads");
    browser.command("stop01", { type: "stop" });
    await until(() => !pageState("stop01").loading, "the load stops");
    assert.deepEqual(pageState("stop01").error, failure, "and after it is stopped");
    browser.navigate("stop01", `${base}/two`, window);
    await until(() => pageState("stop01").title === "Two", "a page that arrives replaces it");
    assert.equal(pageState("stop01").error, null);
    browser.close("stop01");

    // A site asks; the question waits in its tab until the person answers, and the answer is remembered for that site.
    const asking = browser.navigate("perm01", `${base}/two`, window);
    assert.equal(asking.permissionRequest, null);
    await until(async () => (await host.tabs()).find((item) => item.tab === "perm01")?.title === "Two", "the asking page loads");
    const permission = (await host.evaluate({ tab: "perm01", script: "Notification.permission" })).result;
    assert.equal(permission, "denied", "nothing is granted before the person answers");
    const answer = host.evaluate({ tab: "perm01", script: "Notification.requestPermission()" });
    await until(() => browser.states(window).find((state) => state.pageId === "perm01")?.permissionRequest, "the question reaches the tab");
    const question = browser.states(window).find((state) => state.pageId === "perm01").permissionRequest;
    assert.deepEqual(question.kinds, ["notifications"]);
    assert.equal(question.origin, base);
    assert.match((await host.tabs()).find((item) => item.tab === "perm01").asking, /waiting for the person to let it show notifications/);
    browser.respondPermission("perm01", question.requestId, "allow", window);
    assert.equal((await answer).result, "granted");
    assert.equal((await host.evaluate({ tab: "perm01", script: "Notification.permission" })).result, "granted", "the site remembers the answer");
    assert.deepEqual(browser.states(window).find((state) => state.pageId === "perm01").sitePermissions, [{ kind: "notifications", decision: "allow" }]);
    const saved = JSON.parse(await readFile(join(downloads, "site-permissions.json"), "utf8"));
    assert.deepEqual(saved, { version: 1, sites: { [base]: { notifications: "allow" } } });
    browser.command("perm01", { type: "forget-permission", kind: "notifications" });
    await until(() => !browser.states(window).find((state) => state.pageId === "perm01").sitePermissions.length, "Ask again forgets the decision");
    const blocked = host.evaluate({ tab: "perm01", script: "Notification.requestPermission()" });
    await until(() => browser.states(window).find((state) => state.pageId === "perm01")?.permissionRequest, "the site asks again");
    browser.respondPermission("perm01", browser.states(window).find((state) => state.pageId === "perm01").permissionRequest.requestId, "block", window);
    assert.equal((await blocked).result, "denied");
    // A Worker's script that waits on a question is not left waiting: it is told the person has to answer,
    // and the question stays for the person.
    await assert.rejects(
      host.evaluate({ tab: "perm01", script: "navigator.permissions.query({ name: 'midi' }).then(() => navigator.requestMIDIAccess()).then(() => 'granted', () => 'denied')" }),
      /The script has not finished: the page is waiting for the person to let it use your MIDI devices\. Only the person can answer/,
    );
    const waitingQuestion = browser.states(window).find((state) => state.pageId === "perm01").permissionRequest;
    assert.deepEqual(waitingQuestion?.kinds, ["midi"], "the question is still the person's to answer");
    await host.navigate({ tab: "perm01", to: `${base}/two` });
    assert.equal(browser.states(window).find((state) => state.pageId === "perm01").permissionRequest, null);
    // Leaving the page drops a question nobody answered.
    // The script is still waiting when the page goes: the dropped question denies it, or the call ends with the page.
    const unanswered = host.evaluate({ tab: "perm01", script: "navigator.permissions.query({ name: 'midi' }).then(() => navigator.requestMIDIAccess()).then(() => 'granted', () => 'denied')" })
      .then((outcome) => outcome.result, () => "page left");
    await until(() => browser.states(window).find((state) => state.pageId === "perm01")?.permissionRequest, "a second kind of question arrives");
    await host.navigate({ tab: "perm01", to: `${base}/` });
    assert.equal(browser.states(window).find((state) => state.pageId === "perm01").permissionRequest, null);
    assert.ok(["denied", "page left"].includes(await unanswered));

    // Every page a tab reaches is remembered for the address bar and a new tab.
    const suggested = browser.suggest("smoke");
    assert.ok(suggested.some((entry) => entry.url === `${base}/` && entry.title === "Smoke" && entry.visits >= 2), JSON.stringify(suggested));
    assert.ok(browser.suggest("two").some((entry) => entry.url === `${base}/two`));
    assert.equal(browser.recentHistory()[0].url, `${base}/`, "the newest visit leads");
    await browser.clearHistory();
    assert.deepEqual(browser.recentHistory(), []);
    assert.deepEqual(JSON.parse(await readFile(join(downloads, "history.json"), "utf8")), { version: 1, entries: [] });

    // A page that opens a pop-up on its own is stopped; the person can open it or allow the site.
    const popupTab = await host.open({ url: `${base}/two`, owner: "chat-a" });
    const popupState = () => browser.states(window).find((state) => state.pageId === popupTab.tab);
    const tabCount = async () => (await host.tabs()).length;
    const beforePopup = await tabCount();
    assert.equal((await host.evaluate({ tab: popupTab.tab, script: `String(window.open("${base}/") === null)` })).result, "true");
    await until(() => popupState()?.blockedPopup, "the blocked pop-up reaches the tab");
    assert.equal(popupState().blockedPopup.url, `${base}/`);
    assert.equal(await tabCount(), beforePopup, "nothing opened");
    browser.command(popupTab.tab, { type: "open-blocked-popup" });
    assert.equal(popupState().blockedPopup, null);
    await until(async () => (await tabCount()) === beforePopup + 1, "Open it opens the pop-up as a tab");
    await host.evaluate({ tab: popupTab.tab, script: `window.open("${base}/"); true` });
    await until(() => popupState()?.blockedPopup, "a second pop-up is blocked too");
    browser.command(popupTab.tab, { type: "allow-popups" });
    await until(async () => (await tabCount()) === beforePopup + 2, "Always allow opens it");
    await until(() => popupState().sitePermissions.some((item) => item.kind === "popups" && item.decision === "allow"), "the site keeps the allowance");
    assert.equal((await host.evaluate({ tab: popupTab.tab, script: `String(window.open("${base}/") !== null)` })).result, "true", "an allowed site opens pop-ups");
    await until(async () => (await tabCount()) === beforePopup + 3, "the allowed pop-up opens");
    browser.command(popupTab.tab, { type: "forget-permission", kind: "popups" });
    await until(() => !popupState().sitePermissions.some((item) => item.kind === "popups"), "Ask again forgets the allowance");

    // One press opens one pop-up, as in Chrome.
    await host.evaluate({ tab: popupTab.tab, script: `document.body.insertAdjacentHTML("beforeend", '<button onclick="window.first = window.open(\\'/\\') !== null; window.second = window.open(\\'/\\') !== null">Two pop-ups</button>'); true` });
    const twoButton = /button "Two pop-ups"[^\n]*\[ref=(e\d+)\]/.exec((await host.read({ tab: popupTab.tab, mode: "structure" })).text)?.[1];
    assert.ok(twoButton);
    await host.click({ tab: popupTab.tab, ref: twoButton });
    assert.equal((await host.evaluate({ tab: popupTab.tab, script: "String(window.first) + ':' + String(window.second)" })).result, "true:false");
    await until(() => popupState()?.blockedPopup, "the second pop-up is blocked");
    browser.command(popupTab.tab, { type: "dismiss-blocked-popup" });

    // Chromium keeps window.opener for sized pop-ups adopted into the Browser pane.
    const popupOrigin = base.replace("127.0.0.1", "localhost");
    await host.evaluate({ tab: popupTab.tab, script: `const b = document.createElement("button"); b.textContent = "Open window"; b.onclick = () => window.open("${popupOrigin}/two", "secondary", "width=300,height=200"); document.body.append(b); true` });
    const popupButton = /button "Open window"[^\n]*\[ref=(e\d+)\]/.exec((await host.read({ tab: popupTab.tab, mode: "structure" })).text)[1];
    await host.click({ tab: popupTab.tab, ref: popupButton });
    const openedPopup = () => host.tabs().then(tabs => tabs.find(t => t.opener === popupTab.tab && t.url === popupOrigin + "/two"));
    await until(openedPopup, "the sized popup is a browser tab with its opener");
    const popup = await openedPopup();
    assert.ok(events.some(event => event.channel === "amplefile:browser:open-tab" && event.payload.pageId === popup.tab));
    assert.equal((await host.evaluate({ tab: popup.tab, script: "!!window.opener" })).result, "true");
    const nestedPopup = () => host.evaluate({ tab: popup.tab, script: "String(window.open('/two') !== null)" });
    assert.equal((await nestedPopup()).result, "false");
    await until(() => pageState(popup.tab)?.blockedPopup?.origin === popupOrigin, "the blocked pop-up belongs to its own site");
    await browser.command(popup.tab, { type: "allow-popups" });
    assert.equal((await nestedPopup()).result, "true");
    assert.ok((await host.tabs()).some(child => child.opener === popup.tab));
    assert.equal(popupState().sitePermissions.some(item => item.kind === "popups"), false);
    await browser.command(popup.tab, { type: "forget-permission", kind: "popups" });
    assert.equal((await nestedPopup()).result, "false");
    await browser.command(popup.tab, { type: "dismiss-blocked-popup" });

    // Frames, waits, and dialogs use a fresh interactions page; the first one closed above.
    interaction = await host.open({ url: `${base}/interactions`, owner: "chat-a" });
    for (const origin of [base, popupOrigin]) {
      await inspect(`(() => { document.querySelector("iframe")?.remove(); const frame = document.createElement("iframe"); frame.src = "${origin}/framed"; document.body.prepend(frame); })()`);
      let frame;
      await until(async () => {
        const tree = await host.read({ tab: interaction.tab, mode: "structure" });
        frame = tree.text.split("\n").find(line => line.startsWith("Frame ") && line.endsWith(origin + "/framed"))?.split(" ")[1];
        return frame;
      }, "embedded frame is listed");
      const input = { tab: interaction.tab, frame };
      assert.match((await host.read({ ...input, mode: "text" })).text, /Framed control/);
      const tree = await host.read({ ...input, mode: "structure" });
      const target = /button "Framed control"[^\n]*\[ref=([^\]]+)\]/.exec(tree.text)[1];
      await host.click({ tab: interaction.tab, ref: target });
      assert.equal((await host.wait({ ...input, text: "Done", seconds: 2 })).found, true);
    }

    await inspect(`setTimeout(() => document.body.insertAdjacentHTML('afterbegin', '<button id="later" disabled hidden>Later</button>'), 150); true`);
    const control = { tab: interaction.tab, selector: "#later", seconds: 3 };
    assert.equal((await host.wait({ ...control, state: "present" })).found, true);
    assert.equal((await host.wait({ ...control, state: "visible", seconds: 0.1 })).found, false);
    await inspect("document.querySelector('#later').hidden = false; true");
    assert.equal((await host.wait({ ...control, state: "visible" })).found, true);
    assert.equal((await host.wait({ ...control, state: "enabled", seconds: 0.1 })).found, false);
    await inspect("document.querySelector('#later').disabled = false; true");
    assert.equal((await host.wait({ ...control, state: "enabled" })).found, true);
    assert.equal((await host.wait({ tab: interaction.tab, state: "network-idle", seconds: 3 })).found, true);

    for (const [type, accept] of [["alert", true], ["confirm", false], ["prompt", true]]) {
      await inspect(`setTimeout(() => { window.dialogResult = ${type}("Review changes"); }, 50); true`);
      await until(async () => (await host.tabs()).find(t => t.tab === interaction.tab)?.dialog?.message === "Review changes", "the page dialog is readable");
      await host.dialog({ tab: interaction.tab, accept, ...(type === "prompt" && { promptText: "Reviewed" }) });
      assert.equal(await inspect("String(window.dialogResult)"), type === "alert" ? "undefined" : type === "confirm" ? "false" : "Reviewed");
    }
    const pdf = await host.open({ url: base + "/paper", owner: "chat-a" });
    const pdfText = (await host.read({ tab: pdf.tab, mode: "pdf", page: 2 })).text;
    assert.match(pdfText, /Page 2\nPrinted page 2/);
    assert.match(pdfText, /Page 9\nPrinted page 9/);
    assert.doesNotMatch(pdfText, /Printed page 10/);

    browser.command(popupTab.tab, { type: "mute", muted: true });
    assert.equal(popupState().muted, true);
    browser.command(popupTab.tab, { type: "zoom-in" });
    assert.equal(popupState().zoomPercent, 110);
    browser.command(popupTab.tab, { type: "zoom-reset" });
    assert.equal(popupState().zoomPercent, 100);

    // A Worker's step marks the page with its Chat while it runs, and the mark fades after.
    await until(() => !popupState().worker, "the opening step's mark fades", 6_000);
    const waiting = host.wait({ tab: popupTab.tab, text: "never on this page", seconds: 1, owner: "chat-b" });
    await until(() => popupState().worker?.owner === "chat-b", "the page shows which Chat is using it");
    assert.equal((await waiting).found, false);
    assert.deepEqual(popupState().worker, { owner: "chat-b" }, "the mark lingers briefly");
    await until(() => !popupState().worker, "the mark fades", 6_000);
    await host.read({ tab: popupTab.tab, mode: "text" });
    assert.equal(popupState().worker, null, "a step with no Chat leaves no mark");

    // Finishing one Chat's step restores a Chat still using the page, including overlapping steps from that Chat.
    const firstA = host.evaluate({ tab: popupTab.tab, owner: "chat-a", script: "new Promise((resolve) => { window.finishFirstA = resolve; })" });
    await until(() => popupState().worker?.owner === "chat-a", "Chat A starts using the page");
    const secondA = host.evaluate({ tab: popupTab.tab, owner: "chat-a", script: "new Promise((resolve) => { window.finishSecondA = resolve; })" });
    await until(async () => (await host.evaluate({ tab: popupTab.tab, script: "typeof window.finishSecondA" })).result === "function", "Chat A's second step starts");
    const pendingB = host.evaluate({ tab: popupTab.tab, owner: "chat-b", script: "new Promise((resolve) => { window.finishB = resolve; })" });
    await until(() => popupState().worker?.owner === "chat-b", "Chat B is shown while its step runs");
    await until(async () => (await host.evaluate({ tab: popupTab.tab, script: "typeof window.finishB" })).result === "function", "Chat B's step is ready to finish");
    await host.evaluate({ tab: popupTab.tab, script: "window.finishB('B done'); true" });
    assert.equal((await pendingB).result, "B done");
    assert.deepEqual(popupState().worker, { owner: "chat-a" }, "the chip returns to the Chat whose steps are still running");
    await host.evaluate({ tab: popupTab.tab, script: "window.finishFirstA('first done'); true" });
    await firstA;
    await host.read({ tab: popupTab.tab, mode: "text", owner: "chat-b" });
    assert.deepEqual(popupState().worker, { owner: "chat-a" }, "finishing one of a Chat's overlapping steps does not make it idle");
    await host.evaluate({ tab: popupTab.tab, script: "window.finishSecondA('second done'); true" });
    await secondA;
    assert.deepEqual(popupState().worker, { owner: "chat-a" }, "the final active Chat lingers after all steps finish");
    await until(() => !popupState().worker, "the restored Chat's marker fades", 6_000);

    // A blank tab gets its page from the first address typed.
    const typed = browser.navigate("typed01", `127.0.0.1:${server.address().port}/two`, window);
    assert.equal(typed.pageId, "typed01");
    await until(async () => (await host.tabs()).find((item) => item.tab === "typed01")?.title === "Two", "a bare host and port loads over http");

    // Only the Chat that opened a tab closes it.
    await assert.rejects(host.close({ tab: tab.tab, owner: "chat-b" }), /Another Chat opened that tab/);
    await assert.rejects(host.close({ tab: tab.tab }), /Another Chat opened that tab/);
    await host.close({ tab: tab.tab, owner: "chat-a" });
    assert.ok(events.some((event) => event.channel === "amplefile:browser:close-tab" && event.payload.pageId === tab.tab));
    assert.equal((await host.tabs()).some((item) => item.tab === tab.tab), false);

    const closeEvents = events.filter((event) => event.channel === "amplefile:browser:close-tab").length;
    browser.dispose();
    assert.equal(BrowserWindow.getAllWindows().filter((item) => item !== window).length, 0, "quit disposes the background native parent");
    await new Promise((resolve) => setTimeout(resolve, 200));
    assert.equal(events.filter((event) => event.channel === "amplefile:browser:close-tab").length, closeEvents, "quitting closes pages without closing their tabs");
  } finally {
    browser.dispose();
    window?.destroy();
    server.close();
    await rm(downloads, { recursive: true, force: true, maxRetries: 5, retryDelay: 50 });
    assert.equal(existsSync(downloads), false);
  }
}

async function until(check, label, timeoutMs = 10_000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (await check()) return;
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  throw new Error(`Timed out waiting: ${label}`);
}
