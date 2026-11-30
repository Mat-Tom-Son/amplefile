import { randomUUID } from "node:crypto";
import { readFileSync, renameSync, writeFileSync } from "node:fs";

export type FolderSearchMode = "on" | "paused" | "off";
export interface FolderSearchPreference { mode: FolderSearchMode; pictures: boolean; dirty: boolean }
const defaults: FolderSearchPreference = { mode: "on", pictures: true, dirty: false };

/** One writer in the local API. Preferences follow the portable ID on this computer. */
export class SearchPreferences {
  #folders = new Map<string, FolderSearchPreference>();
  constructor(private readonly file?: string) {
    if (!file) return;
    try {
      const saved: unknown = JSON.parse(readFileSync(file, "utf8"));
      for (const [id, value] of Object.entries(saved ?? {})) {
        if (value && ["on", "off", "paused"].includes(value.mode)) this.#folders.set(id, { mode: value.mode, pictures: value.pictures !== false, dirty: value.dirty === true });
      }
    } catch (error) { if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error; }
  }
  get(id: string): FolderSearchPreference { return this.#folders.get(id) ?? defaults; }
  set(id: string, update: Partial<FolderSearchPreference>) {
    const before = this.get(id);
    const next = { ...before, ...update };
    if (next.mode === before.mode && next.pictures === before.pictures && next.dirty === before.dirty) return;
    const folders = new Map(this.#folders);
    if (next.mode === "on" && next.pictures && !next.dirty) folders.delete(id);
    else folders.set(id, next);
    if (this.file) {
      const temporary = this.file + "." + randomUUID() + ".tmp";
      writeFileSync(temporary, JSON.stringify(Object.fromEntries(folders)), { mode: 0o600 });
      renameSync(temporary, this.file);
    }
    this.#folders = folders;
  }
}
