import { join } from "node:path";

import { app, powerMonitor, utilityProcess } from "electron";

import { createDefaultConnectedFolderIndexEmbedder, defaultUseGpu, indexEmbeddingModelInfo, type ConnectedFolderIndexEmbedder } from "../../src/local/index/embedder.js";
import type { IndexWorkerLauncher } from "../../src/local/index/index-worker-process.js";

/**
 * The index worker as an Electron utility process (docs/index-and-recall.md).
 * Its entry is compiled code inside `app.asar`, so it starts under the app's
 * own fuses: no `RunAsNode`, no Node options, ASAR integrity checked. Electron
 * ends it when the app quits, and it ends itself if the app goes away
 * without that (src/local/index/index-worker.ts).
 */
export const electronIndexWorkerLauncher: IndexWorkerLauncher = (entry) => {
  const child = utilityProcess.fork(entry, [], { serviceName: "AmpleFile Index", stdio: "ignore" });
  let exited = false;
  const exitListeners: Array<(code: number | null) => void> = [];
  child.once("exit", (code) => {
    exited = true;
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
};

/**
 * The index's embedder in the desktop app: the shipped model, read from the
 * app's resources when packaged (outside `app.asar`; the worker checks its
 * checksum before first use) and from the build's cache otherwise.
 */
export function createDesktopIndexEmbedder(): ConnectedFolderIndexEmbedder {
  return createDefaultConnectedFolderIndexEmbedder({
    launcher: electronIndexWorkerLauncher,
    // The GPU with enough memory and on mains power; asked at each worker start.
    gpu: () => defaultUseGpu({ onBattery: powerMonitor.isOnBatteryPower() }),
    ...(app.isPackaged ? { modelPath: join(process.resourcesPath, "index-model", indexEmbeddingModelInfo.file) } : {}),
  });
}
