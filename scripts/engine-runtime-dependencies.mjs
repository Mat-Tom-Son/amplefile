// T3's bundle and archive share the external-package selector. Its archive installs those
// roots in a hoisted production node_modules. Use that layout with the server's frozen lock.
import { cpSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { tmpdir } from "node:os";
import { createRequire, isBuiltin } from "node:module";
import { pathToFileURL } from "node:url";
import ts from "typescript";
import yaml from "js-yaml";

const read = path => readFileSync(path, "utf8");

/** Inspect actual module loads. T3 uses named createRequire functions for native and CJS
 * modules; Rolldown emits __require for CommonJS calls in otherwise bundled dependencies. */
export function engineExternalSpecifiers(file, code) {
  const source = ts.createSourceFile(file, code, ts.ScriptTarget.Latest, false, ts.ScriptKind.JS);
  const requireNames = new Set(["require", "__require"]);
  const imports = new Set();
  const calls = [];
  function createsRequire(node) {
    if (!node || !ts.isCallExpression(node)) return false;
    const factory = node.expression;
    const name = ts.isPropertyAccessExpression(factory) ? factory.name : factory;
    return ts.isIdentifier(name) && /^createRequire(?:\$\d+)?$/.test(name.text);
  }
  function visit(node) {
    if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) {
      if (node.moduleSpecifier) imports.add(node.moduleSpecifier.text);
    } else if (ts.isVariableDeclaration(node) && ts.isIdentifier(node.name) && createsRequire(node.initializer)) {
      requireNames.add(node.name.text);
    } else if (ts.isCallExpression(node) && node.arguments[0] && ts.isStringLiteralLike(node.arguments[0])) {
      const id = node.arguments[0].text;
      const callee = node.expression;
      if (callee.kind === ts.SyntaxKind.ImportKeyword) imports.add(id);
      else {
        const loader = ts.isPropertyAccessExpression(callee) && callee.name.text === "resolve" ? callee.expression : callee;
        if (createsRequire(loader)) imports.add(id);
        else if (ts.isIdentifier(loader)) calls.push([loader.text, id]);
      }
    }
    ts.forEachChild(node, visit);
  }
  visit(source);
  for (const [loader, id] of calls) if (requireNames.has(loader)) imports.add(id);
  return [...imports].filter(id => !isBuiltin(id) && !id.startsWith(".") && !id.startsWith("/") && !id.startsWith("bun:"));
}

export async function stageEngineDependencies(checkout, payload, install) {
  const { selectCliRuntimeExternalDependencies } = await import(
    pathToFileURL(join(checkout, "scripts/lib/cli-external-packages.ts"))
  );
  // pnpm 12 also records the package manager in its own YAML document.
  const documents = yaml.loadAll(read(join(checkout, "pnpm-lock.yaml")));
  const lock = documents.find(document => document.importers?.["apps/server"]);
  if (!lock) throw new Error("The upstream lockfile is missing the server importer.");
  const roots = selectCliRuntimeExternalDependencies(lock.importers["apps/server"].dependencies);
  // The selector includes computed lookups (speech and the file finder). Emitted imports
  // also cover externals of bundled packages, such as WebSocket's optional accelerators.
  const specifiers = new Set();
  for (const file of readdirSync(payload).filter(file => file.endsWith(".mjs"))) {
    for (const id of engineExternalSpecifiers(file, read(join(payload, file)))) specifiers.add(id);
  }
  for (const id of specifiers) {
    const name = id.split("/").slice(0, id.startsWith("@") ? 2 : 1).join("/");
    if (roots[name]) continue;
    const pins = Object.keys(lock.snapshots).filter(key => key.startsWith(name + "@"));
    if (pins.length !== 1) throw new Error(`Expected one upstream lock entry for the bundled external ${id}, found ${pins.length}.`);
    const version = pins[0].slice(name.length + 1);
    roots[name] = { version, specifier: version.split("(")[0] };
  }

  const stage = mkdtempSync(join(tmpdir(), "amplefile-engine-deps-"));
  try {
    const dependencies = Object.fromEntries(Object.entries(roots).map(([name, ref]) => [name, ref.specifier]));
    const { packageManager } = JSON.parse(read(join(checkout, "package.json")));
    writeFileSync(join(stage, "package.json"), JSON.stringify({ private: true, dependencies, packageManager }));
    lock.importers = { ".": { dependencies: roots } };
    writeFileSync(join(stage, "pnpm-lock.yaml"), documents.map(doc => `---\n${yaml.dump(doc)}`).join(""));
    writeFileSync(join(stage, "pnpm-workspace.yaml"), read(join(checkout, "pnpm-workspace.yaml")) + "\nnodeLinker: hoisted\n");
    cpSync(join(checkout, ".pnpmfile.cjs"), join(stage, ".pnpmfile.cjs"));
    cpSync(join(checkout, "patches"), join(stage, "patches"), { recursive: true });
    install(stage);

    const modules = join(stage, "node_modules");
    const layout = yaml.load(read(join(modules, ".modules.yaml")));
    if (!layout.included.optionalDependencies) throw new Error("The Engine requires the optional native packages for this computer.");
    // pnpm may skip an optional native dependency on install failure. Only foreign targets
    // may be absent. T3 explicitly requires the file finder’s binary for the shipping platform.
    for (const skipped of layout.skipped) {
      const metadata = lock.packages[skipped.split("(")[0]];
      if ((!metadata.os || metadata.os.includes(process.platform)) && (!metadata.cpu || metadata.cpu.includes(process.arch))
        && (!metadata.libc || (process.platform === "linux" && metadata.libc.includes("glibc")))) {
        throw new Error(`Missing AmpleFile Engine runtime dependency: ${skipped}`);
      }
    }
    cpSync(modules, join(payload, "node_modules"), {
      recursive: true,
      filter(source) {
        if (source === join(modules, "node-pty/third_party/conpty")) return false; // Windows console helpers.
        const name = basename(source);
        if (basename(dirname(source)) === "node_modules" && name.startsWith(".")) return false;
        return basename(dirname(source)) !== "prebuilds" || name === `${process.platform}-${process.arch}`;
      },
    });

    const licenses = [];
    for (const [pin, locations] of Object.entries(layout.hoistedLocations).sort()) {
      for (const location of locations) {
        const pkg = JSON.parse(read(join(payload, location, "package.json")));
        if (pin.split("(")[0] !== `${pkg.name}@${pkg.version}` || !pkg.license) throw new Error(`Missing pinned package or license at ${location}: ${pin}`);
        licenses.push(`- ${pkg.name} ${pkg.version} — ${pkg.license} (${location})`);
      }
    }
    const require = createRequire(join(payload, "bin.mjs"));
    for (const id of specifiers) {
      if (!require.resolve(id).startsWith(join(payload, "node_modules") + "/")) throw new Error(`Engine external resolved outside the payload: ${id}`);
    }
    for (const name of Object.keys(roots)) {
      if (!existsSync(join(payload, "node_modules", name, "package.json"))) throw new Error(`Missing Engine external: ${name}`);
    }
    console.log(`Staged ${licenses.length} runtime packages from ${Object.keys(roots).length} external roots.`);
    return "\n## Packages loaded from node_modules\n\nTheir distributed license and notice files accompany the packages.\n\n" + licenses.join("\n") + "\n";
  } finally {
    rmSync(stage, { recursive: true, force: true });
  }
}
