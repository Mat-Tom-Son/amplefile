/** Linux Computer Control transport, adapted from pi-computer-use (MIT, see LICENSE). */
import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process";
import { randomUUID } from "node:crypto";
const COMMAND_TIMEOUT_MS = 15_000;
const LINUX_HELPER_PROTOCOL_VERSION = 4;
type Pending<T> = { resolve(value: T): void; reject(error: Error): void; timer: ReturnType<typeof setTimeout> };

async function waitForShared<T>(promise: Promise<T>, signal?: AbortSignal): Promise<T> {
  if (!signal) return await promise;
  if (signal.aborted) throw new Error("Operation aborted.");
  return await new Promise<T>((resolve, reject) => {
    const onAbort = () => reject(new Error("Operation aborted."));
    signal.addEventListener("abort", onAbort, { once: true });
    promise.then(
      (value) => {
        signal.removeEventListener("abort", onAbort);
        resolve(value);
      },
      (error) => {
        signal.removeEventListener("abort", onAbort);
        reject(error);
      },
    );
  });
}

export class LinuxHelperClient {
  private child?: ChildProcessWithoutNullStreams;
  private processPromise?: Promise<ChildProcessWithoutNullStreams>;
  private stopping?: Promise<void>;
  private buffer = "";
  private pending = new Map<string, Pending<unknown>>();
  constructor(private readonly helperPath: string) {}

  async dispose(): Promise<void> {
    if (this.stopping) await this.stopping;
    if (this.child) await this.stopProcess(this.child);
  }

  private stopProcess(child: ChildProcessWithoutNullStreams): Promise<void> {
    if (this.stopping) return this.stopping;
    if (child.exitCode !== null || child.signalCode !== null) return Promise.resolve();
    const drain = new Promise<void>(resolve => {
      const killTimer = setTimeout(() => child.kill("SIGKILL"), 500);
      child.once("close", () => { clearTimeout(killTimer); resolve(); });
      child.kill("SIGTERM");
    });
    this.stopping = drain;
    void drain.then(() => { if (this.stopping === drain) this.stopping = undefined; });
    return drain;
  }

  private rejectPending(error: Error): void {
    for (const pending of this.pending.values()) {
      clearTimeout(pending.timer);
      pending.reject(error);
    }
    this.pending.clear();
    this.buffer = "";
  }

  private async process(signal?: AbortSignal): Promise<ChildProcessWithoutNullStreams> {
    signal?.throwIfAborted();
    if (this.stopping) await waitForShared(this.stopping, signal);
    if (this.processPromise) return await waitForShared(this.processPromise, signal);
    if (this.child && this.child.exitCode === null && !this.child.killed) return this.child;
    if (!this.processPromise) {
      const processPromise = this.startProcess();
      this.processPromise = processPromise;
      processPromise.then(
        () => { if (this.processPromise === processPromise) this.processPromise = undefined; },
        () => { if (this.processPromise === processPromise) this.processPromise = undefined; },
      );
    }
    return await waitForShared(this.processPromise, signal);
  }

  private async startProcess(): Promise<ChildProcessWithoutNullStreams> {
    const child = spawn(this.helperPath, [], { stdio: ["pipe", "pipe", "pipe"] });
    child.stdout.setEncoding("utf8");
    child.stderr.resume();
    child.stdin.setDefaultEncoding("utf8");
    child.stdout.on("data", (chunk: string) => { if (this.child === child) this.onStdout(chunk); });
    child.on("exit", (code, signalName) => {
      if (this.child !== child) return;
      this.child = undefined;
      this.rejectPending(new Error(`Linux helper exited${signalName ? ` on ${signalName}` : ` with code ${code ?? "unknown"}`}.`));
    });
    child.on("error", (error) => {
      if (this.child !== child) return;
      this.child = undefined;
      this.rejectPending(error);
    });
    this.child = child;
    this.buffer = "";
    return await new Promise<ChildProcessWithoutNullStreams>((resolve, reject) => {
      child.once("spawn", () => resolve(child));
      child.once("error", reject);
    });
  }

  private onStdout(chunk: string): void {
    this.buffer += chunk;
    for (;;) {
      const newline = this.buffer.indexOf("\n");
      if (newline < 0) return;
      const line = this.buffer.slice(0, newline).trim();
      this.buffer = this.buffer.slice(newline + 1);
      if (!line) continue;
      let parsed: any;
      try { parsed = JSON.parse(line); } catch { continue; }
      const pending = this.pending.get(parsed.id);
      if (!pending) continue;
      this.pending.delete(parsed.id);
      clearTimeout(pending.timer);
      if (parsed.protocolVersion !== LINUX_HELPER_PROTOCOL_VERSION) {
        pending.reject(new Error(`Linux helper protocol mismatch: expected ${LINUX_HELPER_PROTOCOL_VERSION}, got ${parsed.protocolVersion ?? "unknown"}. Restart AmpleFile to use the installed helper.`));
      } else if (parsed.ok === true) {
        pending.resolve(parsed.result);
      } else {
        const error = new Error(parsed.error?.message ?? "Linux helper command failed.") as Error & { code?: string };
        error.code = parsed.error?.code;
        pending.reject(error);
      }
    }
  }

  async command<T>(cmd: string, args: Record<string, unknown> = {}, options?: { timeoutMs?: number; signal?: AbortSignal }): Promise<T> {
    options?.signal?.throwIfAborted();
    const child = await this.process(options?.signal);
    options?.signal?.throwIfAborted();
    if (child.killed) throw new Error("Linux helper is stopping. Observe again before continuing.");
    const id = randomUUID();
    const timeoutMs = options?.timeoutMs ?? COMMAND_TIMEOUT_MS;
    return await new Promise<T>((resolve, reject) => {
      let stopping = false;
      const stop = (message: string) => {
        if (stopping) return;
        stopping = true;
        clearTimeout(timer);
        options?.signal?.removeEventListener("abort", onAbort);
        // A dispatched operation may already have effects. Drain the
        // helper before releasing the shared physical-input scheduler.
        // Never replay it, and invalidate every old native reference.
        const interrupted = Object.assign(new Error(message), { code: "interrupted_unknown" });
        this.pending.delete(id);
        void this.stopProcess(child).then(() => reject(interrupted));
      };
      const onAbort = () => stop("Computer operation interrupted; its external effects are uncertain. Observe again before continuing.");
      const timer = setTimeout(() => stop(`Computer helper '${cmd}' timed out; its external effects are uncertain.`), timeoutMs);
      this.pending.set(id, {
        resolve: (value) => { options?.signal?.removeEventListener("abort", onAbort); resolve(value as T); },
        reject: (error) => { options?.signal?.removeEventListener("abort", onAbort); reject(error); },
        timer,
      });
      options?.signal?.addEventListener("abort", onAbort, { once: true });
      if (options?.signal?.aborted) { onAbort(); return; }
      child.stdin.write(`${JSON.stringify({ protocolVersion: LINUX_HELPER_PROTOCOL_VERSION, id, cmd, args })}\n`, (error) => {
        if (!error || stopping) return;
        options?.signal?.removeEventListener("abort", onAbort);
        this.pending.delete(id);
        clearTimeout(timer);
        reject(error);
      });
    });
  }
}
