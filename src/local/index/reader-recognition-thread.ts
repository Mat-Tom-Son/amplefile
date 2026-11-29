/**
 * One text-recognition thread of the index reader (docs/index-and-recall.md).
 *
 * tesseract.js runs each of its workers in a Node worker thread. Its own
 * thread script would fetch language data from a CDN; this one replaces it,
 * with the same message handling (the worker core of the pinned tesseract.js
 * 7.0.0), so that:
 *
 * - nothing can reach the network: `fetch`, `http`, `https`, and sockets throw
 *   in this thread (as reader-network.ts makes them in the process), and tesseract.js is given a fetch that
 *   always fails;
 * - language data comes only from the bundled packages (`@tesseract.js-data/*`,
 *   the `4.0.0_best_int` model of each), chosen by the language's name; no
 *   other file is read, and nothing is written (no cache).
 *
 * The reader process (reader-process.ts) passes this file to tesseract.js as
 * its `workerPath`.
 */

import { createRequire, syncBuiltinESMExports } from "node:module";
import { readFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { parentPort } from "node:worker_threads";

// This file is started by tesseract.js as a worker thread, without the
// checkout's TypeScript loader, so it imports nothing of the app's own: the
// network is refused here as reader-network.ts refuses it in the process.
const networkRefusal = "The index reader never uses the network.";
blockNetwork();

const require = createRequire(import.meta.url);

/** The bundled languages and their model files (reader-bounds.ts names them); nothing else is read. */
const bundledLanguages = new Map(["eng", "spa", "deu", "jpn"].map((language) => [
  language,
  join(dirname(require.resolve(`@tesseract.js-data/${language}/package.json`)), "4.0.0_best_int", `${language}.traineddata.gz`),
]));

const core = require("tesseract.js/src/worker-script/index.js") as {
  dispatchHandlers(packet: unknown, send: (message: unknown) => void): void;
  setAdapter(adapter: Record<string, unknown>): void;
};

// tesseract.js 7's worker core hands its node `getCore` the `lstmOnly`
// boolean where that function expects an engine mode, so it would load the
// legacy-engine core, which the app does not ship (only the LSTM cores do;
// scripts/index-reader-files.cjs). Recognition is LSTM only: the LSTM core is
// asked for by its engine mode.
const lstmOnlyEngine = 1;
const getCore = require("tesseract.js/src/worker-script/node/getCore.js") as (oem: unknown, corePath: unknown, res: unknown) => Promise<unknown>;

core.setAdapter({
  getCore: (_lstmOnly: unknown, corePath: unknown, res: unknown) => getCore(lstmOnlyEngine, corePath, res),
  gunzip: require("tesseract.js/src/worker-script/node/gunzip.js"),
  fetch: async () => { throw new Error(networkRefusal); },
  // tesseract.js asks for `<langPath>/<language>.traineddata.gz`: only the
  // language's name is used, and only a bundled language is read.
  readCache: async (path: string) => {
    const language = /([a-z_]+)\.traineddata(?:\.gz)?$/u.exec(String(path))?.[1] ?? "";
    const file = bundledLanguages.get(language);
    if (!file) throw new Error(`The language ${language || "asked for"} is not bundled.`);
    return readFile(file);
  },
  writeCache: async () => undefined,
  deleteCache: async () => undefined,
  checkCache: async () => false,
});

parentPort!.on("message", (packet: unknown) => {
  core.dispatchHandlers(packet, (message) => parentPort!.postMessage(message));
});

/** The same refusals as reader-network.ts, and this thread starts no thread or program at all. */
function blockNetwork(): void {
  const refuse = () => { throw new Error(networkRefusal); };
  globalThis.fetch = refuse as unknown as typeof fetch;
  for (const name of ["WebSocket", "EventSource"]) {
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
    for (const key of ["lookup", "lookupService", "resolve", "resolve4", "resolve6", "resolveAny", "resolveCname", "resolveCaa", "resolveMx", "resolveNaptr", "resolveNs", "resolvePtr", "resolveSoa", "resolveSrv", "resolveTxt", "reverse"]) target[key] = refuse;
  }
  const childProcess = require("node:child_process") as Record<string, unknown>;
  for (const key of ["spawn", "spawnSync", "exec", "execSync", "execFile", "execFileSync", "fork"]) childProcess[key] = refuse;
  (require("node:worker_threads") as Record<string, unknown>).Worker = refuse;
  syncBuiltinESMExports();
}
