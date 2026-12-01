// node-llama-cpp probes a Linux prebuild in a disposable process before using
// it. Only Electron's main process can launch that child with RunAsNode off.
import { join } from "node:path";
import { app, utilityProcess } from "electron";

export function startLinuxIndexBindingProbe(gpu: unknown, answer: (passed: boolean) => void): () => void {
  if (gpu !== false && gpu !== "vulkan" && gpu !== "cuda") {
    answer(false);
    return () => {};
  }
  const name = "linux-x64" + (gpu ? "-" + gpu : "");
  const modules = join(app.getAppPath(), "node_modules");
  const binaries = join(app.isPackaged ? app.getAppPath() + ".unpacked" : app.getAppPath(), "node_modules", "@node-llama-cpp");
  const bindingBinaryPath = join(binaries, name, "bins", name, "llama-addon.node");
  const extBackendsPath = gpu === "cuda" ? join(binaries, name + "-ext", "bins", name) : undefined;
  const entry = join(modules, "node-llama-cpp", "dist", "bindings", "utils", "testBindingBinary.js");
  let child: Electron.UtilityProcess;
  try {
    child = utilityProcess.fork(entry, [], {
      serviceName: "AmpleFile Index Runtime Check", stdio: "ignore",
      env: { ...process.env, TEST_BINDING_CP: "true" },
    });
  } catch {
    answer(false);
    return () => {};
  }
  let passed = false;
  let settled = false;
  const timeout = setTimeout(() => child.kill(), 30_000);
  child.on("message", message => {
    if (message?.type === "ready") child.postMessage({ type: "start", bindingBinaryPath, extBackendsPath, gpu });
    if (message?.type === "loaded") child.postMessage({ type: "test", bindingBinaryPath, extBackendsPath, gpu });
    if (message?.type === "done") { passed = true; child.postMessage({ type: "exit" }); }
  });
  child.once("exit", code => {
    clearTimeout(timeout);
    if (!settled) {
      settled = true;
      answer(passed && code === 0);
    }
  });
  return () => {
    if (settled) return;
    settled = true;
    clearTimeout(timeout);
    child.kill();
  };
}
