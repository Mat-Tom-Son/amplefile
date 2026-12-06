/**
 * The AmpleFile Engine as the desktop app runs it: started once for the app's
 * life, with its state in the app's own folder.
 *
 * A packaged app runs the engine shipped in its resources; an unpackaged app
 * runs the one `npm run engine:build` left. An engine that stops is started
 * again when a Chat or Settings next needs it. Chats run nowhere else: with no
 * engine to run, starting fails and says why.
 */
import { join } from "node:path";
import { engineExecutables, startDevEngineChats } from "../../src/local/engine/dev-engine.js";
import { startEngineChats, type RunningEngineChats } from "../../src/local/engine/engine-chats.js";

interface DesktopEngineOptions {
  packaged: boolean;
  /** The packaged app's resources folder. */
  resourcesPath: string;
  /** The app's own state folder; the engine keeps its state in `engine` under it. */
  userData: string;
}

/** The engine set up to run Chats. Throws, saying why, when there is no engine to run or it cannot be set up. */
export async function startDesktopEngine({ packaged, resourcesPath, userData }: DesktopEngineOptions, warn: (message: string) => void = console.warn): Promise<RunningEngineChats> {
  const home = join(userData, "engine");
  if (!packaged) return startDevEngineChats(home);
  const engine = await engineExecutables(join(resourcesPath, "engine"));
  if (!engine) throw new Error("This copy of AmpleFile has no AmpleFile Engine in it. Install AmpleFile again.");
  return startEngineChats({ ...engine, home, warn });
}
