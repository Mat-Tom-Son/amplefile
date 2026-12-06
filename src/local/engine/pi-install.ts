import { spawn } from "node:child_process";
import { access, mkdir, mkdtemp, rename, rm } from "node:fs/promises";
import { dirname, join } from "node:path";

export const piPrefix = (home: string) => join(home, "tools", "pi");

/** npm's global layout lets the Pi driver recognize which installation it should update.
 * Only publish the prefix after npm exits. A cancelled download never exposes a partial pi. */
export async function installPi(home: string, engineBin: string, signal: AbortSignal) {
  const prefix = piPrefix(home);
  await mkdir(dirname(prefix), { recursive: true, mode: 0o700 });
  const stage = await mkdtemp(join(dirname(prefix), ".pi-"));
  try {
    signal.throwIfAborted();
    await new Promise<void>((resolve, reject) => {
      const child = spawn(join(engineBin, "npm"), ["install", "--global", "--prefix", stage,
        "--ignore-scripts", "@earendil-works/pi-coding-agent"], {
        cwd: stage, stdio: "ignore", env: { ...process.env, PATH: [engineBin, process.env.PATH].join(":") },
      });
      const cancel = () => { child.kill("SIGTERM"); };
      signal.addEventListener("abort", cancel, { once: true });
      child.once("error", reject);
      child.once("close", code => {
        signal.removeEventListener("abort", cancel);
        if (code === 0) resolve();
        else reject(new Error("Installation failed."));
      });
    });
    await access(join(stage, "bin", "pi"));
    signal.throwIfAborted();
    await rename(stage, prefix);
  } finally {
    await rm(stage, { recursive: true, force: true });
  }
}

export async function piInstance(home: string) {
  const pi = join(piPrefix(home), "bin", "pi");
  const installed = await access(pi).then(() => true, () => false);
  return { driver: "pi", enabled: true, config: {
    launchArgs: "--no-extensions --no-skills --no-prompt-templates",
    ...(installed ? { binaryPath: pi } : {}),
  } };
}
