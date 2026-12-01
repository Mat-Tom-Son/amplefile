/** IPC, deadlines in the parent, and an independent parent/memory watch are shared by both document readers. */
import { once } from "node:events";
import { setPriority } from "node:os";
import { Worker } from "node:worker_threads";
import { indexReaderBounds as bounds } from "./reader-contract.js";

export async function openReaderChannel() {
  /**
   * Parent watch on a thread of its own, so it runs while PDF.js holds the main
   * thread: when the host is gone (the parent changed), the whole process ends.
   * A thread's own `process.exit` would end only the thread.
   */
  const watch = new Worker(`const { workerData } = require("node:worker_threads");
  setInterval(() => { if (process.ppid !== workerData.parent || process.memoryUsage.rss() > workerData.limit) process.kill(process.pid, "SIGKILL"); }, 250);`, { eval: true, execArgv: [], workerData: { parent: process.ppid, limit: bounds.residentBytes } });
  await once(watch, "online");
  watch.unref();

  interface ParentPort {
    postMessage(message: unknown): void;
    on(event: "message", listener: (event: { data: unknown }) => void): void;
  }

  const parentPort = (process as unknown as { parentPort?: ParentPort }).parentPort;
  const send = (message: Record<string, unknown>): void => {
    if (parentPort) parentPort.postMessage(message);
    else if (process.connected) process.send?.(message);
  };

  // PDF.js reports damaged files on the console; those reports are not the app's.
  for (const method of ["log", "info", "warn", "error", "debug"] as const) console[method] = () => undefined;

  // Indexing is background work: below the app and the person's other work.
  try { setPriority(0, 10); } catch { /* Not permitted here; run at normal priority. */ }
  return (read: (message: unknown) => Promise<Record<string, unknown>>) => {
    const handle = (message: unknown) => { read(message).then(send, () => process.exit(1)); };
    if (parentPort) {
      parentPort.on("message", (event) => handle(event.data));
    } else {
      process.on("message", handle);
      // The host's end of the channel closed: it quit or died. Never linger.
      process.on("disconnect", () => process.exit(0));
    }

    send({ type: "ready" });
  };
}
