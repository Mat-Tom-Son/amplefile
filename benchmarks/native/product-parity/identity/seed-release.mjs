// Add desktop settings to a synthetic profile made by linux-installed-smoke.
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { registerHooks } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const [source, fixture] = process.argv.slice(2).map(path => resolve(path));
const state = join(fixture, "state");
assert.equal(process.env.AMPLEFILE_DESKTOP_STATE_DIR, state);
const receipt = JSON.parse(await readFile(join(fixture, "fixture.json"), "utf8"));
assert.equal(receipt.schema, "amplefile.linux-installed-fixture.v1");
assert.equal(receipt.complete, true);
assert.equal(receipt.version.version, "0.4.1");

registerHooks({
  resolve(specifier, context, next) {
    if (context.parentURL?.startsWith(pathToFileURL(source).href + "/") &&
        specifier.startsWith(".") && specifier.endsWith(".js")) {
      const ts = new URL(specifier.replace(/\.js$/, ".ts"), context.parentURL);
      if (existsSync(fileURLToPath(ts))) return next(ts.href, context);
    }
    return next(specifier, context);
  },
});

const legacy = name => import(pathToFileURL(join(source, name)));
const side = join(fixture, "Picker Start", "Sidebar Place");
await mkdir(side, { recursive: true });
const { addSidebarFolder } = await legacy("src/local/standard-folders.ts");
addSidebarFolder(side);
const { writeWindowPlacements } = await legacy("desktop/src/window-placements.ts");
writeWindowPlacements(join(state, "window-state.json"), [
  { slot: 1, x: 60, y: 78, width: 1100, height: 760, isMaximized: false },
  { slot: 2, x: 100, y: 115, width: 1180, height: 775, isMaximized: false },
]);
const { writeRecentConnectedFolders } = await legacy("desktop/src/recent-connected-folders.ts");
await writeRecentConnectedFolders(join(state, "recent-connected-folders.json"), [receipt.connectedFolderId]);
const { SearchPreferences } = await legacy("src/local/index/preferences.ts");
new SearchPreferences(join(state, "smart-search.json")).set(receipt.connectedFolderId, { mode: "on" });
// The picker preference writer is private to main.ts. Seed its documented fields.
await writeFile(join(state, "desktop-preferences.json"), JSON.stringify({
  closeToTray: true, trayNoticeShown: true, folderPickerDirectory: dirname(side),
}) + "\n", { mode: 0o600 });
