/**
 * The index reader never uses the network (docs/index-and-recall.md): its
 * process and each of its recognition threads call this first, so `fetch`,
 * `http`, `https`, `http2`, sockets (`net`, `tls`, `dgram`), name lookups
 * (`dns` and `dns/promises`), `WebSocket`, and Electron's own `net` throw
 * there whatever a library tries. Starting processes is refused too, and a
 * new worker thread is allowed only for a file the reader names (its
 * recognition threads, which refuse the network themselves).
 *
 * This is a guard inside one process, not a sandbox: it covers the ways
 * JavaScript reaches the network, not native code. It imports nothing of the
 * app's own.
 */

import { createRequire, syncBuiltinESMExports } from "node:module";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const networkRefusal = "The index reader never uses the network.";
export const processRefusal = "The index reader starts no other program.";

/**
 * What became of one recognition thread, for a start that fails: never came
 * online, online, failed (with the error, which the reader reduces to safe
 * facts), or ended with an exit code. Each start watches its own thread.
 */
export interface ThreadWatch {
  state: "not started" | "not yet online" | "online" | "failed" | "ended";
  exitCode?: number;
  error?: unknown;
  /** Told once when the thread fails, so a start that would never finish fails at once. */
  onFailure: ((watch: ThreadWatch) => void) | null;
}
let nextWatch: ThreadWatch | null = null;
/**
 * Watches the next worker thread constructed, and only that one: a library
 * constructs its thread synchronously when asked to start one, so a start
 * claims it by calling this just before, and `endThreadWatch` just after.
 */
export function watchNextThread(onFailure: (watch: ThreadWatch) => void): ThreadWatch {
  const watch: ThreadWatch = { state: "not started", onFailure };
  nextWatch = watch;
  return watch;
}
export function endThreadWatch(): void {
  nextWatch = null;
}

export function blockNetwork(options: { allowedWorkers?: readonly string[] } = {}): void {
  const refuse = () => { throw new Error(networkRefusal); };
  const refuseProcess = () => { throw new Error(processRefusal); };
  globalThis.fetch = refuse as unknown as typeof fetch;
  for (const name of ["WebSocket", "EventSource"] as const) {
    // A class to refuse as `new WebSocket(…)` does: an arrow function cannot be constructed.
    if (name in globalThis) Object.defineProperty(globalThis, name, { value: class { constructor() { refuse(); } }, configurable: true, writable: true });
  }
  const require = createRequire(import.meta.url);
  for (const name of ["node:http", "node:https"]) {
    const module = require(name) as Record<string, unknown>;
    module.request = refuse;
    module.get = refuse;
  }
  (require("node:http2") as Record<string, unknown>).connect = refuse;
  const net = require("node:net") as Record<string, unknown> & { Socket: { prototype: Record<string, unknown> } };
  net.connect = refuse;
  net.createConnection = refuse;
  net.Socket.prototype.connect = refuse;
  (require("node:tls") as Record<string, unknown>).connect = refuse;
  (require("node:dgram") as Record<string, unknown>).createSocket = refuse;
  const dns = require("node:dns") as Record<string, unknown> & { Resolver: { prototype: Record<string, unknown> }; promises: Record<string, unknown> & { Resolver: { prototype: Record<string, unknown> } } };
  for (const target of [dns, dns.Resolver.prototype, dns.promises, dns.promises.Resolver.prototype]) {
    for (const key of Object.keys(target)) if (/^(lookup|lookupService|resolve)/u.test(key) && typeof target[key] === "function") target[key] = refuse;
    for (const key of ["lookup", "lookupService", "resolve", "resolve4", "resolve6", "resolveAny", "resolveCname", "resolveCaa", "resolveMx", "resolveNaptr", "resolveNs", "resolvePtr", "resolveSoa", "resolveSrv", "resolveTxt", "reverse"]) target[key] = refuse;
  }
  const childProcess = require("node:child_process") as Record<string, unknown>;
  for (const key of ["spawn", "spawnSync", "exec", "execSync", "execFile", "execFileSync", "fork"]) childProcess[key] = refuseProcess;
  // Electron's own network module, in a utility process; absent in Node.
  try {
    const electron = require("electron") as { net?: Record<string, unknown> } | string;
    if (electron && typeof electron === "object" && electron.net) for (const key of ["request", "fetch", "resolveHost"]) electron.net[key] = refuse;
  } catch { /* Not Electron. */ }
  // Worker threads only for the files the reader names.
  const workers = require("node:worker_threads") as Record<string, unknown> & { Worker: new (filename: string | URL, options?: Record<string, unknown>) => unknown };
  const allowed = new Set((options.allowedWorkers ?? []).map((path) => resolve(path)));
  const Original = workers.Worker;
  class Guarded extends (Original as unknown as new (...args: unknown[]) => object) {
    constructor(filename: string | URL, workerOptions?: Record<string, unknown>) {
      const path = typeof filename === "string" ? filename : fileURLToPath(filename);
      if (workerOptions?.eval || !allowed.has(resolve(path))) throw new Error(processRefusal);
      super(filename, workerOptions);
      // What became of the thread, for a recognition that will not start: it never came online, failed, or ended.
      const thread = this as unknown as { on(event: string, listener: (value: unknown) => void): void };
      const watch = nextWatch;
      nextWatch = null;
      if (watch) {
        watch.state = "not yet online";
        thread.on("online", () => { if (watch.state === "not yet online") watch.state = "online"; });
        thread.on("error", (error) => {
          watch.state = "failed";
          watch.error = error;
          const notify = watch.onFailure;
          watch.onFailure = null;
          notify?.(watch);
        });
        thread.on("exit", (code) => { if (watch.state !== "failed") { watch.state = "ended"; watch.exitCode = Number(code); } });
      }
    }
  }
  workers.Worker = Guarded;
  // Named imports of these modules (`import { request } from "node:http"`) see the change too.
  syncBuiltinESMExports();
}
