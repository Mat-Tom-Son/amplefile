/**
 * The index reader never uses the network (docs/index-and-recall.md): its
 * process and each of its recognition threads call this first, so `fetch`,
 * `http`, `https`, and sockets throw there whatever a library tries. It
 * imports nothing of the app's own, so a worker thread can load it directly.
 */

import { createRequire, syncBuiltinESMExports } from "node:module";

export const networkRefusal = "The index reader never uses the network.";

export function blockNetwork(): void {
  const refuse = () => { throw new Error(networkRefusal); };
  globalThis.fetch = refuse as unknown as typeof fetch;
  const require = createRequire(import.meta.url);
  for (const name of ["node:http", "node:https"]) {
    const module = require(name) as Record<string, unknown>;
    module.request = refuse;
    module.get = refuse;
  }
  const net = require("node:net") as Record<string, unknown> & { Socket: { prototype: Record<string, unknown> } };
  net.connect = refuse;
  net.createConnection = refuse;
  net.Socket.prototype.connect = refuse;
  const tls = require("node:tls") as Record<string, unknown>;
  tls.connect = refuse;
  const dns = require("node:dns") as Record<string, unknown>;
  dns.lookup = refuse;
  // Named imports of these modules (`import { request } from "node:http"`) see the change too.
  syncBuiltinESMExports();
}
