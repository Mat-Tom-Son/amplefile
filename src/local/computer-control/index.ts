/**
 * Computer Control: seeing the screen and using the mouse and keyboard, for
 * whichever harness runs a Chat.
 *
 * This service is the host's one owner of it: it hands each Chat its tools,
 * keeps the last thing learned about macOS's permissions, and runs setup for
 * the window. Setup and its permission prompts never enter a turn. The tools
 * talk to AmpleFile Computer, the helper app built from native/computer-control.
 *
 * Adapted from @injaneity/pi-computer-use 0.5.1
 * (https://github.com/injaneity/pi-computer-use), MIT License; see LICENSE here.
 */
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import type { ComputerSessionService } from "../agent/computer-session.js";
import type { ComputerHostFacilities } from "../../shared/computer-session.js";
import { linuxNativeComputer } from "./linux.js";
import type { HostTool } from "../engine/host-tools.js";
import { computerControlSetupActions, type ComputerControlSetupAction, type ComputerControlStatus } from "../../shared/computer-control.js";
import { ComputerHelper, HelperTransportError, supportsComputerControl } from "./helper.js";
import { createComputerSession } from "./session.js";
import { ResourceScheduler } from "./state.js";
import { sessionTools } from "./tools.js";

export interface ComputerControlConfiguration {
  /** The helper app macOS lists under Accessibility and Screen Recording. */
  helperAppPath: string;
  /** Machine-local state; it also keeps one profile's helper apart from another's. */
  stateRoot: string;
  computerSession?: ComputerSessionService;
  /** Verifies the helper, putting it in place first when it is not there yet. */
  prepareComputerHelper?: () => Promise<void>;
  /** Replaces a helper that fails verification, after `beforeReplace` has stopped the running one. */
  repairComputerHelper?: (beforeReplace: () => Promise<void>) => Promise<void>;
}

/** A Chat's tools, and the call that ends the Chat's use of them. */
export interface ComputerControlTools { tools: HostTool[]; close(): Promise<void> }

/** What one Chat gives Computer Control. */
export interface ComputerChat {
  cwd: string;
  sharedScreens?: ComputerHostFacilities;
  /** Ends the Chat's turn when the person takes the computer back. */
  stop?: () => void;
}

export interface ComputerControl {
  sharing?: ComputerSessionService;
  /** The last check's result. Reading it never starts the helper. */
  status(): ComputerControlStatus;
  setup(action: ComputerControlSetupAction, signal?: AbortSignal): Promise<ComputerControlStatus>;
  tools(chat: ComputerChat): Promise<ComputerControlTools>;
  /** Stops the helper if it runs. Called once the host's Chats have stopped. */
  shutdown(): Promise<void>;
}

/** The computer itself: what the service asks of the helper. Tests stand in for it. */
export interface NativeComputer {
  probe(signal?: AbortSignal): Promise<ComputerControlStatus>;
  setup(action: Exclude<ComputerControlSetupAction, "check">, signal?: AbortSignal): Promise<ComputerControlStatus>;
  /** `observe` starts a readiness check and returns what records its result. */
  tools(chat: ComputerChat & { observe: () => (status: ComputerControlStatus) => void }): ComputerControlTools;
  shutdown(): Promise<void>;
}

/** Where a development run finds the helper `npm run desktop:computer-helper` built. */
export function builtComputerHelperPath(): string {
  for (let dir = dirname(fileURLToPath(import.meta.url)); dirname(dir) !== dir; dir = dirname(dir)) {
    const manifest = join(dir, "package.json");
    if (!existsSync(manifest)) continue;
    try {
      if (JSON.parse(readFileSync(manifest, "utf8")).name === "amplefile-desktop") return process.platform === "linux" ? join(dir, "out", "included-tools", "computer-helper", "linux-bridge") : join(dir, "out", "computer-helper", "AmpleFile Computer.app");
    } catch { /* Keep walking to the host package. */ }
  }
  throw new Error("The AmpleFile checkout could not be located.");
}

const STALE_AFTER_MS = 5 * 60_000;
const READINESS_REFRESH_MS = 30_000;

export function createComputerControl(config: ComputerControlConfiguration, injected?: NativeComputer): ComputerControl {
  // Nothing touches the helper until a check or a Chat asks for the computer.
  let native = injected;
  let started = false;
  const computer = () => { started = true; return native ??= process.platform === "linux" ? linuxNativeComputer(config) : nativeComputer(config); };
  // A later check always wins: each one takes a number before its native work starts.
  let revision = 0;
  let observed: ComputerControlStatus | undefined;
  const beginObservation = (invalidate = false) => {
    const mine = ++revision;
    if (invalidate) observed = undefined;
    return (status: ComputerControlStatus) => {
      if (mine === revision) observed = { ...status, checkedAt: new Date().toISOString() };
    };
  };
  const status = (): ComputerControlStatus => {
    // macOS permissions can change outside the app, so older evidence is shown as history.
    if (observed) return { ...observed, stale: Date.now() - Date.parse(observed.checkedAt) >= STALE_AFTER_MS };
    const supportedOS = process.platform === "linux" || supportsComputerControl();
    return {
      state: supportedOS ? "unknown" : "unavailable",
      detail: process.platform === "linux" ? "Check Linux accessibility in this desktop session." : supportedOS ? "Check setup to verify Computer Control on this Mac." : "Computer Control requires macOS 14 or later.",
      checkedAt: new Date().toISOString(),
      facts: { supportedOS },
    };
  };

  return {
    sharing: config.computerSession,
    status,
    async setup(action, signal) {
      if (!computerControlSetupActions.includes(action)) throw new Error("Unknown Computer Control setup action.");
      // Starting a check drops earlier evidence even if this attempt throws before it learns anything.
      const finish = beginObservation(true);
      finish(action === "check"
        ? await computer().probe(signal)
        : await computer().setup(action, signal));
      return status();
    },
    async tools(chat) {
      return computer().tools({ ...chat, observe: () => beginObservation() });
    },
    async shutdown() {
      // Nothing asked of the computer means nothing started.
      try { if (started) await native?.shutdown(); } finally { await config.computerSession?.close(); }
    },
  };
}

/** One helper per host process: a second profile in the same process is refused. */
let processHelper: { appPath: string; stateRoot: string; helper: ComputerHelper } | undefined;

function helperFor(config: ComputerControlConfiguration): ComputerHelper {
  const appPath = resolve(config.helperAppPath), stateRoot = resolve(config.stateRoot);
  if (processHelper) {
    if (processHelper.appPath !== appPath || processHelper.stateRoot !== stateRoot) throw new Error("The computer helper is already configured for another AmpleFile profile in this process.");
    return processHelper.helper;
  }
  // Unix socket paths are short. The profile digest keeps development, smoke and
  // production apart without depending on the length of their state roots.
  const profile = createHash("sha256").update(stateRoot).digest("hex").slice(0, 20);
  const socketPath = join(homedir(), "Library", "Caches", "amplefile", `computer-${profile}.sock`);
  if (Buffer.byteLength(socketPath) >= 104) throw new Error("The computer helper socket path exceeds macOS's supported length.");
  processHelper = { appPath, stateRoot, helper: new ComputerHelper(appPath, socketPath) };
  return processHelper.helper;
}

function nativeComputer(config: ComputerControlConfiguration): NativeComputer {
  const helper = helperFor(config);
  // One physical computer: every Chat's live work is ordered through one scheduler.
  const scheduler = new ResourceScheduler();
  let readinessAt: number | undefined;
  let readinessPending: Promise<void> | undefined;

  /** After a tool used the helper, refresh the window's status from the helper's real permissions, without starting it or asking. */
  function observeReadiness(observe: () => (status: ComputerControlStatus) => void, signal: AbortSignal, force: boolean): Promise<void> | undefined {
    if (signal.aborted) return undefined;
    if (readinessPending) return readinessPending;
    if (!force && readinessAt !== undefined && Date.now() - readinessAt < READINESS_REFRESH_MS) return undefined;
    const finish = observe();
    readinessPending = (async () => {
      try {
        const result = await helper.probe(signal);
        if (!signal.aborted) { finish(result); readinessAt = Date.now(); }
      } catch { /* Readiness evidence never changes a tool's result. */ }
      finally { readinessPending = undefined; }
    })();
    return readinessPending;
  }

  return {
    probe: signal => helper.probe(signal),
    async setup(action, signal) {
      signal?.throwIfAborted();
      if (supportsComputerControl()) {
        if (config.repairComputerHelper) {
          // The trusted host runs setup under its own fence; a Chat's tools never get the repair callback.
          await config.repairComputerHelper(async () => {
            try { await helper.shutdown(signal); }
            catch (error) {
              signal?.throwIfAborted();
              if (!(error instanceof HelperTransportError)) throw new Error("Quit AmpleFile and reopen it before repairing the computer helper.");
            }
          });
        } else await config.prepareComputerHelper?.();
      }
      signal?.throwIfAborted();
      return await helper.setup(action, signal);
    },
    tools(chat) {
      const session = createComputerSession(helper, scheduler, { ...(chat.stop ? { onHumanTakeover: chat.stop } : {}) });
      const tools = sessionTools(session).map((tool): HostTool => ({
        ...tool,
        async execute(params, context) {
          if (!supportsComputerControl()) {
            return { isError: true, content: [{ type: "text", text: "Computer Control requires macOS 14 or later." }], details: { error: "unsupported_platform", supportedOS: false } };
          }
          context.signal.throwIfAborted();
          try { await config.prepareComputerHelper?.(); }
          catch (error) {
            if (!context.signal.aborted) chat.observe()({ state: "unavailable", checkedAt: new Date().toISOString(), detail: "The computer helper could not be verified. Open Settings → Computer Control to repair it." });
            throw error;
          }
          context.signal.throwIfAborted();
          let failed = false;
          try { return await tool.execute(params, context); }
          catch (error) { failed = true; throw error; }
          finally { void observeReadiness(chat.observe, context.signal, failed); }
        },
      }));
      return { tools, close: () => session.close() };
    },
    async shutdown() {
      // Called after the host's Chats have stopped.
      await readinessPending;
      await scheduler.close();
      await helper.shutdown().catch(() => undefined);
    },
  };
}
