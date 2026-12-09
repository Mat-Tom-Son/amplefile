// Drive the installed 0.4.1 renderer using the same APIs its Settings pages use.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { setTimeout as delay } from "node:timers/promises";

const portFile = process.argv[2];
let port;
let page;
for (let tries = 0; tries < 80 && !page; tries++) {
  try {
    port = (await readFile(portFile, "utf8")).split("\n")[0];
    assert.match(port, /^\d+$/);
    const response = await fetch(`http://127.0.0.1:${port}/json/list`, { signal: AbortSignal.timeout(1000) });
    page = (await response.json()).find(item => item.type === "page" && item.url.startsWith("amplefile-desktop://"));
  } catch {
    // Wait for the renderer and loopback DevTools socket.
  }
  if (!page) await delay(300);
}
assert.ok(page, "0.4.1 did not open a file window");
const action = process.argv[3] ?? "save-key";
const expressions = {
  "save-key": `(async () => {
          const desktop = window.ampleFileDesktop;
          if (desktop.app.version !== "0.4.1") throw Error("Expected the 0.4.1 desktop");
          const connection = await desktop.api.getConnection();
          const response = await fetch(new URL("/api/agent/configure", connection.baseUrl), {
            method: "POST", credentials: "omit",
            headers: {"content-type": "application/json", ...connection.headers},
            body: JSON.stringify({scope: "agent", provider: "openai", apiKey: "af-synthetic-release-key"}),
          });
          const report = await response.json();
          if (!response.ok) throw Error(report.error?.message ?? report.error ?? response.status);
          return report.providers.some(item => item.id === "openai" && item.configured);
        })()`,
  "file-manager": `(async () => {
    const desktop = window.ampleFileDesktop;
    if (desktop.app.version !== "0.4.1") throw Error("Expected the 0.4.1 desktop");
    const integration = desktop.fileManagerIntegration;
    await integration.setOpenFoldersByDefault(true);
    await integration.setShowFilesFromOtherApps(true);
    return await integration.status();
  })()`,
  "updates": "window.ampleFileDesktop.updates.getStatus()",
};
const expression = expressions[action];
assert.ok(expression, "Unknown qualification action");
const socket = new WebSocket(page.webSocketDebuggerUrl);
try {
  const result = await new Promise((resolve, reject) => {
    socket.addEventListener("error", () => reject(new Error("DevTools connection failed")));
    socket.addEventListener("close", () => reject(new Error("DevTools connection closed")));
    socket.addEventListener("open", () => socket.send(JSON.stringify({
      id: 1, method: "Runtime.evaluate", params: {
        awaitPromise: true, returnByValue: true,
        expression,
      },
    })));
    socket.addEventListener("message", event => {
      const message = JSON.parse(event.data);
      if (message.id === 1) resolve(message.result);
    });
  });
  assert.ok(!result.exceptionDetails, result.result.description);
  if (action === "save-key") {
    assert.equal(result.result.value, true);
    console.log("0.4.1 reported the synthetic OpenAI key saved.");
  } else {
    console.log(JSON.stringify(result.result.value));
  }
} finally {
  socket.close();
}
