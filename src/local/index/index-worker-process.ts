/**
 * How the host starts the index worker process (docs/index-and-recall.md).
 *
 * The index's embedding runs in a process of its own, so nothing it does (a
 * native abort in llama.cpp, a hang, memory it never gives back) can take the
 * host down. One small interface serves both hosts:
 *
 * - the packaged app passes a launcher built on Electron's `utilityProcess`
 *   (desktop/src/main.ts), whose entry is inside `app.asar` and runs under
 *   the app's fuses (no `RunAsNode`, no Node options);
 * - tests and the development API use `nodeIndexWorkerLauncher`, a forked
 *   Node child running the same entry (TypeScript through tsx in a checkout).
 *
 * The worker reads messages on `process.parentPort` (Electron) or on the IPC
 * channel (Node), so the entry is the same file either way.
 */

import { execFile, fork } from "node:child_process";
import { fileURLToPath } from "node:url";

export interface IndexWorkerProcess {
  send(message: unknown): void;
  onMessage(listener: (message: unknown) => void): void;
  /** Called once when the process has ended, for any reason. */
  onExit(listener: (code: number | null) => void): void;
  /** Asks the process to end (SIGTERM); `force` ends it outright (SIGKILL). Safe to call more than once. */
  kill(force?: boolean): void;
  /** Lets the host exit while the worker is idle (a Node child only). */
  setActive?(active: boolean): void;
  /** The process's resident memory in bytes, or null when it cannot be read (or it has ended). */
  memoryBytes?(): Promise<number | null>;
}

export interface IndexWorkerLaunchOptions {
  /** The process's name in Activity Monitor (an Electron utility process). */
  serviceName?: string;
  /** A bound on the process's JavaScript heap, in megabytes. */
  heapMb?: number;
  /** Let the process ask V8 for a full collection (`gc()`), to return pixels promptly between pages. */
  exposeGc?: boolean;
}

export type IndexWorkerLauncher = (entry: string, options?: IndexWorkerLaunchOptions) => IndexWorkerProcess;

/** The worker entry beside this module: `.ts` in a checkout run through tsx, `.js` when compiled. */
export function indexWorkerEntry(): string {
  const extension = import.meta.url.endsWith(".ts") ? "ts" : "js";
  return fileURLToPath(new URL(`./index-worker.${extension}`, import.meta.url));
}

/**
 * A forked Node child. It inherits the host's loader flags (tsx's, in a
 * checkout), takes no stdin and writes nowhere, and exits by itself when the
 * host's end of the channel closes (see index-worker.ts), so it never
 * outlives a host that died.
 */
export const nodeIndexWorkerLauncher: IndexWorkerLauncher = (entry, options = {}) => {
  const execArgv = process.execArgv.filter((argument) => !argument.startsWith("--max-old-space-size"));
  if (options.heapMb) execArgv.push(`--max-old-space-size=${Math.trunc(options.heapMb)}`);
  if (options.exposeGc && !execArgv.includes("--expose-gc")) execArgv.push("--expose-gc");
  if (entry.endsWith(".ts") && !execArgv.some((argument) => argument.includes("tsx"))) execArgv.push("--import", "tsx");
  const child = fork(entry, [], { execArgv, stdio: ["ignore", "ignore", "ignore", "ipc"], serialization: "advanced" });
  let exited = false;
  const exitListeners: Array<(code: number | null) => void> = [];
  const ended = (code: number | null) => {
    if (exited) return;
    exited = true;
    for (const listener of exitListeners.splice(0)) listener(code);
  };
  child.once("exit", (code) => ended(code));
  child.once("error", () => { ended(null); try { child.kill("SIGKILL"); } catch { /* Already gone. */ } });
  return {
    send: (message) => { if (!exited && child.connected) child.send(message as never, (error) => { if (error) child.kill("SIGKILL"); }); },
    onMessage: (listener) => { child.on("message", listener); },
    onExit: (listener) => { if (exited) listener(child.exitCode); else exitListeners.push(listener); },
    kill: (force) => { if (!exited) { try { child.kill(force ? "SIGKILL" : "SIGTERM"); } catch { /* Already gone. */ } } },
    setActive: (active) => {
      if (active) { child.ref(); child.channel?.ref(); } else { child.unref(); child.channel?.unref(); }
    },
    // Read from outside the child, so a child stuck in a computation is still measured.
    memoryBytes: () => new Promise((resolve) => {
      if (exited || !child.pid || process.platform === "win32") { resolve(null); return; }
      execFile("/bin/ps", ["-o", "rss=", "-p", String(child.pid)], { timeout: 2_000 }, (error, stdout) => {
        const kilobytes = Number(String(stdout).trim());
        resolve(error || !Number.isFinite(kilobytes) || kilobytes <= 0 ? null : kilobytes * 1024);
      });
    }),
  };
};
