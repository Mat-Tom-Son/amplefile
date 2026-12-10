// Write preferences under the released origin, as in identity/seed-renderer.mjs.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { releaseModules } from "../product-parity/identity/release-types.mjs";

const [source, fixture, theme, phase, textSize] = process.argv.slice(2);
const state = join(fixture, "state");
assert.equal(process.env.AMPLEFILE_DESKTOP_STATE_DIR, state);
const { defaultApplicationAppearance } = await releaseModules(source)("src/shared/application-appearance.ts");
const preferences = {
  "amplefile.application-appearance.v1": { ...defaultApplicationAppearance, mode: theme, motion: "reduce", textSize },
};
const reload = phase === "child-chat" ? 'location.search = "?fixture=connected-folder"' : "location.reload()";
if (phase === "seed") {
  Object.assign(preferences, {
    "amplefile.file-manager.tour-done.v1": true,
    "amplefile.file-manager.view.v1": "list",
    "amplefile.file-manager.show-hidden.v1": false,
  });
}

let target;
for (let i = 0; i < 80 && !target; i++) {
  try {
    const [port] = (await readFile(join(state, "DevToolsActivePort"), "utf8")).split("\n");
    assert.match(port, /^\d+$/);
    const pages = await (await fetch(`http://127.0.0.1:${port}/json/list`, {
      signal: AbortSignal.timeout(1500),
    })).json();
    const windows = pages.filter(page => page.type === "page" && page.url.startsWith("amplefile-desktop://app"));
    target = windows.find(page => new URL(page.url).pathname === "/index.html")
      ?? (windows.length === 1 ? windows[0] : undefined);
  } catch { /* The renderer is still starting. */ }
  if (!target) await delay(125);
}
assert.ok(target, "The released renderer did not open");
const socket = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  const timer = setTimeout(() => reject(Error("Could not seed renderer preferences")), 15000);
  socket.addEventListener("open", () => socket.send(JSON.stringify({
    id: 1, method: "Runtime.evaluate", params: { returnByValue: true, expression:
      `Object.entries(${JSON.stringify(preferences)}).forEach(([key, value]) => localStorage.setItem(key, JSON.stringify(value)));
       setTimeout(() => { ${reload} }, 100);`,
    },
  })));
  socket.addEventListener("message", ({ data }) => {
    const result = JSON.parse(data);
    if (result.id !== 1) return;
    clearTimeout(timer);
    if (result.error || result.result.exceptionDetails) reject(Error(JSON.stringify(result)));
    else resolve();
  });
  socket.addEventListener("error", reject);
});
socket.close();
// The evaluation was acknowledged. The outer driver waits for Chromium
// to flush localStorage and then closes the isolated release window.
process.exit(0);
