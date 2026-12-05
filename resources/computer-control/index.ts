import { createHash } from "node:crypto";
import { homedir, release } from "node:os";
import { join, resolve } from "node:path";
import type { ExtensionAPI, ToolDefinition } from "@earendil-works/pi-coding-agent";
import type { ComputerControlStatus } from "../../src/shared/computer-control.js";

export type ComputerConfig = { helperAppPath: string; stateRoot: string; prepareComputerHelper?: () => Promise<void>; repairComputerHelper?: (beforeReplace: () => Promise<void>) => Promise<void> };
export type ComputerSetupAction = "request-permissions" | "accessibility" | "screen-recording" | "recheck";

type NativeModules = {
  factory: typeof import("@injaneity/pi-computer-use/extensions/computer-use.ts").default;
  permissions: typeof import("@injaneity/pi-computer-use/src/platform/macos/permissions.ts");
  helper: typeof import("@injaneity/pi-computer-use/src/platform/macos/helper.ts");
  scheduler: InstanceType<typeof import("@injaneity/pi-computer-use/src/runtime.ts").ResourceScheduler>;
};
type HostRuntime = { config: ComputerConfig; socketPath: string; native: Promise<NativeModules>; readinessAt?: number; readinessPending?: Promise<void> };
const runtimeKey = Symbol.for("amplefile:computer-control-host:v1");
const globals = globalThis as typeof globalThis & { [runtimeKey]?: HostRuntime };

/** One immutable helper identity per host process; no Chat state or credentials live here. */
function runtime(config: ComputerConfig): HostRuntime {
  const normalized = { helperAppPath: resolve(config.helperAppPath), stateRoot: resolve(config.stateRoot) };
  const existing = globals[runtimeKey];
  if (existing) {
    if (existing.config.helperAppPath !== normalized.helperAppPath || existing.config.stateRoot !== normalized.stateRoot) {
      throw new Error("The computer helper is already configured for another AmpleFile profile in this process.");
    }
    return existing;
  }
  if (process.env.PI_CU_SOCKET_PATH) throw new Error("The computer helper cannot use an externally configured PI_CU_SOCKET_PATH.");
  // Unix sockets have a short path limit. The profile digest isolates development,
  // smoke and production without depending on the length of their state roots.
  const profile = createHash("sha256").update(normalized.stateRoot).digest("hex").slice(0, 20);
  const socketPath = join(homedir(), "Library", "Caches", "amplefile", `computer-${profile}.sock`);
  if (Buffer.byteLength(socketPath) >= 104) throw new Error("The computer helper socket path exceeds macOS's supported length.");
  for (const [key, value] of Object.entries({
    PI_COMPUTER_USE_HELPER_APP_PATH: normalized.helperAppPath,
    PI_COMPUTER_USE_OWNED_SOCKET_PATH: socketPath,
    PI_COMPUTER_USE_NO_RUNTIME_INSTALL: "1",
  })) {
    if (process.env[key] && process.env[key] !== value) throw new Error(`Conflicting computer helper configuration: ${key}.`);
  }
  Object.assign(process.env, {
    PI_COMPUTER_USE_HELPER_APP_PATH: normalized.helperAppPath,
    PI_COMPUTER_USE_OWNED_SOCKET_PATH: socketPath,
    PI_COMPUTER_USE_NO_RUNTIME_INSTALL: "1",
  });
  const native = (async () => {
    // Import only after resolving the immutable native helper configuration.
    // These modules share an import graph. Load its root first so native Pi
    // loaders never observe a partially initialized helper during setup.
    const factory = await import("@injaneity/pi-computer-use/extensions/computer-use.ts");
    const permissions = await import("@injaneity/pi-computer-use/src/platform/macos/permissions.ts");
    const helper = await import("@injaneity/pi-computer-use/src/platform/macos/helper.ts");
    const scheduling = await import("@injaneity/pi-computer-use/src/runtime.ts");
    if (helper.HELPER_APP_PATH !== normalized.helperAppPath || helper.HELPER_SOCKET_PATH !== socketPath) {
      throw new Error("The computer runtime was loaded before its helper configuration. Restart AmpleFile to use the configured helper.");
    }
    return { factory: factory.default, permissions, helper, scheduler: new scheduling.ResourceScheduler() };
  })();
  return globals[runtimeKey] = { config: normalized, socketPath, native };
}

/** Only the helper's actual Accessibility and capture checks establish readiness. */
function computerStatus(result: Record<string, any>): ComputerControlStatus {
  return { checkedAt: new Date().toISOString(),
    state: result.status === "ready" ? "ready" : result.status === "not_running" ? "unknown" : result.status === "unavailable" || result.status === "error" ? "unavailable" : "setup_required",
    detail: result.status === "not_running" ? "The computer helper is idle. It starts when you use Computer Control; an idle helper is not a lost connection." : result.reason ?? (result.status === "ready" ? "Computer control is ready." : "Allow AmpleFile Computer in Accessibility and Screen Recording."),
    // screenRecordingAllowed is macOS's answer; screenRecording is whether the running helper can capture,
    // which needs a helper restart after the person allows it.
    facts: { accessibility: result.accessibility === true, screenRecording: result.screenRecording === true,
      ...(result.screenRecordingPreflight !== undefined ? { screenRecordingAllowed: result.screenRecordingPreflight === true } : {}),
      ...(result.supportedOS === false ? { supportedOS: false } : {}),
      ...(result.helper?.bundleId ? { helper: String(result.helper.bundleId) } : {}), ...(result.helper?.appPath ? { path: String(result.helper.appPath) } : {}) },
  };
}

export async function probeComputer(config: ComputerConfig, options: { launch?: boolean; signal?: AbortSignal } = {}): Promise<ComputerControlStatus> {
  options.signal?.throwIfAborted();
  // A deliberate start verifies/materializes the immutable helper but never
  // repairs it or disposes peer sessions. Repair remains a separate setup act.
  if (options.launch && supportsComputerControl()) await config.prepareComputerHelper?.();
  options.signal?.throwIfAborted();
  const { permissions } = await runtime(config).native;
  return computerStatus(await permissions.probeMacosComputerUse(options));
}

export async function setupComputer(config: ComputerConfig, action: ComputerSetupAction, signal?: AbortSignal): Promise<ComputerControlStatus> {
  signal?.throwIfAborted();
  if (supportsComputerControl()) await prepareForSetup(config, signal);
  signal?.throwIfAborted();
  const { permissions } = await runtime(config).native;
  return computerStatus(supportsComputerControl() ? await permissions.setupMacosComputerUse(action, signal) : await permissions.probeMacosComputerUse({ signal }));
}

async function prepareForSetup(config: ComputerConfig, signal?: AbortSignal) {
  if (!config.repairComputerHelper) { await config.prepareComputerHelper?.(); return; }
  // These exported setup functions are called by the trusted host under its
  // global capability mutation fence. Native model tools receive no repair callback.
  await config.repairComputerHelper(async () => {
    signal?.throwIfAborted();
    const { helper } = await runtime(config).native;
    try {
      await helper.macosHelper.daemonCommand("shutdown", {}, 2_000, signal);
      // The native shutdown acknowledgement precedes its scheduled exit by 200ms.
      await new Promise(resolve => setTimeout(resolve, 300));
    } catch (error) {
      if (!/ENOENT|ECONNREFUSED/.test(String((error as Error).message))) throw new Error("Quit AmpleFile and reopen it before repairing the computer helper.");
    }
    signal?.throwIfAborted();
  });
}

/** Called after host sessions stop. Never launches a helper just to shut it down. */
export async function shutdownComputer(config: ComputerConfig): Promise<void> {
  if (!globals[runtimeKey]) return;
  const { helper, scheduler } = await runtime(config).native;
  await globals[runtimeKey]?.readinessPending;
  await scheduler.close();
  try {
    await helper.macosHelper.daemonCommand("shutdown", {}, 2_000);
  } catch {
    // A helper that has never started or already quit has nothing to shut down.
  }
}

/** What one Chat gives Computer Control. */
export interface ComputerChat {
  /** The Chat's folder, where the tools read their configuration. */
  cwd: string;
  /** Starts a readiness check and returns what records its result. */
  beginObservation?: () => (status: ComputerControlStatus) => void;
  /** Stops the Chat's turn when the person takes the computer back. */
  stop?: () => void;
}

/**
 * Computer Control's tools for one Chat, for whichever harness runs it. Each Chat
 * owns its observations, handles and cancellation; only the scheduling of the one
 * physical computer is shared. `close` ends the Chat's use of them.
 */
export async function computerTools(config: ComputerConfig, chat: ComputerChat): Promise<{ tools: ToolDefinition<any>[]; close(): Promise<void> }> {
  const host = runtime(config);
  const native = await host.native;
  async function observeReadiness(signal?: AbortSignal, force = false) {
    if (!chat.beginObservation || signal?.aborted) return;
    if (host.readinessPending) return host.readinessPending;
    if (!force && host.readinessAt !== undefined && Date.now() - host.readinessAt < 30_000) return;
    const finish = chat.beginObservation();
    host.readinessPending = (async () => {
      try {
        // Execution has already used the helper. Observe its real permissions,
        // without launching it or prompting merely to refresh the UI.
        const result = await native.permissions.probeMacosComputerUse({ launch: false, signal });
        if (!signal?.aborted) { finish(computerStatus(result)); host.readinessAt = Date.now(); }
      } catch { /* Readiness evidence must never change the tool's result. */ }
      finally { host.readinessPending = undefined; }
    })();
    return host.readinessPending;
  }
  const tools: ToolDefinition<any>[] = [];
  const closing: Array<() => Promise<void> | void> = [];
  // The tools never ask the person anything: setup is the window's, not a turn's.
  const context = { cwd: chat.cwd, hasUI: false, abort: () => chat.stop?.() };
  // The Extension is written for a Pi session. Only its tools and its ending are taken from it.
  const api = {
    registerTool(tool: ToolDefinition<any>) {
      tools.push({ ...tool, execute: async (id: string, params: unknown, signal?: AbortSignal, onUpdate?: unknown) => {
        if (!supportsComputerControl()) return {
          isError: true,
          content: [{ type: "text" as const, text: "Computer Control requires macOS 14 or later." }],
          details: { error: "unsupported_platform", supportedOS: false },
        };
        signal?.throwIfAborted();
        try { await config.prepareComputerHelper?.(); }
        catch (error) {
          if (!signal?.aborted) chat.beginObservation?.()({ state: "unavailable", checkedAt: new Date().toISOString(), detail: "The computer helper could not be verified. Open Settings → Computer Control to repair it." });
          throw error;
        }
        signal?.throwIfAborted();
        let failed = false;
        try { return await (tool.execute as Function)(id, params, signal, onUpdate, context); }
        catch (error) { failed = true; throw error; }
        finally { void observeReadiness(signal, failed); }
      } } as ToolDefinition<any>);
    },
    registerCommand() {},
    on(event: string, handler: () => Promise<void> | void) { if (event === "session_shutdown") closing.push(handler); },
  };
  native.factory(api as unknown as ExtensionAPI, {
    scheduler: native.scheduler,
    setupOnStart: false,
    restoreObservations: false,
    requireExplicitRoot: true,
    enableCdp: false,
    browserTools: false,
    interactiveSetup: false,
  });
  return { tools, close: async () => { for (const end of closing) await end(); } };
}

function supportsComputerControl(): boolean {
  return process.platform === "darwin" && Number.parseInt(release(), 10) >= 23;
}
