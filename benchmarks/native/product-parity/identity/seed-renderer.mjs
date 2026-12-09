// Store renderer preferences inside the actual released AmpleFile renderer.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";

const fixture = process.argv[2];
const state = join(fixture, "state");
assert.equal(process.env.AMPLEFILE_DESKTOP_STATE_DIR, state);
const seed = JSON.parse(await readFile(join(fixture, "fixture.json"), "utf8"));
let target;
for (let attempt = 0; attempt < 150 && !target; ++attempt) {
  try {
    const [port] = (await readFile(join(state, "DevToolsActivePort"), "utf8")).split("\n");
    assert.match(port, /^\d+$/);
    const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
    target = targets.find(item => item.type === "page" && item.url.startsWith("amplefile-desktop://app"));
  } catch { /* Wait for the disposable release to start. */ }
  if (!target) await delay(150);
}
assert.ok(target, "The released application renderer did not start");
const socket = new WebSocket(target.webSocketDebuggerUrl);
const tabs = { active: 1, showTabBar: true, tabs: [
  { location: { place: { kind: "standard", id: "home" }, path: "" }, back: [], forward: [] },
  { location: { place: { kind: "connected-folder", id: seed.connectedFolderId }, path: "" },
    back: [], forward: [] },
]};
const storage = {
  "amplefile.file-manager.tabs.v1": tabs,
  "amplefile.file-manager.tour-done.v1": true,
  "amplefile.file-manager.show-hidden.v1": true,
  "amplefile.file-manager.view.v1": "icons",
};
await new Promise((resolve, reject) => {
  const timer = setTimeout(() => reject(Error("Renderer preference write timed out")), 8000);
  socket.addEventListener("open", () => socket.send(JSON.stringify({
    id: 1, method: "Runtime.evaluate", params: {
      expression: `Object.entries(${JSON.stringify(storage)}).forEach(([key, value]) => localStorage.setItem(key, JSON.stringify(value)))`,
      returnByValue: true,
    },
  })));
  socket.addEventListener("message", ({ data }) => {
    const result = JSON.parse(data);
    if (result.id !== 1) return;
    clearTimeout(timer);
    if (result.error || result.result.exceptionDetails) reject(Error("Renderer rejected fixture preferences"));
    else resolve();
  });
  socket.addEventListener("error", event => reject(event.error ?? Error("Renderer connection failed")));
});
socket.close();
