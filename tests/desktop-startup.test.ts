import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";

import { HeldEvents } from "../desktop/src/held-events.js";

const repoRoot = fileURLToPath(new URL("..", import.meta.url));
const read = (path: string) => readFile(join(repoRoot, path), "utf8");

/**
 * The files the entry loads before it knows whether it is the app, following
 * static imports only (type-only imports load nothing; main.js is a dynamic
 * import the primary alone makes).
 */
async function staticImportGraph(entry: string): Promise<{ files: Set<string>; packages: Set<string> }> {
  const files = new Set<string>();
  const packages = new Set<string>();
  const pending = [entry];
  while (pending.length) {
    const file = pending.pop()!;
    if (files.has(file)) continue;
    files.add(file);
    const source = await read(file);
    for (const match of source.matchAll(/^(?:import|export)\s+(?!type\b)(?:[^"';]*?\sfrom\s+)?["']([^"']+)["']/gm)) {
      const specifier = match[1]!;
      if (!specifier.startsWith(".")) { packages.add(specifier); continue; }
      const target = relative(repoRoot, join(repoRoot, dirname(file), specifier)).replace(/\.js$/, ".ts");
      if (target.endsWith(".json")) continue;
      pending.push(target);
    }
  }
  return { files, packages };
}

test("a CLI launch that hands its request to the running app loads only the light entry", async () => {
  const { files, packages } = await staticImportGraph("desktop/src/bootstrap.ts");
  assert.deepEqual([...packages].filter((name) => name !== "electron" && !name.startsWith("node:")), [], "no npm package but Electron");
  assert.deepEqual([...files].sort(), [
    "desktop/src/bootstrap.ts",
    "desktop/src/early-launch.ts",
    "desktop/src/held-events.ts",
    "desktop/src/launch-arguments.ts",
    "desktop/src/linux-launch.ts",
    "desktop/src/linux-password-store.ts",
    "desktop/src/shell-environment.ts",
    "desktop/src/user-data-path.ts",
    "src/local/cli/protocol.ts",
    "src/local/server-dev-options.ts",
    "src/shared/product-identity.ts",
  ]);
  const bootstrap = await read("desktop/src/bootstrap.ts");
  assert.match(bootstrap, /const launch = beginEarlyLaunch\(\);\s+if \(launch\.ownsInstance\) \{\s+try \{\s+await import\("\.\/main\.js"\);/, "only the primary loads the app");
  // A primary whose app cannot load gives up the lock instead of swallowing every later launch.
  assert.match(bootstrap, /\} catch \(error\) \{[\s\S]*?console\.error\([\s\S]*?if \(launch\.initialCliRequestId === null && launch\.initialCliArgumentError === null\) \{\s+dialog\.showErrorBox\([\s\S]*?\}\s+app\.exit\(1\);/);
  const packageJson = JSON.parse(await read("package.json")) as { main: string; scripts: Record<string, string> };
  assert.equal(packageJson.main, "dist/desktop/desktop/src/bootstrap.js");
  assert.match(packageJson.scripts["desktop:smoke"]!, /node scripts\/run-electron\.mjs \.$/, "the platform launcher opens the package through its declared main");
});

test("everything that must precede ready happens in the early launch, once", async () => {
  const earlyLaunch = await read("desktop/src/early-launch.ts");
  const main = await read("desktop/src/main.ts");
  // No V8 code cache for the renderer scheme: it would run window code from userData, outside app.asar's integrity fuse.
  assert.match(earlyLaunch, /protocol\.registerSchemesAsPrivileged\(\[[\s\S]*?scheme: productIdentity\.internalProtocol,[\s\S]*?standard: true,[\s\S]*?\]\);/);
  assert.doesNotMatch(earlyLaunch, /codeCache:\s*true/);
  const order = [
    "loadLocalEnvironmentFile(",
    "registerSchemesAsPrivileged(",
    "configureStableUserDataPath(productName);",
    "app.requestSingleInstanceLock(",
    "app.exit(0);",
    'app.on("open-file"',
    'app.on("second-instance"',
    "prepareLoginShellEnvironment();",
  ].map((marker) => [marker, earlyLaunch.indexOf(marker)] as const);
  for (const [marker, index] of order) assert.notEqual(index, -1, marker);
  for (let index = 1; index < order.length; index += 1) {
    assert.ok(order[index - 1]![1] < order[index]![1], `${order[index - 1]![0]} before ${order[index]![0]}`);
  }
  for (const once of ["registerSchemesAsPrivileged", "requestSingleInstanceLock", 'app.on("open-file"', 'app.on("second-instance"', "appendSwitch(", "loadLocalEnvironmentFile("]) {
    assert.equal(main.includes(once), false, `main.ts leaves ${once} to the early launch`);
  }
  assert.match(main, /const earlyLaunch = beginEarlyLaunch\(\);/, "main.ts run directly still does the early work");
  assert.match(main, /onOpenFile\(\(path\) => \{/);
  assert.match(main, /\(earlyLaunch\.loginShellEnvironment \?\? prepareLoginShellEnvironment\(\)\)\.apply\(\)/);
});

test("startup opens independent stores together and keeps the recoveries in order", async () => {
  const server = await read("src/local/server.ts");
  const start = server.indexOf("export async function startLocalApi(");
  const body = server.slice(start, server.indexOf("\n}\n", start));
  const at = (marker: string) => {
    const index = body.indexOf(marker);
    assert.notEqual(index, -1, marker);
    return index;
  };
  // Recently Deleted opens before an interrupted removal is finished, so it lands there (docs/act-ledger.md).
  assert.ok(at("AmpleFileRecentlyDeletedStore.open(") < at("await recoverPendingConnectedFolderRemovals("));
  const opens = body.slice(at("await Promise.all(["), at("const pendingConnectedFolderIds"));
  for (const store of ["listPendingConnectedFolderRemovals()", "ConnectedFolderAppearanceStore.create(", "listConnectedFolders()", "AmpleFileTurnStore.create(", "AmpleFileRequestStore.open(", "AmpleFileJobStore.open(", "AmpleFileAutomationStore.create()", "ensureAmpleFileAgentInstructions()"]) {
    assert.ok(opens.includes(store), `${store} opens with the others`);
  }
  assert.ok(at("await recoverPendingConnectedFolderRemovals(") < at("await Promise.all(["), "removals are recovered before the registry is read");
  assert.ok(at("await recoverDurableTurnState(state);") < at("state.requests.reconcile("), "turn recovery before the request reconcile");
});

test("events that arrive before main.ts loads are handed over once each, in order, then delivered live", () => {
  const events = new HeldEvents<[argv: string[], cwd: string, additionalData: unknown]>();
  events.deliver(["--amplefile-cli-request", "a"], "/first", { kind: "amplefile-cli", requestId: "a" });
  events.deliver(["subfolder"], "/second", { kind: "amplefile-gui" });
  const seen: unknown[] = [];
  events.takeOver((argv, cwd, additionalData) => seen.push([argv, cwd, additionalData]));
  assert.deepEqual(seen, [
    [["--amplefile-cli-request", "a"], "/first", { kind: "amplefile-cli", requestId: "a" }],
    [["subfolder"], "/second", { kind: "amplefile-gui" }],
  ]);
  events.deliver(["--amplefile-inspect-context"], "/third", { kind: "amplefile-inspect-context" });
  assert.equal(seen.length, 3, "a later event goes straight to the listener");
  assert.deepEqual(seen[2], [["--amplefile-inspect-context"], "/third", { kind: "amplefile-inspect-context" }]);

  const later: unknown[] = [];
  events.takeOver((argv) => later.push(argv));
  assert.deepEqual(later, [], "nothing held is replayed twice");

  // Paths of one Finder request reach main.ts together, in the order Finder sent them.
  const openFiles = new HeldEvents<[path: string]>();
  for (const path of ["/a", "/b", "/c"]) openFiles.deliver(path);
  const paths: string[] = [];
  openFiles.takeOver((path) => paths.push(path));
  assert.deepEqual(paths, ["/a", "/b", "/c"]);
});
