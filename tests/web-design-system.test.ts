import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import test from "node:test";
import { createRequire } from "node:module";
const postcss = createRequire(import.meta.url)("postcss");


const rendererRoot = join(process.cwd(), "web-local", "src");

const [appSource, connectedFolderChromeSource, connectedFolderPanesSource, connectedFolderIdentitySource, foundationCss] = await Promise.all([
  readRenderer("App.tsx"),
  readRenderer("components/panes/connectedFolderChrome.tsx"),
  readRenderer("components/panes/connectedFolderPanes.tsx"),
  readRenderer("lib/connected-folder-identity.ts"),
  readRenderer("styles.css"),
]);

test("the desktop has no Library", () => {
  assert.doesNotMatch(connectedFolderChromeSource, /Your Library|onOpenLibrary/);
  assert.doesNotMatch(appSource, /LibraryPane|openLibrary\(|libraryTree|migrateLegacyLibraryMode/);
  assert.doesNotMatch(connectedFolderPanesSource, /export function LibraryPane|From Library/);
});

test("Connected Folder identity and typography keep the restrained defaults", () => {
  const defaultIconBody = functionBody(connectedFolderIdentitySource, "defaultConnectedFolderIconName");
  assert.match(defaultIconBody, /^\s*return\s+["']folder["'];?\s*$/);
  assert.doesNotMatch(defaultIconBody, /notebook/i);

  const heavyWeightMatch = foundationCss.match(/--amplefile-font-weight-heavy:\s*(\d+)\s*;/);
  assert.ok(heavyWeightMatch, "professional foundation must declare the heavy-weight token");
  assert.equal(Number(heavyWeightMatch[1]), 700);

  const numericWeights = [
    Number(heavyWeightMatch[1]),
    ...[...foundationCss.matchAll(/font-weight:\s*(\d+)\s*;/g)].map((match) => Number(match[1])),
  ];
  assert.ok(numericWeights.every((weight) => weight <= 700), `foundation contains a weight above 700: ${numericWeights.join(", ")}`);
});

test("every referenced elevation and radius token is defined", () => {
  // A var() whose token is undefined is a silent no-op declaration — the
  // rail add menu and the needs-you flyout shipped shadowless exactly this
  // way — so every
  // referenced --ui-shadow-* token must resolve in the light root and again
  // in the dark override, and every referenced --ui-radius-* token must
  // resolve in the root (radii are theme-invariant, so the dark override
  // never redefines them).
  const referencedShadows = new Set<string>();
  const referencedRadii = new Set<string>();
  for (const match of foundationCss.matchAll(/var\((--ui-shadow-[a-z-]+)[,)]/g)) referencedShadows.add(match[1]!);
  for (const match of foundationCss.matchAll(/var\((--ui-radius-[a-z-]+)[,)]/g)) referencedRadii.add(match[1]!);
  assert.ok(referencedShadows.has("--ui-shadow-lg"), "the elevated flyout shadow is in use");
  const lightBlock = cssRuleBody(foundationCss, ":root");
  const darkBlock = cssRuleBody(foundationCss, ':root[data-theme="dark"]');
  for (const token of referencedShadows) {
    assert.ok(lightBlock.includes(`${token}:`), `${token} must be defined in the light theme`);
    assert.ok(darkBlock.includes(`${token}:`), `${token} must be defined for the dark theme`);
  }
  for (const token of referencedRadii) {
    assert.ok(lightBlock.includes(`${token}:`), `${token} must be defined in the root theme block`);
  }
});

async function readRenderer(relativePath: string): Promise<string> {
  return readFile(join(rendererRoot, relativePath), "utf8");
}

function functionBody(source: string, functionName: string): string {
  const match = source.match(new RegExp(`function\\s+${escapeRegExp(functionName)}\\s*\\([^)]*\\)\\s*:[^{]+\\{([\\s\\S]*?)\\n\\}`));
  assert.ok(match, `could not find ${functionName} function`);
  return match[1];
}

function cssRuleBody(css: string, selector: string): string {
  const target = selector.replace(/\s*\{$/, "");
  const bodies: string[] = [];
  postcss.parse(css).walkRules((rule: { selector: string; nodes: Array<{ type: string; toString(): string }> }) => {
    if (postcss.list.comma(rule.selector).some((s: string) => s === target || (target !== ":root" && s.endsWith(" " + target)))) bodies.push(rule.nodes.filter((n) => n.type === "decl").map((n) => n.toString() + ";").join("\n"));
  });
  assert.ok(bodies.length, `could not find CSS selector: ${target}`);
  return bodies.reverse().join("\n");
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

test("controls keep the arrow pointer like a desktop app; only links in Chat show the hand", async () => {
  const sheets = ["web-local/src/styles.css", "web-local/src/panels.css", "web-local/src/popover/popover.css", "web-local/src/components/chat/work-steps.css", "web-local/src/components/panes/computer-control-setup.css"];
  for (const sheet of sheets) {
    const root = postcss.parse(await readFile(join(process.cwd(), sheet), "utf8"));
    root.walkDecls("cursor", (declaration: { value: string; parent: { selector?: string } }) => {
      assert.notEqual(declaration.value, "not-allowed", `${sheet}: ${declaration.parent.selector} shows a web-style disabled cursor`);
      if (declaration.value !== "pointer") return;
      assert.match(declaration.parent.selector ?? "", /\.message-body [^,]*link/, `${sheet}: ${declaration.parent.selector} uses the hand pointer`);
    });
  }
});

test("text buttons have a visible shape at rest in light and dark", async () => {
  const css = await readFile(join(process.cwd(), "web-local/src/styles.css"), "utf8");
  assert.match(css, /:root \{\s*--ui-button-fill: #ffffff;\s*--ui-button-edge:/);
  assert.match(css, /:root\[data-theme="dark"\] \{\s*--ui-button-fill: color-mix\(in srgb, #ffffff 9%, var\(--ui-surface\)\);\s*--ui-button-edge: rgb\(255 255 255 \/ \.1\);/);
  assert.match(css, /\.ui-control:not\(\.ui-control--primary\):not\(\.ui-control--icon\),[\s\S]*?\.composer-command-menu > button\.composer-context-compact\s*\) \{\s*color: var\(--ui-text\);\s*background: var\(--ui-button-fill\);\s*border: 0;\s*box-shadow: inset 0 0 0 1px var\(--ui-button-edge\);/);
});
