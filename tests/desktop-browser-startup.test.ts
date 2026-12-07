import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { registerHooks } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

test("opening the file manager leaves the browser cookie store closed until a page opens", async t => {
  const fakeElectron = `export const session = { fromPartition() { throw new Error("Opened the cookie store"); } };
    export const WebContentsView = class {};
    export const BrowserWindow = {}, Menu = {}, clipboard = {}, dialog = {}, nativeImage = {},
      screen = {}, shell = {}, systemPreferences = {}, nativeTheme = {};`;
  const hooks = registerHooks({
    resolve(specifier, context, next) {
      return specifier === "electron" ? { url: "data:text/javascript," + encodeURIComponent(fakeElectron), shortCircuit: true } : next(specifier, context);
    },
  });
  t.after(() => hooks.deregister());
  const { BuiltInBrowser } = await import("../desktop/src/built-in-browser.js");
  const root = await mkdtemp(join(tmpdir(), "amplefile-browser-startup-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const window = { id: 1 } as Electron.BrowserWindow;
  const browser = new BuiltInBrowser({ windows: () => [window], workerWindow: () => window, send() {}, openExternal: async () => {},
    downloadsPath: () => root, sitePermissionsPath: join(root, "permissions.json"), historyPath: join(root, "history.json"), userAgentProduct: "AmpleFile/1" });
  t.after(() => browser.dispose());
  browser.sync({ tabs: [], viewingPageId: null }, window);
  assert.deepEqual(browser.states(window), []);
  assert.throws(() => browser.mount({ pageId: "firstpage", url: "https://example.org", active: true, occluded: false,
    sequence: 1, bounds: { x: 0, y: 0, width: 500, height: 400 } }, window), /Opened the cookie store/);
});
