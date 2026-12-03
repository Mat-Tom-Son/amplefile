import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { app, protocol } from "electron";

import { productIdentity } from "../../src/shared/product-identity.js";
import { loadLocalEnvironmentFile } from "../../src/local/server-dev-options.js";
import {
  ampleFileCliInstanceData,
  ampleFileCliRequestIdFromArgv,
  ampleFileInspectContextFromArgv,
} from "./launch-arguments.js";
import { prepareLoginShellEnvironment, type PreparedLoginShellEnvironment } from "./shell-environment.js";
import {
  ampleFileDesktopStateOverride,
  ampleFileDesktopUserDataPath,
  ampleFileDesktopUsesInstalledProductData,
} from "./user-data-path.js";

/**
 * What every launch of the AmpleFile executable does before it knows whether
 * it is the app. The `amplefile` CLI launches the executable once per request
 * (desktop/cli/amplefile-cli.jxa.js), and every such launch while AmpleFile
 * runs only hands its request id to the running app and exits. So this module
 * imports nothing heavy: the entry (desktop/src/bootstrap.ts) runs it, and
 * only the process that holds the single-instance lock goes on to load the
 * rest of the app (desktop/src/main.ts).
 *
 * It also does everything that must happen before Electron's `ready`: the
 * renderer scheme's privileges, command-line switches, the profile's userData
 * path, and listening for `open-file`. Events that may arrive while the rest
 * of the app loads (`open-file`, `second-instance`) are held here until
 * main.ts takes them over.
 */

/** The local API's address; it listens on loopback only. */
export const localApiHost = "127.0.0.1";

export interface EarlyLaunch {
  productName: string;
  /** An ad hoc Mac smoke build: its own name and data, never the production updater. */
  localMacSmokeBuild: boolean;
  /** The request id this launch carries from the `amplefile` CLI, if any. */
  initialCliRequestId: string | null;
  /** The CLI launch arguments could not be read; the primary reports it once ready. */
  initialCliArgumentError: unknown;
  /** The launch asked for the context inspector. */
  initialInspectContext: boolean;
  /** This process holds the single-instance lock. Otherwise it has handed its launch over and is exiting. */
  ownsInstance: boolean;
  /** The login-shell query, started early in the primary; applied when the app is ready (main.ts). */
  loginShellEnvironment: PreparedLoginShellEnvironment | null;
}

type OpenFileListener = (path: string) => void;
type SecondInstanceListener = (argv: string[], additionalData: unknown) => void;

let launch: EarlyLaunch | null = null;
let openFileListener: OpenFileListener | null = null;
const heldOpenFiles: string[] = [];
let secondInstanceListener: SecondInstanceListener | null = null;
const heldSecondInstances: Array<{ argv: string[]; additionalData: unknown }> = [];

/** Runs once per process; later calls return the same launch. */
export function beginEarlyLaunch(): EarlyLaunch {
  if (launch) return launch;
  // Development builds may override public service origins and state through
  // the repository's ignored local configuration, read before the profile's
  // path is chosen. Packaged builds never depend on workstation files.
  if (!app.isPackaged) loadLocalEnvironmentFile(join(fileURLToPath(new URL("../../../../", import.meta.url)), ".env"));

  // Every file manager window, the AmpleFile Agent popover, and the inspector share one Chromium session, which
  // allows six connections to a host at a time. Each window keeps an event stream open to the loopback local API,
  // so a third window's first request would wait forever behind two windows' streams. The limit is lifted for the
  // local API's loopback address alone (it never listens elsewhere; src/local/server.ts).
  app.commandLine.appendSwitch("ignore-connections-limit", localApiHost);

  const localMacSmokeBuild = process.platform === "darwin" && app.isPackaged && packagedBuildChannel() === "mac-local-smoke";
  const productName = localMacSmokeBuild ? productIdentity.macSmokeProductName : productIdentity.productName;

  // The renderer's own scheme. `codeCache` keeps V8's compiled renderer
  // scripts between launches; Electron allows it only on a standard scheme.
  protocol.registerSchemesAsPrivileged([
    {
      scheme: productIdentity.internalProtocol,
      privileges: {
        standard: true,
        secure: true,
        supportFetchAPI: true,
        corsEnabled: true,
        stream: true,
        codeCache: true,
      },
    },
  ]);

  app.setName(productName);
  if (process.platform === "win32") app.setAppUserModelId(productIdentity.productionAppId);
  configureStableUserDataPath(productName);

  let initialCliRequestId: string | null = null;
  let initialCliArgumentError: unknown = null;
  try {
    initialCliRequestId = ampleFileCliRequestIdFromArgv(process.argv);
  } catch (error) {
    initialCliArgumentError = error;
  }
  const initialInspectContext = initialCliRequestId === null && initialCliArgumentError === null
    && ampleFileInspectContextFromArgv(process.argv);
  const ownsInstance = app.requestSingleInstanceLock(ampleFileCliInstanceData(initialCliRequestId, initialInspectContext));
  launch = {
    productName,
    localMacSmokeBuild,
    initialCliRequestId,
    initialCliArgumentError,
    initialInspectContext,
    ownsInstance,
    loginShellEnvironment: null,
  };
  // Chromium has delivered the request to the primary. This forwarding process
  // owns no windows, workers or state to drain through interactive shutdown.
  if (!ownsInstance) {
    app.exit(0);
    return launch;
  }

  if (process.platform === "darwin") {
    // macOS can deliver this before `ready`, and before main.ts has loaded.
    app.on("open-file", (event, path) => {
      event.preventDefault();
      if (openFileListener) openFileListener(path);
      else heldOpenFiles.push(path);
    });
  }
  app.on("second-instance", (_event, argv, _workingDirectory, additionalData) => {
    if (secondInstanceListener) secondInstanceListener(argv, additionalData);
    else heldSecondInstances.push({ argv, additionalData });
  });
  // Dock, Finder, Spotlight, and `open` launches need the person's login-shell
  // environment before any Pi session starts. The shell starts now, so its
  // profile runs while the rest of the app loads; main.ts applies its answer.
  launch.loginShellEnvironment = prepareLoginShellEnvironment();
  return launch;
}

/** Takes over `open-file`; the paths that arrived before are handed over first, in order. */
export function onOpenFile(listener: OpenFileListener): void {
  openFileListener = listener;
  for (const path of heldOpenFiles.splice(0)) listener(path);
}

/** Takes over `second-instance`; the launches that arrived before are handed over first, in order. */
export function onSecondInstance(listener: SecondInstanceListener): void {
  secondInstanceListener = listener;
  for (const held of heldSecondInstances.splice(0)) listener(held.argv, held.additionalData);
}

export function configureStableUserDataPath(productName: string): void {
  const useInstalledProductData = ampleFileDesktopUsesInstalledProductData({
    executablePath: process.execPath,
    productName,
    isPackaged: app.isPackaged,
    fileExists: existsSync,
  });
  const target = ampleFileDesktopUserDataPath({
    appDataPath: app.getPath("appData"),
    productName,
    useInstalledProductData,
    override: ampleFileDesktopStateOverride(process.env),
  });
  if (app.getPath("userData") !== target) app.setPath("userData", target);
}

function packagedBuildChannel(): string {
  try {
    const metadata = JSON.parse(readFileSync(join(app.getAppPath(), "package.json"), "utf8")) as { ampleFileBuildChannel?: unknown };
    return typeof metadata.ampleFileBuildChannel === "string" ? metadata.ampleFileBuildChannel : "production";
  } catch {
    // Historical production packages predate the explicit channel marker.
    return "production";
  }
}
