/**
 * The development lane's AmpleFile Engine: the build `npm run engine:build`
 * left under out/engine, started with its state in the app's own state root.
 */
import { access, readFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { ampleFileStateRoot } from "../state-paths.js";
import { startEngineChats, type RunningEngineChats } from "./engine-chats.js";

/**
 * A file in the checkout, found by walking up from this module: the source
 * and the compiled desktop files sit at different depths under the same root.
 */
async function inCheckout(...path: string[]): Promise<string | null> {
  for (let folder = dirname(fileURLToPath(import.meta.url)); folder !== dirname(folder); folder = dirname(folder)) {
    const candidate = join(folder, ...path);
    if (await access(candidate).then(() => true, () => false)) return candidate;
  }
  return null;
}

/** The built engine's entry file and the Node built beside it. */
export async function builtEngine(): Promise<{ entry: string; nodePath: string }> {
  let record: { entry?: string; node?: string };
  try {
    record = JSON.parse(await readFile(await inCheckout("out", "engine", "build.json") ?? "", "utf8"));
  } catch {
    throw new Error("The AmpleFile Engine is not built. Run `npm run engine:build` first.");
  }
  if (!record.entry || !record.node) throw new Error("The AmpleFile Engine build record is from an older build. Run `npm run engine:build` again.");
  return { entry: record.entry, nodePath: record.node };
}

/**
 * The development lane's engine set up to run Chats, with the Pi the app's own
 * dependencies install. `AMPLEFILE_ENGINE_HARNESS` and `AMPLEFILE_ENGINE_MODEL`
 * name a harness and model; otherwise the first ready harness and its first
 * model are used.
 */
export async function startDevEngineChats(home = join(ampleFileStateRoot(), "engine")): Promise<RunningEngineChats> {
  return startEngineChats({
    ...(await builtEngine()), home,
    // The Pi command line the app's own dependencies install; the engine runs it as a separate process.
    ...(await inCheckout("node_modules", ".bin", "pi").then(pi => (pi ? { piBinaryPath: pi } : {}))),
    ...(process.env.AMPLEFILE_ENGINE_HARNESS ? { harness: process.env.AMPLEFILE_ENGINE_HARNESS } : {}),
    ...(process.env.AMPLEFILE_ENGINE_MODEL ? { model: process.env.AMPLEFILE_ENGINE_MODEL } : {}),
  });
}
