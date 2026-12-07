import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import test from "node:test";

import { createElement } from "react";
import { createDomHarness } from "./support/dom.js";
import { tourCopy } from "../web-local/src/components/file-manager/product-tour-copy.js";
import { AutomationsPane } from "../web-local/src/components/modals/AutomationsPane.js";
import { KeyboardShortcutsPane } from "../web-local/src/components/modals/KeyboardShortcutsPane.js";
import { browserLoadErrorText } from "../web-local/src/lib/browser-pages.js";
import { revealInFileManagerLabel } from "../web-local/src/lib/file-actions.js";
import { desktopShortcutText } from "../web-local/src/lib/keyboard.js";
import { computerNoun, systemFileManagerName } from "../web-local/src/lib/platform.js";
import { readFileManagerWindowSource } from "./support/file-manager-source.js";

// The Mac app's words stay exactly as they ship; Linux gets its own.
const root = process.cwd();
const read = (path: string) => readFile(join(root, path), "utf8");

test("shortcut hints read ⇧⌘G on the Mac and Ctrl+Shift+G on Linux", () => {
  assert.equal(desktopShortcutText(["Command", "Shift", "G"], "darwin"), "⇧⌘G");
  assert.equal(desktopShortcutText(["Ctrl", "Shift", "G"], "linux"), "Ctrl+Shift+G");
  assert.equal(desktopShortcutText(["Ctrl", "Enter"], "linux"), "Ctrl+Enter");
});

test("the computer and its file manager are named for the platform", () => {
  assert.equal(computerNoun("darwin"), "Mac");
  assert.equal(computerNoun("linux"), "computer");
  assert.equal(systemFileManagerName("darwin"), "Finder");
  assert.equal(systemFileManagerName("linux"), "your file manager");
  assert.equal(revealInFileManagerLabel("darwin"), "Show in Finder");
  assert.equal(revealInFileManagerLabel("linux"), null);
  assert.equal(browserLoadErrorText({ code: -106, description: "ERR_INTERNET_DISCONNECTED" }, "darwin"), "This Mac isn’t connected to the internet.");
  assert.equal(browserLoadErrorText({ code: -106, description: "ERR_INTERNET_DISCONNECTED" }, "linux"), "This computer isn’t connected to the internet.");
});

for (const platform of ["linux", "darwin"] as const) {
  test(`the tour, Shortcut Keys and Automations use ${platform} desktop wording`, async t => {
    const dom = await createDomHarness("http://localhost/");
    t.after(() => dom.cleanup());
    Object.defineProperty(window, "ampleFileDesktop", { configurable: true, value: {
      app: { platform },
      automations: { list: async () => ({ automations: [], status: {} }) },
    } });
    const linux = platform === "linux";
    assert.match(tourCopy.connectAny.body, linux ? /this computer.*your file manager/ : /this Mac.*Finder/);
    await dom.render(createElement(KeyboardShortcutsPane));
    const rows = [...dom.container.querySelectorAll(".keyboard-shortcut-row")];
    const text = (key: string) => rows.find(row => row.firstElementChild?.getAttribute("aria-label") === key)?.textContent;
    assert.match(text("Space") ?? "", linux ? /Preview the selected item/ : /Quick Look the selected item/);
    assert.ok(rows.some(row => row.textContent?.includes("Paste items here.")));
    assert.ok(rows.some(row => row.textContent?.includes("Show or hide the AmpleFile Agent.")));
    await dom.render(createElement(AutomationsPane, { fixtureMode: false }));
    await dom.waitFor(() => Boolean(dom.container.textContent?.includes("No automations yet.")));
    assert.match(dom.container.textContent!, linux ? /View → AmpleFile Agent/ : /in the menu bar/);
  });
}

test("renderer strings that name the Mac go through the platform helpers", async () => {
  const [fileManager, commandLine, browserPages, shortcuts] = await Promise.all([
    readFileManagerWindowSource(),
    read("web-local/src/components/modals/CommandLinePane.tsx"),
    read("web-local/src/hooks/useBrowserPages.ts"),
    read("web-local/src/components/modals/KeyboardShortcutsPane.tsx"),
  ]);
  assert.match(fileManager, /Add files to \$\{targetName\} in \$\{systemFileManagerName\(\)\}, or put it to work first\./);
  assert.match(fileManager, /title=\{`Go to Folder… \(\$\{desktopShortcutText\(\[desktopShortcutModifierKey\(\), "Shift", "G"\]\)\}\)`\}/);
  assert.doesNotMatch(fileManager, /⇧⌘G\)"/);
  // Space draws the window's own Preview off the Mac; the Mac asks Quick Look, and the plain browser points to the Mac app for it.
  assert.match(fileManager, /const builtInPreview = !mac && Boolean\(desktopPlatform\(\)\);/);
  assert.match(fileManager, /if \(builtInPreview\) \{[^}]*previewSpaceAction\([^}]*return;\n\s*\}\n[^\n]*\n[^\n]*\n[^\n]*\n\s*if \(!bridge\) \{ showToast\(\{ text: "Quick Look is available in the Mac app", tone: "info" \}\); return; \}\n\s*void bridge\.preview\(entry\.path\)/);
  assert.doesNotMatch(commandLine, /this Mac/);
  assert.match(browserPages, /const revealLabel = revealInFileManagerLabel\(\)/);
  assert.doesNotMatch(shortcuts, /Finder can paste|in Finder\./);
});
