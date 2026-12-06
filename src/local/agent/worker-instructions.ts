import { createHash } from "node:crypto";
import { mkdir, readFile, rename, writeFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";

/** Instructions ride every turn's system prompt; this only guards against a runaway value. */
export const maximumWorkerInstructionsLength = 1024 * 1024;

interface InstructionsFile {
  version: 2;
  scopes: Record<string, { instructions: string }>;
}

export interface WorkerInstructionsStore {
  getInstructions(connectedFolderRoot: string): Promise<string>;
  setInstructions(connectedFolderRoot: string, instructions: string): Promise<void>;
}

export function appendWorkerInstructions(base: string[], instructions: string | undefined): string[] {
  const value = instructions?.trim();
  return value ? [...base, `## Worker instructions\n\n${value}`] : base;
}

/**
 * Machine-local Worker instructions for each portable Connected Folder identity.
 */
export class WorkerInstructions implements WorkerInstructionsStore {
  #writeQueue = Promise.resolve();

  constructor(private readonly filePath: string) {}

  async getInstructions(connectedFolderRoot: string): Promise<string> {
    const data = await this.#read();
    return data.scopes[await this.#scopeKey(connectedFolderRoot)]?.instructions ?? "";
  }

  async setInstructions(connectedFolderRoot: string, instructions: string): Promise<void> {
    const normalized = normalizeWorkerInstructions(instructions);
    const scope = await this.#scopeKey(connectedFolderRoot);
    const write = this.#writeQueue.then(async () => {
      const data = await this.#read();
      if (normalized) data.scopes[scope] = { instructions: normalized };
      else delete data.scopes[scope];
      await this.#write(data);
    });
    this.#writeQueue = write.catch(() => undefined);
    await write;
  }

  async #write(data: InstructionsFile): Promise<void> {
    await mkdir(dirname(this.filePath), { recursive: true });
    const temporaryPath = `${this.filePath}.${process.pid}.tmp`;
    await writeFile(temporaryPath, `${JSON.stringify(data, null, 2)}\n`, { encoding: "utf8", mode: 0o600 });
    await rename(temporaryPath, this.filePath);
  }

  async #read(): Promise<InstructionsFile> {
    let source: string;
    try {
      source = await readFile(this.filePath, "utf8");
    } catch (error) {
      if (isMissingFile(error)) return { version: 2, scopes: {} };
      throw error;
    }
    const parsed = JSON.parse(source);
    if (parsed?.version !== 2 || !parsed.scopes || typeof parsed.scopes !== "object" || Array.isArray(parsed.scopes)) {
      throw new Error("The saved Worker instructions could not be read.");
    }
    const scopes: InstructionsFile["scopes"] = {};
    for (const [scope, entry] of Object.entries(parsed.scopes) as [string, { instructions?: unknown }][]) {
      if (typeof entry?.instructions === "string" && entry.instructions) {
        scopes[scope] = { instructions: normalizeWorkerInstructions(entry.instructions) };
      }
    }
    return { version: 2, scopes };
  }

  async #scopeKey(connectedFolderRoot: string): Promise<string> {
    const normalizedRoot = rootKey(connectedFolderRoot);
    try {
      const source = await readFile(join(connectedFolderRoot, ".amplefile", "connected-folder.json"), "utf8");
      const parsed = JSON.parse(source) as { id?: unknown };
      if (typeof parsed.id === "string" && parsed.id.trim()) return `connected-folder:${parsed.id.trim()}`;
    } catch {
      // Unregistered test and management roots fall back to a non-content path key.
    }
    return `root:${createHash("sha256").update(normalizedRoot).digest("hex")}`;
  }
}

export function normalizeWorkerInstructions(value: string): string {
  const normalized = value.replace(/\r\n?/g, "\n").trim();
  if (normalized.length > maximumWorkerInstructionsLength) {
    throw new Error(`Worker instructions must be ${maximumWorkerInstructionsLength.toLocaleString()} characters or fewer.`);
  }
  if (/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(normalized)) {
    throw new Error("Worker instructions contain unsupported control characters.");
  }
  return normalized;
}

function rootKey(rootPath: string): string {
  const normalized = resolve(rootPath);
  return process.platform === "win32" ? normalized.toLowerCase() : normalized;
}

function isMissingFile(error: unknown): boolean {
  return Boolean(error && typeof error === "object" && "code" in error && error.code === "ENOENT");
}
