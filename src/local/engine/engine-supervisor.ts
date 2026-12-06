/**
 * Starts and stops the AmpleFile Engine: the separate process that runs agent
 * harnesses (Claude Code, Codex, Antigravity, Pi) on the app's behalf.
 *
 * The app owns the engine's whole life. It listens on loopback only, keeps its
 * state under the app's own state root, and is told not to report usage or
 * check for updates. Its access token is minted per start and held in memory.
 * The app holds the engine's standard input open and never writes to it: when
 * the app is gone, however it went, that input ends and the engine stops.
 */
import { execFile, spawn, type ChildProcess } from "node:child_process";
import { join } from "node:path";
import { randomUUID } from "node:crypto";
import { mkdir, readFile, rename, writeFile, rm } from "node:fs/promises";
import { createServer, connect as connectSocket } from "node:net";
import { promisify } from "node:util";
import { EngineRpc } from "./engine-rpc.js";

const run = promisify(execFile);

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

function engineEnvironment(launch: EngineLaunch): NodeJS.ProcessEnv {
  return {
    ...process.env,
    AMPLEFILE_ENGINE_HOME: launch.home,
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

function accepts(port: number): Promise<boolean> {
  return new Promise(resolve => {
    const socket = connectSocket(port, "127.0.0.1");
    socket.once("connect", () => { socket.destroy(); resolve(true); });
    socket.once("error", () => resolve(false));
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
async function disableRestartContinuation(home: string): Promise<void> {
  const directory = join(home, "userdata");
  const path = join(directory, "settings.json");
  await mkdir(directory, { recursive: true, mode: 0o700 });
  const raw = await readFile(path, "utf8").catch((error: NodeJS.ErrnoException) => {
    if (error.code === "ENOENT") return "{}";
    throw error;
  });
  const settings = JSON.parse(raw);
  const projects = Object.values(settings.projectSettingsOverrides ?? {}) as Record<string, unknown>[];
  if (settings.continueThreadsAfterServerUpdate === false && projects.every(project => project.continueThreadsAfterServerUpdate !== true)) return;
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

export async function startEngine(launch: EngineLaunch): Promise<RunningEngine> {
  const node = launch.nodePath ?? process.execPath;
  const env = engineEnvironment(launch);
  await mkdir(launch.home, { recursive: true, mode: 0o700 });
  await disableRestartContinuation(launch.home);
  const port = await freeLoopbackPort();

  const child = spawn(node, [launch.entry, "serve", "--host", "127.0.0.1", "--port", String(port), "--base-dir", launch.home, "--no-browser", launch.home], { cwd: launch.home, env: { ...env, AMPLEFILE_ENGINE_FOLLOWS_APP: "1" }, stdio: ["pipe", "ignore", "pipe"] });
  // A write to an engine that has gone is not an error worth throwing.
  child.stdin?.on("error", () => undefined);
  let lastErrorOutput = "";
  child.stderr?.on("data", chunk => { lastErrorOutput = `${lastErrorOutput}${chunk}`.slice(-2_000); });
  const exited = new Promise<number | null>(resolve => {
    child.once("exit", code => resolve(code));
    child.once("error", error => { lastErrorOutput = error.message; resolve(null); });
  });

  let ended = false;
  void exited.then(() => { ended = true; });
  const deadline = Date.now() + (launch.readyTimeoutMs ?? 30_000);
  while (!(await accepts(port))) {
    if (ended) throw new Error(`The AmpleFile Engine stopped before it was ready.${lastErrorOutput.trim() ? ` ${lastErrorOutput.trim()}` : ""}`);
    if (Date.now() > deadline) {
      await stopProcess(child, exited);
      throw new Error("The AmpleFile Engine did not become ready in time.");
    }
    await new Promise(resolve => setTimeout(resolve, 100));
  }

  const origin = `http://127.0.0.1:${port}`;
  try {
    // A starting engine owns its database until it has brought it up to date, and refuses the
    // token command meanwhile. The command is asked again until it answers or the engine is given up on.
    let stdout = "";
    for (;;) {
      try {
        ({ stdout } = await run(node, [launch.entry, "auth", "session", "issue", "--base-dir", launch.home, "--token-only"], { cwd: launch.home, env, timeout: 20_000 }));
        break;
      } catch (error) {
        if (!ended && Date.now() <= deadline) {
          await new Promise(resolve => setTimeout(resolve, 250));
          continue;
        }
        // A refusal is written where the token would be; its first line says why.
        const failure = error as { code?: unknown; signal?: unknown; stdout?: unknown; stderr?: unknown };
        const said = (String(failure.stderr ?? "").trim() || String(failure.stdout ?? "").trim().split("\n")[0] || "").slice(0, 500);
        throw new Error(`The AmpleFile Engine issued no access token (${failure.signal ? `stopped by ${String(failure.signal)}` : `exit ${String(failure.code)}`})${said ? `: ${said}` : "."}`);
      }
    }
    const token = stdout.trim();
    if (!token) throw new Error("The AmpleFile Engine issued no access token.");
    const connect = () => EngineRpc.connect(origin, token);
    // The port opens before the engine serves; it answers 503 until it does.
    let settings: EngineRpc | undefined;
    while (!settings) {
      try {
        settings = await connect();
      } catch (error) {
        if (ended || Date.now() > deadline || !/HTTP 503/.test(String(error))) throw error;
        await new Promise(resolve => setTimeout(resolve, 200));
      }
    }
    // No calls home: this one setting also stops the hourly model-list fetch.
    try {
      await settings.call("server.updateSettings", { patch: { enableProviderUpdateChecks: false } });
    } finally {
      settings.close();
    }
    return { origin, connect, exited, stop: () => stopProcess(child, exited) };
  } catch (error) {
    await stopProcess(child, exited);
    throw error;
  }
}
