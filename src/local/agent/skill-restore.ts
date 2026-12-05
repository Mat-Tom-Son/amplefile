/**
 * Putting back a Skill that an earlier AmpleFile moved into Recently Deleted.
 * AmpleFile no longer installs or removes Skills; what it removed before stays
 * restorable until its retention ends.
 */
import { lstat, mkdir, open, readdir, realpath } from "node:fs/promises";
import { basename, dirname, extname, isAbsolute, join, relative, resolve, sep } from "node:path";

import {
  hasExplicitPiProjectMutationTrust,
  resolvePiRuntime,
  type PiRuntimeProvider,
} from "./pi-runtime-config.js";

function skillFrontmatterName(markdown: string): string | null {
  const frontmatter = /^---\s*\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/.exec(markdown)?.[1];
  if (!frontmatter) return null;
  const rawName = /^name\s*:\s*(.+?)\s*$/im.exec(frontmatter)?.[1]?.trim();
  if (!rawName) return null;
  const unquoted = rawName.replace(/^(?:"([\s\S]*)"|'([\s\S]*)')$/, (_match, doubleQuoted, singleQuoted) => doubleQuoted ?? singleQuoted ?? "");
  return unquoted.trim() || null;
}


/** Restoring would put a second Skill under a name Pi already loads in that scope, or over an existing folder. */
export class PiSkillRestoreConflictError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "PiSkillRestoreConflictError";
  }
}

/**
 * Puts a removed Skill back into the same scope's import root at the same
 * path inside it, through `putBack`, which moves the kept folder to the
 * destination it is given. The destination is re-derived from the current
 * runtime, never taken from the record, and every folder above it that
 * already exists must be an ordinary directory inside the root.
 *
 * Pi loads only the first Skill of a given name, so a restore that would sit
 * beside a Skill of the same name — such as the same Skill imported again in
 * the meantime — is refused with PiSkillRestoreConflictError rather than
 * renamed into a Skill that silently does not load. An occupied destination
 * folder is refused the same way; nothing is merged or replaced.
 */
export async function restorePiSkill<R>(
  connectedFolderRoot: string,
  input: {
    scope: "user" | "project";
    relativePath: string;
    skillName: string;
    putBack: (destination: string) => Promise<R>;
  },
  runtimeProvider?: PiRuntimeProvider,
): Promise<{ scope: "user" | "project"; restoredPath: string; restored: R }> {
  const runtime = await resolvePiRuntime(connectedFolderRoot, runtimeProvider, { requestProjectTrust: false });
  if (input.scope === "project" && !hasExplicitPiProjectMutationTrust(runtime)) {
    throw new Error("Trust this Connected Folder before restoring Connected Folder–scoped Skills.");
  }
  const segments = input.relativePath.split("/");
  if (!segments.length || segments.some((segment) => (
    !segment || segment === "." || segment === ".." || /[\\\u0000-\u001f:]/.test(segment)
  ))) {
    throw new Error("The kept Skill's path is invalid.");
  }
  const root = piSkillsRoot(connectedFolderRoot, runtime.agentDir, input.scope);
  await mkdir(root, { recursive: true });
  const realRoot = await realpath(root);
  const destination = join(root, ...segments);
  const where = input.scope === "project" ? "in this Connected Folder" : "Everywhere";
  let ancestor = root;
  for (const segment of segments.slice(0, -1)) {
    ancestor = join(ancestor, segment);
    const info = await lstat(ancestor).catch(() => null);
    if (!info) break;
    if (info.isSymbolicLink() || !info.isDirectory()) {
      throw new PiSkillRestoreConflictError(`${relative(root, ancestor)} is not an ordinary folder, so the Skill cannot go back inside it.`);
    }
    const realRelative = relative(realRoot, await realpath(ancestor));
    if (!realRelative || realRelative.startsWith("..") || isAbsolute(realRelative)) {
      throw new Error("The Skill's folder resolves outside AmpleFile's import root, so it cannot go back there.");
    }
  }
  const sameName = await findPiSkillNamed(root, input.skillName);
  if (sameName) {
    throw new PiSkillRestoreConflictError(
      `A Skill named "${input.skillName}" is already installed ${where} (${relative(root, dirname(sameName)).split(sep).join("/") || "."}). `
        + "Remove that one first, then restore this one.",
    );
  }
  if (await lstat(destination).catch(() => null)) {
    throw new PiSkillRestoreConflictError(
      `Something is already at ${input.relativePath} ${where}. Remove it, then restore this Skill.`,
    );
  }
  const restored = await input.putBack(destination);
  return { scope: input.scope, restoredPath: destination, restored };
}

function piSkillsRoot(connectedFolderRoot: string, agentDir: string, scope: "user" | "project"): string {
  return resolve(scope === "project" ? join(connectedFolderRoot, ".pi", "skills") : join(agentDir, "skills"));
}

/** Pi's rule for a SKILL.md's name: the frontmatter `name`, else the folder that holds it. */
async function piSkillName(skillFile: string): Promise<string> {
  return skillFrontmatterName(await readSkillHead(skillFile) ?? "") ?? basename(dirname(skillFile));
}

/** The start of a Skill file, enough for its frontmatter; null when it cannot be read. */
async function readSkillHead(path: string): Promise<string | null> {
  const handle = await open(path, "r").catch(() => null);
  if (!handle) return null;
  try {
    const buffer = Buffer.alloc(maxSkillHeadBytes);
    const { bytesRead } = await handle.read(buffer, 0, buffer.length, 0);
    return buffer.subarray(0, bytesRead).toString("utf8");
  } catch {
    return null;
  } finally {
    await handle.close().catch(() => undefined);
  }
}

/**
 * The first Skill in an import root that Pi would load under `name`, walked
 * the way Pi walks a skills folder: a folder holding SKILL.md is one Skill,
 * dot-folders and node_modules are skipped, and a root-level Markdown file
 * with a frontmatter name counts too. Links are not followed. The walk is
 * bounded; past the bound it stops looking rather than guessing.
 */
async function findPiSkillNamed(root: string, name: string): Promise<string | null> {
  const stack = [root];
  let visited = 0;
  while (stack.length) {
    const dir = stack.pop()!;
    const entries = await readdir(dir, { withFileTypes: true }).catch(() => null);
    if (!entries) continue;
    const skillFile = entries.find((entry) => entry.name === "SKILL.md" && entry.isFile());
    if (skillFile) {
      if (await piSkillName(join(dir, skillFile.name)) === name) return join(dir, skillFile.name);
      continue;
    }
    for (const entry of entries) {
      if (++visited > maxSkillScanEntries) return null;
      if (entry.name.startsWith(".") || entry.name === "node_modules") continue;
      const path = join(dir, entry.name);
      if (entry.isDirectory()) stack.push(path);
      else if (dir === root && entry.isFile() && extname(entry.name) === ".md") {
        if (skillFrontmatterName(await readSkillHead(path) ?? "") === name) return path;
      }
    }
  }
  return null;
}

const maxSkillHeadBytes = 64 * 1024;
const maxSkillScanEntries = 64 * 1024;
