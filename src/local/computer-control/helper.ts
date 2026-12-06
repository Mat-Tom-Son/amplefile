/**
 * AmpleFile Computer: the helper app macOS lists under Accessibility and Screen
 * Recording. It runs as a daemon serving one Unix socket; each request is one
 * JSON line in and one JSON line out. Sources: native/computer-control.
 */
import { execFile } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import { constants as fsConstants } from "node:fs";
import { access, lstat, mkdir, readdir, readFile, realpath } from "node:fs/promises";
import net from "node:net";
import { release } from "node:os";
import path from "node:path";
import { promisify } from "node:util";
import type { ComputerControlStatus } from "../../shared/computer-control.js";
import { parseLookResponse, type LookResponse } from "./outline.js";
import {
  toFiniteNumber, toOptionalString,
  type ActRequest, type HelperActResult, type HelperApp, type HelperRoot, type PermissionStatus, type ReadTextResponse, type RootKind, type WaitForRequest, type WaitForResponse, type WindowRequest,
} from "./types.js";

const run = promisify(execFile);
const COMMAND_TIMEOUT_MS = 15_000;
/** The request protocol the in-repo helper speaks; scripts/build-computer-helper.mjs records it too. */
export const HELPER_PROTOCOL_VERSION = 7;
/** Requests whose effect may already have happened when the reply is lost. */
const EFFECTS = new Set(["act"]);

export class HelperTransportError extends Error {
  override name = "HelperTransportError";
}

export class HelperCommandError extends Error {
  override name = "HelperCommandError";
  constructor(message: string, readonly code?: string) { super(message); }
}

export interface HelperDiagnostics {
  protocolVersion: number;
  pid: number;
  executablePath?: string;
}

/** macOS 14 or later, where the helper's capture and Accessibility code runs. */
export function supportsComputerControl(): boolean {
  return process.platform === "darwin" && Number.parseInt(release(), 10) >= 23;
}

export class ComputerHelper {
  readonly executablePath: string;

  constructor(readonly appPath: string, readonly socketPath: string) {
    this.executablePath = path.join(appPath, "Contents", "MacOS", "bridge");
  }

  /** One request over the socket. Never retries: an effect whose reply is lost is reported as uncertain. */
  async daemonCommand<T>(cmd: string, args: object, timeoutMs: number, signal?: AbortSignal): Promise<T> {
    signal?.throwIfAborted();
    return await new Promise<T>((resolve, reject) => {
      const id = randomUUID();
      const socket = net.createConnection(this.socketPath);
      let buffer = "";
      let settled = false;
      let dispatched = false;
      const cleanup = () => { clearTimeout(timer); signal?.removeEventListener("abort", onAbort); };
      const fail = (error: Error) => {
        if (settled) return;
        settled = true;
        cleanup();
        // The helper checks for a closed peer before each effect, but a dispatched
        // effect can already have happened. Cancellation never becomes a retry.
        socket.destroy();
        if (dispatched && EFFECTS.has(cmd)) {
          void this.awaitRequestCompletion(id).finally(() => reject(new HelperCommandError(`${error.message} The computer operation's outcome is uncertain. Observe before continuing; do not automatically repeat it.`, "interrupted_unknown")));
        } else reject(error);
      };
      const timer = setTimeout(() => fail(new HelperTransportError(`The computer helper did not answer '${cmd}' within ${timeoutMs}ms.`)), timeoutMs);
      const onAbort = () => fail(new Error("Operation aborted."));
      signal?.addEventListener("abort", onAbort, { once: true });
      socket.setEncoding("utf8");
      socket.on("connect", () => {
        if (settled || signal?.aborted) { onAbort(); return; }
        dispatched = true;
        socket.write(`${JSON.stringify({ id, cmd, ...args })}\n`);
      });
      socket.on("data", (chunk: string) => {
        if (settled) return;
        buffer += chunk;
        if (Buffer.byteLength(buffer) > 16 * 1024 * 1024) { fail(new HelperTransportError("The computer helper's answer exceeded 16 MiB.")); return; }
        const newline = buffer.indexOf("\n");
        if (newline < 0) return;
        try {
          const parsed = JSON.parse(buffer.slice(0, newline));
          if (parsed.id !== id) throw new HelperTransportError("The computer helper's answer did not match its request.");
          settled = true;
          cleanup();
          socket.end();
          if (parsed.ok === true) resolve(parsed.result as T);
          else reject(new HelperCommandError(parsed?.error?.message ?? `The computer helper could not do '${cmd}'.`, parsed?.error?.code));
        } catch (error) { fail(error instanceof Error ? error : new Error(String(error))); }
      });
      socket.on("error", (error) => fail(new HelperTransportError(error.message)));
      socket.on("end", () => { if (!settled) fail(new HelperTransportError(`The computer helper disconnected during '${cmd}'.`)); });
    });
  }

  /** After a lost reply, waits briefly for the helper to finish the request so its effects are in place before anyone observes. */
  private async awaitRequestCompletion(id: string): Promise<void> {
    const deadline = Date.now() + 2_000;
    while (Date.now() < deadline) {
      try {
        const result = await this.daemonCommand<{ recentCompletedRequestIds?: string[] }>("diagnostics", {}, 250);
        if (result.recentCompletedRequestIds?.includes(id)) return;
      } catch { return; }
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
  }

  /** Starts the helper when it is not answering. Only this read-only preflight recovers; an effect never replays. */
  async ensureDaemon(signal?: AbortSignal): Promise<void> {
    if (await this.answers(signal)) return;
    if (!await isExecutable(this.executablePath)) throw new Error(`The computer helper is missing at ${this.appPath}. Reinstall AmpleFile.`);
    await mkdir(path.dirname(this.socketPath), { recursive: true });
    // Open this exact bundle so no other copy with the same bundle id can win LaunchServices' choice.
    await run("open", ["-n", "-g", this.appPath, "--args", "serve", "--socket", this.socketPath], { timeout: COMMAND_TIMEOUT_MS, ...(signal ? { signal } : {}) }).catch(() => signal?.throwIfAborted());
    for (let attempt = 0; attempt < 30; attempt += 1) {
      if (await this.answers(signal)) return;
      await sleep(100, signal);
    }
    throw new HelperTransportError(`The computer helper did not start. Helper: ${this.appPath}`);
  }

  private async answers(signal?: AbortSignal): Promise<boolean> {
    try {
      await this.daemonCommand("diagnostics", {}, 1_000, signal);
      return true;
    } catch (error) {
      signal?.throwIfAborted();
      if (error instanceof HelperTransportError) return false;
      throw error;
    }
  }

  /** A request to a running helper, starting it first when it is not answering. */
  async command<T>(cmd: string, args: object = {}, options: { timeoutMs?: number; signal?: AbortSignal } = {}): Promise<T> {
    await this.ensureDaemon(options.signal);
    return await this.daemonCommand<T>(cmd, args, options.timeoutMs ?? COMMAND_TIMEOUT_MS, options.signal);
  }

  /** Quits and relaunches the helper: macOS answers permission questions per process, so a new grant needs a new process. */
  async restart(signal?: AbortSignal): Promise<void> {
    await this.shutdown(signal);
    await sleep(400, signal);
    await this.ensureDaemon(signal);
  }

  /** Asks a running helper to quit. Never launches one just to stop it. */
  async shutdown(signal?: AbortSignal): Promise<void> {
    try {
      await this.daemonCommand("shutdown", {}, 2_000, signal);
      // The helper acknowledges first and exits 200ms later.
      await sleep(300, signal);
    } catch (error) {
      signal?.throwIfAborted();
      if (!(error instanceof HelperTransportError)) throw error;
    }
  }

  async diagnostics(signal?: AbortSignal): Promise<HelperDiagnostics> {
    const result = await this.command<any>("diagnostics", {}, { ...(signal ? { signal } : {}) });
    return {
      protocolVersion: Math.trunc(toFiniteNumber(result?.protocolVersion, 0)),
      pid: Math.trunc(toFiniteNumber(result?.pid, 0)),
      ...(toOptionalString(result?.executablePath) ? { executablePath: result.executablePath } : {}),
    };
  }

  /** The running helper must be this app's helper speaking this protocol; a stale one is relaunched once. */
  async ensureProtocol(signal?: AbortSignal): Promise<HelperDiagnostics> {
    let diagnostics = await this.diagnostics(signal);
    if (await this.isThisHelper(diagnostics, signal)) return diagnostics;
    await this.restart(signal);
    diagnostics = await this.diagnostics(signal);
    if (!await this.isThisHelper(diagnostics, signal)) {
      throw new Error(`The running computer helper does not match this application (protocol ${diagnostics.protocolVersion}, ${diagnostics.executablePath ?? "unknown executable"}). Reinstall AmpleFile.`);
    }
    return diagnostics;
  }

  private async isThisHelper(diagnostics: HelperDiagnostics, signal?: AbortSignal): Promise<boolean> {
    return diagnostics.protocolVersion === HELPER_PROTOCOL_VERSION && Boolean(diagnostics.executablePath)
      && await verifyHelperExecutable(diagnostics.executablePath!, this.executablePath, signal);
  }

  async checkPermissions(signal?: AbortSignal): Promise<PermissionStatus> {
    const result = await this.command<any>("checkPermissions", {}, { ...(signal ? { signal } : {}) });
    return { accessibility: result?.accessibility === true, screenRecording: result?.screenRecordingCapturable === true };
  }

  /**
   * What the window shows. A plain check asks only a helper that is already
   * running; `launch` starts it first. Neither asks macOS for anything.
   */
  async probe(options: { launch?: boolean; signal?: AbortSignal } = {}): Promise<ComputerControlStatus> {
    const checkedAt = new Date().toISOString();
    if (!supportsComputerControl()) {
      return { state: "unavailable", checkedAt, detail: "Computer Control requires macOS 14 or later.", facts: { accessibility: false, screenRecording: false, supportedOS: false } };
    }
    let connected = false;
    try {
      if (options.launch) await this.ensureProtocol(options.signal);
      const diagnostics = await this.daemonCommand<any>("diagnostics", {}, 1_000, options.signal);
      connected = true;
      if (!await this.isThisHelper({ protocolVersion: diagnostics.protocolVersion, pid: diagnostics.pid, executablePath: toOptionalString(diagnostics.executablePath) }, options.signal)) {
        throw new Error("The running computer helper does not match this application. Check setup again while no Chat is working.");
      }
      const permissions = await this.daemonCommand<any>("checkPermissions", {}, 6_000, options.signal);
      const ready = permissions.accessibility === true && permissions.screenRecordingCapturable === true;
      return {
        state: ready ? "ready" : "setup_required", checkedAt,
        detail: ready ? "Computer Control is ready." : "Allow AmpleFile Computer in Accessibility and Screen Recording.",
        // screenRecordingAllowed is macOS's answer; screenRecording is whether the running helper
        // can capture, which needs a helper restart after the person allows it.
        facts: {
          accessibility: permissions.accessibility === true,
          screenRecording: permissions.screenRecordingCapturable === true,
          screenRecordingAllowed: permissions.screenRecordingPreflight === true,
          ...(toOptionalString(permissions.source?.bundleId) ? { helper: permissions.source.bundleId } : {}),
          path: this.appPath,
        },
      };
    } catch (error) {
      if (options.signal?.aborted) throw error;
      const idle = !options.launch && !connected;
      return {
        state: idle ? "unknown" : "unavailable", checkedAt,
        detail: idle ? "The computer helper is idle. It starts when you use Computer Control; an idle helper is not a lost connection." : error instanceof Error ? error.message : String(error),
        facts: { accessibility: false, screenRecording: false, path: this.appPath },
      };
    }
  }

  /** A setup step the window asked for: ask macOS for both permissions, open one Settings pane, or restart the helper. */
  async setup(action: "request-permissions" | "accessibility" | "screen-recording" | "recheck", signal?: AbortSignal): Promise<ComputerControlStatus> {
    if (!supportsComputerControl()) return await this.probe({ ...(signal ? { signal } : {}) });
    await this.ensureProtocol(signal);
    const options = { ...(signal ? { signal } : {}) };
    // Asking for Accessibility and attempting a capture lists the helper in both Settings panes.
    if (action === "request-permissions") await this.command("registerPermissions", {}, options);
    else if (action === "accessibility") await this.command("openPermissionPane", { kind: "accessibility" }, options);
    else if (action === "screen-recording") await this.command("openPermissionPane", { kind: "screenRecording" }, options);
    else await this.restart(signal);
    return await this.probe(options);
  }

  async listApps(signal?: AbortSignal): Promise<HelperApp[]> {
    const result = await this.command<any>("listApps", {}, { ...(signal ? { signal } : {}) });
    const apps: unknown[] = Array.isArray(result) ? result : Array.isArray(result?.apps) ? result.apps : [];
    return apps.flatMap((raw: any) => {
      const pid = Math.trunc(toFiniteNumber(raw?.pid, NaN));
      return Number.isFinite(pid) && pid > 0 ? [{ appName: toOptionalString(raw?.appName) ?? "Unknown App", bundleId: toOptionalString(raw?.bundleId), pid }] : [];
    });
  }

  async listRoots(query: { pid?: number }, signal?: AbortSignal): Promise<HelperRoot[]> {
    const result = await this.command<any>("listRoots", query.pid !== undefined ? { pid: query.pid } : {}, { ...(signal ? { signal } : {}) });
    const roots: unknown[] = Array.isArray(result) ? result : Array.isArray(result?.roots) ? result.roots : [];
    return roots.map(parseRoot);
  }

  async look(request: { target: WindowRequest; baseLookId?: string; readText: "auto" | "always" | "never"; scopeRef?: string; maxDimension: number; includeImage: boolean }, options: { timeoutMs: number; signal?: AbortSignal }): Promise<LookResponse> {
    return parseLookResponse(await this.command("look", {
      baseLookId: request.baseLookId,
      windowId: request.target.windowId,
      windowRef: request.target.windowRef,
      maxDimension: request.maxDimension,
      readText: request.readText,
      scopeRef: request.scopeRef,
      includeImage: request.includeImage,
    }, options));
  }

  async act(request: ActRequest, options: { timeoutMs: number; signal?: AbortSignal }): Promise<HelperActResult> {
    // Typing into the focus a click established keeps that focus instead of clicking again.
    const wire = "focus" in request.target ? { ...request, target: request.target.focus, params: { ...request.params, preserveFocus: true } } : request;
    const result = await this.command<HelperActResult>("act", wire, options);
    if (!result || !["worked", "didnt", "unknown"].includes(result.outcome)) throw new Error("The computer helper answered an action without an outcome.");
    return result;
  }

  async readText(request: { lookId: string; elementRef: string; offset: number; limit: number }, options: { timeoutMs: number; signal?: AbortSignal }): Promise<ReadTextResponse> {
    return await this.command("axReadText", request, options);
  }

  async waitFor(request: WaitForRequest, options: { timeoutMs: number; signal?: AbortSignal }): Promise<WaitForResponse> {
    return await this.command("axWaitFor", request, options);
  }
}

function parseRoot(raw: any): HelperRoot {
  const frame = raw?.framePoints ?? {};
  const kinds: RootKind[] = ["window", "menu", "sheet", "popover", "dialog"];
  return {
    kind: kinds.includes(raw?.kind) ? raw.kind : "window",
    rootRef: toOptionalString(raw?.rootRef ?? raw?.windowRef),
    windowRef: toOptionalString(raw?.windowRef ?? raw?.rootRef),
    windowId: Number.isFinite(raw?.windowId) ? Math.trunc(raw.windowId) : undefined,
    pid: Number.isFinite(raw?.pid) ? Math.trunc(raw.pid) : undefined,
    appName: toOptionalString(raw?.appName),
    bundleId: toOptionalString(raw?.bundleId),
    title: toOptionalString(raw?.title) ?? "",
    role: toOptionalString(raw?.role),
    subrole: toOptionalString(raw?.subrole),
    framePoints: { x: toFiniteNumber(frame.x, 0), y: toFiniteNumber(frame.y, 0), w: Math.max(1, toFiniteNumber(frame.w, 1)), h: Math.max(1, toFiniteNumber(frame.h, 1)) },
    scaleFactor: Math.max(1, toFiniteNumber(raw?.scaleFactor, 1)),
    zOrder: Math.trunc(toFiniteNumber(raw?.zOrder, 0)),
    isMinimized: raw?.isMinimized === true,
    isOnscreen: raw?.isOnscreen === true,
    isMain: raw?.isMain === true,
    isFocused: raw?.isFocused === true,
    isModal: raw?.isModal === true,
    metadata: raw?.metadata && typeof raw.metadata === "object" ? raw.metadata : {},
  };
}

async function isExecutable(filePath: string): Promise<boolean> {
  try { await access(filePath, fsConstants.X_OK); return true; } catch { return false; }
}

async function sleep(ms: number, signal?: AbortSignal): Promise<void> {
  signal?.throwIfAborted();
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => { signal?.removeEventListener("abort", onAbort); resolve(); }, ms);
    const onAbort = () => { clearTimeout(timer); reject(new Error("Operation aborted.")); };
    signal?.addEventListener("abort", onAbort, { once: true });
  });
}

class HelperArtifactMismatch extends Error {}

/**
 * Whether the executable a running helper reports is this app's helper.
 * Gatekeeper may relocate an exact signed helper without changing its bytes
 * (App Translocation), so a copy under the user's AppTranslocation directory
 * passes too, but only when its whole bundle matches byte for byte and both
 * code signatures validate. A filename or signing team alone never passes,
 * and quarantine is never removed.
 */
export async function verifyHelperExecutable(actual: string, expected: string, signal?: AbortSignal): Promise<boolean> {
  signal?.throwIfAborted();
  const [actualPath, expectedPath] = await Promise.all([
    realpath(actual).catch(() => path.resolve(actual)),
    realpath(expected).catch(() => path.resolve(expected)),
  ]);
  if (actualPath === expectedPath) return true;
  if (process.platform !== "darwin") return false;
  const options = { timeout: 5_000, maxBuffer: 4096, ...(signal ? { signal } : {}) };
  try {
    if (actual.split(path.sep).includes("..")) return false;
    // Unlike TMPDIR, this system value cannot point validation at an imitation of the translocation directory.
    const result = await run("/usr/bin/getconf", ["DARWIN_USER_TEMP_DIR"], options);
    const temporaryRoot = await realpath(result.stdout.trim());
    const parts = path.relative(temporaryRoot, actualPath).split(path.sep);
    const expectedApp = path.dirname(path.dirname(path.dirname(expectedPath)));
    const actualApp = path.dirname(path.dirname(path.dirname(actualPath)));
    // The randomised layout in between is not an Apple API: only the user directory and
    // the bundle's own executable matter, and matching bytes below supply identity.
    if (parts[0] !== "AppTranslocation" || parts.length < 5
      || parts.slice(-3).join(path.sep) !== path.join("Contents", "MacOS", path.basename(expectedPath))
      || path.basename(actualApp) !== path.basename(expectedApp) || !expectedApp.endsWith(".app")) return false;
    const [actualDigest, expectedDigest] = await Promise.all([bundleDigest(actualApp, signal), bundleDigest(expectedApp, signal)]);
    if (actualDigest !== expectedDigest) return false;
    const executable = await run("/usr/bin/plutil", ["-extract", "CFBundleExecutable", "raw", "-o", "-", path.join(expectedApp, "Contents", "Info.plist")], options);
    if (executable.stdout.trim() !== path.basename(expectedPath)) return false;
    // The digest covers the signatures too; verification also rejects identical but unsealed copies.
    for (const app of [expectedApp, actualApp]) {
      try {
        await run("/usr/bin/codesign", ["--verify", "--strict", app], { timeout: 10_000, ...(signal ? { signal } : {}) });
      } catch (error: any) {
        if (Number.isInteger(error?.code) && !error.killed && !error.signal) return false;
        throw error;
      }
    }
    signal?.throwIfAborted();
    return true;
  } catch (error: any) {
    signal?.throwIfAborted();
    if (error instanceof HelperArtifactMismatch || error?.code === "ENOENT") return false;
    // A failed inspection is no evidence of a different helper: report it rather than restart a possibly busy one.
    throw new Error("Unable to verify the running computer helper identity.", { cause: error });
  }
}

async function bundleDigest(root: string, signal?: AbortSignal): Promise<string> {
  const digest = createHash("sha256");
  let entries = 0, bytes = 0;
  async function visit(relative: string): Promise<void> {
    signal?.throwIfAborted();
    const filename = path.join(root, relative), info = await lstat(filename);
    if (++entries > 128 || info.isSymbolicLink() || (!info.isDirectory() && !info.isFile())) throw new HelperArtifactMismatch("Unexpected helper contents.");
    digest.update(`${info.isDirectory() ? "directory" : "file"}\0${relative}\0${info.mode & 0o777}\0`);
    if (info.isDirectory()) {
      for (const name of (await readdir(filename)).sort()) await visit(path.join(relative, name));
    } else {
      bytes += info.size;
      if (bytes > 64 * 1024 * 1024) throw new HelperArtifactMismatch("Helper exceeds its expected size.");
      digest.update(await readFile(filename)); digest.update("\0");
    }
  }
  await visit("");
  return digest.digest("hex");
}
