import { spawn } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { isAbsolute, join } from "node:path";
import { fileURLToPath } from "node:url";
import { app, protocol } from "electron";

import { productIdentity } from "../../src/shared/product-identity.js";
import { loadLocalEnvironmentFile } from "../../src/local/server-dev-options.js";
import {
  ampleFileCliInstanceData,
  ampleFileCliRequestIdFromArgv,
  ampleFileInspectContextFromArgv,
} from "./launch-arguments.js";
import { linuxX11RelaunchArguments } from "./linux-launch.js";
import { configureLinuxPasswordStore } from "./linux-password-store.js";
import { HeldEvents } from "./held-events.js";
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

let launch: EarlyLaunch | null = null;
const openFiles = new HeldEvents<[path: string]>();
const secondInstances = new HeldEvents<[argv: string[], workingDirectory: string, additionalData: unknown]>();

/** Runs once per process; later calls return the same launch. */
export function beginEarlyLaunch(): EarlyLaunch {
  if (launch) return launch;
  // AppImage launchers can fall back to --no-sandbox when namespaces are blocked.
  if (process.platform === "linux" && app.commandLine.hasSwitch("no-sandbox")) {
    console.error("AmpleFile requires the Chromium sandbox. Install the DEB/RPM with the distribution's supported sandbox configuration.");
    app.exit(1);
  }
  configureLinuxPasswordStore(app.commandLine, process.platform, process.env);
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

  // The renderer's own scheme. It has no `codeCache`: V8 would then run
  // compiled window code read back from userData, outside app.asar and the
  // integrity fuse that covers the code both windows run (SECURITY.md).
  protocol.registerSchemesAsPrivileged([
    {
      scheme: productIdentity.internalProtocol,
      privileges: {
        standard: true,
        secure: true,
        supportFetchAPI: true,
        corsEnabled: true,
        stream: true,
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
  const ownsInstance = app.requestSingleInstanceLock(ampleFileCliInstanceData(initialCliRequestId, initialInspectContext))
    && !relaunchedUnderX11(productName);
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
      openFiles.deliver(path);
    });
  }
  app.on("second-instance", (_event, argv, workingDirectory, additionalData) => {
    secondInstances.deliver(argv, workingDirectory, additionalData);
  });
  // Dock, Finder, Spotlight, and `open` launches need the person's login-shell
  // environment before any Pi session starts. The shell starts now, so its
  // profile runs while the rest of the app loads; main.ts applies its answer.
  launch.loginShellEnvironment = prepareLoginShellEnvironment();
  return launch;
}

/** Takes over `open-file`; the paths that arrived before are handed over first, in order. */
export function onOpenFile(listener: (path: string) => void): void {
  openFiles.takeOver(listener);
}

/** Takes over `second-instance`; the launches that arrived before are handed over first, in order. */
export function onSecondInstance(listener: (argv: string[], workingDirectory: string, additionalData: unknown) => void): void {
  secondInstances.takeOver(listener);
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

function relaunchedUnderX11(productName: string): boolean {
  const linuxX11Relaunch = linuxX11RelaunchArguments({
    platform: process.platform,
    display: process.env.DISPLAY,
    argv: process.argv,
    selectedOzonePlatform: app.commandLine.getSwitchValue("ozone-platform"),
    socketExists: existsSync,
  });
  if (!linuxX11Relaunch) return false;
  app.releaseSingleInstanceLock();
  // An AppImage's mount ends with this process, so start the image again.
  const appImage = process.env.APPIMAGE;
  const executable = appImage && isAbsolute(appImage) && existsSync(appImage) ? appImage : process.execPath;
  // Chromium keeps some files open and inheritable (ICU data, the archive);
  // close everything but stdio first, or the new instance holds them, and an
  // AppImage's old mount, for its lifetime. Output stays on this launch's
  // stdout and stderr, which Electron's own relauncher would discard.
  const closeInheritedFiles = 'for fd in /proc/self/fd/*; do n=${fd##*/}; case $n in 0|1|2) ;; *) eval "exec $n>&-" 2>/dev/null;; esac; done; exec "$0" "$@"';
  const child = spawn("/bin/sh", ["-c", closeInheritedFiles, executable, ...linuxX11Relaunch], { stdio: "inherit", env: process.env });
  child.once("error", (error) => console.error(`${productName} could not start under X11: ${error.message}`));
  child.unref();
  return true;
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
