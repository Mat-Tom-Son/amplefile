/**
 * The AmpleFile Engine as the desktop app runs it: started once for the app's
 * life, with its state in the app's own folder.
 *
 * A packaged app runs the engine shipped in its resources. An unpackaged app
 * runs the one `npm run engine:build` left, and only when `AMPLEFILE_ENGINE=1`
 * asks for it. An engine that will not start is started again when a Chat or
 * Settings next needs it. Only an app with no engine to run at all keeps Chats
 * on the in-process Pi runtime.
 */
import { access } from "node:fs/promises";
import { join } from "node:path";
import { startDevEngineChats } from "../../src/local/engine/dev-engine.js";
import { startEngineChats, type RunningEngineChats } from "../../src/local/engine/engine-chats.js";

export interface DesktopEngineOptions {
  packaged: boolean;
  /** The packaged app's resources folder. */
  resourcesPath: string;
  /** The app's own state folder; the engine keeps its state in `engine` under it. */
  userData: string;
  environment?: NodeJS.ProcessEnv;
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

/** The engine set up to run Chats, or null when Chats should run on the in-process Pi runtime. */
export async function startDesktopEngine({ packaged, resourcesPath, userData, environment = process.env }: DesktopEngineOptions, warn: (message: string) => void = console.warn): Promise<RunningEngineChats | null> {
  const home = join(userData, "engine");
  try {
    if (!packaged) return environment.AMPLEFILE_ENGINE === "1" ? await startDevEngineChats(home) : null;
    const engine = await packagedEngine(resourcesPath);
    return engine ? await startEngineChats({ ...engine, home, warn }) : null;
  } catch (error) {
    warn(`The AmpleFile Engine could not be set up; Chats run on the built-in Pi runtime: ${error instanceof Error ? error.message : String(error)}`);
    return null;
  }
}
