/**
 * The development lane's AmpleFile Engine: the build `npm run engine:build`
 * left under out/engine, started with its state in the app's own state root.
 */
import { access, readFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { findPackageJSON } from "node:module";
import { startEngineChats, type RunningEngineChats } from "./engine-chats.js";

/** The same two executables in a development build and in the packaged app. */
export async function engineExecutables(folder: string): Promise<{ entry: string; nodePath: string } | null> {
  const entry = join(folder, "bin.mjs");
  const nodePath = join(folder, "node");
  return Promise.all([access(entry), access(nodePath)]).then(() => ({ entry, nodePath }), () => null);
}

export async function builtEngine(checkout: string): Promise<{ entry: string; nodePath: string }> {
  const output = join(checkout, "out", "engine");
  const complete = await readFile(join(output, "build.json"), "utf8")
    .then(text => typeof JSON.parse(text)?.packageDigest === "string").catch(() => false);
  const files = complete && await engineExecutables(join(output, "package"));
  if (!files) throw new Error("The AmpleFile Engine is not built. Run `npm run engine:build` first.");
  return files;
}

/**
 * The development lane's engine set up to run Chats on the harnesses on this
 * Mac, as the app's are. `AMPLEFILE_ENGINE_HARNESS` and `AMPLEFILE_ENGINE_MODEL`
 * name a harness and model; otherwise the first ready harness and its first
 * model are used.
 */
export async function startDevEngineChats(home: string): Promise<RunningEngineChats> {
  return startEngineChats({
    ...(await builtEngine(dirname(findPackageJSON(import.meta.url)!))), home,
    ...(process.env.AMPLEFILE_ENGINE_HARNESS ? { harness: process.env.AMPLEFILE_ENGINE_HARNESS } : {}),
    ...(process.env.AMPLEFILE_ENGINE_MODEL ? { model: process.env.AMPLEFILE_ENGINE_MODEL } : {}),
  });
}
