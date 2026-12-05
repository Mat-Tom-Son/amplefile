/**
 * Computer Control: seeing the screen and using the mouse and keyboard, for
 * whichever harness runs a Chat.
 *
 * The tools and the native helper come from the `@injaneity/pi-computer-use`
 * package, loaded from `resources/computer-control`. This service is their one
 * owner in the host: it hands each Chat its tools, keeps the last thing learned
 * about macOS's permissions, and runs setup for the window. Setup and its
 * permission prompts never enter a turn.
 */
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { ToolDefinition } from "@earendil-works/pi-coding-agent";
import { createJiti } from "jiti";
import { computerControlSetupActions, type ComputerControlSetupAction, type ComputerControlStatus } from "../../shared/computer-control.js";

export interface ComputerControlConfiguration {
  /** The helper app macOS lists under Accessibility and Screen Recording. */
  helperAppPath: string;
  /** Machine-local state; it also keeps one profile's helper apart from another's. */
  stateRoot: string;
  /** Verifies the helper, putting it in place first when it is not there yet. */
  prepareComputerHelper?: () => Promise<void>;
  /** Replaces a helper that fails verification, after `beforeReplace` has stopped the running one. */
  repairComputerHelper?: (beforeReplace: () => Promise<void>) => Promise<void>;
}

/** A Chat's tools, and the call that ends the Chat's use of them. */
export interface ComputerControlTools { tools: ToolDefinition<any>[]; close(): Promise<void> }

export interface ComputerControl {
  /** The last check's result. Reading it never starts the helper. */
  status(): ComputerControlStatus;
  setup(action: ComputerControlSetupAction, signal?: AbortSignal): Promise<ComputerControlStatus>;
  /** `stop` ends the Chat's turn when the person takes the computer back. */
  tools(chat: { cwd: string; stop?: () => void }): Promise<ComputerControlTools>;
  /** Stops the helper if it runs. Called once the host's Chats have stopped. */
  shutdown(): Promise<void>;
}

interface NativeComputer {
  probeComputer(config: ComputerControlConfiguration, options: { launch?: boolean; signal?: AbortSignal }): Promise<ComputerControlStatus>;
  setupComputer(config: ComputerControlConfiguration, action: string, signal?: AbortSignal): Promise<ComputerControlStatus>;
  computerTools(config: ComputerControlConfiguration, chat: { cwd: string; stop?: () => void; beginObservation: () => (status: ComputerControlStatus) => void }): Promise<ComputerControlTools>;
  shutdownComputer(config: ComputerControlConfiguration): Promise<void>;
}

const jiti = createJiti(import.meta.url, { moduleCache: true });

/** Where the app keeps the code it loads as written: beside the host package's manifest. */
export function computerControlModulePath(): string {
  let dir = dirname(fileURLToPath(import.meta.url));
  while (dirname(dir) !== dir) {
    const manifest = join(dir, "package.json");
    if (existsSync(manifest)) {
      try { if (JSON.parse(readFileSync(manifest, "utf8")).name === "amplefile-desktop") return join(dir, "resources", "computer-control", "index.ts"); } catch { /* Keep walking to the host package. */ }
    }
    dir = dirname(dir);
  }
  throw new Error("Computer Control could not be located.");
}

/** Where a development run finds the helper `npm run desktop:computer-helper` built. */
export function builtComputerHelperPath(): string {
  return join(dirname(computerControlModulePath()), "..", "..", "out", "included-tools", "computer-helper", "AmpleFile Computer.app");
}

const STALE_AFTER_MS = 5 * 60_000;

export function createComputerControl(config: ComputerControlConfiguration, modulePath = computerControlModulePath()): ComputerControl {
  let native: Promise<NativeComputer> | undefined;
  const load = () => native ??= jiti.import<NativeComputer>(modulePath);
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
  const status = (): ComputerControlStatus => observed
    // macOS permissions can change outside the app, so older evidence is shown as history.
    ? { ...observed, stale: Date.now() - Date.parse(observed.checkedAt) >= STALE_AFTER_MS }
    : { state: "unknown", detail: "Check setup to verify Computer Control on this Mac.", checkedAt: new Date().toISOString() };

  return {
    status,
    async setup(action, signal) {
      if (!computerControlSetupActions.includes(action)) throw new Error("Unknown Computer Control setup action.");
      // Starting a check drops earlier evidence even if this attempt throws before it learns anything.
      const finish = beginObservation(true);
      const computer = await load();
      finish(action === "check" || action === "start-check"
        ? await computer.probeComputer(config, { launch: action === "start-check", ...(signal ? { signal } : {}) })
        : await computer.setupComputer(config, action, signal));
      return status();
    },
    async tools(chat) {
      return (await load()).computerTools(config, { ...chat, beginObservation: () => beginObservation() });
    },
    async shutdown() {
      // Nothing loaded means nothing started.
      if (native) await (await native).shutdownComputer(config);
    },
  };
}
