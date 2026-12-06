import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, posix, win32 } from "node:path";
import { comparableForms, formsContain } from "./path-comparison.js";

const developmentStateDirectoryName = "AmpleFile Development";
const productionStateDirectoryName = "AmpleFile";

type Environment = Readonly<Record<string, string | undefined>>;
type MutableEnvironment = Record<string, string | undefined>;

export interface LocalDevelopmentEnvironment {
  environment?: Environment;
  platform?: NodeJS.Platform;
  homeDirectory?: string;
  currentDirectory?: string;
}

export interface LocalDevelopmentApiOptions {
  appMode: "dev";
  port: number;
  stateBase: string;
}

/**
 * Builds the development entrypoint options without starting the API. Keeping
 * this pure makes the state boundary testable without opening a listening port.
 */
export function createLocalDevelopmentApiOptions(
  input: LocalDevelopmentEnvironment = {},
): LocalDevelopmentApiOptions {
  const environment = input.environment ?? process.env;
  const configuredPort = Number(environment.AMPLEFILE_LOCAL_API_PORT);
  return {
    appMode: "dev",
    port: Number.isFinite(configuredPort) && configuredPort >= 0 ? configuredPort : 4327,
    stateBase: localDevelopmentStateRoot(input),
  };
}

export function loadLocalEnvironmentFile(
  path: string,
  environment: MutableEnvironment = process.env,
): void {
  if (!existsSync(path)) return;
  for (const line of readFileSync(path, "utf8").split(/\r?\n/)) {
    const match = /^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*)\s*$/.exec(line);
    if (!match || match[1] in environment) continue;
    environment[match[1]] = match[2].replace(/^(['"])(.*)\1$/, "$2");
  }
}

/** Resolve all three services together before any one of them opens its state. */
export async function localDevelopmentServices(input: LocalDevelopmentEnvironment = {}) {
  const api = createLocalDevelopmentApiOptions(input);
  const engineHome = join(api.stateBase, "engine");
  const computerControlRoot = join(api.stateBase, "assistant-tools");
  const installed = await comparableForms(join(platformApplicationDataBase(input), productionStateDirectoryName));
  for (const path of [api.stateBase, engineHome, computerControlRoot]) {
    if (formsContain(installed, await comparableForms(path))) {
      throw new Error("Choose a development state directory separate from the installed AmpleFile profile.");
    }
  }
  return { api, engineHome, computerControlRoot };
}

/**
 * Development must not silently open the installed product's state. An
 * explicit AMPLEFILE_STATE_DIR remains available for intentional fixtures and
 * migration testing.
 */
export function localDevelopmentStateRoot(input: LocalDevelopmentEnvironment = {}): string {
  const environment = input.environment ?? process.env;
  const platform = input.platform ?? process.platform;
  const paths = platform === "win32" ? win32 : posix;
  const currentDirectory = input.currentDirectory ?? process.cwd();
  const override = environment.AMPLEFILE_STATE_DIR?.trim();
  return override ? paths.resolve(currentDirectory, override) : paths.resolve(platformApplicationDataBase(input), developmentStateDirectoryName);
}

function platformApplicationDataBase(input: LocalDevelopmentEnvironment): string {
  const platform = input.platform ?? process.platform;
  const environment = input.environment ?? process.env;
  const homeDirectory = input.homeDirectory ?? homedir();
  const paths = platform === "win32" ? win32 : posix;
  if (platform === "win32") {
    const appData = environment.APPDATA?.trim();
    if (appData) return paths.resolve(appData);
  }
  if (platform === "darwin") {
    return paths.resolve(homeDirectory, "Library", "Application Support");
  }
  const xdgConfigHome = environment.XDG_CONFIG_HOME?.trim();
  return xdgConfigHome
    ? paths.resolve(xdgConfigHome)
    : paths.resolve(homeDirectory, ".config");
}
