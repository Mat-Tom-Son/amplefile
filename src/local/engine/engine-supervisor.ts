/**
 * Starts and stops the AmpleFile Engine: the separate process that runs agent
 * harnesses (Claude Code, Codex, Antigravity, GitHub Copilot, Pi) on the app's behalf.
 *
 * The app owns the engine's whole life. It listens on loopback only, keeps its
 * state under the app's own state root, and checks for provider updates with usage reporting off. Its access token is minted per start and held in memory.
 * Desktop bootstrap binds the loopback listener to this launch. In desktop
 * mode the Engine watches its parent and stops if the app exits.
 */
import { spawn, type ChildProcess } from "node:child_process";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { createHmac, randomBytes, randomUUID } from "node:crypto";
import { mkdir, readFile, rename, writeFile, rm } from "node:fs/promises";
import { createServer } from "node:net";
import type { Writable } from "node:stream";
import { setTimeout as delay } from "node:timers/promises";
import { isDeepStrictEqual } from "node:util";
import { copilotInstance } from "./copilot.js";
import { piPrefix } from "./pi-install.js";
import { EngineRpc } from "./engine-rpc.js";

export interface EngineLaunch {
  /** The built engine's entry file (see `npm run engine:build`). */
  entry: string;
  /** Where the engine keeps its state. Machine-local; never inside a Connected Folder. */
  home: string;
  /**
   * The Node that runs the engine: the one built beside it. Defaults to the program running this
   * code, which works only where that is Node itself; the desktop app's own program is not.
   */
  nodePath?: string;
  /** Where the engine sends each Chat's tool traffic: the app's own tool server. */
  hostTools?: { url: string; token: string };
  /** How long to wait for the engine to accept connections. */
  readyTimeoutMs?: number;
}

export interface RunningEngine {
  origin: string;
  /** A new connection to the engine. The caller closes it. */
  connect(): Promise<EngineRpc>;
  /** Settles with the exit code when the engine process ends, however it ends. */
  exited: Promise<number | null>;
  stop(): Promise<void>;
}

function engineEnvironment(launch: EngineLaunch, environment: NodeJS.ProcessEnv): NodeJS.ProcessEnv {
  const tools = [join(dirname(launch.entry), "bin"), join(piPrefix(launch.home), "bin")].join(":");
  return {
    ...environment,
    ...(["darwin", "linux"].includes(process.platform) ? {
      // T3 re-reads the login shell on provider refresh. Keep the private tools first then too.
      AMPLEFILE_ENGINE_TOOL_PATH: tools,
      PATH: [tools, environment.PATH || "/usr/bin:/bin", join(environment.HOME || homedir(), ".local", "bin")].join(":"),
    } : {}),
    AMPLEFILE_ENGINE_HOME: launch.home,
    AMPLEFILE_CLI_STATE_DIR: dirname(resolve(launch.home)),
    AMPLEFILE_ENGINE_TELEMETRY_ENABLED: "false",
    AMPLEFILE_ENGINE_NO_BROWSER: "1",
    ...(launch.hostTools ? { AMPLEFILE_ENGINE_HOST_TOOLS_URL: launch.hostTools.url, AMPLEFILE_ENGINE_HOST_TOOLS_TOKEN: launch.hostTools.token } : {}),
  };
}

async function freeLoopbackPort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const probe = createServer();
    probe.once("error", reject);
    probe.listen(0, "127.0.0.1", () => {
      const { port } = probe.address() as { port: number };
      probe.close(() => resolve(port));
    });
  });
}

function stopProcess(child: ChildProcess, exited: Promise<number | null>): Promise<void> {
  if (child.exitCode !== null || child.signalCode !== null) return Promise.resolve();
  child.kill("SIGTERM");
  const forced = setTimeout(() => child.kill("SIGKILL"), 5_000);
  return exited.then(() => clearTimeout(forced));
}

// Recovery reads these settings before the RPC server opens. A project can
// override the global setting, including in a profile written by an older engine.
async function prepareStartupSettings(home: string): Promise<void> {
  const directory = join(home, "userdata");
  const path = join(directory, "settings.json");
  await mkdir(directory, { recursive: true, mode: 0o700 });
  const raw = await readFile(path, "utf8").catch((error: NodeJS.ErrnoException) => {
    if (error.code === "ENOENT") return "{}";
    throw error;
  });
  const settings = JSON.parse(raw);
  const projects = Object.values(settings.projectSettingsOverrides ?? {}) as Record<string, unknown>[];
  const hasCopilot = isDeepStrictEqual(settings.providerInstances?.copilot, copilotInstance);
  if (hasCopilot && settings.enableProviderUpdateChecks === true && settings.continueThreadsAfterServerUpdate === false && projects.every(project => project.continueThreadsAfterServerUpdate !== true)) return;
  settings.providerInstances = { ...settings.providerInstances, copilot: copilotInstance };
  settings.enableProviderUpdateChecks = true;
  settings.continueThreadsAfterServerUpdate = false;
  for (const project of projects) {
    delete project.continueThreadsAfterServerUpdate;
  }
  const temporary = join(directory, `settings-${randomUUID()}.tmp`);
  try {
    await writeFile(temporary, JSON.stringify(settings, null, 2), { mode: 0o600, flag: "wx" });
    await rename(temporary, path);
  } finally {
    await rm(temporary, { force: true });
  }
}

export class EngineStartError extends Error {}

export function startEngine(launch: EngineLaunch, environment = process.env): Promise<RunningEngine> {
  return launchEngine(launch, environment).catch(cause => {
    throw new EngineStartError(cause instanceof Error ? cause.message : String(cause), { cause });
  });
}

async function launchEngine(launch: EngineLaunch, environment: NodeJS.ProcessEnv): Promise<RunningEngine> {
  const node = launch.nodePath ?? process.execPath;
  const env = engineEnvironment(launch, environment);
  await mkdir(launch.home, { recursive: true, mode: 0o700 });
  await prepareStartupSettings(launch.home);
  const port = await freeLoopbackPort();

  const origin = `http://127.0.0.1:${port}`;
  const desktopBootstrapSecret = randomBytes(32).toString("hex");
  const desktopReadinessSecret = randomBytes(32).toString("hex");
  const bootstrapToken = () => createHmac("sha256", desktopBootstrapSecret)
    .update(`amplefile_engine-desktop-bootstrap:${Math.floor(Date.now() / (12 * 60 * 60_000))}`).digest("hex");
  const envelope = {
    mode: "desktop", host: "127.0.0.1", port, noBrowser: true, t3Home: launch.home,
    desktopBootstrapToken: bootstrapToken(), desktopBootstrapSecret, desktopReadinessSecret,
    shellEnvironmentPrepared: true, tailscaleServeEnabled: false, tailscaleServePort: 443,
  };
  const child = spawn(node, [launch.entry, "serve", "--bootstrap-fd", "3"], {
    cwd: launch.home,
    env: { ...env, AMPLEFILE_ENGINE_MODE: "desktop", AMPLEFILE_ENGINE_PORT: String(port),
      AMPLEFILE_ENGINE_HOST: envelope.host, AMPLEFILE_ENGINE_TAILSCALE_SERVE: "false" },
    stdio: ["ignore", "ignore", "pipe", "pipe"],
  });
  const bootstrap = child.stdio[3] as Writable;
  bootstrap.on("error", () => {}); // Early exit is reported below.
  bootstrap.end(JSON.stringify(envelope) + "\n");
  let diagnostic = "";
  child.stderr?.on("data", chunk => { diagnostic = (diagnostic + chunk).slice(-2000); });
  const gone = new AbortController();
  const exited = new Promise<number | null>(resolve => {
    child.once("exit", resolve);
    child.once("error", error => { diagnostic = error.message; resolve(null); });
  });
  void exited.then(() => gone.abort());
  const timeout = launch.readyTimeoutMs ?? 30_000;

  async function authenticate(): Promise<{ token: string; expires: number }> {
    const limit = AbortSignal.timeout(timeout);
    const signal = AbortSignal.any([limit, gone.signal]);
    const challenge = randomUUID();
    const proof = createHmac("sha256", desktopReadinessSecret)
      .update(`amplefile_engine-desktop-readiness:${challenge}`).digest("hex");
    while (!signal.aborted) {
      try {
        const ready = await fetch(`${origin}/.well-known/t3/desktop-readiness?challenge=${challenge}`, { signal, redirect: "error" });
        if (ready.ok && (await ready.text()).trim() === proof) {
          const response = await fetch(origin + "/oauth/token", {
            method: "POST", signal, redirect: "error", body: new URLSearchParams({
              grant_type: "urn:ietf:params:oauth:grant-type:token-exchange", subject_token: bootstrapToken(),
              subject_token_type: "urn:t3:params:oauth:token-type:environment-bootstrap",
              requested_token_type: "urn:ietf:params:oauth:token-type:access_token",
              client_label: "AmpleFile", client_device_type: "desktop",
            }),
          });
          if (response.ok) {
            const data = await response.json();
            if (data.token_type !== "Bearer" || typeof data.access_token !== "string" || !data.access_token ||
                !(Number.isFinite(data.expires_in) && data.expires_in > 0)) {
              throw new Error("The AmpleFile Engine returned an invalid desktop session. Restart AmpleFile.");
            }
            return { token: data.access_token, expires: Date.now() + data.expires_in * 1000 };
          }
          await response.body?.cancel();
          if (![502, 503, 504].includes(response.status)) {
            throw new Error(`The AmpleFile Engine refused desktop sign-in (HTTP ${response.status}). Restart AmpleFile.`);
          }
        } else if (!ready.bodyUsed) {
          await ready.body?.cancel();
        }
      } catch (error) {
        if (!signal.aborted && !(error instanceof TypeError)) throw error;
      }
      await delay(100, undefined, { signal }).catch(() => {});
    }
    if (gone.signal.aborted) throw new Error(`The AmpleFile Engine stopped before it was ready. ${diagnostic.trim() || "Restart AmpleFile to try again."}`);
    throw new Error("The AmpleFile Engine did not become ready in time. Restart AmpleFile to try again.");
  }

  try {
    let session = await authenticate();
    let renewing: Promise<void> | undefined;
    const connect = async () => {
      if (Date.now() >= session.expires) {
        renewing ??= authenticate().then(next => { session = next; }).finally(() => { renewing = undefined; });
        await renewing;
      }
      return EngineRpc.connect(origin, session.token);
    };
    return { origin, connect, exited, stop: () => stopProcess(child, exited) };
  } catch (error) {
    await stopProcess(child, exited);
    throw error;
  }
}
