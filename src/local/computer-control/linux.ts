/** Native Linux Computer Control. The engine and each Chat use the same tools and observation checks as on macOS. */
import { createHash } from "node:crypto";
import { readFile, stat } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import type { ComputerControlStatus } from "../../shared/computer-control.js";
import type { ComputerControlConfiguration, NativeComputer } from "./index.js";
import { parseRoot } from "./helper.js";
import { LinuxHelperClient } from "./linux-transport.js";
import { parseLookResponse } from "./outline.js";
import { createComputerSession, type ComputerSessionHelper } from "./session.js";
import { SharedScreenTools } from "./shared-screen.js";
import { ResourceScheduler } from "./state.js";
import { sessionTools } from "./tools.js";
import type { HelperActResult } from "./types.js";

interface Diagnostics {
  protocolVersion: number; architectureVersion: number; invariants: string[]; pid: number;
  sessionType: string; accessibility: boolean; screenRecording: boolean;
}
const invariants = ["state-scoped-observations", "bounded-observation-history", "multi-root-forest",
  "progressive-disclosure", "atomic-physical-input", "concurrent-requests", "transactional-batching"];

let activeHost: { helperPath: string; stateRoot: string; native: NativeComputer; references: number; closing?: boolean } | undefined;

/** All Chats in a host share the native process and the physical-input scheduler. */
export function linuxNativeComputer(config: ComputerControlConfiguration): NativeComputer {
  const helperPath = resolve(config.helperAppPath), stateRoot = resolve(config.stateRoot);
  if (activeHost && (activeHost.helperPath !== helperPath || activeHost.stateRoot !== stateRoot)) {
    throw new Error("The computer helper is already configured for another AmpleFile profile in this process.");
  }
  const host = activeHost ??= { helperPath, stateRoot, native: createLinuxComputer(config), references: 0 };
  if (host.closing) throw new Error("The Linux computer helper is stopping.");
  host.references++;
  let closed = false;
  return {
    ...host.native,
    async shutdown() {
      if (closed) return;
      closed = true;
      if (--host.references === 0) {
        host.closing = true;
        try { await host.native.shutdown(); } finally { if (activeHost === host) activeHost = undefined; }
      }
    },
  };
}

function createLinuxComputer(config: ComputerControlConfiguration): NativeComputer {
  const path = config.helperAppPath;
  const client = new LinuxHelperClient(path);
  const scheduler = new ResourceScheduler();
  async function verify() {
    const source = JSON.parse(await readFile(join(dirname(path), "source.json"), "utf8"));
    if (source.schema !== "amplefile.computer-helper-source.v1" || source.target !== "x86_64-unknown-linux-gnu"
      || source.protocolVersion !== 4 || source.binarySha256 !== createHash("sha256").update(await readFile(path)).digest("hex")
      || !((await stat(path)).mode & 0o111)) throw new Error("The Linux Computer Control helper changed. Reinstall AmpleFile.");
  }
  async function diagnostics(signal?: AbortSignal) {
    await verify();
    const result = await client.command<Diagnostics>("diagnostics", {}, { signal, timeoutMs: 10_000 });
    if (result.protocolVersion !== 4 || result.architectureVersion !== 1 || !invariants.every(value => result.invariants?.includes(value))) {
      throw new Error("The Linux Computer Control helper does not match this version of AmpleFile.");
    }
    return result;
  }
  async function probe(signal?: AbortSignal): Promise<ComputerControlStatus> {
    try {
      const facts = await diagnostics(signal);
      return { state: facts.accessibility ? "ready" : "setup_required", checkedAt: new Date().toISOString(),
        detail: facts.accessibility ? "Linux accessibility is ready." : "Enable accessibility in your desktop session and check again.",
        facts: { supportedOS: true, accessibility: facts.accessibility, screenRecording: facts.screenRecording,
          sessionType: facts.sessionType, platform: "linux" } };
    } catch (error) {
      signal?.throwIfAborted();
      return { state: "unavailable", detail: error instanceof Error ? error.message : String(error), checkedAt: new Date().toISOString() };
    }
  }
  const helper: ComputerSessionHelper = {
    ensureProtocol: diagnostics, checkPermissions: diagnostics,
    async listRoots(query, signal) {
      const result = await client.command<{ roots: unknown[] }>("listRoots", query, { signal });
      return result.roots.map(parseRoot);
    },
    async listApps(signal) {
      const roots = await this.listRoots({}, signal);
      return [...new Map(roots.flatMap(root => root.pid ? [[root.pid, { pid: root.pid, appName: root.appName || "Unknown", bundleId: root.bundleId }] as const] : [])).values()];
    },
    async look({ target, ...request }, options) {
      return parseLookResponse(await client.command("look", { ...target, ...request }, options));
    },
    async act(request, options) {
      const args = "focus" in request.target ? { ...request, target: request.target.focus, params: { ...request.params, preserveFocus: true } } : request;
      const result = await client.command<HelperActResult>("act", args, options);
      if (!result || !["worked", "didnt", "unknown"].includes(result.outcome)) throw new Error("The computer helper returned no action outcome.");
      return result;
    },
    readText: (request, options) => client.command("atspiReadText", { ...request }, options),
    waitFor: (request, options) => client.command("atspiWaitFor", { ...request }, options),
  };
  return {
    probe, async setup(action, signal) {
      if (action !== "recheck") throw new Error("Open Computer Control to check Linux accessibility or share the desktop.");
      await client.dispose();
      return probe(signal);
    },
    tools(chat) {
      const session = createComputerSession(helper, scheduler, { linuxAccessibility: true, onHumanTakeover: chat.stop });
      const screens = chat.sharedScreens && new SharedScreenTools(chat.sharedScreens, scheduler);
      const tools = sessionTools({
        execute: (name, params, signal) => screens
          ? screens.execute(name, params, signal, next => session.execute(name, params, next))
          : session.execute(name, params, signal),
        close: () => session.close(),
      }, Boolean(screens));
      return { tools, close: async () => { await screens?.close(); await session.close(); } };
    },
    async shutdown() { await scheduler.close(); await client.dispose(); },
  };
}
