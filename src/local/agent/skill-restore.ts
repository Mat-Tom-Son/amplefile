/**
 * Putting back a Skill that an earlier AmpleFile moved into Recently Deleted.
 * AmpleFile no longer installs or removes Skills; what it removed before stays
 * restorable until its retention ends.
 */
import { lstat, mkdir, open, readdir } from "node:fs/promises";
import { homedir } from "node:os";
import { basename, dirname, extname, join, relative, resolve, sep } from "node:path";

import { ordinaryDirectoryRoot, withOrdinaryDirectory } from "../ordinary-directory.js";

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

/** Put the retained Skill back in its original scope, at an unoccupied name and path. */
export async function restorePiSkill(
  connectedFolderRoot: string,
  input: {
    scope: "user" | "project";
    relativePath: string;
    skillName: string;
    putBack: (destination: string) => Promise<unknown>;
  },
): Promise<string> {
  const segments = input.relativePath.split("/");
  if (segments.some(segment => !segment || segment === "." || segment === ".." || /[\\\u0000-\u001f:]/.test(segment))) {
    throw new Error("The kept Skill's path is invalid.");
  }
  const project = input.scope === "project";
  const base = project ? connectedFolderRoot : resolve(process.env.PI_CODING_AGENT_DIR?.trim() || join(homedir(), ".pi", "agent"));
  const folders = project ? [".pi", "skills"] : ["skills"];
  const root = join(base, ...folders);
  if (!project) await mkdir(base, { recursive: true });
  const where = project ? "in this Connected Folder" : "Everywhere";
  try {
    return await withOrdinaryDirectory(await ordinaryDirectoryRoot(base), [...folders, ...segments.slice(0, -1)], async (parent, checkParent) => {
      const sameName = await findPiSkillNamed(root, input.skillName);
      if (sameName) throw new PiSkillRestoreConflictError(
        `A Skill named "${input.skillName}" is already installed ${where} (${relative(root, dirname(sameName)).split(sep).join("/") || "."}). Remove that one first, then restore this one.`,
      );
      const destination = join(parent, segments.at(-1)!);
      const occupied = await lstat(destination).catch((error: NodeJS.ErrnoException) => { if (error.code !== "ENOENT") throw error; });
      if (occupied) throw new PiSkillRestoreConflictError(`Something is already at ${input.relativePath} ${where}. Remove it, then restore this Skill.`);
      await checkParent();
      await input.putBack(destination);
      return join(root, ...segments);
    });
  } catch (error) {
    if (["ENOTDIR", "ELOOP"].includes((error as NodeJS.ErrnoException).code ?? "")) {
      throw new PiSkillRestoreConflictError("The Skill's path goes through a link or a file. Restore the ordinary folder and try Put Back again.");
    }
    throw error;
  }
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
