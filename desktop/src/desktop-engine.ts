/**
 * The AmpleFile Engine as the desktop app runs it: started once for the app's
 * life, with its state in the app's own folder.
 *
 * A packaged app runs the engine shipped in its resources; an unpackaged app
 * runs the one `npm run engine:build` left. An engine that stops is started
 * again when a Chat or Settings next needs it. Chats run nowhere else: with no
 * engine to run, starting fails and says why.
 */
import { access } from "node:fs/promises";
import { join } from "node:path";
import { startDevEngineChats } from "../../src/local/engine/dev-engine.js";
import { startEngineChats, type RunningEngineChats } from "../../src/local/engine/engine-chats.js";

interface DesktopEngineOptions {
  packaged: boolean;
  /** The packaged app's resources folder. */
  resourcesPath: string;
  /** The app's own state folder; the engine keeps its state in `engine` under it. */
  userData: string;
}

/**
 * The packaged app's engine and the Node shipped beside it, or null when it ships without one.
 * The app's own program cannot run the engine: a packaged app is locked so it never acts as Node.
 */
export async function packagedEngine(resourcesPath: string): Promise<{ entry: string; nodePath: string } | null> {
  const entry = join(resourcesPath, "engine", "bin.mjs");
  const nodePath = join(resourcesPath, "engine", "node");
  return await Promise.all([access(entry), access(nodePath)]).then(() => ({ entry, nodePath }), () => null);
}

/** The engine set up to run Chats. Throws, saying why, when there is no engine to run or it cannot be set up. */
export async function startDesktopEngine({ packaged, resourcesPath, userData }: DesktopEngineOptions, warn: (message: string) => void = console.warn): Promise<RunningEngineChats> {
  const home = join(userData, "engine");
  if (!packaged) return startDevEngineChats(home);
  const engine = await packagedEngine(resourcesPath);
  if (!engine) throw new Error("This copy of AmpleFile has no AmpleFile Engine in it. Install AmpleFile again.");
  return startEngineChats({ ...engine, home, warn });
}
