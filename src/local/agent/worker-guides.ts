/**
 * Guides AmpleFile writes for its Workers: how to do a job the window offers,
 * such as Set Up for Me. A guide is an ordinary file that whichever harness runs
 * the Chat reads with its own tools, when the work it covers is asked for. The
 * Worker's standing instructions say which guides there are and where.
 *
 * The files are kept under the app's state root, outside every Connected
 * Folder, and written again at each start so they match the running build.
 */
import { existsSync, readFileSync } from "node:fs";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

interface WorkerGuide { file: string; covers: string }

const guides: WorkerGuide[] = [
  { file: "use-the-browser.md", covers: "reading and interacting with a page in the built-in browser" },
  { file: "set-up-connected-folder.md", covers: "setting up, organizing or tidying this Connected Folder, getting started with it, or giving it a look (the window's Set Up for Me and Organize ask for this)" },
];

/** Where the guides ship: beside the host package's manifest. */
function shippedGuidesRoot(): string {
  let dir = dirname(fileURLToPath(import.meta.url));
  while (dirname(dir) !== dir) {
    const manifest = join(dir, "package.json");
    if (existsSync(manifest)) {
      try { if (JSON.parse(readFileSync(manifest, "utf8")).name === "amplefile-desktop") return join(dir, "resources", "guides"); } catch { /* Keep walking to the host package. */ }
    }
    dir = dirname(dir);
  }
  throw new Error("AmpleFile's Worker guides could not be located.");
}

const installedGuidesRoot = (stateRoot: string) => join(stateRoot, "guides");

/** Puts this build's guides where a harness can read them. */
export async function installWorkerGuides(stateRoot: string): Promise<void> {
  const target = installedGuidesRoot(stateRoot);
  await mkdir(target, { recursive: true, mode: 0o700 });
  for (const guide of guides) await writeFile(join(target, guide.file), await readFile(join(shippedGuidesRoot(), guide.file)));
}

/** The part of a Worker's standing instructions that names the guides. */
export function workerGuidesNote(stateRoot: string): string {
  return [
    "## AmpleFile's guides",
    "",
    "Before starting work a guide covers, read that guide in full and follow it:",
    "",
    ...guides.map(guide => `- \`${join(installedGuidesRoot(stateRoot), guide.file)}\`: ${guide.covers}.`),
  ].join("\n");
}
