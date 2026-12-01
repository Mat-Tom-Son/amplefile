import { join } from "node:path";

import { app, utilityProcess } from "electron";

import { createDefaultConnectedFolderIndexEmbedder, indexEmbeddingModelInfo, type ConnectedFolderIndexEmbedder } from "../../src/local/index/embedder.js";
import type { IndexWorkerLauncher, IndexWorkerLaunchOptions, IndexWorkerProcess } from "../../src/local/index/index-worker-process.js";
import { IndexReader } from "../../src/local/index/reader.js";
import { startLinuxIndexBindingProbe } from "./linux-index-binding-probe.js";

/**
 * The index worker, and the index reader, as Electron utility processes (docs/index-and-recall.md).
 * Its entry is compiled code inside `app.asar`, so it starts under the app's
 * own fuses: no `RunAsNode`, no Node options, ASAR integrity checked. Electron
 * ends it when the app quits, and it ends itself if the app goes away
 * without that (src/local/index/index-worker.ts).
 */
function launchIndexUtility(entry: string, options: IndexWorkerLaunchOptions = {}, probeBindings = false): IndexWorkerProcess {
  const child = utilityProcess.fork(entry, [], {
    serviceName: options.serviceName ?? "AmpleFile Index",
    stdio: "ignore",
    ...(probeBindings ? { env: { ...process.env, AMPLEFILE_INDEX_BINDING_PROBE: "1" } } : {}),
    // A utility process takes V8's flags as a Chromium switch, not as Node's own option.
    ...(options.heapMb ? { execArgv: [`--js-flags=--max-old-space-size=${Math.trunc(options.heapMb)}`] } : {}),
  });
  let exited = false;
  let stopProbe: (() => void) | undefined;
  if (probeBindings) child.on("message", message => {
    if (message?.type !== "index-test-binding") return;
    stopProbe?.();
    stopProbe = startLinuxIndexBindingProbe(message.gpu, passed => {
      if (!exited) child.postMessage({ type: "index-binding-tested", gpu: message.gpu, passed });
    });
  });
  const exitListeners: Array<(code: number | null) => void> = [];
  child.once("exit", (code) => {
    exited = true;
    stopProbe?.();
    for (const listener of exitListeners.splice(0)) listener(code);
  });
  return {
    send: (message) => { if (!exited) child.postMessage(message); },
    onMessage: (listener) => { child.on("message", listener); },
    onExit: (listener) => { if (exited) listener(null); else exitListeners.push(listener); },
    kill: (force) => {
      if (exited) return;
      if (force && child.pid) { try { process.kill(child.pid, "SIGKILL"); } catch { /* Already gone. */ } } else child.kill();
    },
  };
}

export const electronIndexWorkerLauncher: IndexWorkerLauncher = (entry, options) => launchIndexUtility(entry, options);

/**
 * The index's embedder in the desktop app: the shipped model, read from the
 * app's resources when packaged (outside `app.asar`; the worker checks its
 * checksum before first use) and from the build's cache otherwise.
 */
export function createDesktopIndexEmbedder(): ConnectedFolderIndexEmbedder {
  return createDefaultConnectedFolderIndexEmbedder({
    launcher: (entry, options) => launchIndexUtility(entry, options, process.platform === "linux"),
    ...(app.isPackaged ? { modelPath: join(process.resourcesPath, "index-model", indexEmbeddingModelInfo.file) } : {}),
  });
}

/** The index's PDF reader in the desktop app: a utility process of its own, its entry inside `app.asar`. */
export function createDesktopIndexReader(): IndexReader {
  return new IndexReader({ launcher: electronIndexWorkerLauncher });
}
